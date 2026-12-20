use super::*;
use engicloud_protocol::SERVICES_HEADER;
use engicloud_protocol::{Batch, Compatibility, MAX_BATCH, PROTOCOL};
use std::sync::atomic::Ordering;

pub async fn protocol() -> Json<Compatibility> {
    Json(Compatibility {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    })
}

pub fn validate(r: &Report, at: i64) -> Result<()> {
    if r.protocol.is_some_and(|p| p != PROTOCOL) {
        return Err(Failure(StatusCode::UPGRADE_REQUIRED));
    }
    if !r.valid()
        || (r.protocol.is_some() && r.sampled_at.is_none())
        || r.sampled_at
            .is_some_and(|time| !(at - DAY - 60_000..=at + 10_000).contains(&time))
        || r.boot_id.as_ref().is_some_and(|id| id.len() > 128)
        || r.extra.len() > 64
        || r.extra.iter().any(|(k, v)| {
            k.is_empty()
                || history::BASE.contains(&k.as_str())
                || k.len() > 40
                || !k.bytes().all(|c| c.is_ascii_alphanumeric())
                || !v.is_finite()
                || !(0.0..=1e30).contains(v)
                || ((k.starts_with("cpu") || k.starts_with("psi")) && *v > 100.)
        })
    {
        return Err(BAD);
    }
    Ok(())
}

// Count transport and validation failures, including malformed JSON rejected by Axum.
pub async fn observe(State(app): State<App>, request: Request, next: Next) -> Response {
    let res = next.run(request).await;
    if !res.status().is_success() {
        app.health.errors.fetch_add(1, Ordering::Relaxed);
    }
    res
}

// A batch may be older than the current snapshot, but never older than
// enrollment. The very first measurement may precede receipt by a few seconds.
async fn accept_history(db: &mut SqliteConnection, id: &str, at: i64, r: &Report) -> Result<bool> {
    let first:Option<i64>=sqlx::query_scalar("SELECT min(since,coalesce((SELECT min(time) FROM samples WHERE server=servers.id),since)) FROM servers WHERE id=?").bind(id).fetch_one(&mut *db).await?;
    if first.is_some_and(|time| at < time) {
        return Err(BAD);
    }
    let inserted = metrics::record(db, id, at, r, None).await?;
    if inserted {
        // Replay must not bypass the live endpoint's per-node rate limit.
        let start = at / 60_000 * 60_000;
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM samples WHERE server=? AND time>=? AND time<?",
        )
        .bind(id)
        .bind(start)
        .bind(start + 60000)
        .fetch_one(db)
        .await?;
        if count > 24 {
            return Err(BAD);
        }
    }
    Ok(inserted)
}

pub async fn report(
    State(app): State<App>,
    h: HeaderMap,
    Json(r): Json<Report>,
) -> Result<Response> {
    let key = header(&h, "x-engicloud-agent")?;
    let at = now();
    validate(&r, at)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT id,updated,report FROM servers WHERE digest=?")
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DENIED)?;
    let id: &str = row.get("id");
    let updated: i64 = row.get("updated");
    let prev: Report = serde_json::from_str(row.get("report"))?;
    let sampled = r.sampled_at.unwrap_or(at);
    let current = r.sampled_at.is_none()
        || (sampled > prev.sampled_at.unwrap_or(updated) && sampled >= at - 30_000);
    if current && at - updated < 2500 {
        return Err(SLOW);
    }
    let inserted = if current {
        metrics::record(&mut tx, id, sampled, &r, Some(&prev)).await?
    } else {
        accept_history(&mut tx, id, sampled, &r).await?
    };
    let mut response = StatusCode::NO_CONTENT.into_response();
    if current && inserted {
        sqlx::query("UPDATE servers SET report=?,updated=?,previous_cpu=? WHERE id=?")
            .bind(serde_json::to_string(&r)?)
            .bind(at)
            .bind(prev.cpu)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO agent_activity(server,reports) VALUES(?,1)
          ON CONFLICT(server) DO UPDATE SET reports=reports+1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        let replay_pending = r.protocol == Some(PROTOCOL)
            && h.get("x-engicloud-replay-pending")
                .is_some_and(|v| v == "1");
        nodes::live(&mut tx, id, &r, &prev, at, replay_pending).await?;
        if r.services.is_some() {
            let names = services::record(&mut tx, id, updated, at, &r, &prev).await?;
            response
                .headers_mut()
                .insert(SERVICES_HEADER, names.parse().map_err(|_| INTERNAL)?);
        }
    }
    tx.commit().await?;
    if inserted {
        app.health.reports.fetch_add(1, Ordering::Relaxed);
        app.notify();
    }
    Ok(response)
}

pub async fn batch(
    State(app): State<App>,
    h: HeaderMap,
    Json(mut batch): Json<Batch>,
) -> Result<StatusCode> {
    let key = header(&h, "x-engicloud-agent")?;
    let at = now();
    if !(1..=MAX_BATCH).contains(&batch.samples.len()) {
        return Err(BAD);
    }
    for sample in &batch.samples {
        validate(sample, at)?;
        if sample.sampled_at.is_none() || sample.protocol != Some(PROTOCOL) {
            return Err(BAD);
        }
    }
    batch.samples.sort_by_key(|x| x.sampled_at);
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let id: String = sqlx::query_scalar("SELECT id FROM servers WHERE digest=?")
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DENIED)?;
    let mut count = 0;
    for sample in &batch.samples {
        if accept_history(&mut tx, &id, sample.sampled_at.ok_or(BAD)?, sample).await? {
            count += 1;
        }
    }
    if count > 0 {
        let accepted = sqlx::query(
            "INSERT INTO agent_activity(server,last_batch) VALUES(?,?)
            ON CONFLICT(server) DO UPDATE SET last_batch=excluded.last_batch
            WHERE last_batch<=excluded.last_batch-250",
        )
        .bind(&id)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        if accepted.rows_affected() == 0 {
            return Err(SLOW);
        }
    }
    tx.commit().await?;
    app.health.reports.fetch_add(count, Ordering::Relaxed);
    if count > 0 {
        app.notify();
    }
    Ok(StatusCode::NO_CONTENT)
}
