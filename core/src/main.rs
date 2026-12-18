mod auth;
mod metrics;
mod nodes;
mod setup;

use axum::{
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use engicloud_protocol::Report;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
    Row, SqliteConnection, SqlitePool,
};
use std::{env, fs, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{watch, Mutex};

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
struct Failure(StatusCode);
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}
impl From<sqlx::Error> for Failure {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(ref db) = e {
            if db.is_unique_violation() {
                return Failure(StatusCode::CONFLICT);
            }
        }
        if matches!(e, sqlx::Error::RowNotFound) {
            return Failure(StatusCode::NOT_FOUND);
        }
        eprintln!("database error: {e}");
        INTERNAL
    }
}
impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        INTERNAL
    }
}
const BAD: Failure = Failure(StatusCode::BAD_REQUEST);
const DENIED: Failure = Failure(StatusCode::UNAUTHORIZED);
const INTERNAL: Failure = Failure(StatusCode::INTERNAL_SERVER_ERROR);
const SLOW: Failure = Failure(StatusCode::TOO_MANY_REQUESTS);
const DAY: i64 = 86_400_000;
fn now() -> i64 {
    Utc::now().timestamp_millis()
}
fn digest(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn secret() -> String {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).expect("OS randomness required");
    digest(buf)
}
fn header(h: &HeaderMap, name: &str) -> Result<String> {
    h.get(name)
        .and_then(|x| x.to_str().ok())
        .filter(|s| s.len() == 64)
        .map(digest)
        .ok_or(DENIED)
}
#[derive(Clone)]
struct App {
    db: SqlitePool,
    setup: PathBuf,
    login: Arc<Mutex<i64>>,
    changes: watch::Sender<u64>,
    installer: String,
    provision: setup::Manager,
}
impl App {
    fn notify(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }
    async fn open(dir: PathBuf, installer: String) -> anyhow::Result<Self> {
        fs::create_dir_all(&dir)?;
        let opts = SqliteConnectOptions::new()
            .filename(dir.join("core.sqlite3"))
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5))
            .pragma("cache_size", "-2048");
        let db = SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(opts)
            .await?;
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&db)
            .await?;
        let app = Self {
            db,
            setup: dir.join("setup-code"),
            login: Default::default(),
            changes: watch::channel(0).0,
            installer,
            provision: setup::Manager::new(env::var_os("ENGICLOUD_SSH_SOCKET").map(PathBuf::from)),
        };
        if !auth::configured(&app).await? && !app.setup.exists() {
            use std::{io::Write, os::unix::fs::OpenOptionsExt};
            let mut f = fs::OpenOptions::new()
                .mode(0o600)
                .create_new(true)
                .write(true)
                .open(&app.setup)?;
            writeln!(f, "{}", secret())?;
        }
        Ok(app)
    }
}

fn router(app: App) -> Router {
    let owner = Router::new()
        .route("/logout", post(auth::logout))
        .route("/password", put(auth::password))
        .route("/settings", put(auth::save))
        .route("/enrollments", post(nodes::invite))
        .merge(setup::routes())
        .route("/servers/{id}", put(nodes::update).delete(nodes::remove))
        .route("/state", get(nodes::state))
        .route("/history", get(metrics::history))
        .route("/traffic/{id}", get(metrics::traffic))
        .route("/events", get(nodes::events))
        .route("/events/{id}", put(nodes::ack))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::guard));
    let api = owner
        .route("/session", get(auth::session))
        .route("/login", post(auth::login))
        .route("/live", get(auth::live))
        .route("/agent/enroll", post(nodes::enroll))
        .route("/agent/report", post(nodes::report))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .with_state(app);
    Router::new().nest("/api/v1", api)
}

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    if env::args().nth(1).as_deref() == Some("ssh-worker") {
        return setup::serve().await;
    }
    let dir = env::var("ENGICLOUD_DATA").unwrap_or_else(|_| "/data".into());
    let script = env::var("ENGICLOUD_INSTALLER")
        .unwrap_or_else(|_| "/runtime/current/downloads/install.sh".into());
    let app = App::open(dir.into(), digest(fs::read(script)?)).await?;
    if let Some(cmd) = env::args().nth(1) {
        anyhow::ensure!(
            cmd == "invite",
            "expected invite NAME COUNTRY CITY [PROVIDER]"
        );
        let mut args = env::args().skip(2);
        let info = nodes::Info {
            name: args.next().unwrap_or_default(),
            country: args.next().unwrap_or_default(),
            city: args.next().unwrap_or_default(),
            provider: args.next().unwrap_or_default(),
            ..Default::default()
        };
        let invite = nodes::issue(&app, info)
            .await
            .map_err(|e| anyhow::anyhow!("invitation refused: {}", e.0))?;
        println!("{}", invite["token"].as_str().unwrap());
        return Ok(());
    }
    setup::recover(&app).await?;
    let addr = env::var("ENGICLOUD_BIND").unwrap_or_else(|_| "0.0.0.0:8081".into());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let worker = app.clone();
    tokio::spawn(async move {
        let mut ticks = 0;
        loop {
            if let Err(e) = nodes::sweep(&worker, ticks == 0).await {
                eprintln!("cleanup: {e:?}")
            }
            worker.provision.expire().await;
            tokio::time::sleep(Duration::from_secs(5)).await;
            ticks = (ticks + 1) % 720;
        }
    });
    axum::serve(listener, router(app)).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
