//! Service observations are scoped to an authenticated node. Only fresh reports
//! can extend intervals, change current state or advance an incident.
mod history;
mod live;
#[cfg(test)]
mod tests;
use super::*;
use engicloud_protocol::{valid_units, ActiveState, ServiceReason, ServiceSample};
pub use history::prune;
pub use live::record;
use serde::Serialize;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/servers/{id}/services", get(list).put(save))
        .route("/servers/{id}/services/history", get(history::history))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    services: Vec<Config>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    unit: String,
    expect_enabled: bool,
}

async fn save(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Selection>,
) -> Result<StatusCode> {
    if !valid_units(body.services.iter().map(|s| s.unit.as_str())) {
        return Err(BAD);
    }
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("SELECT 1 FROM servers WHERE id=?")
        .bind(&id)
        .fetch_one(&mut *db)
        .await?;
    let at = now();
    let selection = serde_json::to_string(&body.services)?;
    sqlx::query(
        "DELETE FROM service_units WHERE server=? AND unit NOT IN
        (SELECT json_extract(value,'$.unit') FROM json_each(?))",
    )
    .bind(&id)
    .bind(&selection)
    .execute(&mut *db)
    .await?;
    sqlx::query("INSERT INTO service_units(server,unit,expect_enabled,since)
        SELECT ?,json_extract(value,'$.unit'),json_extract(value,'$.expectEnabled'),? FROM json_each(?) WHERE 1
        ON CONFLICT(server,unit) DO UPDATE SET expect_enabled=excluded.expect_enabled")
        .bind(&id).bind(at).bind(selection).execute(&mut *db).await?;
    let retired = sqlx::query_scalar("UPDATE events SET ended=? WHERE source='service' AND server=? AND ended IS NULL
        AND NOT EXISTS (SELECT 1 FROM service_units u WHERE u.server=events.server AND u.unit=events.resource
            AND (events.type<>'serviceAutostart' OR u.expect_enabled)) RETURNING id")
        .bind(at).bind(&id).fetch_all(&mut *db).await?;
    crate::incidents::retire(&mut db, retired, at).await?;
    db.commit().await?;
    app.notify();
    Ok(StatusCode::NO_CONTENT)
}

pub async fn summary(db: &mut SqliteConnection, id: &str, offline: bool) -> sqlx::Result<Value> {
    let row = sqlx::query(
        "WITH states AS (
        SELECT json_extract(j.value,'$.activeState') AS state FROM service_units u
        JOIN servers s ON s.id=u.server LEFT JOIN json_each(s.report,'$.services') j
        ON NOT ? AND s.updated>=u.since AND json_extract(j.value,'$.unit')=u.unit WHERE u.server=?)
        SELECT count(*), count(*) FILTER (WHERE state IN ('active','reloading')),
        count(*) FILTER (WHERE state IN ('inactive','notInstalled','failed')) FROM states",
    )
    .bind(offline)
    .bind(id)
    .fetch_one(db)
    .await?;
    let (total, active, failed): (i64, i64, i64) = (row.get(0), row.get(1), row.get(2));
    Ok(json!({"total":total,"active":active,"failed":failed,"unknown":total-active-failed}))
}

#[derive(Serialize)]
struct Services {
    capable: bool,
    services: Vec<Service>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    #[serde(flatten)]
    config: Config,
    active_state: ActiveState,
    sub_state: Option<String>,
    description: Option<String>,
    reason: Option<&'static str>,
    enabled: Option<bool>,
    started_at: Option<i64>,
    uptime_ms: Option<i64>,
    updated_at: Option<i64>,
    restarts: i64,
    ram_bytes: Option<u64>,
    cpu_percent: Option<f64>,
    exit_code: Option<u8>,
}

async fn list(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Services>> {
    let mut db = app.db.begin().await?;
    let row = sqlx::query(
        "SELECT report, updated, offline IS NOT NULL AS offline FROM servers WHERE id=?",
    )
    .bind(&id)
    .fetch_one(&mut *db)
    .await?;
    let report: Report = serde_json::from_str(row.get("report"))?;
    let updated: i64 = row.get("updated");
    let at = now();
    let offline = row.get::<bool, _>("offline") || updated < at - 30_000;
    let capable = report.services.is_some();
    let samples = report.services.unwrap_or_default();
    let configs = sqlx::query(
        "SELECT unit,expect_enabled,since,
        (SELECT coalesce(sum(restarts),0) FROM service_history h WHERE h.server=u.server
        AND h.unit=u.unit AND h.started>=? AND h.restarts>0) AS restarts
        FROM service_units u WHERE server=? ORDER BY unit",
    )
    .bind(at - DAY)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    db.commit().await?;
    let mut services = Vec::new();
    for config in configs {
        let unit: String = config.get("unit");
        let current = samples
            .iter()
            .find(|s| s.unit == unit && updated >= config.get::<i64, _>("since"));
        let sample = current.filter(|_| !offline).cloned().unwrap_or_default();
        let reason = if offline {
            Some("offline")
        } else if !capable {
            Some("legacy")
        } else if current.is_none() {
            Some("pending")
        } else {
            sample.reason.map(|reason| match reason {
                ServiceReason::Permission => "permission",
                ServiceReason::Systemd => "systemd",
                ServiceReason::Timeout => "timeout",
                ServiceReason::Unavailable => "unavailable",
            })
        };
        services.push(Service {
            config: Config {
                unit,
                expect_enabled: config.get("expect_enabled"),
            },
            active_state: if !capable && !offline {
                ActiveState::Unsupported
            } else {
                sample.active_state
            },
            reason,
            sub_state: sample.sub_state,
            description: sample.description,
            enabled: sample.enabled,
            started_at: sample.started_at,
            uptime_ms: sample.uptime_ms,
            updated_at: current.map(|_| updated),
            ram_bytes: sample.ram_bytes,
            cpu_percent: sample.cpu_percent,
            exit_code: sample.exit_code,
            restarts: config.get("restarts"),
        })
    }
    Ok(Json(Services { capable, services }))
}
