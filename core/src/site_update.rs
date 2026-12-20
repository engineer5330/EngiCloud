//! The host updater accepts only a check or an exact, owner-approved site release.
use crate::{auth, header, App, Result, BAD, DENIED};
use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
use serde::{Deserialize, Deserializer, Serialize};
use std::{io, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::Mutex,
    time::timeout,
};
use zeroize::Zeroizing;

const MAX_LINE: usize = 1024;
const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct Client {
    socket: Option<PathBuf>,
    active: Arc<Mutex<()>>,
}

impl Client {
    pub fn new(socket: Option<PathBuf>) -> Self {
        Self {
            socket: socket.filter(|p| !p.as_os_str().is_empty()),
            active: Default::default(),
        }
    }
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(try_from = "String")]
struct Sha(String);

impl TryFrom<String> for Sha {
    type Error = &'static str;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        if value.len() == 40
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            Ok(Self(value))
        } else {
            Err("invalid commit")
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Release {
    current: Sha,
    revision: Sha,
    site: Sha,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Apply {
    current_password: Zeroizing<String>,
    #[serde(flatten)]
    release: Release,
}

#[derive(Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Action {
    Check,
    Apply(Release),
}

// A missing SHA is allowed here, an explicit null is not a commit.
fn optional_sha<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Sha>, D::Error> {
    Sha::deserialize(d).map(Some)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Metadata {
    #[serde(
        deserialize_with = "optional_sha",
        skip_serializing_if = "Option::is_none"
    )]
    current: Option<Sha>,
    #[serde(
        deserialize_with = "optional_sha",
        skip_serializing_if = "Option::is_none"
    )]
    revision: Option<Sha>,
    #[serde(
        deserialize_with = "optional_sha",
        skip_serializing_if = "Option::is_none"
    )]
    site: Option<Sha>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum Reply {
    Available(Release),
    Updated(Release),
    Current(Metadata),
    RequiresCore(Metadata),
    Pending(Metadata),
    Disabled(Metadata),
    Busy(Metadata),
    Stale(Metadata),
    Failed(Metadata),
    Unavailable(Metadata),
}

impl Reply {
    fn unavailable() -> Self {
        Self::Unavailable(Metadata::default())
    }

    fn decode(line: &[u8], action: &Action) -> Option<Self> {
        if line.len() > MAX_LINE {
            return None;
        }
        let body = line.strip_suffix(b"\n")?;
        if !body.trim_ascii_start().starts_with(b"{")
            || body.contains(&b'\n')
            || body.contains(&b'\r')
        {
            return None;
        }
        let reply: Self = serde_json::from_slice(body).ok()?;
        let valid = match (&reply, action) {
            (Self::Available(r), Action::Check) => r.current != r.revision,
            (Self::Updated(r), Action::Apply(expected)) => {
                r.current == expected.revision
                    && r.revision == expected.revision
                    && r.site == expected.site
            }
            (Self::Current(m), Action::Check) => match (&m.current, &m.revision) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            },
            (Self::Available(_) | Self::Updated(_) | Self::Current(_), _) => false,
            _ => true,
        };
        valid.then_some(reply)
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/site-update/check", post(check))
        .route("/site-update/apply", post(apply))
}

async fn check(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<serde_json::Map<String, serde_json::Value>>,
) -> Result<Json<Reply>> {
    if !input.is_empty() {
        return Err(BAD);
    }
    request(&app, &headers, None).await
}

async fn apply(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Apply>,
) -> Result<Json<Reply>> {
    if input.release.current == input.release.revision {
        return Err(BAD);
    }
    request(&app, &headers, Some(input)).await
}

async fn request(app: &App, headers: &HeaderMap, input: Option<Apply>) -> Result<Json<Reply>> {
    let Ok(_active) = app.site_update.active.try_lock() else {
        return Ok(Json(Reply::Busy(Metadata::default())));
    };
    let (action, login) = match input {
        Some(input) => (
            Action::Apply(input.release),
            Some(auth::reauthenticate(app, input.current_password).await?),
        ),
        None => (Action::Check, None),
    };
    let Some(socket) = &app.site_update.socket else {
        return Ok(Json(Reply::Disabled(Metadata::default())));
    };
    let mut data = serde_json::to_vec(&action)?;
    data.push(b'\n');
    let exchange = async {
        let mut stream = match UnixStream::connect(socket).await {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Reply::Disabled(Metadata::default()));
            }
            Err(_) => return Ok(Reply::unavailable()),
        };
        // A logout during reauthentication must invalidate the approval. Keep
        // password changes excluded until dispatch, not while waiting for GitHub.
        if !auth::valid(app, &header(headers, "x-engicloud-session")?).await? {
            return Err(DENIED);
        }
        let sent = stream.write_all(&data).await;
        drop(login);
        if sent.is_err() || stream.shutdown().await.is_err() {
            return Ok(Reply::unavailable());
        }
        let mut line = Vec::new();
        if stream
            .take(MAX_LINE as u64 + 1)
            .read_to_end(&mut line)
            .await
            .is_err()
        {
            return Ok(Reply::unavailable());
        }
        Ok(Reply::decode(&line, &action).unwrap_or_else(Reply::unavailable))
    };
    timeout(TIMEOUT, exchange)
        .await
        .unwrap_or_else(|_| Ok(Reply::unavailable()))
        .map(Json)
}

#[cfg(test)]
mod tests;
