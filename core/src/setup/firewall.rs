//! The server computes all three outcomes from the same SSH inspection.
//! The browser can select an outcome, but cannot change its rules at apply time.
use super::model::*;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Preserve,
    Merge,
    Replace,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    ExistingUfw,
    InactiveRules,
    PolicyChanged,
    DefaultsChanged,
    SshChanged,
    SshRestricted,
    HookChanged,
    KernelChanged,
    Firewalld,
    Nftables,
    NftTables,
    Ipv6Off,
    InputChain,
    CustomUfw,
    Incomplete,
    InvalidPolicy,
    Unreadable,
    DockerPublished,
    DockerNetwork,
}

// Only structured firewall fields cross the SSH boundary. In particular, no
// comments, application names, command output or interface names are retained.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub family: u8,
    pub action: String,
    pub protocol: String,
    pub ports: String,
    pub source: String,
    pub destination: String,
    pub direction: String,
    pub scoped: bool,
    pub kernel: bool,
}

impl Entry {
    fn valid(&self) -> bool {
        let address = |s: &str| {
            if s == "any" {
                return true;
            }
            let rule = Rule {
                port: 1,
                protocol: Transport::Udp,
                source: s.into(),
            };
            let ip = s.split('/').next().unwrap_or_default().parse::<IpAddr>();
            rule.valid() && ip.is_ok_and(|a| a.is_ipv4() == (self.family == 4))
        };
        matches!(self.family, 4 | 6)
            && matches!(
                self.action.as_str(),
                "allow" | "deny" | "reject" | "limit" | "other"
            )
            && matches!(self.protocol.as_str(), "tcp" | "udp" | "any" | "other")
            && matches!(self.direction.as_str(), "in" | "out" | "route")
            && address(&self.source)
            && address(&self.destination)
            && self.ports.len() <= 90
            && (self.ports == "any"
                || self.ports.split(',').all(|s| {
                    let (a, b) = s.split_once(':').unwrap_or((s, s));
                    matches!((a.parse::<u16>(), b.parse::<u16>()), (Ok(a),Ok(b)) if a>0 && a<=b)
                }))
    }

    fn includes(&self, port: u16) -> bool {
        self.ports == "any"
            || self.ports.split(',').any(|s| {
                let (a, b) = s.split_once(':').unwrap_or((s, s));
                a.parse::<u16>().is_ok_and(|a| a <= port)
                    && b.parse::<u16>().is_ok_and(|b| port <= b)
            })
    }

    fn same_source(&self, rule: &Rule) -> bool {
        if self.source == rule.source {
            return true;
        }
        let parse = |s: &str| {
            let (addr, bits) = s
                .split_once('/')
                .map_or((s, None), |(ip, mask)| (ip, Some(mask)));
            let ip = addr.parse::<IpAddr>().ok()?;
            let bits = bits.map_or(Some(if ip.is_ipv4() { 32 } else { 128 }), |s| {
                s.parse::<u32>().ok()
            })?;
            Some((ip, bits))
        };
        parse(&self.source).is_some_and(|a| Some(a) == parse(&rule.source))
    }

    fn overlaps(&self, rule: &Rule) -> bool {
        self.direction == "in"
            && self.includes(rule.port)
            && matches!(
                (self.protocol.as_str(), rule.protocol),
                ("any" | "other", _) | ("tcp", Transport::Tcp) | ("udp", Transport::Udp)
            )
            && (rule.source == "any" || rule.source.contains(':') == (self.family == 6))
            && Rule {
                source: self.source.clone(),
                ..rule.clone()
            }
            .overlaps(rule)
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Audit {
    pub entries: Vec<Entry>,
    pub reasons: Vec<Reason>,
    pub inherited: bool,
}

impl Audit {
    pub fn empty(&self) -> bool {
        self.entries.is_empty() && self.reasons.is_empty() && !self.inherited
    }
    pub fn valid(&self) -> bool {
        self.entries.len() <= 96
            && self.reasons.len() <= 24
            && self.entries.iter().all(Entry::valid)
    }
    fn compatible(&self, mode: Mode) -> bool {
        use Reason::*;
        self.reasons.iter().all(|r| match r {
            ExistingUfw | InactiveRules | PolicyChanged | SshChanged => true,
            DefaultsChanged | SshRestricted => mode == Mode::Replace,
            _ => false,
        })
    }

    // A merge must not widen a narrow permission, bypass a deny or remove
    // limits. A fully matching plain permission can be reused as-is.
    fn conflicts(&self, rules: &[Rule]) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, e)| {
                rules
                    .iter()
                    .any(|r| {
                        e.overlaps(r)
                            && (e.action != "allow"
                                || e.scoped
                                || e.destination != "any"
                                || !e.same_source(r)
                                || e.protocol == "other")
                    })
                    .then_some(index)
            })
            .collect()
    }

    fn merged_size(&self, rules: &[Rule], facts: &Facts) -> usize {
        let mut size = self.entries.len();
        if !facts.ufw
            && !self.entries.iter().any(|e| {
                e.overlaps(&Rule {
                    port: facts.ssh_port,
                    protocol: Transport::Tcp,
                    source: "any".into(),
                })
            })
        {
            size += 2;
        }
        for family in [4, 6] {
            size += rules
                .iter()
                .filter(|r| {
                    (r.source == "any" || r.source.contains(':') == (family == 6))
                        && !self
                            .entries
                            .iter()
                            .any(|e| e.family == family && e.overlaps(r))
                })
                .count();
        }
        size
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub mode: Mode,
    pub rules: Vec<Rule>,
    pub issues: Vec<Problem>,
    pub conflicts: Vec<usize>,
    pub steps: Vec<Step>,
}

impl Choice {
    pub fn new(mode: Mode, facts: &Facts, profile: &Profile, extra: &[Problem]) -> Self {
        let mut effective = profile.clone();
        if mode == Mode::Preserve {
            effective.firewall = false;
            effective.rules.clear();
        }
        let audit = &facts.firewall_audit;
        let mut issues = facts.issues(&effective);
        let mut conflicts = Vec::new();
        if effective.firewall {
            if !audit.reasons.is_empty() && audit.compatible(mode) {
                issues.retain(|i| *i != Problem::FirewallConflict);
            }
            if mode == Mode::Merge {
                if !facts.firewall_conflict {
                    for rule in &facts.rules {
                        if !effective.rules.contains(rule) {
                            effective.rules.push(rule.clone());
                        }
                    }
                }
                conflicts = audit.conflicts(&effective.rules);
                if effective.rules.len() > 32 || audit.merged_size(&effective.rules, facts) > 96 {
                    issues.push(Problem::MergeLimit);
                } else if !conflicts.is_empty() || effective.validate_rules().is_err() {
                    issues.push(Problem::MergeConflict);
                }
            }
        }
        issues.extend_from_slice(extra);
        Self {
            mode,
            steps: steps(&effective, facts),
            rules: effective.rules,
            conflicts,
            issues,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approval {
    pub mode: Mode,
    #[serde(default)]
    pub confirm_replace: bool,
}

impl Plan {
    pub fn approve(&mut self, approval: Option<Approval>) -> Outcome<()> {
        let Some(approval) = approval else {
            // Legacy clients have no way to show the inventory or approve replacement.
            if !self.issues.is_empty()
                || self.facts.firewall_conflict && self.choices.len() > 1
                || self.firewall_mode == Some(Mode::Replace)
            {
                return Err(Problem::Invalid);
            }
            self.choices.clear();
            return Ok(());
        };
        if (approval.mode == Mode::Replace) != approval.confirm_replace {
            return Err(Problem::Invalid);
        }
        let choice = std::mem::take(&mut self.choices)
            .into_iter()
            .find(|c| c.mode == approval.mode)
            .ok_or(Problem::Invalid)?;
        if let Some(issue) = choice.issues.first() {
            return Err(*issue);
        }
        self.select(&choice);
        Ok(())
    }

    pub fn select(&mut self, choice: &Choice) {
        self.firewall_mode = Some(choice.mode);
        self.profile.firewall = choice.mode != Mode::Preserve;
        self.profile.rules.clone_from(&choice.rules);
        self.issues.clone_from(&choice.issues);
        self.steps.clone_from(&choice.steps);
    }
}
