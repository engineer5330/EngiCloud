use super::*;
use chrono::{Datelike, Days, TimeZone, Timelike};
use chrono_tz::Tz;
use serde::Serialize;

const METRICS: [&str; 11] = [
    "servers",
    "monitors",
    "availability",
    "incidents",
    "traffic",
    "cpu",
    "memory",
    "resources",
    "certificates",
    "forecast",
    "mttr",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub period: String,
    enabled: bool,
    time: String,
    day: u32,
    timezone: String,
    pub channels: Vec<String>,
    pub recipients: Vec<String>,
    metrics: Vec<String>,
}
impl Schedule {
    fn valid(&self) -> bool {
        matches!(self.period.as_str(), "daily" | "weekly")
            && self.timezone.parse::<Tz>().is_ok()
            && notifications::minute(&self.time).is_some()
            && (1..=7).contains(&self.day)
            && (!self.enabled || !self.channels.is_empty())
            && self.channels.len() <= 32
            && self.recipients.len() <= 128
            && self.metrics.len() <= METRICS.len()
            && self.metrics.iter().all(|m| METRICS.contains(&m.as_str()))
    }
    fn period(&self, at: i64, preview: bool) -> Option<(String, i64, i64, i64)> {
        let zone = self.timezone.parse::<Tz>().ok()?;
        let local = zone.timestamp_millis_opt(at).single()?;
        let weekly = self.period == "weekly";
        let today = local.date_naive();
        if !preview
            && (local.hour() * 60 + local.minute() < notifications::minute(&self.time)?
                || (weekly && today.weekday().number_from_monday() != self.day))
        {
            return None;
        }
        let length = Days::new(if weekly { 7 } else { 1 });
        let midnight = |date: chrono::NaiveDate| {
            (0..=3).find_map(|h| {
                zone.from_local_datetime(&date.and_hms_opt(h, 0, 0)?)
                    .earliest()
                    .map(|v| v.timestamp_millis())
            })
        };
        Some((
            format!("{}-{today}", self.period),
            midnight(today - length - length)?,
            midnight(today - length)?,
            midnight(today)?,
        ))
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/reports", get(list))
        .route("/reports/{period}", put(save))
        .route("/reports/preview", post(preview))
}
async fn list(State(app): State<App>) -> Result<Json<Vec<Schedule>>> {
    let mut items = Vec::new();
    for period in ["daily", "weekly"] {
        let raw: Option<String> = sqlx::query_scalar("SELECT config FROM reports WHERE period=?")
            .bind(period)
            .fetch_optional(&app.db)
            .await?;
        items.push(if let Some(s) = raw {
            serde_json::from_str(&s)?
        } else {
            Schedule {
                period: period.into(),
                enabled: false,
                time: "09:00".into(),
                day: 1,
                timezone: "UTC".into(),
                channels: vec![],
                recipients: vec![],
                metrics: vec![],
            }
        });
    }
    Ok(Json(items))
}
async fn save(
    State(app): State<App>,
    Path(period): Path<String>,
    Json(input): Json<Schedule>,
) -> Result<StatusCode> {
    if !input.valid() || period != input.period {
        return Err(BAD);
    }
    for id in &input.channels {
        sqlx::query("SELECT id FROM channels WHERE id=? AND json_extract(config,'$.kind') IN ('email','telegram')").bind(id).fetch_one(&app.db).await?;
    }
    sqlx::query("INSERT INTO reports(period,config) VALUES(?,?) ON CONFLICT(period) DO UPDATE SET config=excluded.config").bind(&period).bind(serde_json::to_string(&input)?).execute(&app.db).await?;
    app.changed("notifications", "");
    Ok(StatusCode::NO_CONTENT)
}

async fn preview(State(app): State<App>, Json(input): Json<Schedule>) -> Result<Json<Value>> {
    if !input.valid() {
        return Err(BAD);
    }
    let (_, previous, start, end) = input.period(now(), true).ok_or(BAD)?;
    let mut data = build(&app.db, &input, previous, start, end).await?;
    let prefs = metrics::settings(&mut *app.db.acquire().await?).await?;
    if prefs["privacy"] == true {
        if let Some(data) = data.as_object_mut() {
            data.remove("resources");
        }
    }
    Ok(Json(
        json!({"text":render(&data,prefs["locale"].as_str().unwrap_or("en"))}),
    ))
}

async fn availability(db: &SqlitePool, start: i64, end: i64) -> Result<(Option<f64>, Option<i64>)> {
    let (observed, down) = monitors::summary(db, start, end).await?;
    Ok((
        (observed > 0).then(|| 100. - 100. * down as f64 / observed as f64),
        (observed > 0).then_some(down / 1000),
    ))
}
async fn traffic(db: &SqlitePool, start: i64, end: i64) -> Result<Option<f64>> {
    Ok(
        sqlx::query_scalar("SELECT sum(rx+tx)/1000. FROM traffic WHERE time>=? AND time<?")
            .bind(start)
            .bind(end)
            .fetch_one(db)
            .await?,
    )
}
async fn build(
    db: &SqlitePool,
    s: &Schedule,
    previous: i64,
    start: i64,
    end: i64,
) -> Result<Value> {
    let mut out = json!({"period":s.period,"start":start,"end":end,"dashboardUrl":notifications::dashboard()});
    let enabled = |key: &str| s.metrics.is_empty() || s.metrics.iter().any(|k| k == key);
    let weekly = s.period == "weekly";
    if enabled("servers") {
        let (active, total): (i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE updated>=? AND offline IS NULL),count(*) FROM servers",
        )
        .bind(now() - 30000)
        .fetch_one(db)
        .await?;
        out["servers"] = json!(format!("{active}/{total}"));
    }
    if enabled("monitors") {
        let (up, total): (i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE status IN ('up','slow')
             AND (SELECT end FROM monitor_spans WHERE monitor=m.id ORDER BY start DESC LIMIT 1)>=?),
             count(*) FROM monitors m",
        )
        .bind(now())
        .fetch_one(db)
        .await?;
        out["monitors"] = json!(format!("{up}/{total}"));
    }
    if enabled("availability") {
        let (percent, down) = availability(db, start, end).await?;
        out["availability"] = json!(percent);
        out["down"] = json!(down);
        if weekly {
            let (before, _) = availability(db, previous, start).await?;
            out["change"] = json!(percent.zip(before).map(|(p, b)| p - b));
        }
    }
    if enabled("traffic") {
        out["traffic"] = json!(traffic(db, start, end).await?);
        if weekly {
            out["priorTraffic"] = json!(traffic(db, previous, start).await?)
        }
    }
    if enabled("cpu") || enabled("memory") {
        let (cpu, memory): (Option<f64>, Option<f64>) =
            sqlx::query_as("SELECT avg(cpu),avg(memory) FROM samples WHERE time>=? AND time<?")
                .bind(start)
                .bind(end)
                .fetch_one(db)
                .await?;
        if enabled("cpu") {
            out["cpu"] = json!(cpu)
        }
        if enabled("memory") {
            out["memory"] = json!(memory)
        }
    }
    let (total,critical,mttr):(i64,i64,Option<f64>)=sqlx::query_as("SELECT count(*),count(*) FILTER(WHERE severity='critical'),avg(ended-started)/1000. FROM events WHERE started>=? AND started<? AND type<>'online'").bind(start).bind(end).fetch_one(db).await?;
    if enabled("incidents") {
        out["incidents"] = json!(total);
        out["critical"] = json!(critical)
    }
    if enabled("mttr") {
        out["mttr"] = json!(mttr)
    }
    if enabled("resources") {
        let rows:Vec<(String,String,i64)>=sqlx::query_as(
            "SELECT coalesce(s.name,e.label,'Core'),e.type,count(*) FROM events e
             LEFT JOIN servers s ON s.id=e.server WHERE e.started>=? AND e.started<? AND e.type<>'online'
             GROUP BY e.server,e.monitor,e.type ORDER BY count(*) DESC LIMIT 5",
        ).bind(start).bind(end).fetch_all(db).await?;
        out["resources"] = json!(rows);
    }
    for (key, kind) in [("certificates", "certificate"), ("forecast", "forecast")] {
        if enabled(key) {
            let n: i64 =
                sqlx::query_scalar("SELECT count(*) FROM events WHERE type=? AND ended IS NULL")
                    .bind(kind)
                    .fetch_one(db)
                    .await?;
            out[key] = json!(n)
        }
    }
    Ok(out)
}

pub fn render(v: &Value, locale: &str) -> String {
    let ru = locale == "ru";
    let weekly = v["period"] == "weekly";
    let mut lines = vec![match (ru, weekly) {
        (true, true) => "📊 EngiCloud · Отчёт за неделю",
        (true, false) => "📊 EngiCloud · Отчёт за сутки",
        (false, true) => "📊 EngiCloud · Weekly report",
        _ => "📊 EngiCloud · Daily report",
    }
    .to_owned()];
    for (key, en, local, unit) in [
        ("servers", "Servers online now", "Серверы в сети сейчас", ""),
        (
            "monitors",
            "Monitors up now",
            "Доступные мониторы сейчас",
            "",
        ),
        (
            "availability",
            "Monitor uptime",
            "Доступность мониторов",
            "%",
        ),
        ("change", "Weekly change", "Изменение за неделю", " pp"),
        ("down", "Downtime", "Простой", " s"),
        ("incidents", "Incidents", "Инциденты", ""),
        ("critical", "Critical", "Критические", ""),
        ("traffic", "Traffic", "Трафик", " GB"),
        ("priorTraffic", "Previous week", "За прошлую неделю", " GB"),
        ("cpu", "CPU", "CPU", "%"),
        ("memory", "RAM", "RAM", "%"),
        ("mttr", "MTTR", "MTTR", " s"),
        ("resources", "Frequent issues", "Частые проблемы", ""),
        (
            "certificates",
            "Certificates needing attention",
            "Проблемные сертификаты",
            "",
        ),
        (
            "forecast",
            "At risk of exceeding quota",
            "Риск превышения лимита",
            "",
        ),
    ] {
        let Some(value) = v.get(key) else { continue };
        let title = if ru { local } else { en };
        let unit = match (ru, unit) {
            (true, " pp") => " п.п.",
            (true, " s") => " с",
            (true, " GB") => " ГБ",
            _ => unit,
        };
        let data = if let Some(rows) = value.as_array().filter(|rows| !rows.is_empty()) {
            rows.iter()
                .filter_map(|row| {
                    Some(format!(
                        "{} · {} × {}",
                        row[0].as_str()?,
                        notifications::label(row[1].as_str()?, ru),
                        row[2].as_i64()?
                    ))
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else if value.is_null() || value == &json!([]) || value == "" {
            "—".into()
        } else if value.is_f64() {
            let n = format!("{:.2}{unit}", value.as_f64().unwrap());
            if ru {
                n.replacen('.', ",", 1)
            } else {
                n
            }
        } else if let Some(text) = value.as_str() {
            text.to_string()
        } else {
            format!("{value}{unit}")
        };
        lines.push(format!("{title} · {data}"));
    }
    if let Some(url) = v["dashboardUrl"].as_str() {
        lines.push(url.into())
    }
    lines.join("\n")
}
async fn tick(app: &App, at: i64) -> Result<()> {
    let schedules: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT config,last FROM reports WHERE json_extract(config,'$.enabled')")
            .fetch_all(&app.db)
            .await?;
    for (raw, last) in schedules {
        let schedule: Schedule = serde_json::from_str(&raw)?;
        let Some((key, previous, start, end)) = schedule.period(at, false) else {
            continue;
        };
        if last.as_ref().is_some_and(|v| v >= &key) {
            continue;
        }
        let payload = build(&app.db, &schedule, previous, start, end).await?;
        let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
        if sqlx::query("UPDATE reports SET last=? WHERE config=? AND (last IS NULL OR last<?)")
            .bind(&key)
            .bind(&raw)
            .bind(&key)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            > 0
        {
            notifications::report(&mut tx, &schedule, &key, &payload).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}
pub async fn run(app: App) {
    loop {
        if tick(&app, now()).await.is_err() {
            eprintln!("Report scheduling failed")
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn calendar_days_unknown_readings_and_idempotent_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let at = chrono::DateTime::parse_from_rfc3339("2026-03-30T09:00:00+02:00")
            .unwrap()
            .timestamp_millis();
        let schedule:Schedule=serde_json::from_value(json!({"period":"daily","enabled":true,"time":"09:00","day":1,"timezone":"Europe/Berlin","channels":["mail"],"recipients":[],"metrics":[]})).unwrap();
        let (_, before, start, end) = schedule.period(at, false).unwrap();
        assert_eq!(end - start, 23 * 3600000);
        let data = build(&app.db, &schedule, before, start, end).await.unwrap();
        for field in ["traffic", "availability", "cpu", "mttr"] {
            assert!(data[field].is_null())
        }
        assert!(render(&data, "ru").contains("CPU · —"));
        let cfg = json!({"kind":"email","enabled":true,"name":"mail","locale":"ru","emails":["test@example.test"],"retries":1,"timeoutMs":5000});
        sqlx::query("INSERT INTO channels(id,config,sealed) VALUES('mail',?,X'')")
            .bind(cfg.to_string())
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO reports(period,config) VALUES('daily',?)")
            .bind(serde_json::to_string(&schedule).unwrap())
            .execute(&app.db)
            .await
            .unwrap();
        tick(&app, at).await.unwrap();
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        tick(&app, at + 60000).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM deliveries")
                .fetch_one(&app.db)
                .await
                .unwrap(),
            1
        );
    }
}
