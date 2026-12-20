use super::*;
use engicloud_protocol::valid_unit;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
    unit: String,
    page: Option<u32>,
    limit: Option<u32>,
}

#[derive(Serialize)]
pub(super) struct History {
    windows: Vec<Window>,
    total: i64,
    items: Vec<Interval>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    days: i64,
    uptime_ms: i64,
    down_ms: i64,
    failures: i64,
    restarts: i64,
    availability: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Interval {
    start: i64,
    end: i64,
    active_state: String,
    restarts: i64,
    excluded: bool,
}

pub(super) async fn history(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(q): Query<Filter>,
) -> Result<Json<History>> {
    let page = q.page.unwrap_or(1);
    let limit = q.limit.unwrap_or(25);
    if !valid_unit(&q.unit) || page == 0 || !(1..=100).contains(&limit) {
        return Err(BAD);
    }
    let at = now();
    let mut db = app.db.begin().await?;
    sqlx::query(
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM service_units WHERE server=?1 AND unit=?2)
        OR EXISTS (SELECT 1 FROM service_history WHERE server=?1 AND unit=?2)",
    )
    .bind(&id)
    .bind(&q.unit)
    .fetch_one(&mut *db)
    .await?;
    // Clip both edges before summing. Only observed states enter the denominator.
    let rows = sqlx::query("WITH windows(days,from_ms) AS (VALUES (1,?1-?2),(7,?1-7*?2),(30,?1-30*?2))
        SELECT days, count(h.started) AS total,
        coalesce(sum(min(ended,?1)-max(started,from_ms))
            FILTER (WHERE NOT excluded AND state IN ('active','reloading')),0) AS up,
        coalesce(sum(min(ended,?1)-max(started,from_ms))
            FILTER (WHERE NOT excluded AND state IN ('failed','inactive','notInstalled')),0) AS down,
        coalesce(sum(failure) FILTER (WHERE started>=from_ms),0) AS failures,
        coalesce(sum(restarts) FILTER (WHERE started>=from_ms),0) AS restarts
        FROM windows LEFT JOIN service_history h ON h.server=?3 AND h.unit=?4 AND h.ended>=from_ms AND h.started<=?1
        GROUP BY days ORDER BY days")
        .bind(at).bind(DAY).bind(&id).bind(&q.unit).fetch_all(&mut *db).await?;
    let mut windows = Vec::new();
    let mut total = 0;
    for row in rows {
        let uptime_ms: i64 = row.get("up");
        let down_ms: i64 = row.get("down");
        let observed = uptime_ms + down_ms;
        windows.push(Window {
            days: row.get("days"),
            uptime_ms,
            down_ms,
            failures: row.get("failures"),
            restarts: row.get("restarts"),
            availability: (observed > 0).then(|| 100. * uptime_ms as f64 / observed as f64),
        });
        total = row.get("total");
    }
    let rows = sqlx::query(
        "SELECT * FROM service_history WHERE server=? AND unit=? AND ended>=? AND started<=?
        ORDER BY started DESC LIMIT ? OFFSET ?",
    )
    .bind(&id)
    .bind(&q.unit)
    .bind(at - 30 * DAY)
    .bind(at)
    .bind(limit)
    .bind(i64::from(page - 1) * i64::from(limit))
    .fetch_all(&mut *db)
    .await?;
    db.commit().await?;
    let items = rows
        .into_iter()
        .map(|row| Interval {
            start: row.get::<i64, _>("started").max(at - 30 * DAY),
            end: row.get::<i64, _>("ended").min(at),
            active_state: row.get("state"),
            restarts: if row.get::<i64, _>("started") < at - 30 * DAY {
                0
            } else {
                row.get("restarts")
            },
            excluded: row.get("excluded"),
        })
        .collect();
    Ok(Json(History {
        windows,
        total,
        items,
    }))
}

pub async fn prune(db: &SqlitePool, at: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM service_history WHERE ended<?")
        .bind(at - 30 * DAY)
        .execute(db)
        .await?;
    Ok(())
}
