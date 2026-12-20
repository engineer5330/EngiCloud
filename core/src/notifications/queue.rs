use super::*;
use channels::{SendError, Sent};
use rules::{matches, Rule};
use tokio::task::JoinSet;

struct Target {
    id: String,
    revision: i64,
    config: Channel,
    recipients: Vec<String>,
}

async fn targets(db: &mut SqliteConnection) -> Result<Vec<Target>> {
    let mut out = vec![];
    for row in sqlx::query(
        "SELECT id,revision,config FROM channels WHERE json_extract(config,'$.enabled')",
    )
    .fetch_all(&mut *db)
    .await?
    {
        let id: String = row.get("id");
        let config: Channel = serde_json::from_str(row.get("config"))?;
        let recipients = match config.kind.as_str() {
            "telegram" => {
                sqlx::query_scalar("SELECT id FROM recipients WHERE channel=? AND approved")
                    .bind(&id)
                    .fetch_all(&mut *db)
                    .await?
            }
            "email" => config.emails.clone(),
            _ => vec!["webhook".into()],
        };
        out.push(Target {
            id,
            revision: row.get("revision"),
            config,
            recipients,
        });
    }
    Ok(out)
}
struct Entry<'a> {
    key: &'a str,
    phase: &'a str,
    event: Option<i64>,
    due: i64,
    payload: &'a Value,
}
impl Entry<'_> {
    async fn insert(
        &self,
        db: &mut SqliteConnection,
        target: &Target,
        recipient: &str,
    ) -> Result<bool> {
        let dedup = digest(serde_json::to_vec(&(
            self.key, self.phase, &target.id, recipient,
        ))?);
        // The rule deadline is immutable. Provider backoff can move due many times.
        let written = sqlx::query(
            "INSERT OR IGNORE INTO deliveries
             (id,dedup,event,phase,channel,revision,recipient,time,due,eligible,status,payload)
             VALUES(?,?,?,?,?,?,?,?,?,?,'pending',?)",
        )
        .bind(secret()[..32].to_owned())
        .bind(dedup)
        .bind(self.event)
        .bind(self.phase)
        .bind(&target.id)
        .bind(target.revision)
        .bind(recipient)
        .bind(now())
        .bind(self.due)
        .bind(
            (self.due > self.payload["timestamp"].as_i64().unwrap_or(self.due)).then_some(self.due),
        )
        .bind(self.payload.to_string())
        .execute(&mut *db)
        .await?
        .rows_affected()
            > 0;
        if written && self.phase != "reminder" {
            if let Some(event) = self.event {
                note(db, event, "queued", &target.config.kind).await?;
            }
        }
        Ok(written)
    }
}
async fn note(db: &mut SqliteConnection, event: i64, kind: &str, detail: &str) -> Result<()> {
    sqlx::query("INSERT INTO timeline VALUES(?,?,?,?)")
        .bind(event)
        .bind(now())
        .bind(kind)
        .bind(detail)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn report(
    db: &mut SqliteConnection,
    schedule: &reports::Schedule,
    key: &str,
    payload: &Value,
) -> Result<()> {
    let entry = Entry {
        key,
        phase: &schedule.period,
        event: None,
        due: now(),
        payload,
    };
    for target in targets(db).await? {
        if target.config.kind == "webhook" || !schedule.channels.contains(&target.id) {
            continue;
        }
        for who in &target.recipients {
            if matches(&schedule.recipients, who) {
                entry.insert(db, &target, who).await?;
            }
        }
    }
    Ok(())
}
pub async fn test(app: &App, id: &str) -> Result<()> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let target = targets(&mut db)
        .await?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(BAD)?;
    if target.recipients.is_empty() {
        return Err(BAD);
    }
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM deliveries WHERE channel=? AND phase='test' AND time>?)",
    )
    .bind(id)
    .bind(now() - 10000)
    .fetch_one(&mut *db)
    .await?
    {
        return Err(SLOW);
    }
    let key = secret();
    let payload = json!({"eventType":"test","schemaVersion":1,"severity":"info","timestamp":now(),"status":"test","eventId":key,"dashboardUrl":dashboard()});
    let entry = Entry {
        key: &key,
        phase: "test",
        event: None,
        due: now(),
        payload: &payload,
    };
    for who in &target.recipients {
        entry.insert(&mut db, &target, who).await?;
    }
    db.commit().await?;
    app.changed("notifications", "");
    Ok(())
}

fn applicable<'a>(rules: &'a [Rule], event: &Event) -> Vec<&'a Rule> {
    let pinned = event.config["ruleId"].as_str().filter(|v| !v.is_empty());
    let mut found: Vec<_> = rules
        .iter()
        .filter(|r| pinned.is_none_or(|id| id == r.id) && r.accepts(event, event.time))
        .collect();
    if found.iter().any(|r| r.specific) {
        found.retain(|r| r.specific)
    }
    found
}

async fn route(
    db: &mut SqliteConnection,
    event: Event,
    rules: &[Rule],
    targets: &[Target],
    default_delay: i64,
) -> Result<()> {
    if event.phase == "escalated" {
        sqlx::query("UPDATE deliveries SET status='cancelled',finished=? WHERE event=?
            AND phase IN ('opened','reminder') AND status IN ('pending','retrying') AND json_extract(payload,'$.severity')<>'critical'")
            .bind(now()).bind(event.id).execute(&mut *db).await?;
    }
    let payload = event.payload();
    let selected = applicable(rules, &event);
    let implicit = rules.is_empty() && event.config["ruleId"].as_str().is_none_or(str::is_empty);
    let resolved = event.phase == "resolved";
    for channel in targets {
        let c = &channel.config;
        if event.source == "delivery"
            || !matches(&c.events, &event.kind)
            || !matches(&c.severities, &event.severity)
        {
            continue;
        }
        for recipient in &channel.recipients {
            // Point events (reboots, OOM, failed setups) cannot stay open.
            let instant = event.ended == Some(event.started);
            let mut first = implicit.then_some(if instant { 0 } else { default_delay });
            let mut reminders = std::collections::BTreeSet::new();
            for rule in &selected {
                if c.kind != "webhook" && !matches(&rule.recipients, recipient) {
                    continue;
                }
                let direct = rule.channels.contains(&channel.id);
                if direct {
                    first = Some(first.map_or(rule.delay_sec, |d: i64| d.min(rule.delay_sec)))
                }
                reminders.extend(rule.times(&channel.id));
            }
            if resolved {
                let prior = sqlx::query_scalar::<_,bool>(
                    "SELECT EXISTS(SELECT 1 FROM deliveries WHERE event=? AND channel=? AND revision=?
                     AND recipient=? AND status IN ('pending','sending','delivered','retrying')
                     AND (eligible IS NULL OR eligible<=?))",
                )
                .bind(event.id)
                .bind(&channel.id)
                .bind(channel.revision)
                .bind(recipient)
                .bind(event.ended.unwrap_or(event.time))
                .fetch_one(&mut *db)
                .await?;
                if !prior {
                    continue;
                }
                first = Some(0);
            }
            if let Some(delay) = first {
                let due = if instant {
                    event.time
                } else {
                    event.time.max(event.started + delay * 1000)
                };
                if resolved || instant || delay == 0 || event.ended.is_none_or(|end| end >= due) {
                    Entry {
                        key: &event.notice.to_string(),
                        event: Some(event.id),
                        phase: &event.phase,
                        payload: &payload,
                        due,
                    }
                    .insert(db, channel, recipient)
                    .await?;
                }
            }
            if !resolved
                && event.ended.is_none()
                && !event.ack
                && matches!(event.phase.as_str(), "opened" | "escalated")
            {
                for delay in reminders {
                    Entry {
                        key: &format!("{}:{delay}", event.notice),
                        event: Some(event.id),
                        phase: "reminder",
                        payload: &payload,
                        due: if event.phase == "escalated" {
                            event.time
                        } else {
                            event.started
                        } + delay * 1000,
                    }
                    .insert(db, channel, recipient)
                    .await?;
                }
            }
        }
    }
    sqlx::query("UPDATE notices SET routed=1 WHERE id=?")
        .bind(event.notice)
        .execute(db)
        .await?;
    Ok(())
}

// Short write transactions. No external await holds a SQLite connection.
async fn drain(app: &App) -> Result<bool> {
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM notices WHERE routed=0)")
        .fetch_one(&app.db)
        .await?
    {
        return Ok(false);
    }
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let targets = targets(&mut db).await?;
    let rules = rules::all(&mut db).await?;
    let default_delay = if targets.is_empty() || !rules.is_empty() {
        0
    } else {
        metrics::settings(&mut db).await?["delay"]
            .as_i64()
            .unwrap_or(60)
            .clamp(0, 3600)
    };
    let rows=sqlx::query("SELECT n.id AS notice,n.time,n.phase,n.severity AS level,e.*,m.last_success,m.failures,coalesce(s.config,m.config,'{}') AS config,coalesce(s.name,e.label,'EngiCloud') AS name
        FROM notices n JOIN events e ON n.event=e.id LEFT JOIN servers s ON s.id=e.server LEFT JOIN monitors m ON m.id=e.monitor WHERE n.routed=0 ORDER BY n.id LIMIT 8").fetch_all(&mut *db).await?;
    for row in rows {
        let event = Event {
            id: row.get("id"),
            notice: row.get("notice"),
            time: row.get("time"),
            started: row.get("started"),
            ended: row.get("ended"),
            ack: row.get("acknowledged"),
            kind: row.get("type"),
            phase: row.get("phase"),
            source: row.get("source"),
            resource: row.get("resource"),
            severity: row.get("level"),
            server: row.get::<Option<String>, _>("server").unwrap_or_default(),
            monitor: row.get::<Option<String>, _>("monitor").unwrap_or_default(),
            config: serde_json::from_str(row.get("config"))?,
            value: if row.get::<&str, _>("phase") == "resolved" {
                row.get::<Option<f64>, _>("recovered_value")
                    .or_else(|| row.get("value"))
            } else {
                row.get("value")
            },
            last_success: row.get("last_success"),
            failures: row.get("failures"),
            peak: row.get("peak"),
            threshold: row.get("threshold"),
            name: row.get("name"),
        };
        route(&mut db, event, &rules, &targets, default_delay).await?;
    }
    db.commit().await?;
    app.changed("notifications", "");
    Ok(true)
}

struct Job {
    id: String,
    channel: String,
    revision: i64,
    who: String,
    payload: Value,
    phase: String,
    attempt: i64,
}

async fn claim(app: &App) -> Result<Option<Job>> {
    let at = now();
    if !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM deliveries WHERE status IN ('pending','retrying') AND due<=?)",
    )
    .bind(at)
    .fetch_one(&app.db)
    .await?
    {
        return Ok(None);
    }
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let Some(row)=sqlx::query(
        "SELECT d.* FROM deliveries d LEFT JOIN channels c ON c.id=d.channel
         WHERE d.status IN ('pending','retrying') AND d.due<=?1 AND coalesce(c.cooldown,0)<=?1
         AND NOT EXISTS (SELECT 1 FROM deliveries x WHERE x.channel=d.channel AND x.status='sending')
         AND NOT EXISTS (SELECT 1 FROM deliveries x WHERE x.channel=d.channel AND x.finished>?1-300 AND x.status IN ('delivered','failed'))
         AND (d.phase NOT IN ('resolved','reminder') OR NOT EXISTS (
           SELECT 1 FROM deliveries x WHERE x.event=d.event AND x.channel=d.channel AND x.revision=d.revision
           AND x.recipient=d.recipient AND x.phase IN ('opened','escalated') AND x.status IN ('pending','retrying')))
         ORDER BY d.due,d.rowid LIMIT 1",
    ).bind(at).fetch_optional(&mut *db).await? else {return Ok(None)};
    let mut job = Job {
        id: row.get("id"),
        channel: row.get("channel"),
        revision: row.get("revision"),
        who: row.get("recipient"),
        payload: serde_json::from_str(row.get("payload"))?,
        phase: row.get("phase"),
        attempt: row.get::<i64, _>("attempts") + 1,
    };
    let event: Option<i64> = row.get("event");
    let mut stopped = None;
    if let Some(id) = event {
        let state=sqlx::query("SELECT e.server,e.resource,e.source,e.monitor,e.ended,e.acknowledged,
            s.offline,s.config,s.id IN (SELECT server FROM setup_maintenance) AS setup,m.suppress FROM events e
            LEFT JOIN servers s ON s.id=e.server LEFT JOIN monitors m ON m.id=e.monitor WHERE e.id=?").bind(id).fetch_one(&mut *db).await?;
        let ended: Option<i64> = state.get("ended");
        if (job.phase == "reminder" && (state.get::<bool, _>("acknowledged") || ended.is_some()))
            || (matches!(job.phase.as_str(), "opened" | "escalated")
                && ended
                    .zip(row.get::<Option<i64>, _>("eligible"))
                    .is_some_and(|(end, eligible)| end < eligible))
        {
            stopped = Some(("cancelled", "closed"));
        }
        if job.phase == "resolved"
            && !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM deliveries WHERE event=? AND channel=? AND revision=?
             AND recipient=? AND phase<>'resolved' AND status='delivered')",
            )
            .bind(id)
            .bind(&job.channel)
            .bind(job.revision)
            .bind(&job.who)
            .fetch_one(&mut *db)
            .await?
        {
            stopped = Some(("cancelled", "undelivered"));
        }
        if let Some(server) = state.get::<Option<&str>, _>("server") {
            let cfg: Value = serde_json::from_str(state.get("config"))?;
            let service = state.get::<&str, _>("source") == "service";
            let planned = maintenance::flags(
                &mut db,
                if service { "service" } else { "server" },
                server,
                if service { state.get("resource") } else { "" },
            )
            .await?
            .1;
            if planned
                || state.get::<bool, _>("setup")
                || cfg["maintenance"] == true
                || cfg["notifications"] == false
            {
                stopped = Some(("suppressed", "maintenance"))
            }
            if service && state.get::<Option<i64>, _>("offline").is_some() {
                stopped = Some(("suppressed", "offline"))
            }
        } else if state.get::<Option<bool>, _>("suppress") == Some(true) {
            stopped = Some(("suppressed", "maintenance"))
        }
        let quiet = rules::quiet(&mut db).await?;
        if stopped.is_none() && quiet.active(job.payload["severity"].as_str().unwrap_or(""), at) {
            stopped = Some((
                "suppressed",
                if quiet.summary {
                    "quiet"
                } else {
                    "quietNoSummary"
                },
            ));
        }
    }
    if let Some((status, reason)) = stopped {
        sqlx::query("UPDATE deliveries SET status=?,error=?,finished=? WHERE id=?")
            .bind(status)
            .bind(reason)
            .bind(at)
            .bind(&job.id)
            .execute(&mut *db)
            .await?;
        if let Some(id) = event {
            note(&mut db, id, status, reason).await?
        }
        db.commit().await?;
        return Ok(None);
    }
    // Group simultaneous failures only for conversational channels. A webhook
    // consumer receives each individual, independently signed event.
    if job.phase == "opened"
        && job.attempt == 1
        && job.who != "webhook"
        && (!job.payload["serverId"].is_null() || !job.payload["monitorId"].is_null())
    {
        let peers:Vec<String>=sqlx::query_scalar(
            "SELECT d.id FROM deliveries d JOIN events e ON e.id=d.event
             LEFT JOIN monitors m ON m.id=e.monitor LEFT JOIN servers s ON s.id=e.server
             WHERE d.phase='opened' AND d.channel=? AND d.revision=? AND d.recipient=?
             AND d.status='pending' AND d.due<=? AND d.attempts=0
             AND json_extract(d.payload,'$.eventType')=? AND json_extract(d.payload,'$.severity')=?
             AND d.id<>? AND e.ended IS NULL
             AND ((m.id IS NOT NULL AND NOT m.suppress AND json_extract(m.config,'$.enabled'))
              OR (s.id IS NOT NULL AND NOT json_extract(s.config,'$.maintenance') AND json_extract(s.config,'$.notifications')
                AND (e.source<>'service' OR s.offline IS NULL)
                AND NOT EXISTS (SELECT 1 FROM setup_maintenance WHERE server=s.id)
                AND NOT EXISTS (SELECT 1 FROM planned WHERE target=s.id AND end IS NULL AND suppress
                  AND (scope='server' OR (scope='service' AND e.source='service' AND unit=e.resource)))))
             ORDER BY d.due LIMIT 99",
        ).bind(&job.channel).bind(job.revision).bind(&job.who).bind(at)
            .bind(job.payload["eventType"].as_str()).bind(job.payload["severity"].as_str())
            .bind(&job.id).fetch_all(&mut *db).await?;
        if peers.len() >= 4 {
            job.payload["groupCount"] = json!(peers.len() + 1);
            sqlx::query("UPDATE deliveries SET grouped=?,status='sending',due=CAST(unixepoch('subsec')*1000 AS INTEGER),attempts=attempts+1 WHERE id IN (SELECT value FROM json_each(?))").bind(&job.id).bind(serde_json::to_string(&peers)?).execute(&mut *db).await?;
        }
    }
    sqlx::query("UPDATE deliveries SET status='sending',due=CAST(unixepoch('subsec')*1000 AS INTEGER),attempts=attempts+1 WHERE id=?").bind(&job.id).execute(&mut *db).await?;
    db.commit().await?;
    Ok(Some(job))
}

async fn dispatch(app: &App, job: &mut Job) -> Result<(Sent, u32)> {
    let cancel = || (Err(SendError::permanent("revoked")), 0);
    let Some(row) = sqlx::query("SELECT config,sealed FROM channels WHERE id=? AND revision=?")
        .bind(&job.channel)
        .bind(job.revision)
        .fetch_optional(&app.db)
        .await?
    else {
        return Ok(cancel());
    };
    let cfg: Channel = serde_json::from_str(row.get("config"))?;
    if !cfg.enabled {
        return Ok(cancel());
    }
    let mut locale = cfg.locale.clone();
    if cfg.kind == "telegram" {
        let Some(person)=sqlx::query("SELECT locale,events,severities,muted_until FROM recipients WHERE id=? AND channel=? AND approved").bind(&job.who).bind(&job.channel).fetch_optional(&app.db).await? else{return Ok(cancel())};
        locale = person.get("locale");
        if job.phase != "test"
            && (person.get::<i64, _>("muted_until") > now()
                || (job.payload["incidentId"].is_string()
                    && (!matches(
                        &serde_json::from_str::<Vec<String>>(person.get("events"))?,
                        job.payload["eventType"].as_str().unwrap_or(""),
                    ) || !matches(
                        &serde_json::from_str::<Vec<String>>(person.get("severities"))?,
                        job.payload["severity"].as_str().unwrap_or(""),
                    ))))
        {
            return Ok((Err(SendError::permanent("muted")), 0));
        }
    }
    let prefs = metrics::settings(&mut *app.db.acquire().await?).await?;
    if prefs["privacy"] == true {
        if let Some(obj) = job.payload.as_object_mut() {
            for key in [
                "host",
                "serverName",
                "name",
                "city",
                "country",
                "resource",
                "resources",
            ] {
                obj.remove(key);
            }
        }
    }
    if job.phase == "reminder" {
        if let Some(start) = job.payload["started"].as_i64() {
            job.payload["duration"] = json!((now() - start).max(0));
        }
    }
    let auth = channels::decode(app, &job.channel, row.get("sealed"))?;
    let text = format::message(
        &job.payload,
        &job.phase,
        &locale,
        prefs["timezone"].as_str().unwrap_or("UTC"),
    );
    let msg = channels::Message {
        delivery: &job.id,
        recipient: &job.who,
        payload: &job.payload,
        text: &text,
        locale: &locale,
        phase: &job.phase,
    };
    Ok((channels::send(app, &cfg, &auth, msg).await, cfg.retries))
}

fn outcome(result: &Sent, attempt: i64, retries: u32) -> (&'static str, Option<&'static str>, i64) {
    match result {
        Ok(()) => ("delivered", None, 0),
        Err(e) if e.code == "revoked" => ("cancelled", Some(e.code), 0),
        Err(e) if e.code == "muted" => ("suppressed", Some(e.code), 0),
        Err(e) if e.permanent || attempt > i64::from(retries) => ("failed", Some(e.code), 0),
        Err(e) => (
            "retrying",
            Some(e.code),
            e.retry_after.max(5000_i64 << (attempt - 1).clamp(0, 8)),
        ),
    }
}

async fn finish(app: &App, job: &Job, result: Sent, retries: u32) -> Result<()> {
    let retry_after = result.as_ref().err().map_or(0, |e| e.retry_after);
    let (status, error, wait) = outcome(&result, job.attempt, retries);
    let at = now();
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let ids:Vec<Option<i64>>=sqlx::query_scalar("UPDATE deliveries SET status=?,error=?,due=?,finished=?,grouped=NULL WHERE (id=? OR grouped=?) AND status='sending' RETURNING event")
        .bind(status).bind(error).bind(at+wait).bind((wait==0).then_some(at)).bind(&job.id).bind(&job.id).fetch_all(&mut *db).await?;
    let detail = match error {
        Some(code) => code.to_owned(),
        None => sqlx::query_scalar::<_, String>(
            "SELECT json_extract(config,'$.kind') FROM channels WHERE id=?",
        )
        .bind(&job.channel)
        .fetch_optional(&mut *db)
        .await?
        .unwrap_or_default(),
    };
    for id in ids.into_iter().flatten() {
        note(&mut db, id, status, &detail).await?
    }
    if status == "delivered" {
        sqlx::query("UPDATE channels SET last_success=?,error=NULL WHERE id=? AND revision=?")
            .bind(at)
            .bind(&job.channel)
            .bind(job.revision)
            .execute(&mut *db)
            .await?;
        sqlx::query(
            "UPDATE events SET ended=? WHERE source='delivery' AND resource=? AND ended IS NULL",
        )
        .bind(at)
        .bind(&job.channel)
        .execute(&mut *db)
        .await?;
    } else if status == "failed" || status == "retrying" {
        sqlx::query("UPDATE channels SET error=?,errors=errors+1 WHERE id=? AND revision=?")
            .bind(error)
            .bind(&job.channel)
            .bind(job.revision)
            .execute(&mut *db)
            .await?;
        if error == Some("rateLimit") {
            let resume = at + wait.max(retry_after).max(1000);
            sqlx::query("UPDATE channels SET cooldown=max(cooldown,?) WHERE id=? AND revision=?")
                .bind(resume)
                .bind(&job.channel)
                .bind(job.revision)
                .execute(&mut *db)
                .await?;
            sqlx::query("UPDATE deliveries SET due=max(due,?) WHERE channel=? AND revision=? AND status IN ('pending','retrying')")
                .bind(resume).bind(&job.channel).bind(job.revision).execute(&mut *db).await?;
        }
        if status == "failed" {
            sqlx::query("INSERT OR IGNORE INTO events(source,resource,type,label,severity,started) SELECT 'delivery',id,'delivery',json_extract(config,'$.name'),'warning',? FROM channels WHERE id=? AND revision=?")
                .bind(at).bind(&job.channel).bind(job.revision).execute(&mut *db).await?;
        }
    }
    db.commit().await?;
    app.changed("notifications", "");
    Ok(())
}

async fn summarize(app: &App) -> Result<()> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if rules::quiet(&mut db).await?.active("info", now()) {
        return Ok(());
    }
    let groups:Vec<(String,i64,String,i64,i64)>=sqlx::query_as("SELECT channel,revision,recipient,count(*),max(rowid) FROM deliveries WHERE status='suppressed' AND error='quiet' AND NOT summarized GROUP BY channel,revision,recipient").fetch_all(&mut *db).await?;
    for (channel, revision, who, count, last) in groups {
        let id = secret();
        let payload = json!({"schemaVersion":1,"eventId":id,"eventType":"summary","status":"summary","timestamp":now(),"count":count,"severity":"info","dashboardUrl":dashboard()});
        sqlx::query("INSERT OR IGNORE INTO deliveries(id,dedup,phase,channel,revision,recipient,time,due,status,payload) VALUES(?,?,'summary',?,?,?,?,?,'pending',?)")
            .bind(&id).bind(format!("summary:{last}:{id}")).bind(&channel).bind(revision).bind(who).bind(now()).bind(now()).bind(payload.to_string()).execute(&mut *db).await?;
    }
    sqlx::query("UPDATE deliveries SET summarized=1 WHERE status='suppressed' AND error='quiet' AND NOT summarized").execute(&mut *db).await?;
    db.commit().await?;
    Ok(())
}

async fn execute(app: App, mut job: Job) {
    let (result, retries) = dispatch(&app, &mut job)
        .await
        .unwrap_or_else(|_| (Err(SendError::temporary("internal")), 3));
    if finish(&app, &job, result, retries).await.is_err() {
        eprintln!("Failed to record delivery outcome")
    }
}
pub async fn run(app: App) {
    let mut workers = JoinSet::new();
    let mut next_summary = 0;
    loop {
        while workers.try_join_next().is_some() {}
        let busy = drain(&app).await.unwrap_or_else(|_| {
            eprintln!("Notification routing failed");
            false
        });
        if now() >= next_summary {
            if summarize(&app).await.is_err() {
                eprintln!("Notification summary failed")
            }
            // Never leave a stranded claim, including after a panicked worker.
            let _=sqlx::query("UPDATE deliveries SET status='retrying',grouped=NULL,due=? WHERE status='sending' AND due<?").bind(now()).bind(now()-90000).execute(&app.db).await;
            next_summary = now() + 30000;
        }
        while workers.len() < 6 {
            match claim(&app).await {
                Ok(Some(job)) => {
                    workers.spawn(execute(app.clone(), job));
                }
                Ok(None) => break,
                Err(_) => {
                    eprintln!("Delivery claim failed");
                    break;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(if busy { 20 } else { 350 })).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::call;

    async fn setup() -> (tempfile::TempDir, App, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let pass = secret();
        let login=call(&app,"POST","login","",json!({"code":fs::read_to_string(&app.setup).unwrap(),"email":"test@example.test","password":pass}),200).await;
        let owner = login["session"].as_str().unwrap().to_owned();
        sqlx::query("UPDATE owner SET settings=json_set(settings,'$.delay',0)")
            .execute(&app.db)
            .await
            .unwrap();
        let hook = secret();
        let mut input = json!({"kind":"webhook","url":"https://example.test/events","name":"test hook","secret":hook,"locale":"ru","enabled":true,"retries":3,"timeoutMs":3500,"currentPassword":"incorrect"});
        call(
            &app,
            "POST",
            "notifications/channels",
            "",
            input.clone(),
            401,
        )
        .await;
        call(
            &app,
            "POST",
            "notifications/channels",
            &owner,
            input.clone(),
            403,
        )
        .await;
        *app.login.lock().await = 0;
        input["currentPassword"] = json!(pass);
        let created = call(&app, "POST", "notifications/channels", &owner, input, 200).await;
        let config = call(
            &app,
            "GET",
            "notifications/channels",
            &owner,
            Value::Null,
            200,
        )
        .await;
        assert!(!config.to_string().contains(&hook));
        assert!(!config.to_string().contains("example.test"));
        let data: String = sqlx::query_scalar("SELECT config FROM channels")
            .fetch_one(&app.db)
            .await
            .unwrap();
        assert!(!data.contains(&hook));
        (dir, app, owner, created["id"].as_str().unwrap().to_string())
    }
    async fn event(app: &App) -> i64 {
        sqlx::query("INSERT INTO events(source,type,label,severity,started) VALUES('backup','backup','Backup','critical',?)").bind(now()).execute(&app.db).await.unwrap().last_insert_rowid()
    }
    async fn counts(app: &App, status: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM deliveries WHERE status=?")
            .bind(status)
            .fetch_one(&app.db)
            .await
            .unwrap()
    }
    #[tokio::test]
    async fn default_delay_skips_short_incidents_but_not_instant_events() {
        let (_dir, app, _, _) = setup().await;
        sqlx::query("UPDATE owner SET settings=json_set(settings,'$.delay',120)")
            .execute(&app.db)
            .await
            .unwrap();
        let id = event(&app).await;
        drain(&app).await.unwrap();
        assert!(claim(&app).await.unwrap().is_none());
        sqlx::query("UPDATE events SET ended=started+1 WHERE id=?")
            .bind(id)
            .execute(&app.db)
            .await
            .unwrap();
        let t = now();
        sqlx::query("INSERT INTO events(source,type,severity,started,ended) VALUES('core','setup','critical',?,?)").bind(t).bind(t).execute(&app.db).await.unwrap();
        drain(&app).await.unwrap();
        let job = claim(&app).await.unwrap().unwrap();
        assert_eq!(job.payload["eventType"], "setup");
        assert_eq!(counts(&app, "pending").await, 1);
    }
    #[tokio::test]
    async fn recovery_waits_for_opening_and_rate_limit_applies_to_new_jobs() {
        let (_dir, app, _, _) = setup().await;
        let n = event(&app).await;
        drain(&app).await.unwrap();
        let initial = claim(&app).await.unwrap().unwrap();
        finish(&app, &initial, Err(SendError::temporary("timeout")), 3)
            .await
            .unwrap();
        sqlx::query("UPDATE events SET ended=? WHERE id=?")
            .bind(now())
            .bind(n)
            .execute(&app.db)
            .await
            .unwrap();
        drain(&app).await.unwrap();
        assert!(claim(&app).await.unwrap().is_none());
        sqlx::query("UPDATE deliveries SET due=? WHERE status='retrying'")
            .bind(now())
            .execute(&app.db)
            .await
            .unwrap();
        let retry = claim(&app).await.unwrap().unwrap();
        assert_eq!(retry.id, initial.id);
        finish(&app, &retry, Ok(()), 3).await.unwrap();
        sqlx::query("UPDATE deliveries SET finished=finished-1000")
            .execute(&app.db)
            .await
            .unwrap();
        let recovery = claim(&app).await.unwrap().unwrap();
        assert_eq!(recovery.phase, "resolved");
        let error = SendError {
            code: "rateLimit",
            retry_after: 90000,
            permanent: false,
        };
        finish(&app, &recovery, Err(error), 0).await.unwrap();
        event(&app).await;
        drain(&app).await.unwrap();
        sqlx::query("UPDATE deliveries SET finished=finished-1000")
            .execute(&app.db)
            .await
            .unwrap();
        assert!(claim(&app).await.unwrap().is_none());
        assert!(
            sqlx::query_scalar::<_, i64>("SELECT cooldown FROM channels")
                .fetch_one(&app.db)
                .await
                .unwrap()
                > now() + 80000
        );
    }
    #[tokio::test]
    async fn escalation_replaces_warning_reminders() {
        let (_dir, app, owner, id) = setup().await;
        for (severity, delay) in [("warning", 300), ("critical", 60)] {
            let rule = json!({"name":severity,"enabled":true,"channels":[id],"start":"00:00","end":"00:00","timezone":"UTC","severities":[severity],"delaySec":if severity=="warning"{60}else{0},"reminders":[delay]});
            call(&app, "POST", "notifications/rules", &owner, rule, 200).await;
        }
        let event=sqlx::query("INSERT INTO events(source,type,severity,started) VALUES('backup','backup','warning',?)").bind(now()).execute(&app.db).await.unwrap().last_insert_rowid();
        drain(&app).await.unwrap();
        sqlx::query("UPDATE events SET severity='critical' WHERE id=?")
            .bind(event)
            .execute(&app.db)
            .await
            .unwrap();
        drain(&app).await.unwrap();
        assert_eq!(counts(&app, "cancelled").await, 2);
        assert_eq!(claim(&app).await.unwrap().unwrap().phase, "escalated");
        let rows:Vec<(String,String)>=sqlx::query_as("SELECT status,json_extract(payload,'$.severity') FROM deliveries WHERE phase='reminder' ORDER BY rowid").fetch_all(&app.db).await.unwrap();
        assert_eq!(
            rows,
            vec![
                ("cancelled".into(), "warning".into()),
                ("pending".into(), "critical".into())
            ]
        );
    }
    #[tokio::test]
    async fn disabling_the_last_rule_does_not_broadcast() {
        let (_dir, app, owner, id) = setup().await;
        let rule = json!({"name":"paused","enabled":false,"events":["backup"],"channels":[id],"timezone":"UTC","start":"00:00","end":"00:00"});
        call(&app, "POST", "notifications/rules", &owner, rule, 200).await;
        event(&app).await;
        assert!(drain(&app).await.unwrap());
        assert_eq!(counts(&app, "pending").await, 0);
    }
    #[tokio::test]
    async fn routing_survives_restart_ack_cancels_only_reminders() {
        let (dir, app, owner, id) = setup().await;
        let rule = json!({"name":"backups","enabled":true,"events":["backup"],"severities":["critical"],"start":"00:00","end":"00:00","timezone":"UTC","channels":[id],"reminders":[300,900]});
        call(&app, "POST", "notifications/rules", &owner, rule, 200).await;
        let n = event(&app).await;
        assert!(drain(&app).await.unwrap());
        sqlx::query("UPDATE notices SET routed=0")
            .execute(&app.db)
            .await
            .unwrap();
        drain(&app).await.unwrap();
        assert_eq!(counts(&app, "pending").await, 3);
        let inbox = call(
            &app,
            "GET",
            "notifications?filter=unread",
            &owner,
            Value::Null,
            200,
        )
        .await;
        assert_eq!(inbox["total"], 1);
        call(
            &app,
            "PUT",
            "notifications/read",
            &owner,
            json!({"ids":[inbox["items"][0]["id"]]}),
            204,
        )
        .await;
        assert_eq!(
            call(
                &app,
                "GET",
                "notifications?filter=unread",
                &owner,
                Value::Null,
                200
            )
            .await["total"],
            0
        );
        assert_eq!(
            call(
                &app,
                "GET",
                "incidents?status=active",
                &owner,
                Value::Null,
                200
            )
            .await["total"],
            1
        );
        let job = claim(&app).await.unwrap().unwrap();
        assert_eq!(counts(&app, "sending").await, 1);
        let e = SendError {
            code: "rateLimit",
            retry_after: 30000,
            permanent: false,
        };
        assert_eq!(
            outcome(&Err(e), 1, 2),
            ("retrying", Some("rateLimit"), 30000)
        );
        finish(&app, &job, Err(SendError::temporary("timeout")), 3)
            .await
            .unwrap();
        assert_eq!(counts(&app, "retrying").await, 1);
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        assert_eq!(counts(&app, "retrying").await, 1);
        sqlx::query("UPDATE deliveries SET due=? WHERE status='retrying'")
            .bind(now())
            .execute(&app.db)
            .await
            .unwrap();
        let retried = claim(&app).await.unwrap().unwrap();
        assert_eq!(retried.id, job.id);
        assert_eq!(retried.attempt, 2);
        finish(&app, &retried, Ok(()), 3).await.unwrap();
        call(
            &app,
            "PUT",
            &format!("events/{n}"),
            &owner,
            Value::Null,
            204,
        )
        .await;
        assert_eq!(counts(&app, "cancelled").await, 2);
        sqlx::query("UPDATE events SET ended=? WHERE id=?")
            .bind(now())
            .bind(n)
            .execute(&app.db)
            .await
            .unwrap();
        drain(&app).await.unwrap();
        assert_eq!(counts(&app, "pending").await, 1);
        call(
            &app,
            "POST",
            &format!("incidents/{n}/timeline"),
            &owner,
            json!({"comment":"reviewed"}),
            204,
        )
        .await;
        let history = call(
            &app,
            "GET",
            &format!("incidents/{n}/timeline"),
            &owner,
            Value::Null,
            200,
        )
        .await;
        for kind in [
            "opened",
            "acknowledged",
            "resolved",
            "queued",
            "delivered",
            "comment",
        ] {
            assert!(history
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["kind"] == kind));
        }
        let stats = call(&app, "GET", "incidents/stats", &owner, Value::Null, 200).await;
        assert!(stats["mtta"].is_number() && stats["mttr"].is_number());
        assert_eq!(
            call(
                &app,
                "GET",
                "notifications/deliveries",
                &owner,
                Value::Null,
                200
            )
            .await["total"],
            4
        );
        call(
            &app,
            "POST",
            &format!("notifications/deliveries/{}/retry", job.id),
            &owner,
            json!({}),
            409,
        )
        .await;
    }

    #[tokio::test]
    async fn bulk_alert_skips_maintenance_and_does_not_merge_webhooks() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        for kind in ["email", "webhook"] {
            let cfg = json!({"kind":kind,"name":kind,"enabled":true,"locale":"en","retries":1,"timeoutMs":3000,"emails":["owner@example.test"]});
            sqlx::query("INSERT INTO channels(id,config,sealed) VALUES(?,?,X'')")
                .bind(kind)
                .bind(cfg.to_string())
                .execute(&app.db)
                .await
                .unwrap();
        }
        let immediate = json!({"name":"immediate","enabled":true,"channels":["email","webhook"],"start":"00:00","end":"00:00","timezone":"UTC","delaySec":0});
        sqlx::query("INSERT INTO notification_rules VALUES('immediate',?)")
            .bind(immediate.to_string())
            .execute(&app.db)
            .await
            .unwrap();
        for n in 0..6 {
            let id = format!("monitor-{n}");
            let cfg = json!({"name":id,"type":"http","address":"http://example.test/health","enabled":true});
            sqlx::query("INSERT INTO monitors(id,config,suppress) VALUES(?,?,?)")
                .bind(&id)
                .bind(cfg.to_string())
                .bind(n == 5)
                .execute(&app.db)
                .await
                .unwrap();
            sqlx::query("INSERT INTO events(monitor,type,source,severity,started) VALUES(?,'http','monitor','critical',?)").bind(&id).bind(now()).execute(&app.db).await.unwrap();
        }
        drain(&app).await.unwrap();
        let mail = claim(&app).await.unwrap().unwrap();
        assert_eq!(mail.channel, "email");
        assert_eq!(mail.payload["groupCount"], 5);
        let hook = claim(&app).await.unwrap().unwrap();
        assert_eq!(hook.channel, "webhook");
        assert!(hook.payload["groupCount"].is_null());
        finish(&app, &mail, Ok(()), 1).await.unwrap();
        assert_eq!(counts(&app, "delivered").await, 5);
        assert_eq!(counts(&app, "pending").await, 6);
    }
    #[tokio::test]
    async fn quiet_summary_and_stale_delivery_claims() {
        let (_dir, app, owner, _) = setup().await;
        let mut quiet = json!({"start":"00:00","end":"00:00","timezone":"UTC","days":[],"enabled":true,"criticalBypass":false,"summary":true});
        call(
            &app,
            "PUT",
            "notifications/quiet",
            &owner,
            quiet.clone(),
            204,
        )
        .await;
        event(&app).await;
        drain(&app).await.unwrap();
        assert!(claim(&app).await.unwrap().is_none());
        assert_eq!(counts(&app, "suppressed").await, 1);
        summarize(&app).await.unwrap();
        assert_eq!(counts(&app, "pending").await, 0);
        quiet["enabled"] = json!(false);
        call(&app, "PUT", "notifications/quiet", &owner, quiet, 204).await;
        summarize(&app).await.unwrap();
        summarize(&app).await.unwrap();
        assert_eq!(counts(&app, "pending").await, 1);
        let job = claim(&app).await.unwrap().unwrap();
        assert_eq!(job.phase, "summary");
        finish(&app, &job, Err(SendError::permanent("blocked")), 2)
            .await
            .unwrap();
        assert_eq!(counts(&app, "failed").await, 1);
        let retry = format!("notifications/deliveries/{}/retry", job.id);
        call(&app, "POST", &retry, &owner, json!({}), 204).await;
        call(&app, "POST", &retry, &owner, json!({}), 409).await;
    }
}

#[cfg(test)]
mod burst {
    use super::*;
    // Exercise the real durable queue and state transitions, substituting the
    // outcome of network I/O. Advance only retry and rate-limit clocks.
    #[tokio::test]
    async fn hundred_incidents_three_unavailable_channels_restart_and_drain() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let mut db = app.db.begin().await.unwrap();
        for kind in ["email", "telegram", "webhook"] {
            let cfg = json!({"kind":kind,"name":kind,"enabled":true,"locale":"en","retries":2,"timeoutMs":3000,"emails":["alerts@example.test"]});
            sqlx::query("INSERT INTO channels(id,config,sealed) VALUES(?,?,X'')")
                .bind(kind)
                .bind(cfg.to_string())
                .execute(&mut *db)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO recipients(id,channel,chat,actor,name,approved,locale,expires) VALUES('owner','telegram',1,1,'Test',1,'en',0)").execute(&mut *db).await.unwrap();
        let immediate = json!({"name":"immediate","enabled":true,"channels":["email","telegram","webhook"],"start":"00:00","end":"00:00","timezone":"UTC","delaySec":0});
        sqlx::query("INSERT INTO notification_rules VALUES('immediate',?)")
            .bind(immediate.to_string())
            .execute(&mut *db)
            .await
            .unwrap();
        let begin = std::time::Instant::now();
        let at = now();
        for i in 0..100 {
            sqlx::query("INSERT INTO events(source,type,resource,severity,started) VALUES('core','setup',?,'critical',?)").bind(i.to_string()).bind(at).execute(&mut *db).await.unwrap();
        }
        db.commit().await.unwrap();
        while drain(&app).await.unwrap() {}
        let enqueue = begin.elapsed();
        for i in 0..300 {
            let job = claim(&app).await.unwrap().unwrap();
            assert_eq!(job.attempt, 1);
            if i < 299 {
                finish(&app, &job, Err(SendError::temporary("timeout")), 2)
                    .await
                    .unwrap()
            }
        }
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        crate::scheduler::recover(&app).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM deliveries WHERE status='retrying'")
                .fetch_one(&app.db)
                .await
                .unwrap(),
            300
        );
        sqlx::query("UPDATE deliveries SET due=?")
            .bind(now())
            .execute(&app.db)
            .await
            .unwrap();
        let restart = std::time::Instant::now();
        for _ in 0..300 {
            let job = claim(&app).await.unwrap().unwrap();
            assert_eq!(job.attempt, 2);
            finish(&app, &job, Ok(()), 2).await.unwrap();
            sqlx::query("UPDATE deliveries SET finished=finished-1000 WHERE id=?")
                .bind(job.id)
                .execute(&app.db)
                .await
                .unwrap();
        }
        let (all,unique):(i64,i64)=sqlx::query_as("SELECT count(*),count(DISTINCT event||':'||channel) FROM deliveries WHERE status='delivered'").fetch_one(&app.db).await.unwrap();
        assert_eq!((all, unique), (300, 300));
        println!("100 incidents / 300 deliveries: enqueue {enqueue:?}, recovery {:?}, missing {}, duplicate {}",restart.elapsed(),300-unique,all-unique);
    }
}
