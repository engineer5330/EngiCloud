//! A separate process with outbound networking and no mount of Core's data.
//! A live Unix stream is the capability for one SSH session and its one-time credentials.
use super::{firewall::Mode, model::*, ssh};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    env, fs,
    net::IpAddr,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::Semaphore,
    time::timeout,
};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
pub enum Hello {
    Probe(Target),
    Open {
        target: Target,
        fingerprint: String,
        access: Access,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Action {
    Inspect,
    Updates,
    Docker,
    Arm {
        id: String,
        firewall: bool,
        mode: Mode,
        proof: String,
        hardening: bool,
        listeners: Vec<Listener>,
    },
    Firewall {
        id: String,
        rules: Vec<Rule>,
        mode: Mode,
        port: u16,
    },
    Hardening {
        id: String,
        password: bool,
        root: bool,
    },
    Reconnect,
    Commit {
        id: String,
    },
    Restore {
        id: String,
    },
    Agent {
        token: Zeroizing<String>,
        sha256: String,
    },
}

impl Action {
    pub fn seconds(&self) -> u64 {
        match self {
            Self::Updates => 2700,
            Self::Docker => 2100,
            Self::Agent { .. } => 300,
            Self::Arm { .. } => 600,
            Self::Firewall { .. } => 80,
            Self::Hardening { .. } => 45,
            Self::Reconnect => 32,
            Self::Commit { .. } => 20,
            Self::Restore { .. } => 165,
            _ => 35,
        }
    }
}

pub struct Pipe(pub UnixStream);

impl Pipe {
    pub async fn connect(socket: &Path) -> Outcome<Self> {
        Ok(Self(
            UnixStream::connect(socket)
                .await
                .map_err(|_| Problem::Disabled)?,
        ))
    }
    pub async fn send(&mut self, msg: &impl Serialize) -> Outcome<()> {
        let data = Zeroizing::new(serde_json::to_vec(msg)?);
        self.0
            .write_u32(data.len() as u32)
            .await
            .map_err(|_| Problem::Interrupted)?;
        self.0
            .write_all(&data)
            .await
            .map_err(|_| Problem::Interrupted)
    }
    pub async fn read<T: DeserializeOwned>(&mut self) -> Outcome<T> {
        let n = self.0.read_u32().await.map_err(|_| Problem::Interrupted)? as usize;
        if n > 64 * 1024 {
            return Err(Problem::Invalid);
        }
        let mut data = Zeroizing::new(vec![0; n]);
        self.0
            .read_exact(&mut data)
            .await
            .map_err(|_| Problem::Interrupted)?;
        Ok(serde_json::from_slice(&data)?)
    }
    pub async fn request<T: DeserializeOwned>(
        &mut self,
        msg: impl Serialize,
        seconds: u64,
    ) -> Outcome<T> {
        let result = timeout(Duration::from_secs(seconds + 3), async {
            self.send(&msg).await?;
            drop(msg);
            self.read::<Outcome<T>>().await
        })
        .await;
        match result {
            Ok(Ok(response)) => response,
            error => {
                // A late or partial frame must never satisfy the next request.
                let _ = self.0.shutdown().await;
                Err(match error {
                    Ok(Err(problem)) => problem,
                    _ => Problem::Timeout,
                })
            }
        }
    }
    pub async fn inspect(&mut self) -> Outcome<Inspection> {
        let inspection: Inspection = self
            .request(Action::Inspect, Action::Inspect.seconds())
            .await?;
        inspection.facts.validate()?;
        let proof = |v: &str| v.len() == 64 && v.as_bytes().iter().all(u8::is_ascii_hexdigit);
        if !proof(&inspection.state_hash)
            || !proof(&inspection.firewall_hash)
            || !proof(&inspection.access_hash)
            || !inspection.agent_hash.is_empty() && !proof(&inspection.agent_hash)
        {
            return Err(Problem::Invalid);
        }
        Ok(inspection)
    }
    pub async fn perform(&mut self, action: Action) -> Outcome<()> {
        let seconds = action.seconds();
        let reply: Value = self.request(action, seconds).await?;
        if !reply.as_object().is_some_and(|v| v.is_empty()) {
            return Err(Problem::Invalid);
        }
        Ok(())
    }
}

struct Policy {
    allowed: HashSet<IpAddr>,
    blocked: HashSet<IpAddr>,
}
impl Policy {
    fn parse(allow: &str, deny: &str) -> anyhow::Result<Self> {
        fn addresses(raw: &str) -> Result<HashSet<IpAddr>, std::net::AddrParseError> {
            raw.split(',')
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::parse)
                .collect()
        }
        let allowed = addresses(allow)?;
        anyhow::ensure!(
            allow.is_empty() || !allowed.is_empty(),
            "Empty SSH allow list"
        );
        Ok(Self {
            allowed,
            blocked: addresses(deny)?,
        })
    }
    fn permits(&self, ip: &IpAddr) -> bool {
        !self.blocked.contains(ip) && (self.allowed.is_empty() || self.allowed.contains(ip))
    }
}

async fn open(
    hello: Hello,
    policy: &Policy,
) -> Outcome<(Value, Option<(Target, String, Access, ssh::Session)>)> {
    let target = match &hello {
        Hello::Probe(t) | Hello::Open { target: t, .. } => t,
    };
    target.validate()?;
    if !policy.permits(&target.ip) {
        return Err(Problem::Invalid);
    }
    match hello {
        Hello::Probe(target) => Ok((Value::String(ssh::fingerprint(&target).await?), None)),
        Hello::Open {
            target,
            fingerprint,
            access,
        } => {
            access.validate()?;
            let client = ssh::Session::login(&target, &fingerprint, &access).await?;
            Ok((Value::Null, Some((target, fingerprint, access, client))))
        }
    }
}

async fn handle(mut pipe: Pipe, policy: &Policy, gate: &Semaphore) -> Outcome<()> {
    let hello = timeout(Duration::from_secs(5), pipe.read::<Hello>())
        .await
        .map_err(|_| Problem::Timeout)??;
    // Health checks connect and immediately close. Only real SSH requests
    // consume a slot, and a full worker reports an explicit retryable error.
    let Ok(_permit) = gate.try_acquire() else {
        return pipe.send(&Outcome::<Value>::Err(Problem::Busy)).await;
    };
    let result = timeout(Duration::from_secs(25), open(hello, policy))
        .await
        .unwrap_or(Err(Problem::Timeout));
    let (data, session) = match result {
        Ok((data, session)) => (Ok(data), session),
        Err(e) => (Err(e), None),
    };
    pipe.send(&data).await?;
    let Some((target, fingerprint, access, mut client)) = session else {
        return Ok(());
    };
    loop {
        let action = timeout(Duration::from_secs(300), pipe.read::<Action>())
            .await
            .map_err(|_| Problem::Expired)??;
        let time = action.seconds();
        let response = timeout(Duration::from_secs(time), async {
            if matches!(action, Action::Reconnect) {
                let new = ssh::Session::login(&target, &fingerprint, &access).await?;
                let check = new.run(&target, &access, &Action::Reconnect).await?;
                client = new;
                Ok(check)
            } else {
                client.run(&target, &access, &action).await
            }
        })
        .await
        .unwrap_or(Err(Problem::Timeout));
        pipe.send(&response).await?;
    }
}

pub async fn serve() -> anyhow::Result<()> {
    let socket = PathBuf::from(env::var("ENGICLOUD_SSH_SOCKET")?);
    let allow = env::var("ENGICLOUD_SSH_ALLOW").unwrap_or_default();
    let mut deny = env::var("ENGICLOUD_SSH_EXCLUDE").unwrap_or_default();
    if let Some(path) = env::var_os("ENGICLOUD_SSH_HOST_ADDRESSES") {
        deny.push(',');
        deny.push_str(&fs::read_to_string(path)?);
    }
    let policy = Arc::new(Policy::parse(&allow, &deny)?);
    if let Ok(meta) = fs::symlink_metadata(&socket) {
        anyhow::ensure!(
            meta.file_type().is_socket() && UnixStream::connect(&socket).await.is_err(),
            "SSH socket in use"
        );
        fs::remove_file(&socket)?;
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    let gate = Arc::new(Semaphore::new(4));
    loop {
        let (stream, _) = listener.accept().await?;
        let gate = gate.clone();
        let policy = policy.clone();
        tokio::spawn(async move {
            let _ = timeout(
                Duration::from_secs(6000),
                handle(Pipe(stream), &policy, &gate),
            )
            .await;
        });
    }
}

#[tokio::test]
async fn saturated_worker_replies_without_connecting() {
    let (server, client) = UnixStream::pair().unwrap();
    let mut pipe = Pipe(client);
    let policy = Policy::parse("", "").unwrap();
    let gate = Semaphore::new(0);
    let probe = Hello::Probe(Target {
        ip: "192.0.2.20".parse().unwrap(),
        port: 22,
        user: "ubuntu".into(),
    });
    let (served, reply) = tokio::join!(
        handle(Pipe(server), &policy, &gate),
        pipe.request::<String>(probe, 1)
    );
    assert!(served.is_ok());
    assert_eq!(reply, Err(Problem::Busy));
}

#[test]
fn address_policy_is_strict_and_exclusions_win() {
    assert!(Policy::parse(" , ", "").is_err());
    assert!(Policy::parse("example.org", "").is_err());
    let policy = Policy::parse("192.0.2.10, 192.0.2.11", "192.0.2.10").unwrap();
    assert!(!policy.permits(&"192.0.2.10".parse().unwrap()));
    assert!(policy.permits(&"192.0.2.11".parse().unwrap()));
    assert!(!policy.permits(&"192.0.2.12".parse().unwrap()));
}
