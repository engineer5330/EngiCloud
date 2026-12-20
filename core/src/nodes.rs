use super::*;
use serde::Serialize;

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Info {
    pub name: String,
    pub country: String,
    pub city: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: String,
}
impl Info {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 48
            || self.country.len() != 2
            || !self.country.chars().all(|c| c.is_ascii_uppercase())
            || self.city.chars().count() > 48
            || self.provider.chars().count() > 64
            || self.tags.len() > 70
            || self.tags.iter().map(String::len).sum::<usize>() > 560
            || self.description.chars().count() > 400
        {
            return Err(BAD);
        }
        Ok(())
    }
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    #[serde(flatten)]
    info: Info,
    maintenance: bool,
    notifications: bool,
    quota: metrics::Quota,
    #[serde(default, skip_serializing_if = "incidents::Thresholds::is_empty")]
    thresholds: incidents::Thresholds,
}
pub async fn issue(app: &App, info: Info) -> Result<Value> {
    issue_for(app, info, None).await
}

pub async fn issue_for(app: &App, info: Info, setup: Option<&str>) -> Result<Value> {
    info.validate()?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM servers WHERE name=?1)
         OR EXISTS(SELECT 1 FROM setup_jobs WHERE active AND name=?1 AND id IS NOT ?2)",
    )
    .bind(&info.name)
    .bind(setup)
    .fetch_one(&mut *tx)
    .await?
    {
        return Err(Failure(StatusCode::CONFLICT));
    }
    // A new node uses its random setup ID, so crash recovery can safely
    // revoke an invitation or link the exact node without matching on name.
    let id = setup
        .map(str::to_owned)
        .unwrap_or_else(|| secret()[..24].to_string());
    let token = secret();
    let expires = now() + 600_000;
    let config = Config {
        info,
        maintenance: false,
        notifications: true,
        thresholds: incidents::Thresholds::new(),
        quota: metrics::Quota {
            levels: None,
            gb: 10000,
            day: 1,
            direction: "total".into(),
        },
    };
    sqlx::query("INSERT INTO invitations VALUES(?,?,?,?)")
        .bind(digest(&token))
        .bind(&id)
        .bind(serde_json::to_string(&config)?)
        .bind(expires)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(json!({"id":id,"token":token,"expiresAt":expires,"sha256":app.installer}))
}
pub async fn invite(State(app): State<App>, Json(info): Json<Info>) -> Result<Json<Value>> {
    Ok(Json(issue(&app, info).await?))
}
pub async fn enroll(
    State(app): State<App>,
    h: HeaderMap,
    Json(r): Json<Report>,
) -> Result<Json<Value>> {
    let at = now();
    ingest::validate(&r, at)?;
    let sampled = r.sampled_at.unwrap_or(at);
    if sampled < at - 30_000 {
        return Err(BAD);
    }
    let mut tx = app.db.begin().await?;
    let row =
        sqlx::query("DELETE FROM invitations WHERE digest=? AND expires>? RETURNING id,config")
            .bind(header(&h, "x-engicloud-agent")?)
            .bind(at)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(DENIED)?;
    let id: String = row.get("id");
    let config: &str = row.get("config");
    let cfg: Config = serde_json::from_str(config)?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM setup_jobs WHERE active AND name=? AND id<>?)",
    )
    .bind(&cfg.info.name)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?
    {
        return Err(Failure(StatusCode::CONFLICT));
    }
    let key = secret();
    sqlx::query("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu) VALUES(?,?,?,?,?,?,?,?)")
        .bind(&id).bind(cfg.info.name).bind(digest(&key)).bind(config).bind(serde_json::to_string(&r)?)
        .bind(at).bind(at).bind(r.cpu).execute(&mut *tx).await?;
    metrics::record(&mut tx, &id, sampled, &r, None).await?;
    instant(&mut tx, &id, "online", at).await?;
    live(&mut tx, &id, &r, &r, at, false).await?;
    tx.commit().await?;
    app.notify();
    Ok(Json(json!({"id":id,"key":key})))
}

async fn instant(db: &mut SqliteConnection, id: &str, kind: &str, at: i64) -> Result<()> {
    sqlx::query("INSERT INTO events(server,type,severity,started,ended) VALUES(?,?,'info',?,?)")
        .bind(id)
        .bind(kind)
        .bind(at)
        .bind(at)
        .execute(db)
        .await?;
    Ok(())
}
// Called in the same transaction as the new live sample. Historical
// reports and retries must never advance clocks or change current alarms.
pub async fn live(
    db: &mut SqliteConnection,
    id: &str,
    r: &Report,
    prev: &Report,
    at: i64,
    replay_pending: bool,
) -> Result<()> {
    let row = sqlx::query(
        "SELECT config,offline,id IN (SELECT server FROM setup_maintenance) AS setup_active
        FROM servers WHERE id=?",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    let cfg: Config = serde_json::from_str(row.get("config"))?;
    let watch = !maintenance::flags(db, "server", id, "").await?.1
        && cfg.notifications
        && !cfg.maintenance
        && !row.get::<bool, _>("setup_active");
    if row.get::<Option<i64>, _>("offline").is_some() {
        sqlx::query("UPDATE servers SET offline=NULL WHERE id=?")
            .bind(id)
            .execute(&mut *db)
            .await?;
        sqlx::query(
            "UPDATE events SET ended=? WHERE server=? AND type='offline' AND ended IS NULL",
        )
        .bind(at)
        .bind(id)
        .execute(&mut *db)
        .await?;
        if watch {
            instant(db, id, "online", at).await?;
        }
    }
    if watch {
        let rebooted = match (&prev.boot_id, &r.boot_id) {
            (Some(old), Some(new)) => old != new,
            _ => r.uptime < prev.uptime,
        };
        if rebooted {
            instant(db, id, "reboot", at).await?;
        }
        if rebooted
            || r.sampled_at
                .zip(prev.sampled_at)
                .is_some_and(|(time, old)| time - old > 8_000)
        {
            sqlx::query("DELETE FROM alert_timers WHERE server=?")
                .bind(id)
                .execute(&mut *db)
                .await?;
        }
        incidents::evaluate(
            db,
            id,
            r,
            &cfg.thresholds,
            (!replay_pending).then_some(&cfg.quota),
            at,
        )
        .await?;
    }
    Ok(())
}

pub async fn sweep(app: &App, prune: bool) -> Result<()> {
    let at = now();
    let mut tx = app.db.begin().await?;
    let gone =
        sqlx::query("UPDATE servers SET offline=updated+30000 WHERE updated>0 AND updated<? AND offline IS NULL")
            .bind(at - 30_000)
            .execute(&mut *tx)
            .await?;
    // A node may have gone offline during maintenance. Start its incident
    // on the first unsilenced sweep, without charging planned downtime.
    let opened = sqlx::query(
        "INSERT INTO events(server,type,severity,started,value)
         SELECT id,'offline','critical',?,0 FROM servers
         WHERE offline IS NOT NULL AND json_extract(config,'$.notifications')
         AND NOT json_extract(config,'$.maintenance')
         AND id NOT IN (SELECT server FROM setup_maintenance)
         AND id NOT IN (SELECT target FROM planned WHERE scope='server' AND end IS NULL AND suppress)
         AND NOT EXISTS (SELECT 1 FROM events WHERE server=servers.id
                         AND type='offline' AND ended IS NULL)",
    )
    .bind(at)
    .execute(&mut *tx)
    .await?;
    if prune {
        history::prune(&mut tx, at).await?;
        for q in [
            "DELETE FROM invitations WHERE expires<?",
            "DELETE FROM sessions WHERE expires<?",
        ] {
            sqlx::query(q).bind(at).execute(&mut *tx).await?;
        }
        for (q, days) in [
            ("DELETE FROM setup_jobs WHERE active=0 AND updated<?", 90),
            ("DELETE FROM samples WHERE time<?", 30),
            ("DELETE FROM availability_intervals WHERE ended<?", 30),
            ("DELETE FROM traffic WHERE time<?", 65),
            ("DELETE FROM events WHERE ended<?", 90),
        ] {
            sqlx::query(q)
                .bind(at - DAY * days)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    if gone.rows_affected() > 0 || opened.rows_affected() > 0 {
        app.notify()
    }
    Ok(())
}
fn agent_version(value: &str) -> Option<[u32; 3]> {
    let mut parts = value
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?
        .split('.');
    let version = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(version)
}

pub async fn state(State(app): State<App>) -> Result<Json<Value>> {
    let mut db = app.db.begin().await?;
    let at_now = now();
    let mut reasons = std::collections::BTreeMap::<String, Vec<Value>>::new();
    let events = sqlx::query("SELECT * FROM events WHERE server IS NOT NULL AND ended IS NULL ORDER BY severity='critical' DESC, started DESC,id DESC")
        .fetch_all(&mut *db).await?;
    for event in events {
        reasons
            .entry(event.get("server"))
            .or_default()
            .push(incidents::event(&event));
    }
    let prefs = metrics::settings(&mut db).await?;
    let mut servers = Vec::new();
    let mut metrics = Vec::new();
    let rows = sqlx::query(
        "SELECT s.id,config,report,since,updated,offline,previous_cpu,
        s.id IN (SELECT server FROM setup_maintenance) AS setup_active,
        (SELECT cpu FROM samples m WHERE m.server=s.id
            AND m.time BETWEEN COALESCE(json_extract(s.report,'$.sampledAt'),s.updated)-63000
            AND COALESCE(json_extract(s.report,'$.sampledAt'),s.updated)-57000
            ORDER BY m.time DESC LIMIT 1) AS minute_cpu,
        TOTAL(t.rx) AS month_rx,TOTAL(t.tx) AS month_tx
        FROM servers s LEFT JOIN traffic t ON t.server=s.id AND t.time>=? AND t.time<=?
        GROUP BY s.id ORDER BY since",
    )
    .bind(metrics::month_start(&prefs, at_now))
    .bind(at_now)
    .fetch_all(&mut *db)
    .await?;
    for row in rows {
        let id: &str = row.get("id");
        let mut server: Value = serde_json::from_str(row.get("config"))?;
        let mut report: Value = serde_json::from_str(row.get("report"))?;
        let at: i64 = row.get("updated");
        let offline = row
            .get::<Option<i64>, _>("offline")
            .or_else(|| (at > 0 && at < at_now - 30_000).then_some(at.saturating_add(30_000)));
        let open = reasons.remove(id).unwrap_or_default();
        let setup_active = row.get::<bool, _>("setup_active");
        server["setupMaintenance"] = json!(setup_active);
        report.as_object_mut().ok_or(INTERNAL)?.remove("services");
        server["serviceSummary"] = services::summary(&mut db, id, offline.is_some()).await?;
        let scheduled = maintenance::flags(&mut db, "server", id, "").await?.0;
        server["scheduledMaintenance"] = json!(scheduled);
        let status = if scheduled || setup_active || server["maintenance"] == true {
            "maintenance"
        } else if at <= 0 {
            "unknown"
        } else if offline.is_some() {
            "offline"
        } else if open.iter().any(|e| e["severity"] == "critical") {
            "critical"
        } else if !open.is_empty() {
            "warning"
        } else {
            "online"
        };
        for k in ["os", "arch", "model", "cores", "frequency", "ram", "ip"] {
            server[k] = report[k].take()
        }
        server["id"] = json!(id);
        server["since"] = json!(row.get::<i64, _>("since"));
        server["status"] = json!(status);
        server["lastReportAt"] = json!(at);
        server["reasons"] = Value::Array(open);
        server["agentCompatible"] = json!(report["protocol"]
            .as_u64()
            .is_none_or(|v| v == u64::from(engicloud_protocol::PROTOCOL)));
        if let Some(version) = report["system"]["agent"].as_str().and_then(agent_version) {
            server["agentUpdate"] = json!(
                agent_version(env!("CARGO_PKG_VERSION")).is_some_and(|latest| version < latest)
            );
        }
        server["disk"] = report["capacity"].take();
        let sampled = report["sampledAt"].as_i64().unwrap_or(at);
        server["boot"] = json!(sampled - report["uptime"].as_i64().unwrap_or_default());
        if let Some(time) = offline {
            server["offlineAt"] = json!(time)
        }
        report["id"] = json!(id);
        report["time"] = json!(sampled);
        report["cpuMinuteAgo"] = json!(row.get::<Option<f64>, _>("minute_cpu"));
        report["previousCpu"] = json!(row.get::<f64, _>("previous_cpu"));
        report["month"] =
            json!({"rx":row.get::<f64,_>("month_rx"),"tx":row.get::<f64,_>("month_tx")});
        servers.push(server);
        metrics.push(report);
    }
    db.commit().await?;
    Ok(Json(json!({"servers":servers,"metrics":metrics})))
}
pub(crate) async fn close_incidents(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM alert_timers WHERE server=?")
        .bind(id)
        .execute(&mut *db)
        .await?;
    let retired = sqlx::query_scalar(
        "UPDATE events SET ended=? WHERE server=? AND ended IS NULL RETURNING id",
    )
    .bind(at)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    incidents::retire(db, retired, at).await
}

pub async fn update(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(cfg): Json<Config>,
) -> Result<StatusCode> {
    cfg.info.validate()?;
    cfg.quota.validate()?;
    incidents::validate(&cfg.thresholds)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM setup_jobs WHERE active AND name=? AND server IS NOT ? AND id<>?)")
        .bind(&cfg.info.name).bind(&id).bind(&id).fetch_one(&mut *tx).await? {
        return Err(Failure(StatusCode::CONFLICT));
    }
    sqlx::query("UPDATE servers SET name=?,config=? WHERE id=? RETURNING id")
        .bind(&cfg.info.name)
        .bind(serde_json::to_string(&cfg)?)
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
    if cfg.maintenance || !cfg.notifications {
        close_incidents(&mut tx, &id, now()).await?;
    }
    tx.commit().await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM setup_jobs j JOIN servers s ON s.id=? WHERE j.active=1 AND (j.server=s.id OR j.name=s.name))")
        .bind(&id).fetch_one(&mut *tx).await? {
        return Err(Failure(StatusCode::CONFLICT))
    }
    sqlx::query("DELETE FROM setup_jobs WHERE server=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM servers WHERE id=? RETURNING id")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn events(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    let rows = sqlx::query(
        "SELECT * FROM events WHERE server IS NOT NULL ORDER BY ended IS NULL DESC,started DESC,id DESC LIMIT 500",
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(rows.iter().map(incidents::event).collect()))
}
pub async fn ack(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    sqlx::query("UPDATE events SET acknowledged=1 WHERE id=? AND ended IS NULL RETURNING id")
        .bind(id)
        .fetch_one(&app.db)
        .await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}
