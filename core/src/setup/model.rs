use super::firewall::{Audit, Choice, Mode};
use crate::nodes::Info;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Disabled,
    Invalid,
    Busy,
    Owner,
    Expired,
    Unreachable,
    HostChanged,
    Login,
    KeyFormat,
    Privileges,
    Unsupported,
    NoSpace,
    UpdateConflict,
    SshConflict,
    PackageConflict,
    PortConflict,
    NetworkConflict,
    FirewallConflict,
    MergeConflict,
    MergeLimit,
    AgentConflict,
    NameConflict,
    Changed,
    Timeout,
    Interrupted,
    Packages,
    Docker,
    Firewall,
    Access,
    Restored,
    Unknown,
    Agent,
    Internal,
}

pub type Outcome<T> = std::result::Result<T, Problem>;

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        use Problem::*;
        let status = match self {
            Disabled => StatusCode::SERVICE_UNAVAILABLE,
            Owner => StatusCode::FORBIDDEN,
            Busy => StatusCode::TOO_MANY_REQUESTS,
            Expired => StatusCode::GONE,
            HostChanged | Changed | AgentConflict | NameConflict => StatusCode::CONFLICT,
            Internal => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, Json(json!({"error":self}))).into_response()
    }
}
impl From<sqlx::Error> for Problem {
    fn from(e: sqlx::Error) -> Self {
        if matches!(&e, sqlx::Error::Database(d) if d.is_unique_violation()) {
            Self::Busy
        } else {
            Self::Internal
        }
    }
}
impl From<serde_json::Error> for Problem {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub ip: IpAddr,
    pub port: u16,
    pub user: String,
}

impl Target {
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::new(self.ip, self.port)
    }
    pub fn validate(&self) -> Outcome<()> {
        let name = self.user.as_bytes();
        if self.port == 0
            || name.is_empty()
            || name.len() > 32
            || !matches!(name[0], b'a'..=b'z' | b'_')
            || !name
                .iter()
                .all(|v| matches!(v, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
            || !public(self.ip)
        {
            return Err(Problem::Invalid);
        }
        Ok(())
    }
}

// Only literal global unicast targets. In particular, no DNS or v4-in-v6 aliases.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => !matches!(
            v.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
                | [168, 63, 129, 16]
        ),
        IpAddr::V6(v) => {
            let [a, b, ..] = v.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xff)
                )
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Access {
    pub method: Method,
    pub secret: Zeroizing<String>,
    #[serde(default)]
    pub sudo_password: Zeroizing<String>,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Password,
    Key,
}

impl Access {
    pub fn validate(&self) -> Outcome<()> {
        if self.secret.is_empty()
            || self.secret.len() > 16_384
            || (self.method == Method::Password && self.secret.len() > 1024)
            || self.secret.contains('\0')
            || self.sudo_password.len() > 512
            || self.sudo_password.contains(['\n', '\r', '\0'])
        {
            return Err(Problem::Invalid);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Tcp,
    Udp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub port: u16,
    pub protocol: Transport,
    pub source: String,
}

impl Rule {
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        if self.port != other.port || self.protocol != other.protocol {
            return false;
        }
        if self.source == "any" || other.source == "any" {
            return true;
        }
        let network = |s: &str| -> Option<(IpAddr, u32)> {
            if let Some((ip, mask)) = s.split_once('/') {
                Some((ip.parse().ok()?, mask.parse().ok()?))
            } else {
                Some((s.parse().ok()?, 128))
            }
        };
        match (network(&self.source), network(&other.source)) {
            (Some((IpAddr::V4(a), m)), Some((IpAddr::V4(b), n))) => {
                (a.to_bits() ^ b.to_bits()).leading_zeros() >= m.min(n).min(32)
            }
            (Some((IpAddr::V6(a), m)), Some((IpAddr::V6(b), n))) => {
                (a.to_bits() ^ b.to_bits()).leading_zeros() >= m.min(n)
            }
            _ => false,
        }
    }
    pub(super) fn valid(&self) -> bool {
        if self.port == 0 || (self.protocol == Transport::Tcp && matches!(self.port, 2375 | 2376)) {
            return false;
        }
        if self.source == "any" {
            return true;
        }
        let (addr, prefix) = self
            .source
            .split_once('/')
            .map_or((self.source.as_str(), None), |(ip, mask)| (ip, Some(mask)));
        let Ok(ip) = addr.parse::<IpAddr>() else {
            return false;
        };
        if ip.is_unspecified()
            || ip.is_multicast()
            || ip.to_canonical() != ip
            || ip.is_ipv6() && addr.contains('.')
        {
            return false;
        }
        if let Some(size) = prefix {
            let Ok(n) = size.parse::<u32>() else {
                return false;
            };
            if size != n.to_string() || n == 0 {
                return false;
            }
            match ip {
                IpAddr::V4(a) => n <= 32 && a.to_bits().trailing_zeros() >= 32 - n,
                IpAddr::V6(a) => n <= 128 && a.to_bits().trailing_zeros() >= 128 - n,
            }
        } else {
            true
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Profile {
    pub updates: bool,
    pub docker: bool,
    pub firewall: bool,
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub disable_password: bool,
    #[serde(default)]
    pub disable_root: bool,
}

impl Profile {
    pub fn harden(&self) -> bool {
        self.disable_password || self.disable_root
    }
    pub fn validate(&self, target: &Target, method: Method) -> Outcome<()> {
        if self.harden() && (method != Method::Key || target.user == "root") {
            return Err(Problem::Invalid);
        }
        self.validate_rules()
    }
    pub(super) fn validate_rules(&self) -> Outcome<()> {
        if self.rules.len() > 32 || !self.firewall && !self.rules.is_empty() {
            return Err(Problem::Invalid);
        }
        for (i, r) in self.rules.iter().enumerate() {
            if !r.valid() || self.rules[..i].iter().any(|prev| r.overlaps(prev)) {
                return Err(Problem::Invalid);
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    name: String,
    profile: Profile,
}

pub fn valid_templates(data: &serde_json::Value) -> bool {
    let Ok(entries) = serde_json::from_value::<Vec<Template>>(data.clone()) else {
        return false;
    };
    entries.len() <= 12
        && entries.iter().enumerate().all(|(i, e)| {
            !e.name.trim().is_empty()
                && e.name.chars().count() <= 40
                && !e.profile.harden()
                && e.profile.validate_rules().is_ok()
                && !entries[..i].iter().any(|prev| prev.name == e.name)
        })
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub protocol: Transport,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub release: String,
    pub arch: String,
    pub ssh_port: u16,
    #[serde(default)]
    pub ssh_conflict: bool,
    #[serde(default)]
    pub password_disabled: bool,
    #[serde(default)]
    pub root_disabled: bool,
    pub updates_enabled: bool,
    #[serde(default)]
    pub update_conflict: bool,
    #[serde(default)]
    pub listeners: Vec<Listener>,
    pub reboot: bool,
    pub ufw: bool,
    pub rules: Vec<Rule>,
    pub docker: String,
    pub compose: String,
    pub published: Vec<u16>,
    pub docker_guard: bool,
    pub firewall_conflict: bool,
    #[serde(default, skip_serializing_if = "Audit::empty")]
    pub firewall_audit: Audit,
    pub package_conflict: bool,
    pub network_conflict: bool,
    pub agent: bool,
}
impl Facts {
    pub fn validate(&self) -> Outcome<()> {
        if !matches!(self.release.as_str(), "22.04" | "24.04")
            || !matches!(self.arch.as_str(), "amd64" | "arm64")
            || self.ssh_port == 0
            || !self.firewall_audit.valid()
            || self.rules.len() > 32
            || self.rules.iter().any(|r| !r.valid())
            || self.published.len() > 128
            || self.listeners.len() > 128
            || self.listeners.iter().any(|entry| entry.port == 0)
            || [&self.docker, &self.compose].iter().any(|s| {
                s.len() > 64
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-+~:_".contains(&b))
            })
        {
            return Err(Problem::Unsupported);
        }
        Ok(())
    }
    pub fn issues(&self, profile: &Profile) -> Vec<Problem> {
        let mut issues = vec![];
        if profile.updates && self.update_conflict {
            issues.push(Problem::UpdateConflict);
        }
        if profile.harden() && self.ssh_conflict {
            issues.push(Problem::SshConflict);
        }
        if profile.docker && self.package_conflict {
            issues.push(Problem::PackageConflict)
        }
        if profile.docker
            && self.docker.is_empty()
            && (self.ufw || self.firewall_conflict)
            && !profile.firewall
        {
            issues.push(Problem::NetworkConflict);
        }
        if profile.firewall {
            if self.firewall_conflict {
                issues.push(Problem::FirewallConflict)
            }
            if self.network_conflict {
                issues.push(Problem::NetworkConflict)
            }
            if profile
                .rules
                .iter()
                .any(|r| r.port == self.ssh_port && r.protocol == Transport::Tcp)
            {
                issues.push(Problem::PortConflict);
            }
        }
        issues
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub facts: Facts,
    pub pending: bool,
    // Never include these server proofs in browser responses or job history.
    pub state_hash: String,
    pub firewall_hash: String,
    pub access_hash: String,
    pub agent_hash: String,
}

impl Inspection {
    pub fn fits_plan(&self, baseline: &Self) -> bool {
        // An ephemeral UDP socket seen during boot can close before approval.
        // A new port, however, can change which services the proposal affects.
        let mut previous = baseline.clone();
        previous
            .facts
            .listeners
            .retain(|p| self.facts.listeners.contains(p));
        self == &previous
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Check,
    Updates,
    Docker,
    Firewall,
    Hardening,
    Verify,
    Agent,
    Finish,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub target: Target,
    pub fingerprint: String,
    pub server_id: Option<String>,
    pub info: Info,
    pub profile: Profile,
    pub facts: Facts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firewall_mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    pub issues: Vec<Problem>,
    pub steps: Vec<Step>,
    pub expires_at: i64,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Restoring,
    Done,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub plan: Plan,
    pub status: Status,
    pub current: Step,
    pub completed: Vec<Step>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub durations: BTreeMap<Step, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reboot_required: Option<bool>,
    pub problem: Option<Problem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<Problem>,
    pub started: i64,
    pub updated: i64,
    pub restore_by: Option<i64>,
    pub result: Option<Facts>,
}

pub fn steps(profile: &Profile, facts: &Facts) -> Vec<Step> {
    let mut result = vec![Step::Check];
    if profile.updates {
        result.push(Step::Updates)
    }
    if profile.docker && (facts.docker.is_empty() || facts.compose.is_empty()) {
        result.push(Step::Docker)
    }
    if profile.firewall {
        result.push(Step::Firewall)
    }
    if profile.harden() {
        result.push(Step::Hardening)
    }
    if profile.firewall || profile.harden() {
        result.push(Step::Verify)
    }
    if !facts.agent {
        result.push(Step::Agent)
    }
    result.push(Step::Finish);
    result
}
