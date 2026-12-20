//! Optional extension of protocol 2. Both sides validate the complete selection.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const SERVICES_HEADER: &str = "x-engicloud-services";
pub const MAX_SERVICES: usize = 32;

pub fn valid_unit(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".service") else {
        return false;
    };
    let valid_part = |part: &str| {
        part.as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_:.-".contains(&c))
    };
    name.len() <= 128
        && !name.contains("..")
        && stem.split_once('@').map_or_else(
            || valid_part(stem),
            |(unit, instance)| valid_part(unit) && valid_part(instance),
        )
}

pub fn valid_units<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    names
        .into_iter()
        .all(|name| seen.len() < MAX_SERVICES && valid_unit(name) && seen.insert(name))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActiveState {
    Active,
    Inactive,
    Failed,
    Activating,
    Deactivating,
    Reloading,
    #[default]
    Unknown,
    NotInstalled,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceReason {
    Permission,
    Systemd,
    Timeout,
    Unavailable,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServiceSample {
    pub unit: String,
    pub active_state: ActiveState,
    pub description: Option<String>,
    pub sub_state: Option<String>,
    pub enabled: Option<bool>,
    pub started_at: Option<i64>,
    pub uptime_ms: Option<i64>,
    pub exit_code: Option<u8>,
    pub ram_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub reason: Option<ServiceReason>,
    // Boot-relative start time identifies a new invocation despite wall clock changes.
    pub start_usec: Option<i64>,
    pub n_restarts: Option<u32>,
}

impl ServiceSample {
    pub fn valid(&self) -> bool {
        valid_unit(&self.unit)
            && self
                .description
                .as_ref()
                .is_none_or(|s| s.len() <= 256 && !s.contains(char::is_control))
            && self.sub_state.as_ref().is_none_or(|s| {
                !s.is_empty()
                    && s.len() <= 64
                    && s.bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
            && self.ram_bytes.is_none_or(|n| n < (1 << 53))
            && self
                .cpu_percent
                .is_none_or(|x| (0.0..=10_000_000.).contains(&x))
            && self
                .uptime_ms
                .is_none_or(|n| (0..=1_000_000_000_000).contains(&n))
            && self
                .start_usec
                .is_none_or(|n| (1..=1_000_000_000_000_000).contains(&n))
            && self
                .started_at
                .is_none_or(|n| (0..=253_402_300_799_999).contains(&n))
            && (self.reason.is_none()
                || matches!(
                    self.active_state,
                    ActiveState::Unsupported | ActiveState::Unknown
                ))
    }
}

#[test]
fn strict_unit_names_and_bounded_selection() {
    for unit in [
        "nginx.service",
        "custom_1:db-dev.service",
        "postgresql@14-main.service",
    ] {
        assert!(valid_unit(unit));
    }
    for unit in [
        "",
        "a",
        ".service",
        "-a.service",
        "*.service",
        "x.timer",
        "x@.service",
        "a@b@c.service",
        "x..service.service",
        "x.service\n",
        "a,b.service",
        "x;id.service",
        "a\\x20b.service",
        "/tmp/y.service",
        "a b.service",
        "a/../b.service",
    ] {
        assert!(!valid_unit(unit), "{unit}");
    }
    assert!(!valid_unit(&format!("{}.service", "a".repeat(121))));
    assert!(!valid_units(["a.service", "a.service"].into_iter()));
    let names: Vec<_> = (0..=MAX_SERVICES).map(|i| format!("{i}.service")).collect();
    assert!(!valid_units(names.iter().map(String::as_str)));
}
