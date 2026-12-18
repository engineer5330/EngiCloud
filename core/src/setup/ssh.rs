//! Outbound SSH only. No interactive shell, arbitrary exec, PTY, forwarding or local key lookup.
use super::{model::*, worker::Action};
use russh::{
    client,
    keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
    ChannelMsg, Disconnect,
};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::time::timeout;
use zeroize::Zeroizing;

struct HostKey {
    observed: Arc<OnceLock<String>>,
    expected: Option<String>,
}

impl client::Handler for HostKey {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        if key.certificate().is_some() {
            return Ok(false);
        }
        let actual = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let pinned = self.expected.as_ref().is_none_or(|pin| pin == &actual);
        let _ = self.observed.set(actual);
        Ok(pinned)
    }
}

type Client = client::Handle<HostKey>;
async fn connect(target: &Target, expected: Option<&str>) -> Outcome<(Client, String)> {
    let observed = Arc::new(OnceLock::new());
    let handler = HostKey {
        observed: observed.clone(),
        expected: expected.map(str::to_owned),
    };
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        ..Default::default()
    };
    let client = timeout(
        Duration::from_secs(12),
        client::connect(Arc::new(config), target.addr(), handler),
    )
    .await
    .map_err(|_| Problem::Timeout)?
    .map_err(|_| {
        if observed.get().is_some()
            && observed.get().map(String::as_str) != expected
            && expected.is_some()
        {
            Problem::HostChanged
        } else {
            Problem::Unreachable
        }
    })?;
    Ok((client, observed.get().cloned().ok_or(Problem::Unreachable)?))
}

pub async fn fingerprint(target: &Target) -> Outcome<String> {
    let (client, fingerprint) = connect(target, None).await?;
    let _ = client.disconnect(Disconnect::ByApplication, "", "").await;
    Ok(fingerprint)
}

pub struct Session(Client);

impl Session {
    pub async fn login(target: &Target, fingerprint: &str, access: &Access) -> Outcome<Self> {
        let (mut client, _) = connect(target, Some(fingerprint)).await?;
        let user = target.user.clone();
        let result = match access.method {
            Method::Password => {
                client
                    .authenticate_password(user, access.secret.as_str())
                    .await
            }
            Method::Key => {
                let key = keys::decode_secret_key(access.secret.trim(), None)
                    .map_err(|_| Problem::KeyFormat)?;
                let hash = if key.algorithm().is_rsa() {
                    Some(HashAlg::Sha512)
                } else if key.algorithm().is_ed25519() {
                    None
                } else {
                    return Err(Problem::KeyFormat);
                };
                client
                    .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                    .await
            }
        };
        if !result.is_ok_and(|a| a.success()) {
            return Err(Problem::Login);
        }
        Ok(Self(client))
    }

    // The fixed loader signals that sudo has finished reading its password before
    // we send the bundled program and parameters. No secrets in argv or environment.
    pub async fn run(
        &self,
        target: &Target,
        access: &Access,
        action: &Action,
    ) -> Outcome<serde_json::Value> {
        const LOADER: &str = r#"/usr/bin/python3 -I -c 'import sys,json;print("EC_READY",flush=True);program,request,domain=json.load(sys.stdin);request["domain"]=domain;exec(compile(program,"engicloud","exec"))' "$SSH_CONNECTION""#;
        let domain = if matches!(action, Action::Agent { .. }) {
            std::env::var("ENGICLOUD_DOMAIN").map_err(|_| Problem::Invalid)?
        } else {
            String::new()
        };
        let prefix = if target.user == "root" {
            ""
        } else if access.sudo_password.is_empty() {
            "/usr/bin/sudo -n -k -H -- "
        } else {
            "/usr/bin/sudo -k -S -p EC_SUDO_PROMPT -H -- "
        };
        let mut channel = self
            .0
            .channel_open_session()
            .await
            .map_err(|_| Problem::Unreachable)?;
        channel
            .exec(true, format!("{prefix}{LOADER}"))
            .await
            .map_err(|_| Problem::Unreachable)?;
        let mut out = Zeroizing::new(Vec::new());
        let mut err = Zeroizing::new(Vec::new());
        let mut sent = false;
        let mut prompted = false;
        let mut status = None;
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } => {
                    // Bounded audit of up to 96 dual-stack rule records and 128 listeners.
                    if out.len() + data.len() > 60 * 1024 {
                        return Err(Problem::Invalid);
                    }
                    out.extend_from_slice(&data);
                    if !sent && out.ends_with(b"EC_READY\n") {
                        out.clear();
                        sent = true;
                        let input = Zeroizing::new(serde_json::to_vec(&(
                            include_str!("remote.py"),
                            action,
                            &domain,
                        ))?);
                        channel
                            .data(input.as_slice())
                            .await
                            .map_err(|_| Problem::Unreachable)?;
                        channel.eof().await.map_err(|_| Problem::Unreachable)?;
                    }
                }
                ChannelMsg::ExtendedData { data, .. } => {
                    if err.len() + data.len() > 8192 {
                        return Err(Problem::Invalid);
                    }
                    err.extend_from_slice(&data);
                    if !sent
                        && !access.sudo_password.is_empty()
                        && target.user != "root"
                        && err.ends_with(b"EC_SUDO_PROMPT")
                    {
                        // A second prompt indicates rejection. Do not repeat
                        // the secret or wait for the server's interactive timeout.
                        if prompted {
                            let _ = channel.eof().await;
                            return Err(Problem::Privileges);
                        }
                        let pw = Zeroizing::new(format!("{}\n", access.sudo_password.as_str()));
                        channel
                            .data(pw.as_bytes())
                            .await
                            .map_err(|_| Problem::Unreachable)?;
                        prompted = true;
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                ChannelMsg::Failure => return Err(Problem::Unreachable),
                _ => {}
            }
        }
        if !sent {
            return Err(if target.user == "root" {
                Problem::Unsupported
            } else {
                Problem::Privileges
            });
        }
        if status != Some(0) {
            return Err(Problem::Interrupted);
        }
        remote_reply(&out)
    }
}

fn remote_reply(data: &[u8]) -> Outcome<serde_json::Value> {
    use Problem::*;
    let result: serde_json::Value = serde_json::from_slice(data)?;
    let Some(error) = result.get("error") else {
        return Ok(result);
    };
    // Only Core can attest to recovery, identity and session state. Never
    // propagate arbitrary text or an unverified success from the SSH peer.
    Err(match serde_json::from_value(error.clone()) {
        Ok(
            p @ (Invalid | Busy | Privileges | Unsupported | NoSpace | UpdateConflict | SshConflict
            | PackageConflict | NetworkConflict | FirewallConflict | Changed | Packages
            | Docker | Firewall | Access | Unknown | Agent),
        ) => p,
        _ => Interrupted,
    })
}

#[test]
fn only_core_can_attest_to_recovery() {
    assert_eq!(
        remote_reply(br#"{"error":"restored"}"#),
        Err(Problem::Interrupted)
    );
    assert_eq!(
        remote_reply(br#"{"error":"owner"}"#),
        Err(Problem::Interrupted)
    );
    assert_eq!(
        remote_reply(br#"{"error":"firewall"}"#),
        Err(Problem::Firewall)
    );
    assert_eq!(remote_reply(b"{}"), Ok(serde_json::json!({})));
}
