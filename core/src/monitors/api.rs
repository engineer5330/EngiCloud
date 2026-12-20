use super::*;
use crate::{digest, secret, Result, BAD, DENIED, SLOW};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
    Json, Router,
};
use serde_json::{json, Value};
use sqlx::sqlite::SqliteRow;
use tokio::sync::Semaphore;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/monitors", get(list).post(create))
        .route(
            "/monitors/capabilities",
            get(|| async { Json(json!({"icmp":probe::ping_supported()})) }),
        )
        .route("/monitors/{id}", get(item).put(edit).delete(remove))
        .route("/monitors/{id}/certificate", get(certificate))
        .route("/monitors/{id}/history", get(history::get_history))
        .route(
            "/monitors/{id}/availability",
            get(history::get_availability),
        )
        .route("/monitors/{id}/check", post(check))
        .route("/monitors/{id}/secret", put(rotate).delete(revoke))
}
pub fn public_routes() -> Router<App> {
    Router::new().route("/heartbeats/{id}", post(heartbeat))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    limit: Option<usize>,
    offset: usize,
    status: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    server: Option<String>,
    tag: Option<String>,
    q: String,
    incident: Option<bool>,
}

const SELECT:&str="SELECT m.*,EXISTS(SELECT 1 FROM events WHERE monitor=m.id AND ended IS NULL) AS incident,
    (SELECT end FROM monitor_spans WHERE monitor=m.id ORDER BY start DESC LIMIT 1) AS fresh_until FROM monitors m";
fn status(row: &SqliteRow, at: i64) -> &str {
    let saved = row.get::<&str, _>("status");
    if !matches!(saved, "maintenance" | "paused")
        && row
            .get::<Option<i64>, _>("fresh_until")
            .is_none_or(|v| v < at)
    {
        "unknown"
    } else {
        saved
    }
}
fn cert(row: &SqliteRow) -> Result<Option<Certificate>> {
    Ok(row
        .get::<Option<&str>, _>("cert")
        .map(serde_json::from_str)
        .transpose()?)
}

async fn view(db: &mut SqliteConnection, row: &SqliteRow, cfg: Config, at: i64) -> Result<Value> {
    let id = row.get::<&str, _>("id");
    let availability = history::monthly(db, id, at + 1).await?;
    Ok(
        json!({"id":id,"config":cfg,"status":status(row,at),"responseMs":row.get::<Option<i64>,_>("response"),
        "code":row.get::<Option<i64>,_>("code"),"error":row.get::<Option<&str>,_>("error"),
        "lastCheck":row.get::<Option<i64>,_>("last_check"),"nextCheck":row.get::<Option<i64>,_>("due"),
        "lastSuccess":row.get::<Option<i64>,_>("last_success"),"incident":row.get::<bool,_>("incident"),
        "hasSecret":row.get::<Option<&str>,_>("secret_hash").is_some(),"certificate":cert(row)?,"availability":availability}),
    )
}

async fn list(State(app): State<App>, Query(filter): Query<Filter>) -> Result<Json<Vec<Value>>> {
    let limit = filter.limit.unwrap_or(500);
    if !(1..=500).contains(&limit) || filter.q.len() > 512 {
        return Err(BAD);
    }
    let mut db = app.db.begin().await?;
    let rows = sqlx::query(&format!("{SELECT} ORDER BY m.rowid"))
        .fetch_all(&mut *db)
        .await?;
    let at = now();
    let mut result = Vec::new();
    let mut skip = filter.offset;
    let text = filter.q.to_lowercase();
    for row in rows {
        let cfg: Config = serde_json::from_str(row.get("config"))?;
        if filter.kind.as_ref().is_some_and(|k| *k != cfg.kind)
            || filter
                .status
                .as_ref()
                .is_some_and(|s| s != status(&row, at))
            || filter
                .server
                .as_ref()
                .is_some_and(|s| Some(s) != cfg.server_id.as_ref())
            || filter.tag.as_ref().is_some_and(|s| !cfg.tags.contains(s))
            || filter
                .incident
                .is_some_and(|b| b != row.get::<bool, _>("incident"))
            || (!text.is_empty()
                && !format!("{} {} {}", cfg.name, cfg.address, cfg.description)
                    .to_lowercase()
                    .contains(&text))
        {
            continue;
        }
        if skip > 0 {
            skip -= 1;
            continue;
        }
        result.push(view(&mut db, &row, cfg, at).await?);
        if result.len() == limit {
            break;
        }
    }
    db.commit().await?;
    Ok(Json(result))
}
async fn item(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let mut db = app.db.begin().await?;
    let row = sqlx::query(&format!("{SELECT} WHERE m.id=?"))
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    let result = view(
        &mut db,
        &row,
        serde_json::from_str(row.get("config"))?,
        now(),
    )
    .await?;
    Ok(Json(result))
}
async fn certificate(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Option<Certificate>>> {
    let row = sqlx::query("SELECT cert FROM monitors WHERE id=?")
        .bind(id)
        .fetch_one(&app.db)
        .await?;
    Ok(Json(cert(&row)?))
}

async fn references(db: &mut SqliteConnection, cfg: &Config) -> Result<()> {
    if let Some(id) = &cfg.server_id {
        if sqlx::query("SELECT 1 FROM servers WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *db)
            .await?
            .is_none()
        {
            return Err(BAD);
        }
    }
    if let Some(id) = &cfg.rule_id {
        if sqlx::query("SELECT 1 FROM notification_rules WHERE id=?")
            .bind(id)
            .fetch_optional(db)
            .await?
            .is_none()
        {
            return Err(BAD);
        }
    }
    Ok(())
}
async fn create(State(app): State<App>, Json(mut cfg): Json<Config>) -> Result<Json<Value>> {
    cfg.validate()?;
    let at = now();
    let id = secret()[..24].to_owned();
    let token = (cfg.kind == "heartbeat").then(secret);
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, i64>("SELECT count(*) FROM monitors")
        .fetch_one(&mut *db)
        .await?
        >= 500
    {
        return Err(SLOW);
    }
    references(&mut db, &cfg).await?;
    let status = if cfg.enabled { "unknown" } else { "paused" };
    sqlx::query("INSERT INTO monitors(id,config,status,secret_hash,due) VALUES (?,?,?,?,?)")
        .bind(&id)
        .bind(serde_json::to_string(&cfg)?)
        .bind(status)
        .bind(token.as_ref().map(digest))
        .bind(cfg.due(at))
        .execute(&mut *db)
        .await?;
    state::refresh(&mut db, &id, at).await?;
    db.commit().await?;
    if !cfg.tags.is_empty() {
        crate::maintenance::reconcile(&app, at).await?;
    }
    app.changed("monitors", &id);
    let mut reply = json!({"id":id});
    if let Some(value) = token {
        reply["secret"] = json!(value);
    }
    Ok(Json(reply))
}

async fn edit(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(mut cfg): Json<Config>,
) -> Result<Json<Value>> {
    cfg.validate()?;
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT config FROM monitors WHERE id=?")
        .bind(&id)
        .fetch_one(&mut *db)
        .await?;
    let old: Config = serde_json::from_str(row.get("config"))?;
    if old.kind != cfg.kind {
        return Err(BAD);
    }
    references(&mut db, &cfg).await?;
    let at = now();
    let moved = old.address != cfg.address || old.port != cfg.port || old.dns_type != cfg.dns_type;
    let reset = moved || old.enabled != cfg.enabled;
    let reschedule = reset || old.interval != cfg.interval || old.grace != cfg.grace;
    if reset {
        history::truncate(&mut db, &id, at).await?;
        if moved || !cfg.enabled {
            alerts::retire(&mut db, &id, at).await?;
        }
        sqlx::query("UPDATE monitors SET status=?,last_check=NULL,response=NULL,error=NULL,code=NULL,records=NULL,
            cert=CASE WHEN ? THEN NULL ELSE cert END,last_success=CASE WHEN ? THEN NULL ELSE last_success END,
            failures=0,successes=0,slow_count=0,fast_count=0,active=0,suppress=0,excluded=0 WHERE id=?")
            .bind(if cfg.enabled{"unknown"}else{"paused"}).bind(moved).bind(moved).bind(&id).execute(&mut *db).await?;
    }
    sqlx::query("UPDATE monitors SET config=?,revision=revision+1,due=CASE WHEN ? THEN ? ELSE due END WHERE id=?")
        .bind(serde_json::to_string(&cfg)?).bind(reschedule).bind(cfg.due(at)).bind(&id).execute(&mut *db).await?;
    state::refresh(&mut db, &id, at).await?;
    db.commit().await?;
    if old.tags != cfg.tags {
        crate::maintenance::reconcile(&app, at).await?;
    }
    app.changed("monitors", &id);
    Ok(Json(json!({"id":id})))
}
async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    alerts::retire(&mut db, &id, now()).await?;
    sqlx::query("DELETE FROM monitors WHERE id=? RETURNING id")
        .bind(&id)
        .fetch_one(&mut *db)
        .await?;
    db.commit().await?;
    app.changed("monitors", &id);
    Ok(StatusCode::NO_CONTENT)
}

async fn check(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT config,requested,last_check FROM monitors WHERE id=?")
        .bind(&id)
        .fetch_one(&mut *db)
        .await?;
    let cfg: Config = serde_json::from_str(row.get("config"))?;
    if !cfg.enabled || cfg.kind == "heartbeat" {
        return Err(BAD);
    }
    let at = now();
    for column in ["requested", "last_check"] {
        if row
            .get::<Option<i64>, _>(column)
            .is_some_and(|last| at - last < 10000)
        {
            return Err(SLOW);
        }
    }
    sqlx::query("UPDATE monitors SET due=min(due,?),requested=? WHERE id=?")
        .bind(at)
        .bind(at)
        .bind(id)
        .execute(&mut *db)
        .await?;
    db.commit().await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirm {
    current_password: String,
}

async fn change_secret(
    app: &App,
    id: &str,
    headers: &HeaderMap,
    input: Confirm,
    token: Option<&str>,
) -> Result<()> {
    crate::confirm(app, headers, input.current_password).await?;
    sqlx::query("UPDATE monitors SET secret_hash=? WHERE id=? AND json_extract(config,'$.type')='heartbeat' RETURNING id")
        .bind(token.map(digest)).bind(id).fetch_one(&app.db).await?;
    app.changed("monitors", id);
    Ok(())
}
async fn rotate(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Confirm>,
) -> Result<Json<Value>> {
    let token = secret();
    change_secret(&app, &id, &headers, input, Some(&token)).await?;
    Ok(Json(json!({"secret":token})))
}
async fn revoke(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Confirm>,
) -> Result<StatusCode> {
    change_secret(&app, &id, &headers, input, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn heartbeat(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    // Reject malformed requests before touching SQLite. Isolate this budget
    // from owner requests and never acquire a write lock on a bad credential.
    static SLOTS: Semaphore = Semaphore::const_new(16);
    let token = headers
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(DENIED)?;
    if id.len() != 24 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(DENIED);
    }
    let _permit = SLOTS.try_acquire().map_err(|_| SLOW)?;
    let hash = digest(token);
    let valid: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM monitors WHERE id=? AND secret_hash=?)")
            .bind(&id)
            .bind(&hash)
            .fetch_one(&app.db)
            .await?;
    if !valid {
        return Err(DENIED);
    }
    state::record(
        &app,
        &id,
        state::Trigger::Signal(hash),
        Observation::default(),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
