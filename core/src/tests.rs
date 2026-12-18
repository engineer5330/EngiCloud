use super::*;
use axum::body::{to_bytes, Body};
use tower::ServiceExt;

pub(crate) async fn call(
    app: &App,
    verb: &str,
    path: &str,
    token: &str,
    input: Value,
    status: u16,
) -> Value {
    let req = Request::builder()
        .uri(format!("/api/v1/{path}"))
        .method(verb)
        .header("content-type", "application/json")
        .header(
            if path.starts_with("agent/") {
                "x-engicloud-agent"
            } else {
                "x-engicloud-session"
            },
            token,
        )
        .body(Body::from(input.to_string()))
        .unwrap();
    let res = router(app.clone()).oneshot(req).await.unwrap();
    let code = res.status();
    let body = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(code.as_u16(), status, "{verb} {path}: {body:?}");
    serde_json::from_slice(&body).unwrap_or_default()
}
#[tokio::test]
async fn owner_enrollment_and_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let code = fs::read_to_string(&app.setup).unwrap();
    let mut login = json!({"email":"owner@example.org","password":secret()});
    call(&app, "POST", "login", "", login.clone(), 401).await;
    *app.login.lock().await = 0;
    login["code"] = json!(code);
    let auth = call(&app, "POST", "login", "", login.clone(), 200).await;
    assert!(!app.setup.exists());
    let session = auth["session"].as_str().unwrap();
    let info = json!({"name":"node-1","city":"London","country":"GB"});
    call(&app, "POST", "enrollments", "", info.clone(), 401).await;
    let ticket = call(&app, "POST", "enrollments", session, info.clone(), 200).await;
    let token = ticket["token"].as_str().unwrap();
    let id = ticket["id"].as_str().unwrap();
    assert_eq!(
        call(&app, "GET", "state", session, Value::Null, 200).await["servers"],
        json!([])
    );
    let mut report = Report {
        ram: 4.,
        cores: 2,
        uptime: 50000,
        rx_bytes: 1000000000,
        ..Default::default()
    };
    report.system.hostname = "example".into();
    report.cpu = 120.;
    call(&app, "POST", "agent/enroll", token, json!(report), 400).await;
    report.cpu = 13.;
    let enrolled = call(&app, "POST", "agent/enroll", token, json!(report), 200).await;
    let key = enrolled["key"].as_str().unwrap();
    call(&app, "POST", "agent/enroll", token, json!(report), 401).await;
    call(&app, "POST", "agent/report", token, json!(report), 401).await;
    call(&app, "GET", "state", key, Value::Null, 401).await;
    call(&app, "POST", "agent/report", key, json!(report), 429).await;
    sqlx::query("UPDATE servers SET updated=updated-60000")
        .execute(&app.db)
        .await
        .unwrap();
    nodes::sweep(&app, true).await.unwrap();
    let state = call(&app, "GET", "state", session, Value::Null, 200).await;
    assert_eq!(state["servers"][0]["status"], "offline");
    assert!(!state.to_string().contains(key));
    report.cpu = 93.;
    report.uptime += 60000;
    report.rx_bytes += 4000000;
    call(&app, "POST", "agent/report", key, json!(report), 204).await;
    let state = call(&app, "GET", "state", session, Value::Null, 200).await;
    assert_eq!(state["servers"][0]["status"], "warning");
    assert_eq!(state["metrics"][0]["month"]["rx"], 4.);
    assert_eq!(state["metrics"][0]["previousCpu"], 13.);
    let events = call(&app, "GET", "events", session, Value::Null, 200).await;
    assert_eq!(events[0]["type"], "cpu");
    call(
        &app,
        "PUT",
        &format!("events/{}", events[0]["id"].as_str().unwrap()),
        session,
        Value::Null,
        204,
    )
    .await;
    let report_id = format!("traffic/{id}");
    assert_eq!(
        call(&app, "GET", &report_id, session, Value::Null, 200).await["today"]["rx"],
        4.
    );
    let history = call(&app, "GET", "history?range=live", session, Value::Null, 200).await;
    assert_eq!(history[0]["id"], id);
    let path = format!("servers/{id}");
    let mut cfg = state["servers"][0].clone();
    cfg["maintenance"] = json!(true);
    call(&app, "PUT", &path, session, cfg, 204).await;
    call(&app, "DELETE", &path, session, Value::Null, 204).await;
    call(&app, "POST", "agent/report", key, json!(report), 401).await;
    assert_eq!(
        call(&app, "GET", "history?range=30d", session, Value::Null, 200).await,
        json!([])
    );
    let ticket = call(&app, "POST", "enrollments", session, info, 200).await;
    sqlx::query("UPDATE invitations SET expires=0")
        .execute(&app.db)
        .await
        .unwrap();
    call(
        &app,
        "POST",
        "agent/enroll",
        ticket["token"].as_str().unwrap(),
        json!(report),
        401,
    )
    .await;
    call(&app, "POST", "logout", session, Value::Null, 204).await;
    call(&app, "GET", "state", session, Value::Null, 401).await;
    call(&app, "POST", "login", "", login, 200).await;
}
