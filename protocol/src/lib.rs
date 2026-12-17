use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    pub ip: String,
    pub connections: u64,
    pub errors: u64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Drive {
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
/// Time is measured by Core. Capacity in GB, rates in MB/s, counters in bytes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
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
impl Report {
    pub fn valid(&self) -> bool {
        self.cores > 0
            && self.ram > 0.0
            && self.capacity >= 0.0
            && self.uptime < i64::MAX as u64
            && self.interfaces.len() <= 256
            && self.drives.len() <= 256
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
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
            && !self.system.hostname.is_empty()
    }
}
