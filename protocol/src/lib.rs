mod services;
pub use services::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PROTOCOL: u32 = 2;
pub const MAX_BATCH: usize = 32;
pub const BODY_LIMIT: usize = 128 * 1024;
pub const RETENTION_MS: i64 = 86_400_000;

#[derive(Debug, Serialize, Deserialize)]
pub struct Batch {
    pub samples: Vec<Report>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Compatibility {
    pub protocol: u32,
    pub version: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_index: Option<u32>,
    pub name: String,
    pub ip: String,
    pub connections: u64,
    pub errors: u64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inodes_total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inodes_used: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inodes_free: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub io_available: Option<bool>,
    pub name: String,
    pub mount: String,
    pub fs: String,
    pub capacity: f64,
    pub used: f64,
    pub read: f64,
    pub write: f64,
    pub iops: u64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct System {
    pub hostname: String,
    pub kernel: String,
    pub virtualization: String,
    pub swap: f64,
    pub agent: String,
    pub zone: String,
}
/// Unix milliseconds at collection, or Core receipt time for legacy agents. Capacity in GB, rates in MB/s, counters in bytes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<ServiceSample>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, f64>,
    pub os: String,
    pub arch: String,
    pub model: String,
    pub cores: u32,
    pub frequency: f64,
    pub ram: f64,
    pub capacity: f64,
    pub ip: String,
    pub uptime: u64,
    pub cpu: f64,
    pub memory: f64,
    pub disk: f64,
    pub load: f64,
    pub swap: f64,
    pub read: f64,
    pub write: f64,
    pub rx: f64,
    pub tx: f64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub system: System,
    pub interfaces: Vec<Interface>,
    pub drives: Vec<Drive>,
}
fn nonnegative(v: f64) -> bool {
    v.is_finite() && v >= 0.0
}

impl Drive {
    fn valid(&self) -> bool {
        !self.mount.is_empty()
            && [self.capacity, self.used, self.read, self.write]
                .into_iter()
                .all(nonnegative)
            && self.used <= self.capacity
            && self.inodes_total.is_none_or(|total| {
                self.inodes_used.is_none_or(|used| used <= total)
                    && self.inodes_free.is_none_or(|free| free <= total)
                    && self
                        .inodes_used
                        .zip(self.inodes_free)
                        .is_none_or(|(used, free)| used.checked_add(free) == Some(total))
            })
    }
}

impl Report {
    pub fn valid(&self) -> bool {
        self.services.as_ref().is_none_or(|items| {
            self.protocol == Some(PROTOCOL)
                && valid_units(items.iter().map(|item| item.unit.as_str()))
                && items.iter().all(ServiceSample::valid)
        }) && self.cores > 0
            && self.ram.is_finite()
            && self.ram > 0.0
            && nonnegative(self.capacity)
            && self.uptime < i64::MAX as u64
            && self.interfaces.len() <= 256
            && self.drives.len() <= 256
            && self.drives.iter().all(Drive::valid)
            && self.interfaces.iter().all(|i| {
                !i.name.is_empty()
                    && i.rx.is_none_or(nonnegative)
                    && i.tx.is_none_or(nonnegative)
                    && i.if_index != Some(0)
            })
            && [self.cpu, self.memory, self.disk, self.swap]
                .iter()
                .all(|v| (0.0..=100.0).contains(v))
            && [
                self.rx,
                self.tx,
                self.read,
                self.write,
                self.load,
                self.frequency,
            ]
            .into_iter()
            .all(nonnegative)
            && !self.system.hostname.is_empty()
    }
}
