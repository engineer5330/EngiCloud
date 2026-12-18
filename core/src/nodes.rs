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
        quota: metrics::Quota {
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
    if !r.valid() {
        return Err(BAD);
    }
    let mut tx = app.db.begin().await?;
    let at = now();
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
    metrics::record(&mut tx, &id, at, &r, None).await?;
    instant(&mut tx, &id, "online", at).await?;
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
async fn alarm(
    db: &mut SqliteConnection,
    id: &str,
    kind: &str,
    value: f64,
    active: bool,
    at: i64,
) -> Result<()> {
    if active {
        sqlx::query(
            "INSERT OR IGNORE INTO events(server,type,severity,started,value) VALUES(?,?,?,?,?)",
        )
        .bind(id)
        .bind(kind)
        .bind(if kind == "offline" {
            "critical"
        } else {
            "warning"
        })
        .bind(at)
        .bind(value)
        .execute(db)
        .await?;
    } else {
        sqlx::query("UPDATE events SET ended=? WHERE server=? AND type=? AND ended IS NULL")
            .bind(at)
            .bind(id)
            .bind(kind)
            .execute(db)
            .await?;
    }
    Ok(())
}

pub async fn report(
    State(app): State<App>,
    h: HeaderMap,
    Json(r): Json<Report>,
) -> Result<StatusCode> {
    let key = header(&h, "x-engicloud-agent")?;
    if !r.valid() {
        return Err(BAD);
    }
    let at = now();
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query(
        "SELECT id,config,updated,offline,report,
         id IN (SELECT server FROM setup_maintenance) AS setup_active
         FROM servers WHERE digest=?",
    )
    .bind(&key)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DENIED)?;
    let id: &str = row.get("id");
    if at - row.get::<i64, _>("updated") < 2500 {
        return Err(SLOW);
    }
    let prev: Report = serde_json::from_str(row.get("report"))?;
    let cfg: Config = serde_json::from_str(row.get("config"))?;
    let prefs = metrics::settings(&mut tx).await?;
    sqlx::query("UPDATE servers SET report=?,updated=?,previous_cpu=?,offline=NULL WHERE id=?")
        .bind(serde_json::to_string(&r)?)
        .bind(at)
        .bind(prev.cpu)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    metrics::record(&mut tx, id, at, &r, Some(&prev)).await?;
    if row.get::<Option<i64>, _>("offline").is_some() {
        alarm(&mut tx, id, "offline", 0., false, at).await?;
        instant(&mut tx, id, "online", at).await?;
    }
    if r.uptime < prev.uptime {
        instant(&mut tx, id, "reboot", at).await?
    }
    let watch = cfg.notifications && !cfg.maintenance && !row.get::<bool, _>("setup_active");
    for (kind, value, default) in [
        ("cpu", r.cpu, 90.),
        ("memory", r.memory, 85.),
        ("disk", r.disk, 90.),
    ] {
        let limit = prefs[kind].as_f64().unwrap_or(default);
        alarm(&mut tx, id, kind, value, watch && value >= limit, at).await?;
    }
    let percent = metrics::usage(&mut tx, id, &prefs, &cfg.quota, at).await?;
    alarm(
        &mut tx,
        id,
        "traffic",
        percent,
        watch && percent >= 100.,
        at,
    )
    .await?;
    tx.commit().await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}
pub async fn sweep(app: &App, prune: bool) -> Result<()> {
    let at = now();
    let mut tx = app.db.begin().await?;
    let gone =
        sqlx::query("UPDATE servers SET offline=updated WHERE updated<? AND offline IS NULL")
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
         AND NOT EXISTS (SELECT 1 FROM events WHERE server=servers.id
                         AND type='offline' AND ended IS NULL)",
    )
    .bind(at)
    .execute(&mut *tx)
    .await?;
    if prune {
        for q in [
            "DELETE FROM invitations WHERE expires<?",
            "DELETE FROM sessions WHERE expires<?",
        ] {
            sqlx::query(q).bind(at).execute(&mut *tx).await?;
        }
        for (q, days) in [
            ("DELETE FROM setup_jobs WHERE active=0 AND updated<?", 90),
            ("DELETE FROM samples WHERE time<?", 30),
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
pub async fn state(State(app): State<App>) -> Result<Json<Value>> {
    let mut db = app.db.acquire().await?;
    let prefs = metrics::settings(&mut db).await?;
    let mut servers = Vec::new();
    let mut metrics = Vec::new();
    let rows = sqlx::query(
        "SELECT id,config,report,since,updated,offline,previous_cpu,
        id IN (SELECT server FROM setup_maintenance) AS setup_active,
        EXISTS(SELECT 1 FROM events WHERE server=servers.id AND ended IS NULL) AS warning
        FROM servers ORDER BY since",
    )
    .fetch_all(&mut *db)
    .await?;
    for row in rows {
        let id: &str = row.get("id");
        let mut server: Value = serde_json::from_str(row.get("config"))?;
        let mut report: Value = serde_json::from_str(row.get("report"))?;
        let at: i64 = row.get("updated");
        let offline: Option<i64> = row.get("offline");
        let setup_active = row.get::<bool, _>("setup_active");
        server["setupMaintenance"] = json!(setup_active);
        let status = if setup_active || server["maintenance"] == true {
            "maintenance"
        } else if offline.is_some() {
            "offline"
        } else if row.get::<bool, _>("warning") {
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
        server["disk"] = report["capacity"].take();
        server["boot"] = json!(at - report["uptime"].as_i64().unwrap_or_default());
        if let Some(time) = offline {
            server["offlineAt"] = json!(time)
        }
        report["id"] = json!(id);
        report["time"] = json!(at);
        report["previousCpu"] = json!(row.get::<f64, _>("previous_cpu"));
        report["month"] = metrics::month(&mut db, id, &prefs, now()).await?;
        servers.push(server);
        metrics.push(report);
    }
    Ok(Json(json!({"servers":servers,"metrics":metrics})))
}
pub(crate) async fn close_incidents(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE events SET ended=? WHERE server=? AND ended IS NULL")
        .bind(at)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn update(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(cfg): Json<Config>,
) -> Result<StatusCode> {
    cfg.info.validate()?;
    cfg.quota.validate()?;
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
    let rows =
        sqlx::query("SELECT * FROM events ORDER BY ended IS NULL DESC,started DESC LIMIT 500")
            .fetch_all(&app.db)
            .await?;
    Ok(Json(rows.iter().map(|row|{
        let ended:Option<i64>=row.get("ended");
        let status=if ended.is_some(){"resolved"}else if row.get::<bool,_>("acknowledged"){"acknowledged"}else{"active"};
        let mut event=json!({"id":row.get::<i64,_>("id").to_string(),"serverId":row.get::<String,_>("server"),
            "type":row.get::<String,_>("type"),"severity":row.get::<String,_>("severity"),"started":row.get::<i64,_>("started"),"status":status});
        if let Some(at)=ended{event["ended"]=json!(at)}
        if let Some(value)=row.get::<Option<f64>,_>("value"){event["value"]=json!(value)}
        event
    }).collect()))
}
pub async fn ack(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    sqlx::query("UPDATE events SET acknowledged=1 WHERE id=? AND ended IS NULL RETURNING id")
        .bind(id)
        .fetch_one(&app.db)
        .await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}
