use super::*;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Window {
    id: Option<String>,
    days: Option<i64>,
}

#[derive(Clone, Copy, Default)]
struct Totals {
    observed: i64,
    down: i64,
}

impl Totals {
    fn percent(self) -> Option<f64> {
        (self.observed > 0)
            .then(|| 100. * (self.observed - self.down) as f64 / self.observed as f64)
    }
}

// Counts, rather than flags, merge overlapping intervals and simultaneous
// transitions. Planned downtime is excluded from both numerator and denominator.
#[derive(Default)]
struct Timeline(BTreeMap<i64, (i32, i32)>);

impl Timeline {
    fn interval(&mut self, start: i64, end: i64, offline: bool) {
        if end <= start {
            return;
        }
        let delta = if offline { (1, 0) } else { (0, 1) };
        let open = self.0.entry(start).or_default();
        open.0 += delta.0;
        open.1 += delta.1;
        let close = self.0.entry(end).or_default();
        close.0 -= delta.0;
        close.1 -= delta.1;
    }

    fn add_to(self, start: i64, days: &mut [Totals]) {
        let (mut offline, mut maintenance) = (0, 0);
        let mut previous = start;
        for (time, (lost, planned)) in self.0 {
            if maintenance == 0 {
                while previous < time {
                    let day = (previous - start) / DAY;
                    let next = time.min(start + (day + 1) * DAY);
                    let elapsed = next - previous;
                    days[day as usize].observed += elapsed;
                    if offline > 0 {
                        days[day as usize].down += elapsed;
                    }
                    previous = next;
                }
            }
            previous = time;
            offline += lost;
            maintenance += planned;
        }
    }
}

pub async fn get(State(app): State<App>, Query(q): Query<Window>) -> Result<Json<Value>> {
    let days = q.days.unwrap_or(30);
    if !(1..=30).contains(&days) {
        return Err(BAD);
    }
    let now = now();
    let start = now - days * DAY;
    let id = q.id.filter(|s| !s.is_empty());
    let rows = sqlx::query(
        "SELECT s.id,s.since,s.updated,s.offline,a.kind,a.started,a.ended
         FROM servers s LEFT JOIN (
           SELECT server,kind,started,ended FROM availability_intervals
           UNION ALL SELECT target,'scheduled',start,end FROM planned WHERE scope='server' AND exclude
         ) a ON a.server=s.id
         AND a.started<?1 AND (a.ended IS NULL OR a.ended>?2)
         WHERE ?3 IS NULL OR s.id=?3",
    )
    .bind(now)
    .bind(start)
    .bind(&id)
    .fetch_all(&app.db)
    .await?;
    if rows.is_empty() && id.is_some() {
        return Err(Failure(StatusCode::NOT_FOUND));
    }

    let mut timelines = BTreeMap::new();
    for row in rows {
        let from = start.max(row.get("since"));
        let updated: i64 = row.get("updated");
        if from >= now || updated <= 0 {
            continue;
        }
        let timeline = timelines
            .entry(row.get::<String, _>("id"))
            .or_insert_with(|| {
                let mut timeline = Timeline::default();
                // Count only time since enrollment. A missing sweep must not make
                // a stale node look healthy on a read immediately after startup.
                timeline.interval(start, from, false);
                if row.get::<Option<i64>, _>("offline").is_none() {
                    timeline.interval(from.max(updated.saturating_add(30_000)), now, true);
                }
                timeline.0.entry(now).or_default();
                timeline
            });
        if let Some(kind) = row.get::<Option<&str>, _>("kind") {
            timeline.interval(
                from.max(row.get("started")),
                now.min(row.get::<Option<i64>, _>("ended").unwrap_or(now)),
                kind == "offline",
            );
        }
    }

    let mut buckets = vec![Totals::default(); days as usize];
    for timeline in timelines.into_values() {
        timeline.add_to(start, &mut buckets);
    }
    let mut total = Totals::default();
    let days = buckets
        .iter()
        .enumerate()
        .map(|(i, day)| {
            total.observed += day.observed;
            total.down += day.down;
            json!({"start":start + i as i64 * DAY,"down":day.down,"value":day.percent()})
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({"percent":total.percent(),"days":days})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::call;

    #[test]
    fn combines_overlaps_before_counting_days() {
        let mut periods = Timeline::default();
        periods.interval(0, DAY, false); // Before enrollment
        periods.interval(DAY, 3 * DAY, true);
        periods.interval(DAY * 2, DAY * 3, true);
        periods.interval(DAY * 3 / 2, DAY * 5 / 2, false);
        periods.interval(DAY * 2, DAY * 11 / 4, false);
        periods.0.entry(4 * DAY).or_default();
        let mut days = [Totals::default(); 4];
        periods.add_to(0, &mut days);
        assert_eq!(days[0].percent(), None);
        assert_eq!(days[1].down, DAY / 2);
        assert_eq!(days[2].down, DAY / 4);
        assert_eq!(days[2].percent(), Some(0.));
        assert_eq!(days[3].percent(), Some(100.));
    }

    #[tokio::test]
    async fn upgrade_preserves_history_outside_the_last_500_events() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqlitePool::connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join("core.sqlite3"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&db)
            .await
            .unwrap();
        let session = secret();
        let at = now();
        sqlx::query("INSERT INTO sessions VALUES(?,?)")
            .bind(digest(&session))
            .bind(at + DAY)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO owner VALUES(1,'owner@test','hash','{\"cpu\":85}')")
            .execute(&db)
            .await
            .unwrap();
        for id in ["target", "other"] {
            sqlx::query(
                "INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu)
                VALUES(?1,?1,?2,'{\"notifications\":false,\"maintenance\":false}','{}',?3,?4,0)",
            )
            .bind(id)
            .bind(digest(id))
            .bind(at - 31 * DAY)
            .bind(at)
            .execute(&db)
            .await
            .unwrap();
        }
        sqlx::query("INSERT INTO samples(server,time,cpu) VALUES('target',?,42)")
            .bind(at)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO events(server,type,severity,started,ended,acknowledged)
            VALUES('target','offline','critical',?,?,1)",
        )
        .bind(at - DAY)
        .bind(at - DAY + 3_600_000)
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<500)
            INSERT INTO events(server,type,severity,started,ended)
            SELECT 'other','reboot','info',?1-x,?1-x FROM n",
        )
        .bind(at)
        .execute(&db)
        .await
        .unwrap();
        db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let legacy = call(&app, "GET", "events", &session, Value::Null, 200).await;
        assert_eq!(legacy.as_array().unwrap().len(), 500);
        assert!(legacy
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["serverId"] == "other"));
        let availability = "availability?id=target&days=30";
        call(&app, "GET", availability, "", Value::Null, 401).await;
        call(
            &app,
            "GET",
            "availability?days=31",
            &session,
            Value::Null,
            400,
        )
        .await;
        let stats = call(&app, "GET", availability, &session, Value::Null, 200).await;
        assert_eq!(
            format!("{:.3}", stats["percent"].as_f64().unwrap()),
            "99.861"
        );
        assert_eq!(stats["days"].as_array().unwrap().len(), 30);
        let history = call(
            &app,
            "GET",
            "incidents?server=target",
            &session,
            Value::Null,
            200,
        )
        .await;
        assert_eq!(history["items"][0]["id"], "1");
        assert_eq!(history["total"], 1);
        let preserved: (String, String, f64, String, i64) = sqlx::query_as(
            "SELECT s.id,s.digest,p.cpu,o.settings,e.acknowledged
             FROM servers s JOIN samples p ON p.server=s.id JOIN events e ON e.server=s.id,owner o",
        )
        .fetch_one(&app.db)
        .await
        .unwrap();
        assert_eq!(
            preserved,
            (
                "target".into(),
                digest("target"),
                42.,
                r#"{"cpu":85}"#.into(),
                1
            )
        );

        sqlx::query("DELETE FROM events")
            .execute(&app.db)
            .await
            .unwrap();
        app.db.close().await;
        let reopened = App::open(dir.path().into(), secret()).await.unwrap();
        let after = call(&reopened, "GET", availability, &session, Value::Null, 200).await;
        assert_eq!(after["percent"], stats["percent"]);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM availability_intervals")
                .fetch_one(&reopened.db)
                .await
                .unwrap(),
            1
        );
    }

    #[tokio::test]
    async fn muted_node_records_contact_gaps_and_both_kinds_of_maintenance() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let at = now();
        let db = &app.db;
        sqlx::query("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu)
            VALUES('s','node','token','{\"notifications\":false,\"maintenance\":false}','{}',?,?,0)")
            .bind(at-2*DAY).bind(at-3_630_000).execute(db).await.unwrap();
        nodes::sweep(&app, true).await.unwrap();
        nodes::sweep(&app, false).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM events")
                .fetch_one(db)
                .await
                .unwrap(),
            0
        );
        sqlx::query("INSERT INTO setup_jobs VALUES('j','host','node','s',1,?1,?1,'{}')")
            .bind(at - 2_400_000)
            .execute(db)
            .await
            .unwrap();
        sqlx::query("UPDATE servers SET config=json_set(config,'$.maintenance',1)")
            .execute(db)
            .await
            .unwrap();
        sqlx::query("UPDATE setup_jobs SET active=0,updated=?")
            .bind(at - 600_000)
            .execute(db)
            .await
            .unwrap();
        sqlx::query("UPDATE servers SET config=json_set(config,'$.maintenance',0)")
            .execute(db)
            .await
            .unwrap();
        // Same old offline marker before and after the restart.
        app.db.close().await;
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let db = &app.db;
        sqlx::query("UPDATE servers SET updated=?,offline=NULL")
            .bind(at)
            .execute(db)
            .await
            .unwrap();
        let stats = get(
            State(app.clone()),
            Query(Window {
                id: Some("s".into()),
                days: Some(1),
            }),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(stats["days"][0]["down"], 1_800_000);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM availability_intervals
            WHERE ended IS NOT NULL"
            )
            .fetch_one(db)
            .await
            .unwrap(),
            3
        );
        // A live report after a gap, before the first sweep.
        sqlx::query("UPDATE servers SET updated=updated+90000")
            .execute(db)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT sum(ended-started) FROM availability_intervals
            WHERE kind='offline'"
            )
            .fetch_one(db)
            .await
            .unwrap(),
            3_660_000
        );
    }
}
