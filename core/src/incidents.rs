use super::*;
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use std::collections::BTreeMap;

pub async fn migrate(db: &mut SqliteConnection) -> sqlx::Result<()> {
    let applied: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('events') WHERE name='resource')",
    )
    .fetch_one(&mut *db)
    .await?;
    if !applied {
        sqlx::raw_sql(include_str!("incidents.sql"))
            .execute(db)
            .await?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Threshold {
    warning: f64,
    critical: f64,
    recovery: f64,
    duration: i64,
    close_delay: i64,
}
pub type Thresholds = BTreeMap<String, Threshold>;

pub fn validate(rules: &Thresholds) -> Result<()> {
    for (kind, rule) in rules {
        if !matches!(
            kind.as_str(),
            "cpu" | "memory" | "disk" | "inodes" | "pressure"
        ) || !(1.0..=100.).contains(&rule.warning)
            || !(rule.critical > rule.warning && rule.critical <= 100.)
            || !(0.0..=rule.warning).contains(&rule.recovery)
            || !(0..=86400).contains(&rule.duration)
            || !(0..=86400).contains(&rule.close_delay)
        {
            return Err(BAD);
        }
    }
    Ok(())
}

pub fn settings(prefs: &Value) -> Result<Thresholds> {
    let Some(data) = prefs.get("thresholds") else {
        return Ok(Thresholds::new());
    };
    let rules = serde_json::from_value(data.clone()).map_err(|_| BAD)?;
    validate(&rules)?;
    Ok(rules)
}

fn default_rule(kind: &str) -> Threshold {
    let (warning, critical, recovery) = match kind {
        "memory" => (85., 95., 80.),
        "ioWait" | "steal" => (15., 30., 10.),
        "load" => (100., 200., 80.),
        "forecast" => (100., 150., 95.),
        "pressure" => (20., 50., 10.),
        "oom" => (1., 1., 0.),
        _ => (90., 95., 85.),
    };
    Threshold {
        warning,
        critical,
        recovery,
        duration: 0,
        close_delay: 0,
    }
}

pub fn defaults() -> Thresholds {
    ["cpu", "memory", "disk", "inodes", "pressure"]
        .into_iter()
        .map(|kind| (kind.to_owned(), default_rule(kind)))
        .collect()
}

fn fallback(prefs: &Value, kind: &str) -> Threshold {
    let mut rule = default_rule(kind);
    if matches!(kind, "cpu" | "memory" | "disk") {
        // The legacy sliders configured an instantaneous warning only.
        rule.warning = prefs[kind].as_f64().unwrap_or(rule.warning);
        rule.critical = f64::INFINITY;
        rule.recovery = rule.warning;
    }
    rule
}

type Key = (String, String);

fn readings(r: &Report) -> BTreeMap<Key, f64> {
    let mut values = BTreeMap::new();
    let mut add = |kind: &str, resource: &str, value| {
        values.insert((kind.to_owned(), resource.to_owned()), value);
    };
    add("cpu", "", r.cpu);
    add("memory", "", r.memory);
    add("swap", "", r.swap);
    add("load", "", r.load * 100. / f64::from(r.cores.max(1)));
    for (key, kind) in [("cpuIoWait", "ioWait"), ("cpuSteal", "steal")] {
        if let Some(value) = r.extra.get(key) {
            add(kind, "", *value)
        }
    }
    if r.drives.is_empty() {
        add("disk", "", r.disk);
    }
    for d in &r.drives {
        if d.capacity > 0. {
            add("disk", &d.mount, d.used / d.capacity * 100.);
        }
        if let (Some(used), Some(total)) = (d.inodes_used, d.inodes_total.filter(|n| *n > 0)) {
            add("inodes", &d.mount, used as f64 / total as f64 * 100.);
        }
    }
    for key in ["psiCpu", "psiMemory", "psiIo"] {
        if let Some(value) = r.extra.get(key) {
            add("pressure", key, *value);
        }
    }
    if let Some(value) = r.extra.get("oom") {
        add("oom", "", *value);
    }
    values
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Timers {
    warning: Option<i64>,
    critical: Option<i64>,
    recovery: Option<i64>,
    peak: Option<f64>,
}

struct Open {
    id: i64,
    started: i64,
    critical: bool,
    peak: Option<f64>,
    threshold: Option<f64>,
}

enum Change {
    Start { at: i64, peak: f64, critical: bool },
    Update { id: i64, escalate: bool },
    End(i64),
    None,
}

fn elapsed(clock: &mut Option<i64>, active: bool, at: i64, seconds: i64) -> bool {
    if !active {
        *clock = None;
        return false;
    }
    at - *clock.get_or_insert(at) >= seconds * 1000
}

impl Timers {
    fn advance(&mut self, current: Option<&Open>, rule: Threshold, value: f64, at: i64) -> Change {
        let critical = elapsed(
            &mut self.critical,
            !current.is_some_and(|e| e.critical) && value >= rule.critical,
            at,
            rule.duration,
        );
        if let Some(event) = current {
            let recovered = value < rule.warning && value <= rule.recovery;
            if elapsed(&mut self.recovery, recovered, at, rule.close_delay) {
                *self = Self::default();
                return Change::End(event.id);
            }
            if critical {
                self.critical = None;
            }
            if critical || event.peak.is_none_or(|peak| value > peak) {
                return Change::Update {
                    id: event.id,
                    escalate: critical,
                };
            }
        } else if value >= rule.warning {
            let peak = value.max(self.peak.unwrap_or(value));
            self.peak = Some(peak);
            if elapsed(&mut self.warning, true, at, rule.duration) {
                let start = self.warning.take().unwrap_or(at);
                self.peak = None;
                if critical {
                    self.critical = None;
                }
                return Change::Start {
                    at: start,
                    peak,
                    critical,
                };
            }
        } else {
            *self = Self::default();
        }
        Change::None
    }

    async fn save(&self, db: &mut SqliteConnection, id: &str, key: &Key) -> Result<()> {
        if *self == Self::default() {
            sqlx::query("DELETE FROM alert_timers WHERE server=? AND type=? AND resource=?")
                .bind(id)
                .bind(&key.0)
                .bind(&key.1)
                .execute(db)
                .await?;
        } else {
            sqlx::query("INSERT OR REPLACE INTO alert_timers VALUES(?,?,?,?,?,?,?)")
                .bind(id)
                .bind(&key.0)
                .bind(&key.1)
                .bind(self.warning)
                .bind(self.critical)
                .bind(self.recovery)
                .bind(self.peak)
                .execute(db)
                .await?;
        }
        Ok(())
    }
}

// End tracking without publishing a recovery that was never observed.
pub async fn retire(db: &mut SqliteConnection, events: Vec<i64>, at: i64) -> sqlx::Result<()> {
    for event in events {
        sqlx::query("UPDATE timeline SET kind='retired' WHERE event=? AND kind='resolved'")
            .bind(event)
            .execute(&mut *db)
            .await?;
        sqlx::query("DELETE FROM notices WHERE event=? AND phase='resolved'")
            .bind(event)
            .execute(&mut *db)
            .await?;
        sqlx::query("UPDATE notices SET routed=1 WHERE event=?")
            .bind(event)
            .execute(&mut *db)
            .await?;
        sqlx::query("UPDATE deliveries SET status='cancelled',finished=? WHERE event=? AND status IN ('pending','retrying')")
            .bind(at).bind(event).execute(&mut *db).await?;
    }
    Ok(())
}

async fn close(db: &mut SqliteConnection, event: i64, at: i64, usage: f64) -> Result<()> {
    sqlx::query("UPDATE events SET ended=?,recovered_value=? WHERE id=?")
        .bind(at)
        .bind(usage)
        .bind(event)
        .execute(db)
        .await?;
    Ok(())
}

async fn traffic(
    db: &mut SqliteConnection,
    id: &str,
    levels: &[u32],
    usage: f64,
    open: Option<Open>,
    at: i64,
) -> Result<()> {
    let crossed = &levels[..levels.partition_point(|level| *level as f64 <= usage)];
    let previous = open
        .as_ref()
        .and_then(|event| event.threshold)
        .unwrap_or(0.);
    if let Some(event) = open {
        if crossed
            .last()
            .is_some_and(|level| *level as f64 == previous)
        {
            if event.peak.is_none_or(|peak| usage > peak) {
                sqlx::query("UPDATE events SET peak=? WHERE id=?")
                    .bind(usage)
                    .bind(event.id)
                    .execute(db)
                    .await?;
            }
            return Ok(());
        }
        close(db, event.id, at, usage).await?;
        if !crossed.is_empty() {
            retire(db, vec![event.id], at).await?;
        }
    }
    // Preserve each level crossed by a large delta. Only the highest remains
    // open. If the billing cycle restarted, start again at the new level.
    for &level in crossed {
        let highest = Some(&level) == crossed.last();
        if !highest && level as f64 <= previous {
            continue;
        }
        sqlx::query(
            "INSERT INTO events(server,type,severity,started,ended,value,peak,threshold)
            VALUES(?,'traffic',?,?,?,?,?,?)",
        )
        .bind(id)
        .bind(if level == 100 { "critical" } else { "warning" })
        .bind(at)
        .bind((!highest).then_some(at))
        .bind(usage)
        .bind(usage)
        .bind(level)
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

pub async fn evaluate(
    db: &mut SqliteConnection,
    id: &str,
    r: &Report,
    overrides: &Thresholds,
    quota: Option<&metrics::Quota>,
    at: i64,
) -> Result<()> {
    let prefs = metrics::settings(db).await?;
    let global = settings(&prefs)?;
    let mut opened = BTreeMap::new();
    for row in sqlx::query("SELECT * FROM events WHERE server=? AND ended IS NULL")
        .bind(id)
        .fetch_all(&mut *db)
        .await?
    {
        let event = Open {
            id: row.get("id"),
            started: row.get("started"),
            critical: row.get::<&str, _>("severity") == "critical",
            peak: row.get("peak"),
            threshold: row.get("threshold"),
        };
        opened.insert((row.get("type"), row.get("resource")), event);
    }
    let mut pending = BTreeMap::new();
    for row in sqlx::query("SELECT * FROM alert_timers WHERE server=?")
        .bind(id)
        .fetch_all(&mut *db)
        .await?
    {
        let timers = Timers {
            warning: row.get("warning"),
            critical: row.get("critical"),
            recovery: row.get("recovery"),
            peak: row.get("peak"),
        };
        pending.insert((row.get("type"), row.get("resource")), timers);
    }

    // A delayed sample can move bytes across the quota reset. Do not
    // announce provisional totals until the live stream has caught up.
    let mut values = readings(r);
    if let Some(quota) = quota {
        let (period, usage) = metrics::usage(db, id, &prefs, quota, at).await?;
        let levels = quota.levels.as_deref().unwrap_or(&[80, 90, 95, 100]);
        let mut active = opened.remove(&("traffic".into(), String::new()));
        if let Some(previous) = active.as_ref().filter(|event| event.started < period) {
            close(db, previous.id, period, usage).await?;
            active = None;
        }
        traffic(db, id, levels, usage, active, at).await?;
        if at - period >= DAY && usage < 100. {
            let end = metrics::cycle_end(&prefs, at, quota.day);
            values.insert(
                ("forecast".to_owned(), String::new()),
                usage * (end - period) as f64 / (at - period) as f64,
            );
        } else if let Some(forecast) = opened.remove(&("forecast".to_owned(), String::new())) {
            close(db, forecast.id, at, usage).await?;
            if usage >= 100. {
                retire(db, vec![forecast.id], at).await?;
            }
        }
    }

    // An aggregate disk alarm may predate per-mount evaluation. Continue
    // observing it until the reported aggregate actually recovers.
    let aggregate = ("disk".to_owned(), String::new());
    if opened.contains_key(&aggregate) {
        values.insert(aggregate, r.disk);
    }
    for (key, value) in values {
        let (kind, resource) = &key;
        let rule = overrides
            .get(kind)
            .or_else(|| global.get(kind))
            .copied()
            .unwrap_or_else(|| fallback(&prefs, kind));
        let before = pending.remove(&key).unwrap_or_default();
        let mut timers = before;
        let current = opened.remove(&key);
        match timers.advance(current.as_ref(), rule, value, at) {
            Change::Start { at, peak, critical } => {
                sqlx::query(
                    "INSERT INTO events(server,type,resource,severity,started,value,peak,threshold)
                 VALUES(?,?,?,?,?,?,?,?)",
                )
                .bind(id)
                .bind(kind)
                .bind(resource)
                .bind(if critical { "critical" } else { "warning" })
                .bind(at)
                .bind(value)
                .bind(peak)
                .bind(if critical {
                    rule.critical
                } else {
                    rule.warning
                })
                .execute(&mut *db)
                .await?;
            }
            Change::Update { id, escalate } => {
                sqlx::query(
                    "UPDATE events SET peak=max(coalesce(peak,?1),?1),
                    value=CASE WHEN ?2 THEN ?1 ELSE value END,
                    severity=CASE WHEN ?2 THEN 'critical' ELSE severity END,
                    threshold=CASE WHEN ?2 THEN ?3 ELSE threshold END,
                    acknowledged=CASE WHEN ?2 THEN 0 ELSE acknowledged END
                    WHERE id=?4",
                )
                .bind(value)
                .bind(escalate)
                .bind(rule.critical)
                .bind(id)
                .execute(&mut *db)
                .await?;
            }
            Change::End(id) => {
                sqlx::query("UPDATE events SET ended=?, recovered_value=? WHERE id=?")
                    .bind(at)
                    .bind(value)
                    .bind(id)
                    .execute(&mut *db)
                    .await?;
            }
            Change::None => {}
        }
        if timers != before {
            timers.save(db, id, &key).await?;
        }
    }
    // A missing reading confirms neither an alarm nor a recovery. Keep
    // open incidents and require fresh evidence for the entire delay.
    for key in pending.keys() {
        Timers::default().save(db, id, key).await?;
    }
    Ok(())
}

pub fn event(row: &SqliteRow) -> Value {
    let ended: Option<i64> = row.get("ended");
    let status = if ended.is_some() {
        "resolved"
    } else if row.get::<bool, _>("acknowledged") {
        "acknowledged"
    } else {
        "active"
    };
    let mut out = json!({
        "id":row.get::<i64,_>("id").to_string(), "serverId":row.get::<Option<&str>,_>("server").unwrap_or_default(),
        "source":row.get::<&str,_>("source"),
        "type":row.get::<&str,_>("type"), "severity":row.get::<&str,_>("severity"),
        "started":row.get::<i64,_>("started"),"status":status
    });
    for (key, col) in [("monitorId", "monitor"), ("label", "label")] {
        if let Some(v) = row.get::<Option<&str>, _>(col) {
            out[key] = json!(v);
        }
    }
    if let Some(v) = row.get::<Option<i64>, _>("acknowledged_at") {
        out["acknowledgedAt"] = json!(v);
    }
    if let Some(time) = ended {
        out["ended"] = json!(time);
    }
    for key in ["value", "peak", "threshold"] {
        if let Some(value) = row.get::<Option<f64>, _>(key) {
            out[key] = json!(value);
        }
    }
    let resource: &str = row.get("resource");
    if !resource.is_empty() {
        out["resource"] = json!(resource);
    }
    out
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filters {
    page: Option<u32>,
    limit: Option<u32>,
    server: String,
    monitor: String,
    source: String,
    #[serde(rename = "type")]
    kind: String,
    severity: String,
    status: String,
    from: Option<i64>,
    until: Option<i64>,
    q: String,
    types: String,
    id: Option<i64>,
}

const FILTERS: &str = "
 FROM events
 WHERE (?1='' OR server=?1)
   AND (?2='' OR type=?2)
   AND (?3='' OR severity=?3)
   AND (?4='' OR (?4='resolved' AND ended IS NOT NULL)
       OR (?4='acknowledged' AND ended IS NULL AND acknowledged)
       OR (?4='active' AND ended IS NULL AND NOT acknowledged))
   AND (?5 IS NULL OR started>=?5) AND (?6 IS NULL OR started<?6)
   AND (?7 IS NULL OR id=?7) AND (?11='' OR monitor=?11) AND (?12='' OR source=?12)
   AND ((?8='' AND ?9='') OR server IN (SELECT value FROM json_each(?10))
       OR (?8<>'' AND instr(lower(type || ' ' || resource || ' ' || coalesce(label,'')),?8)>0)
       OR instr(',' || ?9 || ',', ',' || type || ',')>0)";

pub async fn list(State(app): State<App>, Query(q): Query<Filters>) -> Result<Json<Value>> {
    let limit = q.limit.unwrap_or(25);
    let page = q.page.unwrap_or(1);
    let search = q.q.trim().to_lowercase();
    if !(1..=100).contains(&limit)
        || page == 0
        || search.len() > 512
        || q.types.len() > 512
        || q.from.zip(q.until).is_some_and(|(a, b)| b <= a)
        || !matches!(
            q.status.as_str(),
            "" | "resolved" | "active" | "acknowledged"
        )
        || !matches!(q.severity.as_str(), "" | "info" | "warning" | "critical")
    {
        return Err(BAD);
    }
    let mut tx = app.db.begin().await?;
    // SQLite lower() only folds ASCII. Resolve Unicode node names in Rust,
    // then paginate matching incident IDs entirely inside SQLite.
    let mut matches = Vec::new();
    if !search.is_empty() {
        for row in sqlx::query("SELECT id,name FROM servers")
            .fetch_all(&mut *tx)
            .await?
        {
            if row.get::<&str, _>("name").to_lowercase().contains(&search) {
                matches.push(row.get::<String, _>("id"));
            }
        }
    }
    let names = serde_json::to_string(&matches)?;
    let totals = format!("SELECT count(*) {FILTERS}");
    let items = format!(
        "SELECT * {FILTERS} ORDER BY ended IS NULL DESC,started DESC,id DESC LIMIT ?13 OFFSET ?14"
    );
    let filtered = |sql| {
        sqlx::query(sql)
            .bind(&q.server)
            .bind(&q.kind)
            .bind(&q.severity)
            .bind(&q.status)
            .bind(q.from)
            .bind(q.until)
            .bind(q.id)
            .bind(&search)
            .bind(&q.types)
            .bind(&names)
            .bind(&q.monitor)
            .bind(&q.source)
    };
    let total: i64 = filtered(&totals).fetch_one(&mut *tx).await?.get(0);
    let rows = filtered(&items)
        .bind(limit)
        .bind(i64::from(page - 1) * i64::from(limit))
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"total":total,"items":rows.iter().map(event).collect::<Vec<_>>()}),
    ))
}

pub async fn stats(State(app): State<App>) -> Result<Json<Value>> {
    let row=sqlx::query("SELECT count(*),count(*) FILTER (WHERE severity='critical'),avg(coalesce(ended,?)-started),avg(ended-started),avg(acknowledged_at-started),max(coalesce(ended,?)-started),count(*) FILTER(WHERE ended IS NULL AND NOT acknowledged),count(*) FILTER(WHERE ended IS NULL),count(*) FILTER(WHERE ended IS NULL AND severity='critical') FROM events WHERE type<>'online'").bind(now()).bind(now()).fetch_one(&app.db).await?;
    let mut out = json!({"active":row.get::<i64,_>(6),"unresolved":row.get::<i64,_>(7),"activeCritical":row.get::<i64,_>(8),"total":row.get::<i64,_>(0),"critical":row.get::<i64,_>(1),"averageMs":row.get::<Option<f64>,_>(2),"mttr":row.get::<Option<f64>,_>(3),"mtta":row.get::<Option<f64>,_>(4),"longestMs":row.get::<Option<i64>,_>(5)});
    for (key, col) in [("servers", "server"), ("monitors", "monitor")] {
        let top:Vec<(String,i64)>=sqlx::query_as(&format!("SELECT {col},count(*) FROM events WHERE {col} IS NOT NULL AND type<>'online' GROUP BY {col} ORDER BY count(*) DESC LIMIT 10")).fetch_all(&app.db).await?;
        out[key] = Value::Array(
            top.into_iter()
                .map(|(id, count)| json!({"id":id,"count":count}))
                .collect(),
        );
    }
    Ok(Json(out))
}

pub async fn timeline(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Vec<Value>>> {
    let rows:Vec<(i64,String,String)>=sqlx::query_as("SELECT time,kind,detail FROM (SELECT time,kind,detail,rowid FROM timeline WHERE event=? ORDER BY time DESC,rowid DESC LIMIT 500) ORDER BY time,rowid").bind(id).fetch_all(&app.db).await?;
    if rows.is_empty() {
        return Err(Failure(StatusCode::NOT_FOUND));
    }
    Ok(Json(
        rows.into_iter()
            .map(|(time, kind, detail)| json!({"time":time,"kind":kind,"detail":detail}))
            .collect(),
    ))
}
#[derive(Deserialize)]
pub struct Comment {
    comment: String,
}
pub async fn comment(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(input): Json<Comment>,
) -> Result<StatusCode> {
    let body = input.comment.trim();
    if body.is_empty() || body.chars().count() > 2000 {
        return Err(BAD);
    }
    sqlx::query("INSERT INTO timeline(event,time,kind,detail) SELECT id,?,'comment',? FROM events WHERE id=? RETURNING event").bind(now()).bind(body).bind(id).fetch_one(&app.db).await?;
    app.changed("incidents", &id.to_string());
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::call;
    use engicloud_protocol::Drive;

    async fn fixture() -> (tempfile::TempDir, App, String, String, Report) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let owner = secret();
        sqlx::query("INSERT INTO owner(id,email,password) VALUES(1,'owner@test','hash')")
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions VALUES(?,?)")
            .bind(digest(&owner))
            .bind(now() + DAY)
            .execute(&app.db)
            .await
            .unwrap();
        let ticket = call(
            &app,
            "POST",
            "enrollments",
            &owner,
            json!({"name":"Узел","country":"GB","city":"London"}),
            200,
        )
        .await;
        let token = ticket["token"].as_str().unwrap();
        let mut r = Report {
            ram: 4.,
            cores: 2,
            ..Default::default()
        };
        r.system.hostname = "test".into();
        r.system.agent = "0.2.0".into();
        let mut stale = r.clone();
        stale.sampled_at = Some(now() - 60_000);
        call(&app, "POST", "agent/enroll", token, json!(stale), 400).await;
        let enrolled = call(&app, "POST", "agent/enroll", token, json!(r), 200).await;
        (
            dir,
            app,
            owner,
            enrolled["id"].as_str().unwrap().to_owned(),
            r,
        )
    }

    async fn sample(app: &App, id: &str, r: &Report, at: i64) {
        let mut tx = app.db.begin().await.unwrap();
        nodes::live(&mut tx, id, r, r, at, false).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn get(app: &App, owner: &str, path: &str) -> Value {
        call(app, "GET", path, owner, Value::Null, 200).await
    }

    #[tokio::test]
    async fn first_activation_installs_explicit_thresholds() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let login=call(&app,"POST","login","",json!({
            "email":"admin@test","password":secret(),"code":fs::read_to_string(&app.setup).unwrap()
        }),200).await;
        let owner = login["session"].as_str().unwrap();
        let settings = get(&app, owner, "session").await;
        let rules = &settings["settings"]["thresholds"];
        for (kind, warning, critical, recovery) in [
            ("cpu", 90., 95., 85.),
            ("memory", 85., 95., 80.),
            ("disk", 90., 95., 85.),
            ("inodes", 90., 95., 85.),
            ("pressure", 20., 50., 10.),
        ] {
            assert_eq!(
                rules[kind],
                json!({"warning":warning,"critical":critical,
                "recovery":recovery,"duration":0,"closeDelay":0})
            );
        }
        let ticket = call(
            &app,
            "POST",
            "enrollments",
            owner,
            json!({"name":"node","country":"GB","city":"London"}),
            200,
        )
        .await;
        let mut report = Report {
            ram: 4.,
            cores: 2,
            cpu: 95.,
            ..Default::default()
        };
        report.system.hostname = "example".into();
        call(
            &app,
            "POST",
            "agent/enroll",
            ticket["token"].as_str().unwrap(),
            json!(report),
            200,
        )
        .await;
        let node = get(&app, owner, "state").await["servers"][0].clone();
        assert_eq!(node["status"], "critical");
        assert_eq!(node["reasons"][0]["threshold"], 95.);
    }

    #[tokio::test]
    async fn thresholds_inherit_by_metric_and_timers_survive_restart() {
        let (dir, app, owner, id, mut r) = fixture().await;
        let rule = json!({"warning":70,"critical":90,"recovery":50,"duration":10,"closeDelay":5});
        let prefs = json!({"email":"owner@test","timezone":"UTC","locale":"ru","interval":5,
            "cpu":90,"memory":85,"disk":90,"thresholds":{"cpu":rule,"memory":rule}});
        let mut invalid = prefs.clone();
        invalid["thresholds"]["cpu"]["critical"] = json!(70);
        call(&app, "PUT", "settings", &owner, invalid, 400).await;
        call(&app, "PUT", "settings", &owner, prefs, 204).await;
        assert_eq!(
            get(&app, &owner, "session").await["settings"]["thresholds"]["cpu"],
            rule
        );
        let mut node = get(&app, &owner, "state").await["servers"][0].clone();
        assert_eq!(node["agentUpdate"], true);
        assert_eq!(node["agentCompatible"], true);
        assert!(node["lastReportAt"].as_i64().unwrap() > 0);
        node["thresholds"] = json!({"cpu":rule});
        node["thresholds"]["cpu"]["warning"] = json!(80);
        let path = format!("servers/{id}");
        let mut invalid = node.clone();
        invalid["thresholds"]["cpu"]["duration"] = json!(-1);
        call(&app, "PUT", &path, &owner, invalid, 400).await;
        call(&app, "PUT", &path, &owner, node, 204).await;

        let start = now();
        r.cpu = 75.;
        r.memory = 75.;
        sample(&app, &id, &r, start).await;
        r.cpu = 86.;
        sample(&app, &id, &r, start + 5_000).await;
        assert_eq!(
            get(&app, &owner, "incidents?status=active").await["total"],
            0
        );
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        r.cpu = 82.;
        sample(&app, &id, &r, start + 10_000).await;
        let events = get(&app, &owner, "incidents?status=active").await;
        assert_eq!(events["total"], 1);
        assert_eq!(events["items"][0]["type"], "memory");
        sample(&app, &id, &r, start + 15_000).await;
        let cpu = get(&app, &owner, "incidents?type=cpu").await["items"][0].clone();
        assert_eq!(cpu["severity"], "warning");
        assert_eq!(cpu["peak"], 86.);
        assert_eq!(cpu["threshold"], 80.);
        assert_eq!(cpu["started"], start + 5_000);
        let event = cpu["id"].as_str().unwrap();
        call(
            &app,
            "PUT",
            &format!("events/{event}"),
            &owner,
            Value::Null,
            204,
        )
        .await;
        assert_eq!(
            get(&app, &owner, "incidents?status=acknowledged").await["total"],
            1
        );
        for (seconds, value) in [(20, 92.), (25, 98.), (30, 95.)] {
            r.cpu = value;
            sample(&app, &id, &r, start + seconds * 1000).await;
        }
        let node = get(&app, &owner, "state").await["servers"][0].clone();
        assert_eq!(node["status"], "critical");
        assert_eq!(node["reasons"][0]["id"], event);
        assert_eq!(node["reasons"][0]["threshold"], 90.);
        assert_eq!(node["reasons"][0]["peak"], 98.);
        assert_eq!(node["reasons"][0]["status"], "active");
        // A bounce above recovery interrupts the close delay.
        for (seconds, value) in [(35, 50.), (39, 60.), (42, 44.), (46, 45.)] {
            r.cpu = value;
            sample(&app, &id, &r, start + seconds * 1000).await;
        }
        assert_eq!(
            get(&app, &owner, "incidents?type=cpu&status=active").await["total"],
            1
        );
        sample(&app, &id, &r, start + 47_000).await;
        let cpu = get(
            &app,
            &owner,
            &format!("incidents?id={event}&status=resolved"),
        )
        .await;
        assert_eq!(cpu["total"], 1);
        assert_eq!(cpu["items"][0]["ended"], start + 47_000);
    }

    #[tokio::test]
    async fn resources_filter_and_paginate_separately() {
        let (_dir, app, owner, id, mut r) = fixture().await;
        call(&app, "GET", "incidents", "", Value::Null, 401).await;
        for query in [
            "page=0",
            "limit=101",
            "from=5&until=5",
            "severity=wrong",
            "status=bad",
        ] {
            call(
                &app,
                "GET",
                &format!("incidents?{query}"),
                &owner,
                Value::Null,
                400,
            )
            .await;
        }
        for mount in ["/", "/var"] {
            r.drives.push(Drive {
                mount: mount.into(),
                capacity: 100.,
                used: 95.,
                inodes_total: Some(100),
                inodes_used: Some(96),
                ..Default::default()
            });
        }
        r.extra.extend([
            ("psiCpu".into(), 25.),
            ("psiIo".into(), 51.),
            ("oom".into(), 1.),
        ]);
        let start = now();
        sample(&app, &id, &r, start).await;
        sample(&app, &id, &r, start + 5000).await;
        let page = get(&app, &owner, "incidents?status=active&page=1&limit=2").await;
        assert_eq!(page["total"], 7);
        assert_eq!(page["items"].as_array().unwrap().len(), 2);
        let next = get(&app, &owner, "incidents?status=active&page=2&limit=2").await;
        assert_ne!(page["items"][0]["id"], next["items"][0]["id"]);
        let filter = format!(
            "incidents?type=inodes&severity=critical&server={id}&from={start}&until={}",
            start + 1
        );
        assert_eq!(get(&app, &owner, &filter).await["total"], 2);
        assert_eq!(
            get(&app, &owner, "incidents?q=var&type=disk").await["items"][0]["resource"],
            "/var"
        );
        assert_eq!(
            get(&app, &owner, "incidents?q=none&types=pressure,oom").await["total"],
            3
        );
        assert_eq!(
            get(&app, &owner, "incidents?q=%D1%83%D0%B7&status=active").await["total"],
            7
        );
        assert_eq!(get(&app, &owner, "incidents?q=%25").await["total"], 0);
        r.extra.insert("oom".into(), 0.);
        r.drives[0].used = 60.;
        sample(&app, &id, &r, start + 10_000).await;
        assert_eq!(
            get(&app, &owner, "incidents?type=oom&status=resolved").await["total"],
            1
        );
        assert_eq!(
            get(&app, &owner, "incidents?type=disk&status=active").await["total"],
            1
        );
    }

    #[tokio::test]
    async fn traffic_records_each_crossed_level_once() {
        let (_dir, app, owner, id, r) = fixture().await;
        let mut node = get(&app, &owner, "state").await["servers"][0].clone();
        node["quota"]["gb"] = json!(1);
        let path = format!("servers/{id}");
        let mut bad = node.clone();
        bad["quota"]["levels"] = json!([60, 60]);
        call(&app, "PUT", &path, &owner, bad, 400).await;
        call(&app, "PUT", &path, &owner, node.clone(), 204).await;
        let start = 1_735_689_600_000; // 2025-01-01T00:00:00Z
        for (offset, mb) in [(0, 800), (1, 960), (2, 970), (3, 1000), (4, 1100)] {
            sqlx::query("INSERT OR REPLACE INTO traffic VALUES(?,?,?,0)")
                .bind(&id)
                .bind(start)
                .bind(mb)
                .execute(&app.db)
                .await
                .unwrap();
            sample(&app, &id, &r, start + offset).await;
        }
        let history = get(&app, &owner, "incidents?type=traffic").await;
        assert_eq!(history["total"], 4);
        let first = &history["items"][0];
        assert_eq!(first["severity"], "critical");
        assert_eq!(first["threshold"], 100.);
        assert_eq!(first["peak"], 110.);
        assert_eq!(history["items"][1]["threshold"], 95.);
        assert_eq!(history["items"][1]["status"], "resolved");
        sqlx::query("UPDATE traffic SET rx=300")
            .execute(&app.db)
            .await
            .unwrap();
        sample(&app, &id, &r, start + 5).await;
        assert_eq!(
            get(&app, &owner, "incidents?type=traffic&status=active").await["total"],
            0
        );
        node["quota"]["levels"] = json!([25, 60]);
        call(&app, "PUT", &path, &owner, node, 204).await;
        sample(&app, &id, &r, start + 6).await;
        let active = get(&app, &owner, "incidents?type=traffic&status=active").await;
        assert_eq!(active["items"][0]["threshold"], 25.);
        // The first observation of February already exceeds the same level.
        let reset = start + 31 * DAY;
        sqlx::query("INSERT INTO traffic VALUES(?,?,300,0)")
            .bind(&id)
            .bind(reset)
            .execute(&app.db)
            .await
            .unwrap();
        sample(&app, &id, &r, reset + 1).await;
        let history = get(&app, &owner, "incidents?type=traffic").await;
        assert_eq!(history["total"], 6);
        assert_eq!(history["items"][0]["started"], reset + 1);
        assert_eq!(history["items"][1]["ended"], reset);
    }

    #[tokio::test]
    async fn missing_readings_and_changed_rules_restart_confirmation() {
        let (_dir, app, owner, id, mut r) = fixture().await;
        let start = now();
        let rule = json!({"warning":20,"critical":90,"recovery":10,"duration":5,"closeDelay":5});
        let mut prefs = json!({"email":"owner@test","timezone":"UTC","locale":"ru","interval":5,
            "cpu":90,"memory":85,"disk":90,"thresholds":{"pressure":rule}});
        call(&app, "PUT", "settings", &owner, prefs.clone(), 204).await;
        r.extra.insert("psiIo".into(), 35.);
        sample(&app, &id, &r, start).await;
        prefs["thresholds"]["pressure"]["warning"] = json!(25);
        call(&app, "PUT", "settings", &owner, prefs.clone(), 204).await;
        sample(&app, &id, &r, start + 5000).await;
        let path = "incidents?type=pressure&status=active";
        assert_eq!(get(&app, &owner, path).await["total"], 0);

        let mut node = get(&app, &owner, "state").await["servers"][0].clone();
        node["thresholds"] = json!({"pressure":rule});
        call(&app, "PUT", &format!("servers/{id}"), &owner, node, 204).await;
        sample(&app, &id, &r, start + 10000).await;
        assert_eq!(get(&app, &owner, path).await["total"], 0);
        // Global edits do not reset an explicitly overridden rule.
        prefs["thresholds"]["pressure"]["warning"] = json!(28);
        call(&app, "PUT", "settings", &owner, prefs, 204).await;
        sample(&app, &id, &r, start + 15000).await;
        let first = get(&app, &owner, path).await;
        assert_eq!(first["total"], 1);
        r.extra.insert("psiIo".into(), 5.);
        sample(&app, &id, &r, start + 20000).await;
        r.extra.clear();
        sample(&app, &id, &r, start + 25000).await;
        assert_eq!(get(&app, &owner, path).await, first);
        r.extra.insert("psiIo".into(), 5.);
        sample(&app, &id, &r, start + 30000).await;
        assert_eq!(get(&app, &owner, path).await, first);
        sqlx::query("UPDATE servers SET updated=updated+10000")
            .execute(&app.db)
            .await
            .unwrap();
        sample(&app, &id, &r, start + 40000).await;
        assert_eq!(get(&app, &owner, path).await, first);
        sample(&app, &id, &r, start + 45000).await;
        assert_eq!(get(&app, &owner, path).await["total"], 0);
    }
}
