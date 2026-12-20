use super::*;
use crate::{router, secret, tests::call};
use axum::{
    body::{to_bytes, Body, Bytes},
    extract::Request,
};
use serde_json::{json, Value};
use std::{fs, path::Path};
use tokio::net::UnixListener;
use tower::ServiceExt;

const CHECK: &str = "site-update/check";
const APPLY: &str = "site-update/apply";
const OLD: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SITE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

async fn owner(dir: &Path) -> (App, String, String) {
    let mut app = App::open(dir.into(), secret()).await.unwrap();
    app.site_update = Client::new(Some(dir.join("updater.sock")));
    let password = secret();
    let input = json!({
        "email":"owner@example.org", "password":password,
        "code":fs::read_to_string(&app.setup).unwrap()
    });
    let login = call(&app, "POST", "login", "", input, 200).await;
    (app, login["session"].as_str().unwrap().to_owned(), password)
}

fn approval(password: &str) -> Value {
    json!({"current":OLD, "revision":NEW, "site":SITE, "currentPassword":password})
}

#[tokio::test]
async fn only_owner_with_valid_parameters_and_password_can_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (app, session, password) = owner(dir.path()).await;
    let socket = UnixListener::bind(app.site_update.socket.as_ref().unwrap()).unwrap();
    let post = |path, input, code| call(&app, "POST", path, &session, input, code);

    for path in [CHECK, APPLY] {
        call(&app, "POST", path, "", json!({}), 401).await;
        call(&app, "POST", path, &secret(), json!({}), 401).await;
    }
    post(CHECK, json!({"url":"bad"}), 400).await;
    post(CHECK, json!([]), 422).await;
    post(APPLY, json!([password, OLD, NEW, SITE]), 422).await;
    post(
        APPLY,
        json!({"current":OLD, "revision":NEW, "site":SITE}),
        422,
    )
    .await;
    for (field, bad) in [
        ("current", "0".to_owned()),
        ("revision", NEW.to_uppercase()),
        ("site", "g".repeat(40)),
        ("repository", "other".to_owned()),
    ] {
        let mut input = approval(&password);
        input[field] = json!(bad);
        post(APPLY, input, 422).await;
    }
    let mut unchanged = approval(&password);
    unchanged["current"] = json!(NEW);
    post(APPLY, unchanged, 400).await;
    post(APPLY, approval("wrong"), 403).await;
    *app.login.lock().await = crate::now() + 30_000;
    post(APPLY, approval(&password), 429).await;
    assert!(timeout(Duration::from_millis(50), socket.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn logout_after_owner_guard_prevents_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (app, session, password) = owner(dir.path()).await;
    let socket = UnixListener::bind(app.site_update.socket.as_ref().unwrap()).unwrap();
    let api = router(app.clone());
    let request = Request::builder()
        .uri("/api/v1/site-update/apply")
        .method("POST")
        .header("content-type", "application/json")
        .header("x-engicloud-session", &session)
        .body(Body::from_stream(futures_util::stream::once(async move {
            // Axum extracts the body only after the owner middleware has run.
            call(&app, "POST", "logout", &session, Value::Null, 204).await;
            Ok::<_, io::Error>(Bytes::from(approval(&password).to_string()))
        })))
        .unwrap();
    let res = api.oneshot(request).await.unwrap();
    assert_eq!(res.status(), 401);
    assert_eq!(res.headers()["cache-control"], "no-store");
    assert!(to_bytes(res.into_body(), 10).await.unwrap().is_empty());
    let (mut stream, _) = timeout(Duration::from_secs(1), socket.accept())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
}

async fn exchange(
    app: &App,
    socket: &UnixListener,
    session: &str,
    password: Option<&str>,
    response: &str,
) -> Value {
    let (path, input, command) = match password {
        Some(p) => (
            APPLY,
            approval(p),
            json!({"action":"apply","current":OLD,"revision":NEW,"site":SITE}),
        ),
        None => (CHECK, json!({}), json!({"action":"check"})),
    };
    let host = async {
        let (mut stream, _) = socket.accept().await.unwrap();
        let mut line = String::new();
        stream.read_to_string(&mut line).await.unwrap();
        assert_eq!(line.lines().count(), 1);
        assert!(line.ends_with('\n'));
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), command);
        assert!(app.login.try_lock().is_ok());
        assert_eq!(
            call(app, "POST", CHECK, session, json!({}), 200).await,
            json!({"status":"busy"})
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    };
    timeout(Duration::from_secs(15), async {
        tokio::join!(call(app, "POST", path, session, input, 200), host).0
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn host_can_only_confirm_the_approved_site() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, session, password) = owner(dir.path()).await;
    let disabled = json!({"status":"disabled"});
    assert_eq!(
        call(&app, "POST", CHECK, &session, json!({}), 200).await,
        disabled
    );
    let socket = UnixListener::bind(app.site_update.socket.as_ref().unwrap()).unwrap();
    let available = json!({"status":"available","current":OLD,"revision":NEW,"site":SITE});
    let updated = json!({"status":"updated","current":NEW,"revision":NEW,"site":SITE});
    for (login, response) in [
        (None, available),
        (
            None,
            json!({"status":"current","current":OLD,"revision":OLD,"site":SITE}),
        ),
        (None, json!({"status":"requiresCore","revision":NEW})),
        (None, json!({"status":"pending"})),
        (Some(password.as_str()), json!({"status":"stale"})),
        (Some(password.as_str()), json!({"status":"failed"})),
        (Some(password.as_str()), updated.clone()),
    ] {
        let body = format!("{response}\n");
        assert_eq!(
            exchange(&app, &socket, &session, login, &body).await,
            response
        );
    }
    for field in ["current", "revision", "site"] {
        let mut mismatch = updated.clone();
        mismatch[field] = json!(OLD);
        assert_eq!(
            exchange(
                &app,
                &socket,
                &session,
                Some(&password),
                &format!("{mismatch}\n")
            )
            .await,
            json!({"status":"unavailable"})
        );
    }
    app.site_update = Client::new(None);
    assert_eq!(
        call(&app, "POST", CHECK, &session, json!({}), 200).await,
        disabled
    );
}

#[tokio::test]
async fn malformed_host_replies_are_never_exposed_or_reported_as_success() {
    let dir = tempfile::tempdir().unwrap();
    let (app, session, _) = owner(dir.path()).await;
    let socket = UnixListener::bind(app.site_update.socket.as_ref().unwrap()).unwrap();
    let good = json!({"status":"current"});
    for response in [
        String::new(),
        good.to_string(),
        format!("{good}\n{good}\n"),
        format!("{good}{}\n", " ".repeat(MAX_LINE)),
        format!("{}\n", json!({"status":"unsupported"})),
        format!(
            "{}\n",
            json!({"status":"current","current":OLD,"revision":NEW})
        ),
        format!("{}\n", json!({"status":"failed","message":"private"})),
        format!("{}\n", json!({"status":"pending","site":null})),
        format!("{}\n", json!({"status":"pending","revision":"private"})),
        format!(
            "{}\n",
            json!({"status":"available","current":OLD,"revision":NEW})
        ),
        format!(
            "{}\n",
            json!({"status":"updated","current":NEW,"revision":NEW,"site":SITE})
        ),
    ] {
        assert_eq!(
            exchange(&app, &socket, &session, None, &response).await,
            json!({"status":"unavailable"})
        );
    }
}
