use super::*;
use crate::{Result, BAD};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
const HOUR: i64 = 3600000;
type Point = (i64, Option<i64>, Option<u16>, Option<String>);

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Range {
    range: Option<String>,
    bins: Option<i64>,
    page: Option<i64>,
    limit: Option<i64>,
}
struct Window {
    start: i64,
    end: i64,
    bins: i64,
}
impl Window {
    fn new(query: &Range) -> Result<Self> {
        let end = now() + 1;
        let duration = match query.range.as_deref().unwrap_or("24h") {
            "1h" => HOUR,
            "6h" => 6 * HOUR,
            "24h" => DAY,
            "7d" => 7 * DAY,
            "30d" => 30 * DAY,
            "90d" => 90 * DAY,
            _ => return Err(BAD),
        };
        let bins = query.bins.unwrap_or(48);
        if !(1..=180).contains(&bins) {
            return Err(BAD);
        }
        Ok(Self {
            start: end - duration,
            end,
            bins,
        })
    }
    fn boundary(&self, i: i64) -> i64 {
        self.start + ((self.end - self.start) * i + self.bins - 1) / self.bins
    }
    fn index(&self, time: i64) -> usize {
        (((time - self.start) * self.bins) / (self.end - self.start)) as usize
    }
}

pub(super) async fn save(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
    status: &str,
    ob: &Observation,
    records: Option<&str>,
    changed: bool,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO monitor_checks(monitor,time,status,response,code,error,records,changed) VALUES (?,?,?,?,?,?,?,?)")
        .bind(id).bind(at).bind(status).bind(ob.response).bind(ob.code).bind(ob.error).bind(records).bind(changed)
        .execute(&mut *db).await?;
    let point = json!([at % HOUR, ob.response, ob.code, ob.error]).to_string();
    sqlx::query(
        "INSERT INTO monitor_hours VALUES(?1,?2,1,?3,?4,?4,?4,json_array(json(?5)))
        ON CONFLICT(monitor,time) DO UPDATE SET count=count+1,failures=failures+excluded.failures,
        minimum=coalesce(min(minimum,?4),minimum,?4),maximum=coalesce(max(maximum,?4),maximum,?4),
        total=coalesce(total+?4,total,?4),points=json_insert(points,'$[#]',json(?5))",
    )
    .bind(id)
    .bind(at / HOUR * HOUR)
    .bind(ob.error.is_some())
    .bind(ob.response)
    .bind(point)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn truncate(db: &mut SqliteConnection, id: &str, at: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE monitor_spans SET end=? WHERE monitor=? AND start=(SELECT max(start) FROM monitor_spans WHERE monitor=?) AND end>?")
        .bind(at).bind(id).bind(id).bind(at).execute(db).await?;
    Ok(())
}

pub(super) async fn span(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
    end: i64,
    state: &str,
    maintenance: bool,
    excluded: bool,
) -> sqlx::Result<()> {
    let extended=sqlx::query("UPDATE monitor_spans SET end=? WHERE monitor=? AND start=(SELECT max(start) FROM monitor_spans WHERE monitor=?)
        AND end>=? AND state=? AND maintenance=? AND excluded=?")
        .bind(end).bind(id).bind(id).bind(at).bind(state).bind(maintenance).bind(excluded).execute(&mut *db).await?;
    if extended.rows_affected() == 0 {
        truncate(db, id, at).await?;
        sqlx::query("INSERT INTO monitor_spans VALUES(?,?,?,?,?,?) ON CONFLICT(monitor,start) DO UPDATE SET
            end=excluded.end,state=excluded.state,maintenance=excluded.maintenance,excluded=excluded.excluded")
            .bind(id).bind(at).bind(end).bind(state).bind(maintenance).bind(excluded).execute(db).await?;
    }
    Ok(())
}

pub async fn summary(pool: &SqlitePool, start: i64, end: i64) -> sqlx::Result<(i64, i64)> {
    let end = end.min(now());
    if start >= end {
        return Ok((0, 0));
    }
    sqlx::query_as(
        "SELECT coalesce(sum(min(end,?2)-max(start,?1)),0),
        coalesce(sum(CASE WHEN state='down' THEN min(end,?2)-max(start,?1) ELSE 0 END),0)
        FROM monitor_spans WHERE start<?2 AND end>?1 AND NOT excluded",
    )
    .bind(start)
    .bind(end)
    .fetch_one(pool)
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bin {
    start: i64,
    end: i64,
    status: &'static str,
    percent: Option<f64>,
    count: i64,
    observed_ms: i64,
    down_ms: i64,
}
fn percent(total: i64, down: i64) -> Option<f64> {
    (total > 0).then(|| 100.0 * (total - down) as f64 / total as f64)
}
const STATES: [&str; 5] = ["unknown", "up", "slow", "maintenance", "down"];

async fn availability(db: &mut SqliteConnection, id: &str, w: Window) -> Result<Value> {
    let mut bins: Vec<_> = (0..w.bins)
        .map(|i| Bin {
            start: w.boundary(i),
            end: w.boundary(i + 1),
            status: "unknown",
            percent: None,
            count: 0,
            observed_ms: 0,
            down_ms: 0,
        })
        .collect();
    let rows = sqlx::query(
        "SELECT start,end,state,maintenance,excluded FROM monitor_spans
        WHERE monitor=? AND end>? AND start<? ORDER BY start",
    )
    .bind(id)
    .bind(w.start)
    .bind(w.end)
    .fetch_all(&mut *db)
    .await?;
    let mut observed = 0;
    let mut down = 0;
    for row in rows {
        let start = w.start.max(row.get("start"));
        let end = w.end.min(row.get("end"));
        if end <= start {
            continue;
        }
        let state = row.get::<&str, _>("state");
        let rank = if row.get::<bool, _>("maintenance") {
            3
        } else {
            STATES.iter().position(|s| *s == state).unwrap_or(0)
        };
        for bin in &mut bins[w.index(start)..=w.index(end - 1)] {
            let duration = end.min(bin.end) - start.max(bin.start);
            if rank > STATES.iter().position(|s| *s == bin.status).unwrap_or(0) {
                bin.status = STATES[rank];
            }
            if !row.get::<bool, _>("excluded") {
                bin.observed_ms += duration;
                observed += duration;
                if state == "down" {
                    bin.down_ms += duration;
                    down += duration;
                }
            }
        }
    }
    // Read sample timestamps only in hours straddling a bin boundary.
    let rows = sqlx::query(
        "SELECT time,count,CASE WHEN time<?2 OR time+3600000>?3 OR
        (time-?2)*?4/(?3-?2)<>(time+3599999-?2)*?4/(?3-?2) THEN points END AS detail
        FROM monitor_hours WHERE monitor=?1 AND time>=?5 AND time<?3",
    )
    .bind(id)
    .bind(w.start)
    .bind(w.end)
    .bind(w.bins)
    .bind(w.start / HOUR * HOUR)
    .fetch_all(db)
    .await?;
    for row in rows {
        let time: i64 = row.get("time");
        if let Some(raw) = row.get::<Option<&str>, _>("detail") {
            for (offset, _, _, _) in serde_json::from_str::<Vec<Point>>(raw)? {
                let at = time + offset;
                if (w.start..w.end).contains(&at) {
                    bins[w.index(at)].count += 1;
                }
            }
        } else if (w.start..w.end).contains(&time) {
            bins[w.index(time)].count += row.get::<i64, _>("count");
        }
    }
    for bin in &mut bins {
        bin.percent = percent(bin.observed_ms, bin.down_ms);
    }
    Ok(json!({"percent":percent(observed,down),"observedMs":observed,"downMs":down,"bins":bins}))
}

pub(super) async fn monthly(db: &mut SqliteConnection, id: &str, end: i64) -> Result<Value> {
    availability(
        db,
        id,
        Window {
            start: end - 30 * DAY,
            end,
            bins: 30,
        },
    )
    .await
}

#[derive(Default)]
struct Stats {
    times: Vec<i64>,
    checks: i64,
    failures: i64,
    errors: BTreeMap<String, i64>,
    codes: BTreeMap<u16, i64>,
}
impl Stats {
    fn add(&mut self, (_, ms, code, error): &Point) {
        self.checks += 1;
        if let Some(error) = error {
            self.failures += 1;
            *self.errors.entry(error.clone()).or_default() += 1;
        }
        if let Some(code) = code {
            *self.codes.entry(*code).or_default() += 1;
        }
        if let Some(ms) = ms {
            self.times.push(*ms);
        }
    }
    fn json(mut self) -> Value {
        self.times.sort_unstable();
        let n = self.times.len();
        let rank = |p: usize| (n > 0).then(|| self.times[(p * n).div_ceil(100) - 1]);
        json!({"min":self.times.first(),"max":self.times.last(),
            "avg":(n>0).then(||self.times.iter().sum::<i64>() as f64/n as f64),
            "p50":rank(50),"p95":rank(95),"p99":rank(99),
            "success":percent(self.checks,self.failures),"errors":self.errors,"codes":self.codes})
    }
}

async fn exists(db: &mut SqliteConnection, id: &str) -> Result<()> {
    sqlx::query("SELECT id FROM monitors WHERE id=?")
        .bind(id)
        .fetch_one(db)
        .await?;
    Ok(())
}
pub(super) async fn get_availability(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(query): Query<Range>,
) -> Result<Json<Value>> {
    let window = Window::new(&query)?;
    let mut db = app.db.begin().await?;
    exists(&mut db, &id).await?;
    Ok(Json(availability(&mut db, &id, window).await?))
}

pub(super) async fn get_history(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(query): Query<Range>,
) -> Result<Json<Value>> {
    let w = Window::new(&query)?;
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || !(1..=10000000).contains(&page) {
        return Err(BAD);
    }
    let mut db = app.db.begin().await?;
    exists(&mut db, &id).await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM monitor_checks WHERE monitor=? AND time>=? AND time<?",
    )
    .bind(&id)
    .bind(w.start)
    .bind(w.end)
    .fetch_one(&mut *db)
    .await?;
    let rows=sqlx::query("SELECT * FROM monitor_checks WHERE monitor=? AND time>=? AND time<? ORDER BY time DESC LIMIT ? OFFSET ?")
        .bind(&id).bind(w.start).bind(w.end).bind(limit).bind((page-1)*limit).fetch_all(&mut *db).await?;
    let hours=sqlx::query("SELECT time,points FROM monitor_hours WHERE monitor=? AND time>=? AND time<? AND points IS NOT NULL ORDER BY time")
        .bind(&id).bind(w.start/HOUR*HOUR).bind(w.end).fetch_all(&mut *db).await?;
    db.commit().await?;
    let mut items = Vec::new();
    for row in rows {
        items.push(json!({"time":row.get::<i64,_>("time"),"status":row.get::<&str,_>("status"),
            "responseMs":row.get::<Option<i64>,_>("response"),"code":row.get::<Option<i64>,_>("code"),
            "error":row.get::<Option<&str>,_>("error"),"changed":row.get::<bool,_>("changed"),
            "records":serde_json::from_str::<Vec<String>>(row.get::<Option<&str>,_>("records").unwrap_or("[]"))?}));
    }
    // Parsing and sorting a long range must not monopolise a Core I/O worker.
    tokio::task::spawn_blocking(move || {
        let mut all = Stats::default();
        let mut bins: Vec<_> = (0..w.bins).map(|_| Stats::default()).collect();
        for row in hours {
            let time: i64 = row.get("time");
            for point in serde_json::from_str::<Vec<Point>>(row.get("points"))? {
                let at = time + point.0;
                if (w.start..w.end).contains(&at) {
                    all.add(&point);
                    bins[w.index(at)].add(&point);
                }
            }
        }
        let points: Vec<_> = bins
            .into_iter()
            .enumerate()
            .map(|(i, stats)| {
                let mut point = stats.json();
                point["time"] = json!(w.boundary(i as i64));
                point
            })
            .collect();
        Ok(Json(
            json!({"items":items,"total":total,"stats":all.json(),"points":points}),
        ))
    })
    .await
    .map_err(|_| crate::INTERNAL)?
}

pub async fn prune(db: &SqlitePool, at: i64) -> sqlx::Result<()> {
    // Small autocommits allow telemetry writes between batches.
    for (sql,cutoff) in [
        ("DELETE FROM monitor_checks WHERE (monitor,time) IN (SELECT monitor,time FROM monitor_checks WHERE time<? LIMIT 2000)",at-30*DAY),
        ("DELETE FROM monitor_spans WHERE (monitor,start) IN (SELECT monitor,start FROM monitor_spans WHERE end<? LIMIT 2000)",at-365*DAY),
        ("DELETE FROM monitor_hours WHERE (monitor,time) IN (SELECT monitor,time FROM monitor_hours WHERE time<? LIMIT 2000)",at-365*DAY-HOUR),
        ("UPDATE monitor_hours SET points=NULL WHERE (monitor,time) IN (SELECT monitor,time FROM monitor_hours WHERE time<? AND points IS NOT NULL LIMIT 1000)",at-90*DAY-HOUR),
    ]{
        while sqlx::query(sql).bind(cutoff).execute(db).await?.rows_affected()>0 {
            tokio::task::yield_now().await;
        }
    }
    Ok(())
}
