mod firewall;
mod jobs;
mod model;
mod ssh;
#[cfg(test)]
mod tests;
mod worker;

use crate::{auth, header, nodes, now, secret, App};
use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use firewall::{Approval, Choice, Mode};
use model::*;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;
use worker::{Hello, Pipe};
use zeroize::Zeroizing;

pub use jobs::recover;
pub use model::valid_templates;
pub use worker::serve;

struct KeyCheck {
    checked_at: i64,
    target: Target,
    fingerprint: String,
    previous: Option<String>,
}
struct Review {
    checked_at: i64,
    plan: Plan,
    inspection: Inspection,
    pipe: Pipe,
}

enum Stage {
    Key(KeyCheck),
    Plan(Box<Review>),
}
struct Pending {
    session: String,
    expires: i64,
    stage: Stage,
}

#[derive(Clone)]
pub struct Manager {
    socket: Option<PathBuf>,
    next_probe: Arc<Mutex<i64>>,
    pending: Arc<Mutex<HashMap<String, Pending>>>,
    revision: Arc<AtomicU64>,
}

impl Manager {
    pub fn new(socket: Option<PathBuf>) -> Self {
        Self {
            socket,
            next_probe: Default::default(),
            pending: Default::default(),
            revision: Default::default(),
        }
    }
    pub async fn expire(&self) {
        self.pending.lock().await.retain(|_, p| p.expires > now());
    }
    pub async fn discard(&self, key: &str) {
        let mut entries = self.pending.lock().await;
        self.revision.fetch_add(1, Ordering::SeqCst);
        entries.retain(|_, p| p.session != key);
    }
    pub async fn clear(&self) {
        let mut entries = self.pending.lock().await;
        self.revision.fetch_add(1, Ordering::SeqCst);
        entries.clear()
    }
    fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }
    async fn pipe(&self) -> Outcome<Pipe> {
        Pipe::connect(self.socket.as_ref().ok_or(Problem::Disabled)?).await
    }
    async fn store(&self, id: String, pending: Pending, revision: u64) -> Outcome<()> {
        let mut entries = self.pending.lock().await;
        // Don't resurrect a staged SSH session after logout or credential
        // rotation while an asynchronous probe was in flight.
        if revision != self.revision() {
            return Err(Problem::Expired);
        }
        entries.retain(|_, p| p.expires > now());
        if entries.len() >= 12 {
            return Err(Problem::Busy);
        }
        entries.insert(id, pending);
        Ok(())
    }
    async fn take(&self, id: &str, key: &str) -> Outcome<Stage> {
        let mut entries = self.pending.lock().await;
        if !entries.get(id).is_some_and(|p| p.session == key) {
            return Err(Problem::Expired);
        }
        let p = entries.remove(id).ok_or(Problem::Expired)?;
        if p.expires <= now() {
            return Err(Problem::Expired);
        }
        Ok(p.stage)
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/setup", get(list))
        .route("/setup/key", post(key))
        .route("/setup/preview", post(preview))
        .route("/setup/{id}/apply", post(apply))
        .route("/setup/{id}", axum::routing::delete(cancel))
}

fn session(h: &HeaderMap) -> Outcome<String> {
    header(h, "x-engicloud-session").map_err(|_| Problem::Owner)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyRequest {
    target: Target,
    password: Zeroizing<String>,
}

async fn key(
    State(app): State<App>,
    h: HeaderMap,
    data: Result<Json<KeyRequest>, JsonRejection>,
) -> Outcome<Json<Value>> {
    let Json(input) = data.map_err(|_| Problem::Invalid)?;
    let revision = app.provision.revision();
    let session = session(&h)?;
    let target = input.target;
    target.validate()?;
    if app.provision.socket.is_none() {
        return Err(Problem::Disabled);
    }
    drop(
        auth::reauthenticate(&app, input.password)
            .await
            .map_err(|e| match e.0 {
                StatusCode::FORBIDDEN => Problem::Owner,
                StatusCode::TOO_MANY_REQUESTS => Problem::Busy,
                _ => Problem::Internal,
            })?,
    );
    {
        let mut next = app.provision.next_probe.lock().await;
        if *next > now() {
            return Err(Problem::Busy);
        }
        *next = now() + 3000;
    }
    let address = target.addr().to_string();
    let checked_at = now();
    let previous = pin(&app, &address).await?;
    let mut pipe = app.provision.pipe().await?;
    let fingerprint: String = pipe.request(Hello::Probe(target.clone()), 25).await?;
    let id = secret()[..24].to_owned();
    let expires = now() + 180_000;
    let reply = json!({"id":id,"fingerprint":fingerprint,"previous":previous,"expiresAt":expires});
    app.provision
        .store(
            id,
            Pending {
                session,
                expires,
                stage: Stage::Key(KeyCheck {
                    checked_at,
                    target,
                    fingerprint,
                    previous,
                }),
            },
            revision,
        )
        .await?;
    Ok(Json(reply))
}

async fn pin(app: &App, addr: &str) -> Outcome<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT fingerprint FROM ssh_hosts WHERE address=?")
            .bind(addr)
            .fetch_optional(&app.db)
            .await?,
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Preview {
    id: String,
    fingerprint: String,
    #[serde(default)]
    replace_key: bool,
    access: Access,
    info: Option<nodes::Info>,
    server_id: Option<String>,
    profile: Profile,
}

async fn preview(
    State(app): State<App>,
    h: HeaderMap,
    data: Result<Json<Preview>, JsonRejection>,
) -> Outcome<Json<Plan>> {
    let Json(mut input) = data.map_err(|_| Problem::Invalid)?;
    let revision = app.provision.revision();
    let session = session(&h)?;
    let Stage::Key(KeyCheck {
        checked_at,
        target,
        fingerprint,
        previous,
    }) = app.provision.take(&input.id, &session).await?
    else {
        return Err(Problem::Expired);
    };
    let addr = target.addr().to_string();
    if input.fingerprint != fingerprint
        || pin(&app, &addr).await? != previous
        || previous.as_ref().is_some_and(|p| p != &fingerprint) && !input.replace_key
    {
        return Err(Problem::HostChanged);
    }
    input.access.validate()?;
    input.profile.validate(&target, input.access.method)?;
    let mut info = match (&input.server_id, input.info.take()) {
        (Some(id), None) => {
            let config: String = sqlx::query_scalar("SELECT config FROM servers WHERE id=?")
                .bind(id)
                .fetch_optional(&app.db)
                .await?
                .ok_or(Problem::AgentConflict)?;
            serde_json::from_str(&config)?
        }
        (None, Some(info)) => info,
        _ => return Err(Problem::Invalid),
    };
    info.name = info.name.trim().to_string();
    info.validate().map_err(|_| Problem::Invalid)?;
    let mut pipe = app.provision.pipe().await?;
    let _: () = pipe
        .request(
            Hello::Open {
                target: target.clone(),
                fingerprint: fingerprint.clone(),
                access: input.access,
            },
            25,
        )
        .await?;
    let inspection = pipe.inspect().await?;
    if inspection.pending {
        return Err(Problem::Busy);
    }
    let mut issues = Vec::new();
    let server: Option<String> = if inspection.facts.agent && !inspection.agent_hash.is_empty() {
        sqlx::query_scalar("SELECT id FROM servers WHERE digest=?")
            .bind(&inspection.agent_hash)
            .fetch_optional(&app.db)
            .await?
    } else {
        None
    };
    if input.server_id != server || inspection.facts.agent != server.is_some() {
        issues.push(Problem::AgentConflict)
    }
    if input.server_id.is_none()
        && sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM servers WHERE name=?)")
            .bind(&info.name)
            .fetch_one(&app.db)
            .await?
    {
        issues.push(Problem::NameConflict)
    }
    let changed = sqlx::query(
        "INSERT INTO ssh_hosts(address,fingerprint) VALUES(?,?) ON CONFLICT(address)
            DO UPDATE SET fingerprint=excluded.fingerprint
            WHERE ssh_hosts.fingerprint=? OR ssh_hosts.fingerprint=excluded.fingerprint",
    )
    .bind(&addr)
    .bind(&fingerprint)
    .bind(previous)
    .execute(&app.db)
    .await?;
    if changed.rows_affected() != 1 {
        return Err(Problem::HostChanged);
    }
    let id = secret()[..24].to_owned();
    let facts = &inspection.facts;
    let modes: &[Mode] = if input.profile.firewall {
        &[Mode::Preserve, Mode::Merge, Mode::Replace]
    } else {
        &[Mode::Preserve]
    };
    let choices: Vec<_> = modes
        .iter()
        .map(|mode| Choice::new(*mode, facts, &input.profile, &issues))
        .collect();
    let default = if !input.profile.firewall
        || facts.firewall_conflict && !facts.firewall_audit.reasons.is_empty()
    {
        Mode::Preserve
    } else {
        Mode::Merge
    };
    let mut plan = Plan {
        id: id.clone(),
        name: info.name.clone(),
        server_id: input.server_id,
        info,
        target,
        fingerprint,
        steps: vec![],
        choices: vec![],
        firewall_mode: None,
        profile: input.profile,
        facts: inspection.facts.clone(),
        issues,
        expires_at: now() + 180_000,
    };
    plan.select(
        choices
            .iter()
            .find(|choice| choice.mode == default)
            .ok_or(Problem::Internal)?,
    );
    plan.choices = choices;
    if plan.choices.iter().any(|choice| choice.issues.is_empty()) {
        let review = Review {
            checked_at,
            plan: plan.clone(),
            inspection,
            pipe,
        };
        app.provision
            .store(
                id,
                Pending {
                    session,
                    expires: plan.expires_at,
                    stage: Stage::Plan(Box::new(review)),
                },
                revision,
            )
            .await?;
    }
    Ok(Json(plan))
}

async fn apply(
    State(app): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Outcome<Json<Job>> {
    let Stage::Plan(mut review) = app.provision.take(&id, &session(&h)?).await? else {
        return Err(Problem::Expired);
    };
    let approval = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<Option<Approval>>(&body)?
    };
    review.plan.approve(approval)?;
    Ok(Json(jobs::start(app, *review).await?))
}

async fn cancel(
    State(app): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Outcome<StatusCode> {
    let _ = app.provision.take(&id, &session(&h)?).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Filter {
    server: Option<String>,
}
async fn list(State(app): State<App>, Query(filter): Query<Filter>) -> Outcome<Json<Value>> {
    let mut jobs = Vec::new();
    let rows = sqlx::query(
        "SELECT report FROM setup_jobs WHERE (?1 IS NULL OR server=?1)
            ORDER BY active DESC,started DESC LIMIT 50",
    )
    .bind(filter.server)
    .fetch_all(&app.db)
    .await?;
    for row in rows {
        jobs.push(serde_json::from_str::<Job>(row.get("report"))?);
    }
    let available = tokio::time::timeout(std::time::Duration::from_secs(1), app.provision.pipe())
        .await
        .is_ok_and(|res| res.is_ok());
    Ok(Json(json!({"available":available,"jobs":jobs})))
}
