use super::*;
use crate::{outbound, Result, BAD};
use reqwest::Url;
use std::net::IpAddr;

fn minute() -> i64 {
    60
}
fn timeout() -> i64 {
    10000
}
fn one() -> i64 {
    1
}
fn yes() -> bool {
    true
}
fn thresholds() -> Vec<i64> {
    vec![30, 14, 7, 3, 1]
}
fn codes() -> Vec<u16> {
    vec![200]
}
fn method() -> String {
    "GET".into()
}
fn record() -> String {
    "A".into()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Config {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default = "minute")]
    pub interval: i64,
    #[serde(default = "timeout")]
    pub timeout_ms: i64,
    #[serde(default = "one")]
    pub failures: i64,
    #[serde(default = "one")]
    pub successes: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub maintenance: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "method")]
    pub method: String,
    #[serde(default = "codes")]
    pub codes: Vec<u16>,
    #[serde(default)]
    pub redirects: u8,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub json_field: String,
    #[serde(default)]
    pub json_value: String,
    #[serde(default)]
    pub slow_ms: i64,
    #[serde(default = "record")]
    pub dns_type: String,
    #[serde(default)]
    pub expected: Vec<String>,
    #[serde(default)]
    pub grace: i64,
    #[serde(default = "thresholds")]
    pub thresholds: Vec<i64>,
}

fn domain(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        && ![".localhost", ".local", ".internal", ".home.arpa"]
            .iter()
            .any(|suffix| host.to_ascii_lowercase().ends_with(suffix))
}
fn valid_host(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => outbound::public(ip),
        Err(_) => domain(host),
    }
}
pub(super) fn valid_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(valid_host)
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && url.port() != Some(0)
        && url.as_str().len() <= 2048
}
fn short(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= limit
        && !value.chars().any(char::is_control)
}
impl Config {
    pub fn delay(&self) -> i64 {
        (self.interval
            + if self.kind == "heartbeat" {
                self.grace
            } else {
                0
            })
            * 1000
    }
    pub fn due(&self, at: i64) -> Option<i64> {
        self.enabled.then_some(if self.kind == "heartbeat" {
            at + self.delay()
        } else {
            at
        })
    }
    pub fn validate(&mut self) -> Result<()> {
        self.name = self.name.trim().to_owned();
        self.address = self.address.trim().to_owned();
        self.server_id = self.server_id.take().filter(|s| !s.is_empty());
        self.rule_id = self.rule_id.take().filter(|s| !s.is_empty());
        let target = match self.kind.as_str() {
            "http" | "https" => Url::parse(&self.address)
                .is_ok_and(|url| url.scheme() == self.kind && valid_url(&url)),
            "heartbeat" => self.address.is_empty(),
            "tcp" => self.port.is_some() && valid_host(&self.address),
            "tls" => valid_host(&self.address),
            "icmp" => {
                probe::ping_supported() && valid_host(&self.address) && !self.address.contains(':')
            }
            "dns" => domain(&self.address) && self.address.parse::<IpAddr>().is_err(),
            _ => false,
        };
        if !target
            || !short(&self.name, 100)
            || !matches!(self.interval, 30 | 60 | 120 | 300 | 600 | 900 | 1800 | 3600)
            || !(500..=20000).contains(&self.timeout_ms)
            || !(0..=self.timeout_ms).contains(&self.slow_ms)
            || self.port == Some(0)
            || !(1..=10).contains(&self.failures)
            || !(1..=10).contains(&self.successes)
            || self.description.chars().count() > 1000
            || self.tags.len() > 32
            || !self.tags.iter().all(|t| short(t, 64))
            || self
                .server_id
                .iter()
                .chain(self.rule_id.iter())
                .any(|s| !short(s, 128))
            || !matches!(self.method.as_str(), "GET" | "HEAD")
            || self.redirects > 5
            || self.codes.is_empty()
            || self.codes.len() > 32
            || !self.codes.iter().all(|v| (100..=599).contains(v))
            || self.text.chars().count() > 256
            || self.json_field.chars().count() > 128
            || self.json_value.chars().count() > 256
            || (!self.json_value.is_empty() && self.json_field.is_empty())
            || (self.method == "HEAD" && (!self.text.is_empty() || !self.json_field.is_empty()))
            || !(0..=86400).contains(&self.grace)
            || !matches!(
                self.dns_type.as_str(),
                "A" | "AAAA" | "CNAME" | "NS" | "TXT" | "MX"
            )
            || self.expected.len() > 16
            || !self.expected.iter().all(|t| short(t, 256))
            || self.thresholds.len() > 16
            || !self.thresholds.iter().all(|t| (1..=3650).contains(t))
        {
            return Err(BAD);
        }
        self.thresholds.sort_unstable_by(|a, b| b.cmp(a));
        self.thresholds.dedup();
        Ok(())
    }
}
