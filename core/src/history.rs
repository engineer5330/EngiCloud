use super::*;
use futures_util::TryStreamExt;
use serde::Serialize;
use std::collections::BTreeMap;

// 45 minutes divides the 7d and 30d resolutions. Open, dirty and partial
// buckets are read from raw measurements so late arrivals are immediately visible.
const BLOCK: i64 = 2_700_000;
pub const BASE: [&str; 9] = [
    "cpu", "memory", "disk", "rx", "tx", "read", "write", "load", "swap",
];
type Values = BTreeMap<String, f64>;
type Stats = BTreeMap<String, Summary>;
type DeviceStats = BTreeMap<String, Stats>;

pub async fn append(db: &mut SqliteConnection, id: &str, at: i64, r: &Report) -> Result<()> {
    let mut fields = r.extra.clone();
    for d in &r.drives {
        let mut add = |key: &str, v: f64| {
            fields.insert(format!("drive:{}:{key}", d.mount), v);
        };
        if d.capacity > 0. {
            add("used", d.used);
            add("free", (d.capacity - d.used).max(0.));
            add("percent", 100. * d.used / d.capacity);
        }
        if d.io_available != Some(false) {
            add("read", d.read);
            add("write", d.write);
            add("iops", d.iops as f64);
        }
        if let (Some(total), Some(used), Some(free)) =
            (d.inodes_total, d.inodes_used, d.inodes_free)
        {
            if total > 0 {
                add("inodesTotal", total as f64);
                add("inodesUsed", used as f64);
                add("inodesFree", free as f64);
                add("inodesPercent", 100. * used as f64 / total as f64);
            }
        }
    }
    for n in &r.interfaces {
        for (key, v) in [
            ("rx", n.rx),
            ("tx", n.tx),
            ("rxBytes", n.rx_bytes.map(|v| v as f64)),
            ("txBytes", n.tx_bytes.map(|v| v as f64)),
            ("errors", Some(n.errors as f64)),
            ("dropped", n.dropped.map(|v| v as f64)),
        ] {
            if let Some(v) = v {
                fields.insert(format!("net:{}:{key}", n.name), v);
            }
        }
    }
    if !fields.is_empty() {
        sqlx::query("INSERT INTO measurements VALUES(?,?,?)")
            .bind(id)
            .bind(at)
            .bind(serde_json::to_string(&fields)?)
            .execute(db)
            .await?;
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
struct Summary {
    last: f64,
    min: f64,
    max: f64,
    sum: f64,
    n: u64,
}
impl Summary {
    fn avg(&self) -> f64 {
        self.sum / self.n as f64
    }
    fn combine(&mut self, other: &Self) {
        self.last = other.last;
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.sum += other.sum;
        self.n += other.n;
    }
}
fn add(stats: &mut Stats, name: &str, v: f64) {
    let item = Summary {
        last: v,
        min: v,
        max: v,
        sum: v,
        n: 1,
    };
    if let Some(s) = stats.get_mut(name) {
        s.combine(&item)
    } else {
        stats.insert(name.into(), item);
    }
}
fn merge(stats: &mut Stats, other: &Stats) {
    for (k, s) in other {
        if let Some(v) = stats.get_mut(k) {
            v.combine(s)
        } else {
            stats.insert(k.clone(), s.clone());
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
struct Bucket {
    first: i64,
    last: i64,
    gap: bool,
    stats: Stats,
}
impl Bucket {
    fn observe(&mut self, time: i64) {
        if self.first == 0 {
            self.first = time;
        } else if time - self.last > 8_000 {
            self.gap = true;
        }
        self.last = time;
    }
    fn include(&mut self, other: Bucket) {
        self.observe(other.first);
        self.last = other.last;
        self.gap |= other.gap;
        merge(&mut self.stats, &other.stats);
    }
}

#[derive(Default)]
struct Selection {
    device: Option<String>,
    resources: std::collections::BTreeSet<String>,
    space: usize,
    name_bytes: usize,
    resources_truncated: bool,
    details_truncated: bool,
}
impl Selection {
    fn include(&mut self, key: &str) -> bool {
        let Some((prefix, _)) = key.rsplit_once(':') else {
            return true;
        };
        self.register(prefix);
        self.device
            .as_deref()
            .is_none_or(|selected| selected == prefix)
    }
    fn register(&mut self, prefix: &str) {
        if !self.resources.contains(prefix) {
            if self.resources.len() < 8192 && self.name_bytes + prefix.len() <= 512 * 1024 {
                self.name_bytes += prefix.len();
                self.resources.insert(prefix.to_owned());
            } else {
                self.resources_truncated = true;
            }
        }
    }
    // Limit expansion of a 128 KiB agent report into per-bucket JSON maps.
    // Panel requests explicitly select a device instead of retaining them all.
    fn reserve(&mut self, key: &str) -> Result<()> {
        self.space += key.len() + 128;
        if self.space > 6 * 1024 * 1024 {
            return Err(Failure(StatusCode::PAYLOAD_TOO_LARGE));
        }
        Ok(())
    }
}
#[derive(Default)]
struct Buckets {
    items: BTreeMap<i64, Bucket>,
    selection: Selection,
}

async fn raw(
    db: &mut SqliteConnection,
    id: &str,
    from: i64,
    until: i64,
    step: i64,
    details: bool,
    out: &mut Buckets,
) -> Result<()> {
    let sql = if details {
        "SELECT s.time,cpu,memory,disk,rx,tx,read,write,load,swap,extra
         FROM samples s LEFT JOIN measurements USING(server,time)
         WHERE s.server=? AND s.time>=? AND s.time<? ORDER BY s.time"
    } else {
        "SELECT time,cpu,memory,disk,rx,tx,read,write,load,swap FROM samples
         WHERE server=? AND time>=? AND time<? ORDER BY time"
    };
    let mut rows = sqlx::query(sql).bind(id).bind(from).bind(until).fetch(db);
    while let Some(row) = rows.try_next().await? {
        let time: i64 = row.get(0);
        let bucket = out.items.entry(time / step * step).or_default();
        bucket.observe(time);
        for (i, name) in BASE.iter().enumerate() {
            if let Some(value) = row.get::<Option<f64>, _>(i + 1) {
                add(&mut bucket.stats, name, value);
            }
        }
        if details {
            if let Some(data) = row.get::<Option<&str>, _>(10) {
                for (key, v) in serde_json::from_str::<Values>(data)? {
                    if out.selection.include(&key) {
                        if !bucket.stats.contains_key(&key) {
                            out.selection.reserve(&key)?;
                        }
                        add(&mut bucket.stats, &key, v);
                    }
                }
            }
        }
    }
    Ok(())
}

pub async fn prepare(db: &mut SqliteConnection) -> sqlx::Result<()> {
    // Pre-upgrade rows are scheduled once. The trigger covers later inserts.
    sqlx::query(
        "INSERT OR IGNORE INTO pending_rollups
       SELECT server,time/2700000*2700000,1 FROM samples GROUP BY server,time/2700000",
    )
    .execute(db)
    .await?;
    Ok(())
}
pub async fn aggregate(pool: &SqlitePool, at: i64) -> Result<bool> {
    let next: Option<(String, i64, i64)> = sqlx::query_as(
        "SELECT server,time,revision FROM pending_rollups WHERE time<=? ORDER BY time LIMIT 1",
    )
    .bind(at - BLOCK)
    .fetch_optional(pool)
    .await?;
    let Some((id, time, revision)) = next else {
        return Ok(false);
    };
    let mut out = Buckets::default();
    let mut db = pool.acquire().await?;
    // Highly ephemeral devices can be too numerous to fit in one rollup.
    // Leave this block raw and continue scheduling other servers.
    match raw(&mut db, &id, time, time + BLOCK, BLOCK, true, &mut out).await {
        Ok(()) => (),
        Err(Failure(StatusCode::PAYLOAD_TOO_LARGE)) => out.items.clear(),
        Err(e) => return Err(e),
    }
    drop(db);
    // Do not hold the write lock while decoding history. A simultaneous upload
    // increments revision and leaves this block pending for the next pass.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query("DELETE FROM pending_rollups WHERE server=? AND time=? AND revision=?")
        .bind(&id)
        .bind(time)
        .bind(revision)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 1
    {
        if let Some(mut b) = out.items.remove(&time) {
            // Group extended measurements by resource in SQLite JSONB. A
            // projected read can skip the payloads of all other interfaces.
            let mut extra = DeviceStats::new();
            for (key, value) in std::mem::take(&mut b.stats) {
                if BASE.contains(&key.as_str()) {
                    b.stats.insert(key, value);
                } else {
                    let resource = key.rsplit_once(':').map_or("host", |(name, _)| name);
                    extra
                        .entry(resource.to_owned())
                        .or_default()
                        .insert(key, value);
                }
            }
            sqlx::query("INSERT OR REPLACE INTO rollups VALUES(?,?,?,jsonb(?))")
                .bind(id)
                .bind(time)
                .bind(serde_json::to_string(&b)?)
                .bind(serde_json::to_string(&extra)?)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query("DELETE FROM rollups WHERE server=? AND time=?")
                .bind(id)
                .bind(time)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(true)
}
pub async fn prune(db: &mut SqliteConnection, at: i64) -> Result<()> {
    for table in ["rollups", "pending_rollups"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE time<?"))
            .bind(at - 30 * DAY - BLOCK)
            .execute(&mut *db)
            .await?;
    }
    // Keep the predecessor at the left edge of the agent replay window.
    sqlx::query(
        "DELETE FROM counters AS c WHERE time<?1 AND EXISTS
      (SELECT 1 FROM counters b WHERE b.server=c.server AND b.time>c.time AND b.time<?1)",
    )
    .bind(at - DAY - 60_000)
    .execute(db)
    .await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct Range {
    range: String,
    id: Option<String>,
    end: Option<i64>,
    resource: Option<String>,
}

async fn read(
    db: &mut SqliteConnection,
    id: &str,
    from: i64,
    until: i64,
    step: i64,
    details: bool,
    device: Option<String>,
) -> Result<Buckets> {
    let mut out = Buckets::default();
    out.selection.device = device;
    let mut cursor = from;
    if step >= BLOCK {
        // Read a few rollups per query. A single busy host can have
        // hundreds of interfaces, so avoid materializing 960 JSON blobs.
        loop {
            let blocks=sqlx::query(
                "SELECT time,summary,
                CASE WHEN ?1 THEN (SELECT json_group_object(key,json(value)) FROM json_each(r.details)
                    WHERE ?2 IS NULL OR key='host' OR key=?2) END,
                CASE WHEN ?1 THEN (SELECT json_group_array(key) FROM json_each(r.details) WHERE key<>'host') END
                FROM rollups r
                WHERE server=?3 AND time>=?4 AND time<=?5 AND NOT EXISTS
                (SELECT 1 FROM pending_rollups p WHERE p.server=r.server AND p.time=r.time)
                ORDER BY time LIMIT 8")
                .bind(details)
                .bind(&out.selection.device)
                .bind(id)
                .bind(cursor)
                .bind(until-BLOCK)
                .fetch_all(&mut *db)
                .await?;
            if blocks.is_empty() {
                break;
            }
            for row in blocks {
                let time: i64 = row.get(0);
                if cursor < time {
                    raw(db, id, cursor, time, step, details, &mut out).await?;
                }
                let mut bucket: Bucket = serde_json::from_str(row.get(1))?;
                if details {
                    let current = out.items.get(&(time / step * step));
                    for name in serde_json::from_str::<Vec<String>>(row.get(3))? {
                        out.selection.register(&name);
                    }
                    for (key, value) in serde_json::from_str::<DeviceStats>(row.get(2))?
                        .into_values()
                        .flatten()
                    {
                        if !current.is_some_and(|existing| existing.stats.contains_key(&key)) {
                            out.selection.reserve(&key)?;
                        }
                        bucket.stats.insert(key, value);
                    }
                }
                out.items
                    .entry(time / step * step)
                    .or_default()
                    .include(bucket);
                cursor = time + BLOCK;
            }
        }
    }
    if cursor < until {
        raw(db, id, cursor, until, step, details, &mut out).await?;
    }
    Ok(out)
}

fn series(id: &str, buckets: Buckets, step: i64, details: bool) -> Value {
    let mut points = Vec::new();
    let mut stats = Stats::new();
    let mut last = None;
    for (time, b) in buckets.items {
        merge(&mut stats, &b.stats);
        let mut p = json!({"time":time});
        if b.gap || last.is_some_and(|t: i64| b.first - t > 8000) {
            p["gapBefore"] = json!(true);
        }
        last = Some(b.last);
        for (key, v) in b.stats {
            if BASE.contains(&key.as_str()) {
                p[&key] = json!(v.avg());
            } else {
                p["extra"][&key] = json!(v.avg());
            }
            if details {
                p["last"][&key] = json!(v.last);
                p["min"][&key] = json!(v.min);
                p["max"][&key] = json!(v.max);
            }
        }
        points.push(p);
    }
    let mut result = json!({"id":id,"step":step,"stats":{}});
    if details {
        result["resources"] = json!(buckets.selection.resources);
    }
    if buckets.selection.resources_truncated {
        result["resourcesTruncated"] = json!(true);
    }
    if buckets.selection.details_truncated {
        result["detailsTruncated"] = json!(true);
    }
    result["points"] = Value::Array(points);
    for (k, v) in stats {
        result["stats"][&k] = json!({"min":v.min,"max":v.max,"avg":v.avg()});
    }
    result
}
pub async fn history(State(app): State<App>, Query(q): Query<Range>) -> Result<Json<Vec<Value>>> {
    let (span, step) = match q.range.as_str() {
        "live" => (600_000, 5000),
        "1h" => (3_600_000, 15_000),
        "6h" => (21_600_000, 90_000),
        "24h" => (DAY, 360_000),
        "7d" => (DAY * 7, BLOCK),
        "30d" => (DAY * 30, BLOCK * 4),
        _ => return Err(BAD),
    };
    let now = now();
    let end = q.end.unwrap_or(now).min(now);
    if end <= 0
        || q.resource.as_deref().is_some_and(|device| {
            q.id.is_none()
                || !(device == "host" || device.starts_with("net:") || device.starts_with("drive:"))
        })
    {
        return Err(BAD);
    }
    let ids = if let Some(id) = q.id.as_ref() {
        vec![id.clone()]
    } else {
        sqlx::query_scalar("SELECT id FROM servers ORDER BY id")
            .fetch_all(&app.db)
            .await?
    };
    let mut result = Vec::new();
    for id in ids {
        let mut db = app.db.begin().await?;
        let selection = read(
            &mut db,
            &id,
            end - span,
            end + 1,
            step,
            q.id.is_some(),
            q.resource.clone(),
        )
        .await;
        let buckets = match selection {
            Err(Failure(StatusCode::PAYLOAD_TOO_LARGE)) if q.resource.is_none() => {
                // Older clients consume only host metrics and do not send a selector.
                let mut host = read(
                    &mut db,
                    &id,
                    end - span,
                    end + 1,
                    step,
                    true,
                    Some("host".into()),
                )
                .await?;
                host.selection.details_truncated = true;
                host
            }
            result => result?,
        };
        db.commit().await?;
        if !buckets.items.is_empty() {
            result.push(series(&id, buckets, step, q.id.is_some()));
        }
    }
    Ok(Json(result))
}
