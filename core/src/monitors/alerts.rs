use super::*;
use sqlx::sqlite::SqliteRow;

async fn note(
    db: &mut SqliteConnection,
    event: i64,
    at: i64,
    kind: &str,
    detail: &str,
) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO timeline(event,time,kind,detail) VALUES(?,?,?,?)")
        .bind(event)
        .bind(at)
        .bind(kind)
        .bind(detail)
        .execute(db)
        .await?;
    Ok(())
}

pub(super) async fn retire(db: &mut SqliteConnection, id: &str, at: i64) -> sqlx::Result<()> {
    // An administrative change should never send a false recovery.
    let events: Vec<i64> = sqlx::query_scalar(
        "UPDATE events SET ended=? WHERE monitor=? AND ended IS NULL RETURNING id",
    )
    .bind(at)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    crate::incidents::retire(db, events, at).await
}

fn reason(cfg: &Config, error: &str) -> &'static str {
    match error {
        "missed" => "heartbeat",
        "dns" => "dns",
        "tls" | "expired" | "notYetValid" | "untrusted" | "hostnameMismatch" => "tls",
        _ => match cfg.kind.as_str() {
            "dns" => "dns",
            "tcp" => "tcp",
            "tls" => "tls",
            "http" | "https"
                if matches!(
                    error,
                    "http4xx" | "http5xx" | "unexpected" | "mismatch" | "redirects"
                ) =>
            {
                "http"
            }
            _ => "monitorDown",
        },
    }
}

async fn availability(
    db: &mut SqliteConnection,
    row: &SqliteRow,
    cfg: &Config,
    at: i64,
    events: &[SqliteRow],
) -> sqlx::Result<()> {
    let id = row.get::<&str, _>("id");
    let error = row.get::<Option<&str>, _>("error");
    let response = row.get::<Option<i64>, _>("response");
    let code = row.get::<Option<i64>, _>("code");
    let failed = row.get::<i64, _>("failures");
    let success = row.get::<i64, _>("successes");
    for slow in [false, true] {
        let streak = if slow { row.get("slow_count") } else { failed };
        let recovery = if slow { row.get("fast_count") } else { success };
        let existing = events.iter().find(|e| {
            let kind = e.get::<&str, _>("type");
            kind != "certificate" && (kind == "slow") == slow
        });
        if let Some(existing) = existing {
            let event = existing.get("id");
            if recovery >= cfg.successes {
                note(db, event, at, "success", "").await?;
                sqlx::query("UPDATE events SET ended=?,recovered_value=? WHERE id=?")
                    .bind(at)
                    .bind(if slow { response } else { code.or(Some(0)) })
                    .bind(event)
                    .execute(&mut *db)
                    .await?;
            } else if recovery == 1 {
                note(db, event, at, "success", "").await?;
            } else if streak > 0 {
                let value = if slow {
                    response
                } else if existing.get::<&str, _>("type") == "http" {
                    code
                } else {
                    Some(streak)
                };
                sqlx::query("UPDATE events SET value=?1,peak=coalesce(max(coalesce(peak,?1),?1),peak) WHERE id=?2")
                    .bind(value)
                    .bind(event)
                    .execute(&mut *db)
                    .await?;
                if streak == 1 {
                    note(db, event, at, "failure", error.unwrap_or("slow")).await?;
                }
            }
            continue;
        }
        if streak < cfg.failures || row.get::<bool, _>("suppress") {
            continue;
        }
        let detail = if slow {
            "slow"
        } else {
            error.unwrap_or("unexpected")
        };
        let kind = if slow { "slow" } else { reason(cfg, detail) };
        let (source, severity) = match kind {
            "heartbeat" => ("heartbeat", "critical"),
            "slow" => ("monitor", "warning"),
            "tls" => ("certificate", "critical"),
            _ => ("monitor", "critical"),
        };
        let (value, threshold) = match kind {
            "slow" => (response, Some(cfg.slow_ms)),
            "http" => (code, None),
            _ => (Some(streak), Some(cfg.failures)),
        };
        let event=sqlx::query("INSERT INTO events(source,monitor,label,type,resource,severity,started,value,peak,threshold) VALUES(?,?,?,?,?,?,?,?,?,?)")
            .bind(source).bind(id).bind(&cfg.name).bind(kind).bind(detail).bind(severity).bind(at)
            .bind(value).bind(value).bind(threshold).execute(&mut *db).await?.last_insert_rowid();
        if !slow {
            if let Some(last) = row.get::<Option<i64>, _>("last_success") {
                note(db, event, last, "lastSuccess", "").await?;
            }
        }
        let checks = sqlx::query(
            "SELECT time,code,error FROM monitor_checks WHERE monitor=? ORDER BY time DESC LIMIT ?",
        )
        .bind(id)
        .bind(cfg.failures)
        .fetch_all(&mut *db)
        .await?;
        for check in checks.iter().rev() {
            let cause = check
                .get::<Option<i64>, _>("code")
                .map(|n| n.to_string())
                .unwrap_or_else(|| {
                    check
                        .get::<Option<&str>, _>("error")
                        .unwrap_or(detail)
                        .into()
                });
            note(db, event, check.get("time"), "failure", &cause).await?;
        }
    }
    Ok(())
}

async fn certificate(
    db: &mut SqliteConnection,
    row: &SqliteRow,
    cfg: &Config,
    at: i64,
    events: &[SqliteRow],
) -> sqlx::Result<()> {
    let Some(raw) = row.get::<Option<&str>, _>("cert") else {
        return Ok(());
    };
    let cert: Certificate =
        serde_json::from_str(raw).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let Some(days) = cert.days else { return Ok(()) };
    if !matches!(cert.status.as_str(), "valid" | "expiring") {
        return Ok(());
    }
    let id = row.get::<&str, _>("id");
    let threshold = cert.threshold(cfg);
    let existing = events
        .iter()
        .find(|e| e.get::<&str, _>("type") == "certificate");
    if let Some(existing) = existing {
        let event = existing.get("id");
        let Some(limit) = threshold else {
            note(db, event, at, "renewed", &days.to_string()).await?;
            sqlx::query("UPDATE events SET ended=?,recovered_value=? WHERE id=?")
                .bind(at)
                .bind(days)
                .bind(event)
                .execute(db)
                .await?;
            return Ok(());
        };
        let previous = existing.get::<f64, _>("threshold") as i64;
        if limit != previous && !row.get::<bool, _>("suppress") {
            let severity = if limit <= 3 { "critical" } else { "warning" };
            note(db, event, at, "threshold", &limit.to_string()).await?;
            if limit < previous && severity == existing.get::<&str, _>("severity") {
                sqlx::query(
                    "INSERT OR IGNORE INTO notices(event,time,phase,severity) VALUES(?,?,?,?)",
                )
                .bind(event)
                .bind(at)
                .bind(format!("threshold:{limit}"))
                .bind(severity)
                .execute(&mut *db)
                .await?;
            }
            sqlx::query("UPDATE events SET threshold=?,severity=? WHERE id=?")
                .bind(limit)
                .bind(severity)
                .bind(event)
                .execute(&mut *db)
                .await?;
        }
        sqlx::query("UPDATE events SET value=?,peak=min(peak,?) WHERE id=?")
            .bind(days)
            .bind(days)
            .bind(event)
            .execute(db)
            .await?;
    } else if let Some(limit) = threshold.filter(|_| !row.get::<bool, _>("suppress")) {
        let severity = if limit <= 3 { "critical" } else { "warning" };
        sqlx::query("INSERT INTO events(source,monitor,label,type,resource,severity,started,value,peak,threshold) VALUES('certificate',?,?,'certificate','expiry',?,?,?,?,?)")
            .bind(id).bind(&cfg.name).bind(severity).bind(at).bind(days).bind(days).bind(limit).execute(db).await?;
    }
    Ok(())
}
pub(super) async fn evaluate(
    db: &mut SqliteConnection,
    row: &SqliteRow,
    cfg: &Config,
    at: i64,
    checked_cert: bool,
) -> sqlx::Result<()> {
    let events = sqlx::query(
        "SELECT id,type,severity,threshold FROM events WHERE monitor=? AND ended IS NULL",
    )
    .bind(row.get::<&str, _>("id"))
    .fetch_all(&mut *db)
    .await?;
    availability(db, row, cfg, at, &events).await?;
    if checked_cert {
        certificate(db, row, cfg, at, &events).await?;
    }
    Ok(())
}
