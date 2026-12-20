use super::*;
use crate::tests::call;
use axum::body::Body;
use engicloud_protocol::{PROTOCOL, SERVICES_HEADER};
use tower::ServiceExt;
use ActiveState::*;

const UNIT: &str = "example@one.service";

fn sample(at: i64, state: ActiveState, count: u32) -> Report {
    let mut r = Report {
        protocol: Some(PROTOCOL),
        sampled_at: Some(at),
        boot_id: Some("first".into()),
        ram: 1.,
        cores: 1,
        services: Some(vec![ServiceSample {
            unit: UNIT.into(),
            active_state: state,
            enabled: Some(true),
            start_usec: Some(1000),
            n_restarts: Some(count),
            ..Default::default()
        }]),
        ..Default::default()
    };
    r.system.hostname = "local".into();
    r
}

async fn session(app: &App) -> String {
    let session = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(now() + 60_000)
        .execute(&app.db)
        .await
        .unwrap();
    session
}

#[tokio::test]
async fn authorized_selection_agent_negotiation_stop_replay_recovery_and_downgrade() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let user = session(&app).await;
    let ticket = call(
        &app,
        "POST",
        "enrollments",
        &user,
        json!({"name":"local","country":"GB","city":"city"}),
        200,
    )
    .await;
    let id = ticket["id"].as_str().unwrap();
    let base = now() - 20_000;
    let mut first = sample(base, Active, 0);
    first.services = None;
    let enrollment = call(
        &app,
        "POST",
        "agent/enroll",
        ticket["token"].as_str().unwrap(),
        json!(first),
        200,
    )
    .await;
    let key = enrollment["key"].as_str().unwrap();
    let path = format!("servers/{id}/services");
    let selection = json!({"services":[{"unit":UNIT,"expectEnabled":true}]});
    call(&app, "GET", &path, key, Value::Null, 401).await;
    call(&app, "PUT", &path, key, selection.clone(), 401).await;
    call(
        &app,
        "GET",
        "servers/missing/services",
        &user,
        Value::Null,
        404,
    )
    .await;
    for unit in [
        "--help.service",
        "a@.service",
        "../test.service",
        "x*.service",
        "a,b.service",
    ] {
        call(
            &app,
            "PUT",
            &path,
            &user,
            json!({"services":[{"unit":unit,"expectEnabled":true}]}),
            400,
        )
        .await;
    }
    call(&app, "PUT", &path, &user, selection, 204).await;
    assert_eq!(
        call(&app, "GET", &path, &user, Value::Null, 200).await["services"][0]["reason"],
        "legacy"
    );
    let mut invalid = sample(base + 1000, Inactive, 0);
    invalid.services.as_mut().unwrap()[0].unit = "*".into();
    call(&app, "POST", "agent/report", key, json!(invalid), 400).await;
    for (i, state) in [Active, Inactive, Active].into_iter().enumerate() {
        sqlx::query("UPDATE servers SET updated=updated-5000")
            .execute(&app.db)
            .await
            .unwrap();
        let r = sample(base + (i as i64 + 1) * 5000, state, 0);
        let request = Request::builder()
            .uri("/api/v1/agent/report")
            .method("POST")
            .header("content-type", "application/json")
            .header("x-engicloud-agent", key)
            .body(Body::from(serde_json::to_vec(&r).unwrap()))
            .unwrap();
        let res = router(app.clone()).oneshot(request).await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(res.headers()[SERVICES_HEADER], UNIT);
        let summary = call(&app, "GET", "state", &user, Value::Null, 200).await;
        assert_eq!(
            summary["servers"][0]["serviceSummary"]["failed"],
            i64::from(state == Inactive)
        );
        assert!(summary["metrics"][0].get("services").is_none());
        if state == Inactive {
            let backfill = sample(base + 7000, Active, 0);
            call(
                &app,
                "POST",
                "agent/batch",
                key,
                json!({"samples":[backfill]}),
                204,
            )
            .await;
            call(&app, "POST", "agent/report", key, json!(r), 204).await;
            let latest = call(&app, "GET", &path, &user, Value::Null, 200).await;
            assert_eq!(latest["services"][0]["activeState"], "inactive");
            assert_eq!(latest["services"][0]["unit"], UNIT);
            assert!(latest["services"][0].get("startUsec").is_none());
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM events WHERE type='serviceStopped' AND ended IS NULL",
            )
            .fetch_one(&app.db)
            .await
            .unwrap();
            assert_eq!(count, 1);
        }
    }
    let phases: Vec<String> = sqlx::query_scalar(
        "SELECT phase FROM notices n JOIN events e ON n.event=e.id
        WHERE e.type='serviceStopped' ORDER BY n.id",
    )
    .fetch_all(&app.db)
    .await
    .unwrap();
    assert_eq!(phases, ["opened", "resolved"]);
    let history = format!("{path}/history?unit={UNIT}");
    call(&app, "GET", &history, key, Value::Null, 401).await;
    call(
        &app,
        "GET",
        &format!("{history}&page=0"),
        &user,
        Value::Null,
        400,
    )
    .await;
    sqlx::query("UPDATE servers SET updated=updated-5000")
        .execute(&app.db)
        .await
        .unwrap();
    first.sampled_at = Some(now());
    call(&app, "POST", "agent/report", key, json!(first), 204).await;
    assert_eq!(
        call(&app, "GET", &path, &user, Value::Null, 200).await["capable"],
        false
    );
    let failed=sqlx::query("INSERT INTO events(server,source,type,resource,severity,started) VALUES(?,'service','serviceFailed',?,'critical',?)")
        .bind(id).bind(UNIT).bind(now()).execute(&app.db).await.unwrap().last_insert_rowid();
    call(&app, "PUT", &path, &user, json!({"services":[]}), 204).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM notices WHERE event=? AND (NOT routed OR phase='resolved')"
        )
        .bind(failed)
        .fetch_one(&app.db)
        .await
        .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM timeline WHERE event=? AND kind='retired'"
        )
        .bind(failed)
        .fetch_one(&app.db)
        .await
        .unwrap(),
        1
    );
    let result = call(
        &app,
        "GET",
        &format!("{history}&limit=1"),
        &user,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(result["total"], 3);
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["activeState"], "active");
}

#[tokio::test]
async fn intervals_escalation_counters_maintenance_and_loss_of_contact() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let user = session(&app).await;
    let start = now() - 500_000;
    let mut db = app.db.begin().await.unwrap();
    sqlx::query("INSERT INTO servers VALUES('a','unit','digest','{\"notifications\":true,\"maintenance\":false}','{}',?1,?1,NULL,0)")
        .bind(start).execute(&mut *db).await.unwrap();
    sqlx::query("INSERT INTO service_units VALUES('a',?,1,?)")
        .bind(UNIT)
        .bind(start)
        .execute(&mut *db)
        .await
        .unwrap();
    let mut prev = Report::default();
    for (sec, state, count) in [
        (0, Active, 0),
        (5, Active, 1),
        (10, Active, 3),
        (15, Inactive, 3),
        (20, Failed, 3),
        (25, Active, 0),
        (30, Inactive, 0),
        (35, Inactive, 0),
        (40, Active, 0),
        (100, Active, 60),
        (105, Active, 0),
        (425, Active, 10),
    ] {
        let at = start + sec * 1000;
        if sec == 30 {
            sqlx::query("INSERT INTO planned VALUES('x','service','a',?,?,NULL,1,1)")
                .bind(UNIT)
                .bind(at)
                .execute(&mut *db)
                .await
                .unwrap();
        }
        if sec == 40 {
            sqlx::query("UPDATE planned SET end=?")
                .bind(at)
                .execute(&mut *db)
                .await
                .unwrap();
        }
        let mut r = sample(at, state, count);
        if sec == 105 {
            r.boot_id = Some("second".into());
        }
        if sec == 15 {
            r.services.as_mut().unwrap()[0].enabled = Some(false);
        }
        record(&mut db, "a", prev.sampled_at.unwrap_or(0), at, &r, &prev)
            .await
            .unwrap();
        prev = r;
    }
    let events: Vec<(String, String, bool)> =
        sqlx::query_as("SELECT type,severity,ended IS NOT NULL FROM events ORDER BY type")
            .fetch_all(&mut *db)
            .await
            .unwrap();
    assert_eq!(
        events,
        [
            ("serviceAutostart".into(), "warning".into(), true),
            ("serviceFailed".into(), "critical".into(), true),
            ("serviceFrequent".into(), "critical".into(), true),
        ]
    );
    let escalations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM timeline WHERE kind='escalated'")
            .fetch_one(&mut *db)
            .await
            .unwrap();
    assert_eq!(escalations, 2);
    db.commit().await.unwrap();
    let path = format!("servers/a/services/history?unit={UNIT}&limit=1");
    let result = call(&app, "GET", &path, &user, Value::Null, 200).await;
    for window in result["windows"].as_array().unwrap() {
        assert_eq!(window["restarts"], 3);
        assert_eq!(window["failures"], 2);
        assert_eq!(window["uptimeMs"], 20_000);
        assert_eq!(window["downMs"], 10_000);
        assert!((window["availability"].as_f64().unwrap() - 200. / 3.).abs() < 1e-6);
    }
    prune(&app.db, now() + 31 * DAY).await.unwrap();
    let empty = call(&app, "GET", &path, &user, Value::Null, 200).await;
    assert_eq!(empty["total"], 0);
    assert!(empty["windows"][0]["availability"].is_null());
}
