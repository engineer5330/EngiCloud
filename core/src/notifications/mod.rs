use super::*;
use serde::Serialize;
mod format;
pub(crate) use format::label;
mod queue;
mod rules;
use channels::Channel;
pub use queue::{report, run, test};
pub use rules::{filters_valid, minute};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/notifications", get(inbox))
        .route("/notifications/read", put(read))
        .route("/notifications/deliveries", get(history))
        .route("/notifications/deliveries/{id}/retry", post(retry))
        .route("/notifications/rules", get(rules::list).post(rules::create))
        .route(
            "/notifications/rules/{id}",
            put(rules::edit).delete(rules::remove),
        )
        .route(
            "/notifications/quiet",
            get(rules::get_quiet).put(rules::save_quiet),
        )
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Filters {
    filter: String,
    q: String,
    page: Option<u32>,
    limit: Option<u32>,
    channel: String,
    status: String,
}
impl Filters {
    fn bounds(&self) -> Result<(u32, i64)> {
        let limit = self.limit.unwrap_or(25);
        let page = self.page.unwrap_or(1);
        if self.q.len() > 256 || page == 0 || !(1..=100).contains(&limit) {
            return Err(BAD);
        }
        Ok((limit, i64::from(page - 1) * i64::from(limit)))
    }
}
async fn inbox(State(app): State<App>, Query(q): Query<Filters>) -> Result<Json<Value>> {
    let (limit, offset) = q.bounds()?;
    let condition = match q.filter.as_str() {
        "" | "all" => "1",
        "unread" => "NOT n.read",
        "critical" => "n.severity='critical'",
        "acknowledged" => "e.acknowledged",
        "resolved" => "n.phase='resolved'",
        _ => return Err(BAD),
    };
    let from=format!(" FROM notices n JOIN events e ON e.id=n.event LEFT JOIN servers s ON e.server=s.id
        WHERE {condition} AND (?1='' OR instr(lower(coalesce(s.name,e.label,'EngiCloud')||' '||e.type||' '||e.resource),?1)>0)");
    let search = q.q.trim().to_lowercase();
    let mut db = app.db.begin().await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {from}"))
        .bind(&search)
        .fetch_one(&mut *db)
        .await?;
    let rows=sqlx::query(&format!("SELECT n.*,e.type,e.ended,e.acknowledged,e.resource,coalesce(s.name,e.label,'EngiCloud') as name {from} ORDER BY n.id DESC LIMIT ?2 OFFSET ?3")).bind(search).bind(limit).bind(offset).fetch_all(&mut *db).await?;
    let items:Vec<Value>=rows.iter().map(|r|{
        let status=if r.get::<Option<i64>,_>("ended").is_some(){"resolved"}else if r.get::<bool,_>("acknowledged"){"acknowledged"}else{"active"};
        json!({"id":r.get::<i64,_>("id").to_string(),"time":r.get::<i64,_>("time"),"read":r.get::<bool,_>("read"),"incidentId":r.get::<i64,_>("event").to_string(),"severity":r.get::<&str,_>("severity"),"eventType":r.get::<&str,_>("type"),"phase":r.get::<&str,_>("phase"),"name":r.get::<&str,_>("name"),"resource":r.get::<&str,_>("resource"),"status":status})
    }).collect();
    Ok(Json(json!({"items":items,"total":total})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    ids: Option<Vec<String>>,
}
async fn read(State(app): State<App>, Json(input): Json<Mark>) -> Result<StatusCode> {
    if input
        .ids
        .as_ref()
        .is_some_and(|ids| ids.len() > 500 || ids.iter().any(|id| id.parse::<i64>().is_err()))
    {
        return Err(BAD);
    }
    sqlx::query("UPDATE notices SET read=1 WHERE NOT read AND (?1='null' OR id IN (SELECT value FROM json_each(?1)))").bind(serde_json::to_string(&input.ids)?).execute(&app.db).await?;
    app.changed("notifications", "");
    Ok(StatusCode::NO_CONTENT)
}
async fn history(State(app): State<App>, Query(q): Query<Filters>) -> Result<Json<Value>> {
    let (limit, offset) = q.bounds()?;
    let mut db = app.db.begin().await?;
    let prefs = metrics::settings(&mut db).await?;
    let from=" FROM deliveries d LEFT JOIN channels c ON c.id=d.channel LEFT JOIN recipients r ON r.id=d.recipient WHERE (?1='' OR d.channel=?1) AND (?2='' OR d.status=?2)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {from}"))
        .bind(&q.channel)
        .bind(&q.status)
        .fetch_one(&mut *db)
        .await?;
    let rows=sqlx::query(&format!("SELECT d.*,coalesce(json_extract(c.config,'$.name'),d.channel) AS label,coalesce(r.name,d.recipient) AS target {from} ORDER BY d.time DESC,d.rowid DESC LIMIT ?3 OFFSET ?4")).bind(q.channel).bind(q.status).bind(limit).bind(offset).fetch_all(&mut *db).await?;
    let items:Vec<Value>=rows.iter().map(|r|{
        let status=r.get::<&str,_>("status");
        json!({"id":r.get::<&str,_>("id"),"time":r.get::<i64,_>("time"),"recipient":if prefs["privacy"]==true{"•••"}else{r.get::<&str,_>("target")},"channel":r.get::<&str,_>("label"),"incidentId":r.get::<Option<i64>,_>("event").map(|v|v.to_string()),"status":status,"attempts":r.get::<i64,_>("attempts"),"phase":r.get::<&str,_>("phase"),"error":r.get::<Option<&str>,_>("error"),"next":matches!(status,"pending"|"retrying").then(||r.get::<i64,_>("due"))})
    }).collect();
    Ok(Json(json!({"items":items,"total":total})))
}
async fn retry(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    let changed=sqlx::query("UPDATE deliveries SET status='retrying',due=?,finished=NULL,error=NULL,grouped=NULL WHERE id=? AND status='failed' AND EXISTS(SELECT 1 FROM channels WHERE id=deliveries.channel AND revision=deliveries.revision AND json_extract(config,'$.enabled'))").bind(now()).bind(id).execute(&app.db).await?.rows_affected();
    if changed == 0 {
        return Err(Failure(StatusCode::CONFLICT));
    }
    app.changed("notifications", "");
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Default)]
struct Event {
    id: i64,
    notice: i64,
    time: i64,
    started: i64,
    ended: Option<i64>,
    ack: bool,
    kind: String,
    phase: String,
    source: String,
    resource: String,
    severity: String,
    server: String,
    monitor: String,
    config: Value,
    value: Option<f64>,
    last_success: Option<i64>,
    failures: Option<i64>,
    peak: Option<f64>,
    threshold: Option<f64>,
    name: String,
}
impl Event {
    fn payload(&self) -> Value {
        let mut payload = json!({"eventId":self.notice.to_string(),"eventType":self.kind,"schemaVersion":1,
            "timestamp":self.time,"severity":self.severity,"incidentId":self.id.to_string(),"status":if self.phase=="resolved"{"resolved"}else if self.ack{"acknowledged"}else{"active"},
            "serverId":self.server,"monitorId":self.monitor,"metric":self.kind,"value":self.value,"threshold":self.threshold,
            "lastSuccess":self.last_success,"failures":self.failures,"duration":(self.ended.unwrap_or(self.time)-self.started).max(0),"started":self.started,"peak":self.peak,
            "dashboardUrl":dashboard(),"resource":self.resource});
        if !self.server.is_empty() {
            payload["serverName"] = json!(self.name)
        } else {
            payload["name"] = json!(self.name)
        }
        if !self.monitor.is_empty() {
            if let Some(host) = self.config["address"].as_str().and_then(|address| {
                reqwest::Url::parse(address)
                    .ok()?
                    .host_str()
                    .map(str::to_owned)
            }) {
                payload["host"] = json!(host);
            }
        }
        for k in ["city", "country"] {
            payload[k] = self.config[k].clone()
        }
        payload
            .as_object_mut()
            .unwrap()
            .retain(|_, v| !v.is_null() && v != "");
        payload
    }
}

pub fn dashboard() -> Option<String> {
    let host = env::var("ENGICLOUD_DOMAIN").ok()?;
    if host.is_empty()
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
    {
        return None;
    }
    Some(format!("https://{host}/projects/engicloud/"))
}
