use super::*;
use chrono::{Datelike, Days, Months, NaiveDate, TimeZone};
use chrono_tz::Tz;
use serde::Serialize;
use std::collections::BTreeMap;

pub async fn record(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
    r: &Report,
    prev: Option<&Report>,
) -> Result<()> {
    sqlx::query("INSERT INTO samples VALUES(?,?,?,?,?,?,?,?,?,?,?)")
        .bind(id)
        .bind(at)
        .bind(r.cpu)
        .bind(r.memory)
        .bind(r.disk)
        .bind(r.rx)
        .bind(r.tx)
        .bind(r.read)
        .bind(r.write)
        .bind(r.load)
        .bind(r.swap)
        .execute(&mut *db)
        .await?;
    // Bill deltas, never counters from before enrollment or across a reboot.
    if let Some(old) = prev.filter(|p| p.uptime <= r.uptime) {
        let rx = r.rx_bytes.saturating_sub(old.rx_bytes) as f64 / 1e6;
        let tx = r.tx_bytes.saturating_sub(old.tx_bytes) as f64 / 1e6;
        sqlx::query(
            "INSERT INTO traffic VALUES(?,?,?,?) ON CONFLICT(server,time)
            DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx",
        )
        .bind(id)
        .bind(at / 900_000 * 900_000)
        .bind(rx)
        .bind(tx)
        .execute(db)
        .await?;
    }
    Ok(())
}
pub async fn settings(db: &mut SqliteConnection) -> Result<Value> {
    let s: Option<String> = sqlx::query_scalar("SELECT settings FROM owner")
        .fetch_optional(db)
        .await?;
    Ok(serde_json::from_str(s.as_deref().unwrap_or("{}"))?)
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Quota {
    pub gb: i64,
    pub day: u32,
    pub direction: String,
}
impl Quota {
    pub fn validate(&self) -> Result<()> {
        if !(1..=28).contains(&self.day)
            || !(1..=100_000_000).contains(&self.gb)
            || !matches!(self.direction.as_str(), "rx" | "tx" | "total")
        {
            return Err(BAD);
        }
        Ok(())
    }
}
struct Calendar {
    tz: Tz,
    today: NaiveDate,
    first: NaiveDate,
    start: NaiveDate,
}
impl Calendar {
    fn new(prefs: &Value, at: i64, day: u32) -> Self {
        let tz = prefs["timezone"]
            .as_str()
            .and_then(|x| x.parse::<Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        let today = tz.timestamp_millis_opt(at).unwrap().date_naive();
        let first = today.with_day(1).unwrap();
        let mut start = today.with_day(day).unwrap();
        if day > today.day() {
            start = start - Months::new(1)
        }
        Self {
            tz,
            today,
            first,
            start,
        }
    }
    fn midnight(&self, date: NaiveDate) -> i64 {
        let base = date.and_hms_opt(0, 0, 0).unwrap();
        for hour in 0..=24 {
            if let Some(time) = self
                .tz
                .from_local_datetime(&(base + chrono::Duration::hours(hour)))
                .earliest()
            {
                return time.timestamp_millis();
            }
        }
        base.and_utc().timestamp_millis()
    }
}
async fn sum(db: &mut SqliteConnection, id: &str, start: i64, end: i64) -> Result<Value> {
    let (rx, tx): (f64, f64) = sqlx::query_as(
        "SELECT TOTAL(rx),TOTAL(tx) FROM traffic WHERE server=? AND time>=? AND time<?",
    )
    .bind(id)
    .bind(start)
    .bind(end)
    .fetch_one(db)
    .await?;
    Ok(json!({"rx":rx,"tx":tx}))
}
pub async fn month(db: &mut SqliteConnection, id: &str, prefs: &Value, at: i64) -> Result<Value> {
    let c = Calendar::new(prefs, at, 1);
    sum(db, id, c.midnight(c.first), at + 1).await
}
pub async fn usage(
    db: &mut SqliteConnection,
    id: &str,
    prefs: &Value,
    q: &Quota,
    at: i64,
) -> Result<f64> {
    let c = Calendar::new(prefs, at, q.day);
    let v = sum(db, id, c.midnight(c.start), at + 1).await?;
    let amount = match q.direction.as_str() {
        "rx" | "tx" => v[&q.direction].as_f64().unwrap_or_default(),
        _ => v["rx"].as_f64().unwrap_or_default() + v["tx"].as_f64().unwrap_or_default(),
    };
    Ok(amount / 10. / q.gb as f64)
}
pub async fn traffic(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let mut db = app.db.acquire().await?;
    let cfg: String = sqlx::query_scalar("SELECT config FROM servers WHERE id=?")
        .bind(&id)
        .fetch_one(&mut *db)
        .await?;
    let data: Value = serde_json::from_str(&cfg)?;
    let prefs = settings(&mut db).await?;
    let at = now();
    let c = Calendar::new(
        &prefs,
        at,
        data["quota"]["day"].as_u64().unwrap_or(1) as u32,
    );
    let today = c.midnight(c.today);
    let month = c.midnight(c.first);
    let start = c.midnight(c.start);
    let mut out = json!({"from":start,"until":c.midnight(c.start+Months::new(1))});
    for (key, from, until) in [
        ("today", today, at + 1),
        ("yesterday", c.midnight(c.today - Days::new(1)), today),
        ("week", c.midnight(c.today - Days::new(6)), at + 1),
        ("month", month, at + 1),
        ("lastMonth", c.midnight(c.first - Months::new(1)), month),
        ("period", start, at + 1),
    ] {
        out[key] = sum(&mut db, &id, from, until).await?;
    }
    Ok(Json(out))
}
#[derive(Deserialize)]
pub struct Range {
    range: String,
    id: Option<String>,
}
pub async fn history(State(app): State<App>, Query(q): Query<Range>) -> Result<Json<Vec<Value>>> {
    let (span, step): (i64, i64) = match q.range.as_str() {
        "live" => (600_000, 5_000),
        "1h" => (3_600_000, 15_000),
        "6h" => (21_600_000, 90_000),
        "24h" => (DAY, 360_000),
        "7d" => (7 * DAY, 2_700_000),
        "30d" => (30 * DAY, 10_800_000),
        _ => return Err(BAD),
    };
    let sql = format!(
        "SELECT server, (time/?1)*?1 AS bucket, AVG(cpu), AVG(memory), AVG(disk), AVG(rx), AVG(tx),
        AVG(read), AVG(write), AVG(load), AVG(swap) FROM samples WHERE time>=?2 {}
        GROUP BY server,bucket ORDER BY server,bucket",
        if q.id.is_some() { "AND server=?3" } else { "" }
    );
    let mut query = sqlx::query(&sql).bind(step).bind(now() - span);
    if let Some(id) = q.id {
        query = query.bind(id)
    }
    let mut all = BTreeMap::<String, Vec<Value>>::new();
    for row in query.fetch_all(&app.db).await? {
        let mut point = json!({"time":row.get::<i64,_>("bucket")});
        for (index, key) in [
            "cpu", "memory", "disk", "rx", "tx", "read", "write", "load", "swap",
        ]
        .iter()
        .enumerate()
        {
            point[key] = json!(row.get::<f64, _>(index + 2))
        }
        all.entry(row.get("server")).or_default().push(point);
    }
    Ok(Json(
        all.into_iter()
            .map(|(id, points)| json!({"id":id,"points":points}))
            .collect(),
    ))
}
