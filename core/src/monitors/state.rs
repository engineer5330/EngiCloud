use super::*;
use crate::{Result, BAD, DENIED, SLOW};
use sqlx::sqlite::SqliteRow;

pub(super) enum Trigger {
    Due(i64, i64),
    Signal(String),
}
pub(super) async fn flags(
    db: &mut SqliteConnection,
    id: &str,
    cfg: &Config,
) -> sqlx::Result<(bool, bool, bool)> {
    if cfg.maintenance {
        return Ok((true, true, true));
    }
    crate::maintenance::flags(db, "monitor", id, "").await
}

fn state(row: &SqliteRow, cfg: &Config) -> &'static str {
    if row.get::<Option<i64>, _>("last_check").is_none() {
        "unknown"
    } else if row.get::<Option<&str>, _>("error").is_some() {
        "down"
    } else if row.get::<i64, _>("slow_count") > 0 {
        "slow"
    } else if cfg.enabled {
        "up"
    } else {
        "paused"
    }
}

pub(super) async fn refresh(db: &mut SqliteConnection, id: &str, at: i64) -> sqlx::Result<bool> {
    let Some(row) = sqlx::query("SELECT * FROM monitors WHERE id=?")
        .bind(id)
        .fetch_optional(&mut *db)
        .await?
    else {
        return Ok(false);
    };
    let cfg: Config =
        serde_json::from_str(row.get("config")).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
    let (active, suppress, exclude) = flags(db, id, &cfg).await?;
    let old = (
        row.get("active"),
        row.get::<bool, _>("suppress"),
        row.get("excluded"),
    );
    if (active, suppress, exclude) == old {
        return Ok(false);
    }
    let stale: Option<i64> = sqlx::query_scalar(
        "SELECT end FROM monitor_spans WHERE monitor=? ORDER BY start DESC LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *db)
    .await?;
    let fresh = stale.is_some_and(|until| until > at);
    let raw = if fresh { state(&row, &cfg) } else { "unknown" };
    let status = if !cfg.enabled {
        "paused"
    } else if active {
        "maintenance"
    } else {
        raw
    };
    if cfg.enabled && fresh {
        history::span(db, id, at, stale.unwrap_or(at), raw, active, exclude).await?;
    }
    let recheck = cfg.enabled && old.1 && !suppress;
    let changed = sqlx::query(
        "UPDATE monitors SET active=?,suppress=?,excluded=?,status=?,
        due=CASE WHEN ? THEN ? ELSE due END WHERE id=? RETURNING *",
    )
    .bind(active)
    .bind(suppress)
    .bind(exclude)
    .bind(status)
    .bind(recheck && cfg.kind != "heartbeat")
    .bind(at)
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if recheck && cfg.kind == "heartbeat" && fresh && raw == "down" {
        alerts::evaluate(db, &changed, &cfg, at, false).await?;
    }
    Ok(true)
}
pub async fn reevaluate(app: &App) -> sqlx::Result<()> {
    let ids:Vec<String>=sqlx::query_scalar("SELECT id FROM monitors WHERE active OR id IN (SELECT target FROM planned WHERE scope='monitor' AND end IS NULL)")
        .fetch_all(&app.db).await?;
    for id in ids {
        let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
        let changed = refresh(&mut tx, &id, now()).await?;
        tx.commit().await?;
        if changed {
            app.changed("monitors", &id);
        }
    }
    Ok(())
}

pub(super) async fn record(app: &App, id: &str, trigger: Trigger, ob: Observation) -> Result<()> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let row = sqlx::query("SELECT * FROM monitors WHERE id=?")
        .bind(id)
        .fetch_optional(&mut *db)
        .await?;
    let Some(row) = row else {
        return match trigger {
            Trigger::Due(..) => Ok(()),
            Trigger::Signal(_) => Err(DENIED),
        };
    };
    let cfg: Config = serde_json::from_str(row.get("config"))?;
    let at = now();
    let previous = row.get::<Option<i64>, _>("last_check");
    let last_ok = row.get::<Option<i64>, _>("last_success");
    match trigger {
        Trigger::Due(revision, due) => {
            if row.get::<i64, _>("revision") != revision
                || row.get::<Option<i64>, _>("due") != Some(due)
                || !cfg.enabled
            {
                return Ok(());
            }
        }
        Trigger::Signal(hash) => {
            if cfg.kind != "heartbeat"
                || !cfg.enabled
                || row.get::<Option<&str>, _>("secret_hash") != Some(&hash)
            {
                return Err(DENIED);
            }
            if last_ok.is_some_and(|last| at - last < 10000) {
                return Err(SLOW);
            }
        }
    }
    // A heartbeat arriving in the same millisecond as a missed deadline is
    // valid. Keep unique, strictly ordered observations even on that boundary.
    let at = at.max(previous.unwrap_or(0) + 1);
    if previous.is_some_and(|p| p > now() + 60000) {
        return Err(BAD);
    }
    let (active, suppress, exclude) = flags(&mut db, id, &cfg).await?;
    let failed = ob.error.is_some();
    let slow = !failed && cfg.slow_ms > 0 && ob.response.is_some_and(|v| v > cfg.slow_ms);
    let raw = if failed {
        "down"
    } else if slow {
        "slow"
    } else {
        "up"
    };
    let status = if active { "maintenance" } else { raw };
    let records = ob.records.as_ref().map(serde_json::to_string).transpose()?;
    let changed = records.as_ref().is_some_and(|v| {
        row.get::<Option<&str>, _>("records")
            .is_some_and(|prev| prev != v)
    });
    let cert = ob
        .certificate
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let delay = if cfg.kind == "heartbeat" && !failed {
        cfg.delay()
    } else {
        cfg.interval * 1000
    };
    let due = at + delay;
    let slack = if cfg.kind == "heartbeat" {
        0
    } else {
        cfg.timeout_ms + 2000
    };
    let consecutive = previous.is_some_and(|p| at - p <= cfg.delay() + slack + 2000);
    let streak = |column: &str, yes: bool| {
        if yes {
            if consecutive {
                row.get::<i64, _>(column) + 1
            } else {
                1
            }
        } else {
            0
        }
    };
    history::save(&mut db, id, at, status, &ob, records.as_deref(), changed).await?;
    history::span(&mut db, id, at, due + slack, raw, active, exclude).await?;
    let updated=sqlx::query("UPDATE monitors SET last_check=?,due=?,last_success=?,status=?,response=?,code=?,error=?,
        failures=?,successes=?,slow_count=?,fast_count=?,active=?,suppress=?,excluded=?,cert=coalesce(?,cert),
        records=coalesce(?,records) WHERE id=? RETURNING *")
        .bind(at).bind(due).bind(if failed{last_ok}else{Some(at)}).bind(status).bind(ob.response).bind(ob.code).bind(ob.error)
        .bind(streak("failures",failed)).bind(streak("successes",!failed)).bind(streak("slow_count",slow)).bind(streak("fast_count",!failed&&!slow))
        .bind(active).bind(suppress).bind(exclude).bind(cert).bind(records).bind(id).fetch_one(&mut *db).await?;
    alerts::evaluate(&mut db, &updated, &cfg, at, ob.certificate.is_some()).await?;
    db.commit().await?;
    app.changed("monitors", id);
    Ok(())
}
