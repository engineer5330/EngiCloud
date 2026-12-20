use super::*;
use std::collections::HashMap;
use ActiveState::*;

const CONTINUITY_MS: i64 = 8_000;
const RESTART_WINDOW_MS: i64 = 300_000;
const FREQUENT: i64 = 3;

fn up(state: ActiveState) -> bool {
    matches!(state, Active | Reloading)
}

fn down(state: ActiveState) -> bool {
    matches!(state, Inactive | Failed | NotInstalled)
}

fn restarts(old: &ServiceSample, sample: &ServiceSample) -> u32 {
    // NRestarts counts automatic retries, but resets on a manual restart.
    // A changed invocation while observed running also catches manual restarts.
    let automatic = sample
        .n_restarts
        .zip(old.n_restarts)
        .map_or(0, |(new, old)| new.saturating_sub(old));
    let new_start = up(sample.active_state)
        && up(old.active_state)
        && sample
            .start_usec
            .zip(old.start_usec)
            .is_some_and(|(now, prev)| now > prev);
    automatic.max(u32::from(new_start))
}

struct Observation<'a> {
    id: &'a str,
    sample: &'a ServiceSample,
    at: i64,
    excluded: bool,
    suppressed: bool,
    restarts: u32,
}

type Open = HashMap<(String, String), i64>;

impl Observation<'_> {
    async fn extend(
        &self,
        db: &mut SqliteConnection,
        old: Option<&ServiceSample>,
        updated: i64,
    ) -> Result<()> {
        let state = serde_json::to_value(self.sample.active_state)?;
        let key = state.as_str().ok_or(INTERNAL)?;
        if old.is_some() {
            let extended: Option<(String, bool, bool)> = sqlx::query_as(
                "UPDATE service_history SET ended=?1 WHERE server=?2 AND unit=?3 AND ended=?4
                 AND started=(SELECT max(started) FROM service_history WHERE server=?2 AND unit=?3)
                 RETURNING state,excluded,suppressed",
            )
            .bind(self.at)
            .bind(self.id)
            .bind(&self.sample.unit)
            .bind(updated)
            .fetch_optional(&mut *db)
            .await?;
            if extended.is_some_and(|(state, excluded, suppressed)| {
                state == key
                    && self.excluded == excluded
                    && self.suppressed == suppressed
                    && self.restarts == 0
            }) {
                return Ok(());
            }
        }
        let failure = down(self.sample.active_state) && old.is_none_or(|o| !down(o.active_state));
        sqlx::query(
            "INSERT INTO service_history
            (server,unit,started,ended,state,excluded,suppressed,failure,restarts)
            VALUES(?1,?2,?3,?3,?4,?5,?6,?7,?8)",
        )
        .bind(self.id)
        .bind(&self.sample.unit)
        .bind(self.at)
        .bind(key)
        .bind(self.excluded)
        .bind(self.suppressed)
        .bind(failure)
        .bind(self.restarts)
        .execute(db)
        .await?;
        Ok(())
    }

    // One open incident per family. Escalate in place so a worsening failure
    // never emits a synthetic recovery or resets the downtime clock.
    async fn alarm(
        &self,
        db: &mut SqliteConnection,
        open: &Open,
        warning: &str,
        critical: &str,
        value: i64,
        threshold: i64,
    ) -> Result<()> {
        let find = |kind: &str| {
            open.get(&(self.sample.unit.clone(), kind.to_owned()))
                .copied()
        };
        let serious = find(critical);
        let existing = serious.or_else(|| find(warning));
        let severe = value >= threshold;
        let kind = if severe { critical } else { warning };
        if let Some(id) = existing {
            if value == 0 {
                sqlx::query("UPDATE events SET ended=?,recovered_value=0 WHERE id=?")
                    .bind(self.at)
                    .bind(id)
                    .execute(db)
                    .await?;
            } else if severe && serious.is_none() {
                sqlx::query(
                    "UPDATE events SET type=?, severity='critical', acknowledged=0,
                    value=?2, peak=max(peak,?2) WHERE id=?3",
                )
                .bind(kind)
                .bind(value)
                .bind(id)
                .execute(db)
                .await?;
            } else if self.restarts > 0 && warning == "serviceRestart" {
                sqlx::query("UPDATE events SET peak=max(peak,?) WHERE id=?")
                    .bind(value)
                    .bind(id)
                    .execute(db)
                    .await?;
            }
        } else if value > 0 {
            sqlx::query("INSERT INTO events(server,source,type,resource,severity,started,value,peak,threshold)
                VALUES(?1,'service',?2,?3,?4,?5,?6,?6,?7)")
                .bind(self.id).bind(kind).bind(&self.sample.unit)
                .bind(if severe {"critical"}else{"warning"}).bind(self.at)
                .bind(value).bind(threshold).execute(db).await?;
        }
        Ok(())
    }

    async fn incidents(
        &self,
        db: &mut SqliteConnection,
        open: &Open,
        expect_enabled: bool,
        since: i64,
    ) -> Result<()> {
        let state = self.sample.active_state;
        if up(state) || down(state) {
            let severity = if state == Failed {
                2
            } else {
                i64::from(down(state))
            };
            self.alarm(db, open, "serviceStopped", "serviceFailed", severity, 2)
                .await?;
        }
        if expect_enabled {
            if let Some(enabled) = self.sample.enabled {
                self.alarm(
                    db,
                    open,
                    "serviceAutostart",
                    "serviceAutostart",
                    i64::from(!enabled),
                    2,
                )
                .await?;
            }
        }
        let has_restart = ["serviceRestart", "serviceFrequent"]
            .iter()
            .any(|kind| open.contains_key(&(self.sample.unit.clone(), kind.to_string())));
        if self.restarts > 0 || (has_restart && up(state)) {
            let count:i64 = sqlx::query_scalar("SELECT coalesce(sum(restarts),0) FROM service_history
                WHERE server=? AND unit=? AND restarts>0 AND started>? AND started>=? AND NOT suppressed")
                .bind(self.id).bind(&self.sample.unit).bind(self.at-RESTART_WINDOW_MS)
                .bind(since).fetch_one(&mut *db).await?;
            self.alarm(
                db,
                open,
                "serviceRestart",
                "serviceFrequent",
                count,
                FREQUENT,
            )
            .await?;
        }
        Ok(())
    }
}

/// Called within the same write transaction as a live report. An empty selection
/// still negotiates the capability. Legacy, stale and replayed reports never enter.
pub async fn record(
    db: &mut SqliteConnection,
    id: &str,
    updated: i64,
    at: i64,
    r: &Report,
    prev: &Report,
) -> Result<String> {
    let selected = sqlx::query("SELECT unit,expect_enabled,u.since,
        json_extract(s.config,'$.notifications') AS enabled,
        (json_extract(s.config,'$.maintenance') OR s.id IN (SELECT server FROM setup_maintenance)) AS maintained
        FROM service_units u JOIN servers s ON u.server=s.id WHERE u.server=? ORDER BY unit")
        .bind(id).fetch_all(&mut *db).await?;
    let names: Vec<&str> = selected.iter().map(|row| row.get("unit")).collect();
    if !valid_units(names.iter().copied()) {
        return Err(INTERNAL);
    }
    let header = names.join(",");
    let samples = r.services.as_deref().unwrap_or_default();
    if samples.is_empty() || selected.is_empty() {
        return Ok(header);
    }
    let continuous = (1..=CONTINUITY_MS).contains(&(at - updated))
        && r.sampled_at
            .zip(prev.sampled_at)
            .is_some_and(|(now, before)| (1..=CONTINUITY_MS).contains(&(now - before)))
        && r.boot_id == prev.boot_id
        && r.uptime >= prev.uptime;
    let open: Open = sqlx::query(
        "SELECT id,resource,type FROM events WHERE server=? AND source='service' AND ended IS NULL",
    )
    .bind(id)
    .fetch_all(&mut *db)
    .await?
    .into_iter()
    .map(|row| ((row.get("resource"), row.get("type")), row.get("id")))
    .collect();
    for row in selected {
        let unit: &str = row.get("unit");
        let Some(sample) = samples.iter().find(|s| s.unit == unit) else {
            continue;
        };
        let since: i64 = row.get("since");
        let old = prev
            .services
            .as_ref()
            .filter(|_| continuous && updated >= since)
            .and_then(|list| list.iter().find(|s| s.unit == unit));
        let (_, suppress, exclude) = maintenance::flags(db, "service", id, unit).await?;
        let maintained = row.get::<bool, _>("maintained");
        let observation = Observation {
            id,
            sample,
            at,
            suppressed: !row.get::<bool, _>("enabled") || maintained || suppress,
            excluded: maintained || exclude,
            restarts: old.map_or(0, |old| restarts(old, sample)),
        };
        observation.extend(db, old, updated).await?;
        if !observation.suppressed {
            observation
                .incidents(db, &open, row.get("expect_enabled"), since)
                .await?;
        }
    }
    Ok(header)
}
