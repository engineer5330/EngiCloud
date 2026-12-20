use super::*;
use chrono::{Datelike, Days, Months, NaiveDate, TimeZone};
use chrono_tz::Tz;
use serde::Serialize;

pub async fn record(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
    r: &Report,
    prev: Option<&Report>,
) -> Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO samples VALUES(?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(server,time) DO NOTHING",
    )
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
    if inserted.rows_affected() == 0 {
        return Ok(false);
    }
    counters::store(db, id, at, r, prev).await?;
    history::append(db, id, at, r).await?;
    Ok(true)
}
pub async fn settings(db: &mut SqliteConnection) -> Result<Value> {
    let s: Option<String> = sqlx::query_scalar("SELECT settings FROM owner")
        .fetch_optional(db)
        .await?;
    Ok(serde_json::from_str(s.as_deref().unwrap_or("{}"))?)
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Quota {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<u32>>,
    pub gb: i64,
    pub day: u32,
    pub direction: String,
}
impl Quota {
    pub fn validate(&self) -> Result<()> {
        if self.levels.as_ref().is_some_and(|l| {
            l.is_empty()
                || l.len() > 16
                || l.iter().any(|v| !(1..=100).contains(v))
                || l.windows(2).any(|p| p[0] >= p[1])
        }) || !(1..=28).contains(&self.day)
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
pub fn month_start(prefs: &Value, at: i64) -> i64 {
    let c = Calendar::new(prefs, at, 1);
    c.midnight(c.first)
}
pub async fn usage(
    db: &mut SqliteConnection,
    id: &str,
    prefs: &Value,
    q: &Quota,
    at: i64,
) -> Result<(i64, f64)> {
    let c = Calendar::new(prefs, at, q.day);
    let start = c.midnight(c.start);
    let v = sum(db, id, start, at + 1).await?;
    let amount = match q.direction.as_str() {
        "rx" | "tx" => v[&q.direction].as_f64().unwrap_or_default(),
        _ => v["rx"].as_f64().unwrap_or_default() + v["tx"].as_f64().unwrap_or_default(),
    };
    Ok((start, amount / 10. / q.gb as f64))
}
pub async fn traffic(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let mut db = app.db.begin().await?;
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
    let mut starts = Vec::with_capacity(30);
    for i in (0..30).rev() {
        starts.push(c.midnight(c.today - Days::new(i)));
    }
    let totals:Vec<(i64,f64,f64)>=sqlx::query_as(
        "WITH days AS (SELECT value AS first, LEAD(value,1,?1) OVER (ORDER BY key) AS last FROM json_each(?2))
        SELECT first,TOTAL(rx),TOTAL(tx) FROM days
        LEFT JOIN traffic ON server=?3 AND time>=first AND time<last GROUP BY first ORDER BY first")
        .bind(at+1).bind(serde_json::to_string(&starts)?).bind(&id).fetch_all(&mut *db).await?;
    db.commit().await?;
    out["daily"] = Value::Array(
        totals
            .into_iter()
            .map(|(time, rx, tx)| json!({"time":time,"rx":rx,"tx":tx}))
            .collect(),
    );
    Ok(Json(out))
}

pub fn cycle_end(prefs: &Value, at: i64, day: u32) -> i64 {
    let calendar = Calendar::new(prefs, at, day);
    calendar.midnight(calendar.start + Months::new(1))
}
