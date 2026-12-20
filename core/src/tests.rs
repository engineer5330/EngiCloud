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

fn measurement(at: i64, mb: u64, cpu: f64) -> Report {
    let mut r = Report {
        ram: 4.,
        cores: 2,
        protocol: Some(2),
        sampled_at: Some(at),
        boot_id: Some("same".into()),
        uptime: mb * 5000,
        cpu,
        rx_bytes: mb * 1_000_000,
        tx_bytes: mb * 2_000_000,
        ..Default::default()
    };
    r.extra.insert("cpuSteal".into(), cpu / 10.);
    r.system.hostname = "demo".into();
    r.system.agent = "0.3.1".into();
    r.interfaces.push(engicloud_protocol::Interface {
        name: "eth0".into(),
        counted: Some(true),
        if_index: Some(1),
        rx_bytes: Some(r.rx_bytes),
        tx_bytes: Some(r.tx_bytes),
        ..Default::default()
    });
    r.drives.push(engicloud_protocol::Drive {
        mount: "/var".into(),
        capacity: 10.,
        used: 3.,
        io_available: Some(false),
        ..Default::default()
    });
    r
}
#[tokio::test]
async fn replay_is_order_independent_and_never_replaces_live_data() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let session = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(now() + DAY)
        .execute(&app.db)
        .await
        .unwrap();
    let ticket = nodes::issue(
        &app,
        nodes::Info {
            name: "replay".into(),
            country: "DE".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let t = now();
    let first = measurement(t - 25000, 1, 10.);
    let ticket_token = ticket["token"].as_str().unwrap();
    let enrolled = call(
        &app,
        "POST",
        "agent/enroll",
        ticket_token,
        json!(first),
        200,
    )
    .await;
    let key = enrolled["key"].as_str().unwrap();
    let id = ticket["id"].as_str().unwrap();
    sqlx::query("UPDATE servers SET updated=updated-25000,since=since-25000")
        .execute(&app.db)
        .await
        .unwrap();
    let last = measurement(t, 6, 15.);
    for _ in 0..2 {
        call(&app, "POST", "agent/report", key, json!(last), 204).await;
    }
    call(
        &app,
        "POST",
        "agent/batch",
        key,
        json!({"samples":[measurement(t-30000,0,10.)]}),
        400,
    )
    .await;
    let mut collision = measurement(t - 20000, 2, 10.);
    collision.extra.insert("cpu".into(), 90.);
    call(
        &app,
        "POST",
        "agent/batch",
        key,
        json!({"samples":[collision]}),
        400,
    )
    .await;
    let mut old = measurement(t - 20000, 2, 100.);
    old.extra.insert("oom".into(), 4.);
    let batch = json!({"samples":[measurement(t-15000,3,30.),old,old]});
    call(&app, "POST", "agent/batch", &session, batch.clone(), 401).await;
    for _ in 0..2 {
        call(&app, "POST", "agent/batch", key, batch.clone(), 204).await;
    }
    let state = call(&app, "GET", "state", &session, Value::Null, 200).await;
    assert_eq!(state["servers"][0]["status"], "online");
    assert_eq!(state["metrics"][0]["time"], t);
    assert_eq!(state["metrics"][0]["month"], json!({"rx":5.,"tx":10.}));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM samples")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(count, 4);
    assert!(state["metrics"][0]["cpuMinuteAgo"].is_null());
    sqlx::query("INSERT INTO samples VALUES(?,?,42,0,0,0,0,0,0,0,0)")
        .bind(id)
        .bind(t - 60000)
        .execute(&app.db)
        .await
        .unwrap();
    let minute = call(&app, "GET", "state", &session, Value::Null, 200).await;
    assert_eq!(minute["metrics"][0]["cpuMinuteAgo"], 42.);
    sqlx::query("DELETE FROM samples WHERE server=? AND time=?")
        .bind(id)
        .bind(t - 60000)
        .execute(&app.db)
        .await
        .unwrap();
    let reports: i64 = sqlx::query_scalar("SELECT reports FROM agent_activity")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(reports, 1);
    let data = call(
        &app,
        "GET",
        &format!("history?range=live&id={id}"),
        &session,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(
        data[0]["stats"]["cpu"],
        json!({"min":10.,"max":100.,"avg":38.75})
    );
    assert_eq!(data[0]["stats"]["cpuSteal"]["max"], 10.);
    assert_eq!(data[0]["stats"]["drive:/var:percent"]["max"], 30.);
    assert!(data[0]["stats"].get("drive:/var:iops").is_none());
    assert_eq!(data[0]["stats"]["net:eth0:rxBytes"]["max"], 6_000_000.);
    assert_eq!(data[0]["points"][3]["gapBefore"], true);
    assert_eq!(data[0]["points"][1]["time"], (t - 20000) / 5000 * 5000);
    call(
        &app,
        "POST",
        "agent/batch",
        key,
        json!({"samples":[measurement(t-DAY-90000,1,0.)]}),
        400,
    )
    .await;
    let mut incompatible = last;
    incompatible.protocol = Some(42);
    call(&app, "POST", "agent/report", key, json!(incompatible), 426).await;
    call(&app, "GET", "diagnostics", key, Value::Null, 401).await;
    let health = call(&app, "GET", "diagnostics", &session, Value::Null, 200).await;
    assert_eq!(health["reports"], 3);
    assert_eq!(health["errors"], 5);
    assert!(!health.to_string().contains(key));
    call(
        &app,
        "DELETE",
        &format!("servers/{id}"),
        &session,
        Value::Null,
        204,
    )
    .await;
    call(&app, "POST", "agent/batch", key, batch, 401).await;
}

#[tokio::test]
async fn rollup_recomputes_late_data_without_losing_peaks_or_counting_twice() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let at = now();
    let t = at / 2700000 * 2700000 - 2700000;
    let session = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(at + DAY)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu) VALUES('x','x','d','{}','{}',?,?,0)").bind(t).bind(at).execute(&app.db).await.unwrap();
    let put = |r: Report| {
        let app = &app;
        async move {
            let mut tx = app.db.begin().await.unwrap();
            metrics::record(&mut tx, "x", r.sampled_at.unwrap(), &r, None)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
    };
    put(measurement(t + 1000, 1, 10.)).await;
    put(measurement(t + 11000, 3, 99.)).await;
    assert!(history::aggregate(&app.db, at).await.unwrap());
    put(measurement(t + 6000, 2, 35.)).await;
    let path = "history?range=7d&id=x";
    let raw = call(&app, "GET", path, &session, Value::Null, 200).await;
    assert!(history::aggregate(&app.db, at).await.unwrap());
    assert!(!history::aggregate(&app.db, at).await.unwrap());
    let aggregated = call(&app, "GET", path, &session, Value::Null, 200).await;
    assert_eq!(raw, aggregated);
    assert_eq!(
        aggregated[0]["stats"]["cpu"],
        json!({"min":10.,"max":99.,"avg":48.})
    );
    assert_eq!(aggregated[0]["points"][0]["max"]["cpu"], 99.);
    assert_eq!(aggregated[0]["points"][0]["last"]["cpu"], 99.);
    for suffix in ["", "&end="] {
        let end = if suffix.is_empty() {
            String::new()
        } else {
            format!("{suffix}{}", t + 8000)
        };
        let drive = call(
            &app,
            "GET",
            &format!("{path}&resource=drive%3A%2Fvar{end}"),
            &session,
            Value::Null,
            200,
        )
        .await;
        assert_eq!(drive[0]["resources"], json!(["drive:/var", "net:eth0"]));
        assert!(drive[0]["stats"].get("net:eth0:rx").is_none());
        assert!(drive[0]["stats"].get("net:eth0:rxBytes").is_none());
        assert_eq!(drive[0]["stats"]["drive:/var:used"]["min"], 3.);
        assert_eq!(
            drive[0]["points"][0]["last"]["cpu"],
            if suffix.is_empty() { 99. } else { 35. }
        );
        let host = call(
            &app,
            "GET",
            &format!("{path}&resource=host{end}"),
            &session,
            Value::Null,
            200,
        )
        .await;
        assert!(host[0]["stats"].get("drive:/var:used").is_none());
        assert!(host[0]["stats"].get("cpuSteal").is_some());
    }
    let subset = call(
        &app,
        "GET",
        &format!("{path}&end={}", t + 8000),
        &session,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(subset[0]["stats"]["cpu"]["avg"], 22.5);
}

#[tokio::test]
async fn pending_replay_crossing_quota_reset_does_not_raise_provisional_alerts() {
    let root = tempfile::tempdir().unwrap();
    let app = App::open(root.path().into(), secret()).await.unwrap();
    let owner = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&owner))
        .bind(now() + DAY)
        .execute(&app.db)
        .await
        .unwrap();
    let ticket = nodes::issue(
        &app,
        nodes::Info {
            name: "quota".into(),
            country: "DE".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let enrolled = call(
        &app,
        "POST",
        "agent/enroll",
        ticket["token"].as_str().unwrap(),
        json!(measurement(now(), 0, 10.)),
        200,
    )
    .await;
    let id = enrolled["id"].as_str().unwrap();
    sqlx::query("UPDATE servers SET config=json_set(config,'$.quota.gb',1,'$.quota.day',1,'$.quota.direction','rx') WHERE id=?").bind(id).execute(&app.db).await.unwrap();
    let midnight = 1_735_689_600_000;
    let a = measurement(midnight - 600000, 0, 10.);
    let b = measurement(midnight - 60000, 990, 100.);
    let c = measurement(midnight + 60000, 1000, 10.);
    let d = measurement(midnight + 65000, 1002, 10.);
    let mut tx = app.db.begin().await.unwrap();
    for report in [&a, &c] {
        metrics::record(&mut tx, id, report.sampled_at.unwrap(), report, None)
            .await
            .unwrap();
    }
    nodes::live(&mut tx, id, &c, &a, midnight + 60000, true)
        .await
        .unwrap();
    metrics::record(&mut tx, id, b.sampled_at.unwrap(), &b, None)
        .await
        .unwrap();
    metrics::record(&mut tx, id, d.sampled_at.unwrap(), &d, None)
        .await
        .unwrap();
    nodes::live(&mut tx, id, &d, &c, midnight + 65000, false)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let amounts: Vec<f64> =
        sqlx::query_scalar("SELECT rx FROM traffic WHERE server=? ORDER BY time")
            .bind(id)
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(amounts, vec![990., 12.]);
    let incidents = call(
        &app,
        "GET",
        "incidents?type=traffic",
        &owner,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(incidents["total"], 0);
    let state = call(&app, "GET", "state", &owner, Value::Null, 200).await;
    assert_eq!(state["servers"][0]["status"], "online");
}

#[tokio::test]
async fn traffic_totals_use_one_snapshot_while_reports_arrive() {
    let root = tempfile::tempdir().unwrap();
    let app = App::open(root.path().into(), secret()).await.unwrap();
    let session = secret();
    let at = now();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(at + DAY)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu) VALUES('x','x','d','{}','{}',?,?,0)").bind(at).bind(at).execute(&app.db).await.unwrap();
    let db = app.db.clone();
    let writer = tokio::spawn(async move {
        for n in 1..=80 {
            sqlx::query("INSERT OR REPLACE INTO traffic VALUES('x',?,?,?)")
                .bind(at)
                .bind(n)
                .bind(n * 2)
                .execute(&db)
                .await
                .unwrap();
            tokio::task::yield_now().await;
        }
    });
    for _ in 0..20 {
        let response = call(&app, "GET", "traffic/x", &session, Value::Null, 200).await;
        assert_eq!(response["period"], response["month"]);
        for key in ["rx", "tx"] {
            assert_eq!(response["today"][key], response["daily"][29][key]);
        }
    }
    writer.await.unwrap();
    let stored: i64 =
        sqlx::query_scalar("SELECT CAST(rx AS INTEGER) FROM traffic WHERE server='x'")
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(stored, 80);
}

#[tokio::test]
async fn high_device_churn_keeps_host_history_and_does_not_starve_other_servers() {
    let root = tempfile::tempdir().unwrap();
    let app = App::open(root.path().into(), secret()).await.unwrap();
    let session = secret();
    let at = now();
    let base = (at / 2_700_000 - 3) * 2_700_000;
    let mut tx = app.db.begin().await.unwrap();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(at + DAY)
        .execute(&mut *tx)
        .await
        .unwrap();
    for id in ["churn", "stable"] {
        sqlx::query("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu) VALUES(?1,?1,?1,'{}','{}',?2,?3,0)").bind(id).bind(base).bind(at).execute(&mut *tx).await.unwrap();
    }
    sqlx::query("INSERT INTO samples VALUES('stable',?,5,0,0,0,0,0,0,0,0)")
        .bind(base + 2700000)
        .execute(&mut *tx)
        .await
        .unwrap();
    // 34 consecutive batches of ephemeral veth devices. The old rollup
    // must be removed if a late arrival overflows the replacement.
    sqlx::query("INSERT INTO rollups VALUES('churn',?,'{}','{}')")
        .bind(base)
        .execute(&mut *tx)
        .await
        .unwrap();
    for n in 0..34 {
        let time = base + n * 5000;
        sqlx::query("INSERT INTO samples VALUES('churn',?,5,0,0,0,0,0,0,0,0)")
            .bind(time)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mut values = serde_json::Map::new();
        for i in 0..256 {
            for field in ["rx", "tx", "rxBytes", "txBytes", "errors", "dropped"] {
                values.insert(format!("net:veth{}:{field}", n * 256 + i), json!(n));
            }
        }
        sqlx::query("INSERT INTO measurements VALUES('churn',?,?)")
            .bind(time)
            .bind(Value::Object(values).to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    assert!(history::aggregate(&app.db, at).await.unwrap());
    assert!(history::aggregate(&app.db, at).await.unwrap());
    assert!(!history::aggregate(&app.db, at).await.unwrap());
    let ids: Vec<String> = sqlx::query_scalar("SELECT server FROM rollups")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(ids, ["stable"]);
    let path = "history?range=30d&id=churn";
    let legacy = call(&app, "GET", path, &session, Value::Null, 200).await;
    assert_eq!(legacy[0]["detailsTruncated"], true);
    assert_eq!(legacy[0]["resourcesTruncated"], true);
    assert_eq!(legacy[0]["stats"]["cpu"]["avg"], 5.);
    let selected = call(
        &app,
        "GET",
        &format!("{path}&resource=net:veth8703"),
        &session,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(selected[0]["stats"]["net:veth8703:rx"]["max"], 33.);
}

#[tokio::test]
async fn upgrade_from_31_preserves_open_events_without_replaying_alerts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("core.sqlite3");
    let owner = secret();
    let agent = digest(secret());
    let at = now();
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;PRAGMA foreign_keys=ON;")
            .unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute_batch(include_str!("incidents.sql")).unwrap();
        db.execute_batch("PRAGMA user_version=31; INSERT INTO owner VALUES(1,'owner@example.test','hash','{\"timezone\":\"UTC\",\"privacy\":true}');").unwrap();
        db.execute(
            "INSERT INTO sessions VALUES(?,?)",
            rusqlite::params![digest(&owner), at + DAY],
        )
        .unwrap();
        db.execute("INSERT INTO servers(id,name,digest,config,report,since,updated,previous_cpu) VALUES('a','node',?,'{}','{}',?,?,0)",rusqlite::params![&agent,at,at]).unwrap();
        db.execute("INSERT INTO events(id,server,type,resource,severity,started,acknowledged,peak,threshold) VALUES(100,'a','disk','/data','critical',?,1,99,95)",[at]).unwrap();
        db.execute(
            "INSERT INTO samples(server,time,cpu) VALUES('a',?,23)",
            [at],
        )
        .unwrap();
        db.execute(
            "INSERT INTO measurements VALUES('a',?,'{\"cpuSteal\":2}')",
            [at],
        )
        .unwrap();
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let state = call(&app, "GET", "incidents?server=a", &owner, Value::Null, 200).await;
        assert_eq!(state["items"][0]["status"], "acknowledged");
        assert_eq!(state["items"][0]["resource"], "/data");
        assert_eq!(state["items"][0]["peak"], 99.);
        assert_eq!(
            call(&app, "GET", "notifications", &owner, Value::Null, 200).await["total"],
            0
        );
        let data:(i64,String,f64,i64,i64)=sqlx::query_as("SELECT (SELECT user_version FROM pragma_user_version),digest,cpu,json_extract(extra,'$.cpuSteal'),json_extract(settings,'$.privacy') FROM servers JOIN samples ON server=servers.id JOIN measurements USING(server,time) CROSS JOIN owner").fetch_one(&app.db).await.unwrap();
        assert_eq!(data, (40, agent, 23., 2, 1));
        app.db.close().await;
    }
    let backup = std::fs::read_dir(dir.path().join("backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let snapshot = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        snapshot
            .query_row::<i64, _, _>("PRAGMA user_version", [], |r| r.get(0))
            .unwrap(),
        31
    );
    assert_eq!(
        snapshot
            .query_row::<i64, _, _>("SELECT acknowledged FROM events WHERE id=100", [], |r| r
                .get(0))
            .unwrap(),
        1
    );
}
