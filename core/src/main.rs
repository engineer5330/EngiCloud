mod auth;
mod availability;
mod channels;
mod counters;
mod history;
mod incidents;
mod ingest;
mod maintenance;
mod metrics;
mod monitors;
mod nodes;
mod notifications;
mod outbound;
mod reports;
mod scheduler;
mod services;
mod setup;
mod site_update;
mod storage;
mod vault;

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
    vault: Arc<vault::Vault>,
    updates: tokio::sync::broadcast::Sender<String>,
    rate: Arc<Mutex<(i64, u32)>>,
    health: Arc<storage::Health>,
    setup: PathBuf,
    login: Arc<Mutex<i64>>,
    changes: watch::Sender<u64>,
    installer: String,
    provision: setup::Manager,
    site_update: site_update::Client,
}
impl App {
    fn changed(&self, scope: &str, id: &str) {
        let _ = self.updates.send(format!("{scope}:{id}"));
    }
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
        let health = Arc::new(storage::Health::new()?);
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&db)
            .await?;
        anyhow::ensure!(version <= 40, "database requires a newer Core");
        if version < 40
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='servers')",
            )
            .fetch_one(&db)
            .await?
        {
            storage::protect_upgrade(dir.clone(), &health).await?;
        }
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await?;
        incidents::migrate(&mut tx).await?;
        if version < 31 {
            history::prepare(&mut tx).await?;
        }
        if version < 40 {
            for schema in [
                include_str!("alerts.sql"),
                include_str!("monitors/schema.sql"),
                include_str!("services/schema.sql"),
                include_str!("channels/telegram/schema.sql"),
            ] {
                sqlx::raw_sql(schema).execute(&mut *tx).await?;
            }
            sqlx::query("PRAGMA user_version=40")
                .execute(&mut *tx)
                .await?;
        }
        let vault = Arc::new(vault::Vault::load(&dir, &mut tx, version < 40).await?);
        tx.commit().await?;
        let app = Self {
            db,
            vault,
            updates: tokio::sync::broadcast::channel(512).0,
            rate: Default::default(),
            health,
            setup: dir.join("setup-code"),
            login: Default::default(),
            changes: watch::channel(0).0,
            installer,
            provision: setup::Manager::new(env::var_os("ENGICLOUD_SSH_SOCKET").map(PathBuf::from)),
            site_update: site_update::Client::new(
                env::var_os("ENGICLOUD_SITE_UPDATE_SOCKET").map(PathBuf::from),
            ),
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

async fn confirm(app: &App, h: &HeaderMap, current_password: String) -> Result<()> {
    let _lock = auth::reauthenticate(app, zeroize::Zeroizing::new(current_password)).await?;
    if !auth::valid(app, &header(h, "x-engicloud-session")?).await? {
        return Err(DENIED);
    }
    Ok(())
}

async fn limit(State(app): State<App>, request: Request, next: Next) -> Result<Response> {
    let mut rate = app.rate.lock().await;
    if now() - rate.0 >= 1000 {
        *rate = (now(), 0)
    }
    rate.1 += 1;
    if rate.1 > 120 {
        return Err(SLOW);
    }
    drop(rate);
    let mut response = next.run(request).await;
    // Axum's JSON rejections may contain the offending input value.
    if response.status().is_client_error() {
        response = response.status().into_response();
    }
    response.headers_mut().insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}

fn router(app: App) -> Router {
    let monitoring = monitors::routes()
        .merge(services::routes())
        .merge(maintenance::routes())
        .merge(notifications::routes())
        .merge(channels::routes())
        .merge(reports::routes())
        .merge(site_update::routes())
        .route("/incidents/stats", get(incidents::stats))
        .route(
            "/incidents/{id}/timeline",
            get(incidents::timeline).post(incidents::comment),
        )
        .route_layer(middleware::from_fn_with_state(app.clone(), limit));
    let owner = Router::new()
        .route("/logout", post(auth::logout))
        .route("/password", put(auth::password))
        .route("/settings", put(auth::save))
        .route("/enrollments", post(nodes::invite))
        .merge(setup::routes())
        .merge(monitoring)
        .route("/servers/{id}", put(nodes::update).delete(nodes::remove))
        .route("/diagnostics", get(storage::diagnostics))
        .route("/availability", get(availability::get))
        .route("/incidents", get(incidents::list))
        .route("/state", get(nodes::state))
        .route("/history", get(history::history))
        .route("/traffic/{id}", get(metrics::traffic))
        .route("/events", get(nodes::events))
        .route("/events/{id}", put(nodes::ack))
        .route_layer(middleware::from_fn_with_state(app.clone(), auth::guard));
    let agent = Router::new()
        .route("/agent/enroll", post(nodes::enroll))
        .route("/agent/report", post(ingest::report))
        .route("/agent/batch", post(ingest::batch))
        .route_layer(middleware::from_fn_with_state(app.clone(), ingest::observe));
    let api = owner
        .merge(agent)
        .merge(monitors::public_routes())
        .route("/agent/protocol", get(ingest::protocol))
        .route("/session", get(auth::session))
        .route("/login", post(auth::login))
        .route("/live", get(auth::live))
        .layer(DefaultBodyLimit::max(engicloud_protocol::BODY_LIMIT))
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
    let mut workers = scheduler::start(&app).await?;
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM");
            tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{}}
        })
        .await?;
    workers.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests;
