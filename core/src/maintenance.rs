use super::*;
use chrono::{Datelike, Days, Months, TimeZone};
use chrono_tz::Tz;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Window {
    name: String,
    description: String,
    start: i64,
    end: i64,
    timezone: String,
    repeat: String,
    servers: Vec<String>,
    monitors: Vec<String>,
    services: Vec<String>,
    tags: Vec<String>,
    suppress: bool,
    exclude: bool,
}

impl Window {
    fn valid(&self) -> bool {
        let items = self
            .servers
            .iter()
            .chain(&self.monitors)
            .chain(&self.services)
            .chain(&self.tags);
        (1..=256).contains(&items.clone().count())
            && items
                .into_iter()
                .all(|s| !s.trim().is_empty() && s.len() <= 256)
            && self.services.iter().all(|s| {
                s.split_once('/').is_some_and(|(id, unit)| {
                    !id.is_empty() && engicloud_protocol::valid_unit(unit)
                })
            })
            && self.timezone.parse::<Tz>().is_ok()
            && !self.name.trim().is_empty()
            && self.name.len() <= 160
            && self.description.len() <= 2000
            && (0..=4_102_444_800_000).contains(&self.start)
            && self.end > self.start
            && self.end
                <= self.start
                    + match self.repeat.as_str() {
                        "once" => 365 * DAY,
                        "daily" => DAY,
                        "weekly" => 7 * DAY,
                        "monthly" => 28 * DAY,
                        _ => 0,
                    }
    }
    // Repeat at local wall time. Skip a nonexistent local time. For the
    // repeated hour use the earlier instant, keeping elapsed duration fixed.
    fn active(&self, at: i64) -> bool {
        if at < self.start {
            return false;
        }
        if at < self.end {
            return true;
        }
        if self.repeat == "once" {
            return false;
        }
        let Ok(tz) = self.timezone.parse::<Tz>() else {
            return false;
        };
        let first = tz.timestamp_millis_opt(self.start).unwrap().naive_local();
        let today = tz.timestamp_millis_opt(at).unwrap().date_naive();
        let days = (today - first.date()).num_days().max(0) as u64;
        let n = match self.repeat.as_str() {
            "daily" => days,
            "weekly" => days / 7,
            _ => ((today.year() - first.year()) * 12 + today.month() as i32 - first.month() as i32)
                .max(0) as u64,
        };
        [n, n.saturating_sub(1)].into_iter().any(|count| {
            if count == 0 {
                return false;
            }
            let date = match self.repeat.as_str() {
                "daily" => first + Days::new(count),
                "weekly" => first + Days::new(count * 7),
                _ => first + Months::new(count as u32),
            };
            tz.from_local_datetime(&date).earliest().is_some_and(|d| {
                let time = d.timestamp_millis();
                time <= at && at < time + (self.end - self.start)
            })
        })
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/maintenance", get(list).post(create))
        .route("/maintenance/{id}", put(edit).delete(remove))
}
async fn list(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id,config FROM windows ORDER BY json_extract(config,'$.start') DESC",
    )
    .fetch_all(&app.db)
    .await?;
    let mut items = vec![];
    for (id, cfg) in rows {
        let window: Window = serde_json::from_str(&cfg)?;
        let mut item = serde_json::to_value(&window)?;
        item["id"] = json!(id);
        item["active"] = json!(window.active(now()));
        items.push(item);
    }
    Ok(Json(items))
}
async fn create(State(app): State<App>, Json(window): Json<Window>) -> Result<Json<Value>> {
    save(app, None, window).await
}
async fn edit(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(window): Json<Window>,
) -> Result<Json<Value>> {
    save(app, Some(id), window).await
}
async fn save(app: App, id: Option<String>, window: Window) -> Result<Json<Value>> {
    if !window.valid() {
        return Err(BAD);
    }
    let cfg = serde_json::to_string(&window)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    for (table, ids) in [("servers", &window.servers), ("monitors", &window.monitors)] {
        let missing: bool = sqlx::query_scalar(&format!(
            "SELECT EXISTS(SELECT 1 FROM json_each(?) WHERE value NOT IN (SELECT id FROM {table}))"
        ))
        .bind(serde_json::to_string(ids)?)
        .fetch_one(&mut *tx)
        .await?;
        if missing {
            return Err(BAD);
        }
    }
    if !window.services.is_empty()
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM json_each(?) t WHERE NOT EXISTS (
         SELECT 1 FROM service_units u WHERE u.server||'/'||u.unit=t.value))",
        )
        .bind(serde_json::to_string(&window.services)?)
        .fetch_one(&mut *tx)
        .await?
    {
        return Err(BAD);
    }
    let key = if let Some(id) = id {
        sqlx::query("UPDATE windows SET config=? WHERE id=? RETURNING id")
            .bind(cfg)
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
        id
    } else {
        let id = secret()[..24].to_owned();
        if sqlx::query_scalar::<_, i64>("SELECT count(*) FROM windows")
            .fetch_one(&mut *tx)
            .await?
            >= 256
        {
            return Err(SLOW);
        }
        sqlx::query("INSERT INTO windows VALUES(?,?)")
            .bind(&id)
            .bind(cfg)
            .execute(&mut *tx)
            .await?;
        id
    };
    tx.commit().await?;
    reconcile(&app, now()).await?;
    app.changed("maintenance", &key);
    Ok(Json(json!({"id":key})))
}
async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    sqlx::query("DELETE FROM windows WHERE id=? RETURNING id")
        .bind(&id)
        .fetch_one(&app.db)
        .await?;
    reconcile(&app, now()).await?;
    app.changed("maintenance", &id);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn flags(
    db: &mut SqliteConnection,
    scope: &str,
    id: &str,
    unit: &str,
) -> sqlx::Result<(bool, bool, bool)> {
    sqlx::query_as("SELECT count(*)>0,coalesce(max(suppress),0),coalesce(max(exclude),0) FROM planned WHERE end IS NULL AND target=?1 AND ((scope=?2 AND unit=?3) OR (?2='service' AND scope='server'))").bind(id).bind(scope).bind(unit).fetch_one(db).await
}

type Target = (String, String, String, String, bool, bool);

pub async fn reconcile(app: &App, at: i64) -> Result<()> {
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let windows: Vec<(String, String)> = sqlx::query_as("SELECT id,config FROM windows")
        .fetch_all(&mut *tx)
        .await?;
    let live: BTreeSet<Target> = sqlx::query_as(
        "SELECT window,scope,target,unit,suppress,exclude FROM planned WHERE end IS NULL",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let mut wanted = BTreeSet::new();
    for (id, data) in windows {
        let mut w: Window = serde_json::from_str(&data)?;
        if !w.active(at) {
            continue;
        }
        if !w.tags.is_empty() {
            let tags = serde_json::to_string(&w.tags)?;
            for (table, ids) in [("servers", &mut w.servers), ("monitors", &mut w.monitors)] {
                let tagged:Vec<String>=sqlx::query_scalar(&format!("SELECT id FROM {table} WHERE EXISTS (SELECT 1 FROM json_each(config,'$.tags') WHERE value IN (SELECT value FROM json_each(?)))")).bind(&tags).fetch_all(&mut *tx).await?;
                ids.extend(tagged);
            }
        }
        for (scope, ids) in [
            ("server", w.servers),
            ("monitor", w.monitors),
            ("service", w.services),
        ] {
            for item in ids {
                let (target, unit) = if scope == "service" {
                    item.split_once('/').ok_or(BAD)?
                } else {
                    (item.as_str(), "")
                };
                wanted.insert((
                    id.clone(),
                    scope.to_string(),
                    target.to_owned(),
                    unit.to_owned(),
                    w.suppress,
                    w.exclude,
                ));
            }
        }
    }
    for (w, scope, target, unit, _, _) in live.difference(&wanted) {
        sqlx::query("UPDATE planned SET end=? WHERE window=? AND scope=? AND target=? AND unit=? AND end IS NULL").bind(at).bind(w).bind(scope).bind(target).bind(unit).execute(&mut *tx).await?;
    }
    for (w, scope, target, unit, suppress, exclude) in wanted.difference(&live) {
        sqlx::query("INSERT INTO planned VALUES(?,?,?,?,?,NULL,?,?)")
            .bind(w)
            .bind(scope)
            .bind(target)
            .bind(unit)
            .bind(at)
            .bind(suppress)
            .bind(exclude)
            .execute(&mut *tx)
            .await?;
        if *suppress && scope == "server" {
            sqlx::query("DELETE FROM alert_timers WHERE server=?")
                .bind(target)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    if live != wanted {
        app.notify();
        app.changed("maintenance", "");
        monitors::reevaluate(app).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn recurrence_dst_and_independent_end_times() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let start = chrono::DateTime::parse_from_rfc3339("2026-03-28T10:00:00+01:00")
            .unwrap()
            .timestamp_millis();
        let mut window = Window {
            name: "patch".into(),
            description: String::new(),
            start,
            end: start + 3600000,
            timezone: "Europe/Berlin".into(),
            repeat: "daily".into(),
            servers: vec!["one".into()],
            services: vec![],
            tags: vec![],
            monitors: vec![],
            exclude: true,
            suppress: false,
        };
        assert!(window.valid());
        assert!(window.active(start + 23 * 3600000));
        assert!(!window.active(start + DAY));
        for id in ["first", "second"] {
            sqlx::query("INSERT INTO windows VALUES(?,?)")
                .bind(id)
                .bind(serde_json::to_string(&window).unwrap())
                .execute(&app.db)
                .await
                .unwrap();
            window.suppress = true;
            window.exclude = false;
            window.end += 300000;
        }
        for (delay, expected) in [
            (0, (true, true, true)),
            (3600000, (true, true, false)),
            (3900000, (false, false, false)),
        ] {
            reconcile(&app, start + delay).await.unwrap();
            assert_eq!(
                flags(
                    &mut app.db.acquire().await.unwrap(),
                    "service",
                    "one",
                    "a.service"
                )
                .await
                .unwrap(),
                expected
            );
        }
    }
}
