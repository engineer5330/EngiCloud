//! Read-only systemd properties. Selection comes only from a live HTTPS ACK.
//! The subprocess has no inherited credentials, shell, pager or interactive prompt.
use engicloud_protocol::{
    valid_units, ActiveState, Report, ServiceReason as Reason, ServiceSample,
};
use nix::{
    fcntl::{fcntl, FcntlArg, OFlag},
    sys::time::TimeValLike,
    time::{clock_gettime, ClockId},
};
use std::{
    collections::HashMap,
    io::{self, Read},
    os::fd::AsFd,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const PROPERTIES: &str = "Id,Names,LoadState,Description,ActiveState,SubState,UnitFileState,ExecMainStartTimestampMonotonic,ActiveEnterTimestampMonotonic,ExecMainCode,ExecMainStatus,NRestarts,MemoryCurrent,CPUUsageNSec";
const TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(super) struct Watch {
    units: Vec<String>,
    cpu: HashMap<String, Cpu>,
}

struct Cpu {
    start: i64,
    at: i64,
    nsec: u64,
}

impl Watch {
    pub(super) fn select(&mut self, header: Option<&str>) {
        let names: Vec<_> = header.unwrap_or_default().split(',').collect();
        self.units = if valid_units(names.iter().copied()) {
            names.into_iter().map(str::to_owned).collect()
        } else {
            Vec::new()
        };
        self.cpu.retain(|unit, _| self.units.contains(unit));
    }

    pub(super) fn attach(&mut self, packet: &mut super::Packet) {
        if self.units.is_empty() {
            return;
        }
        let Ok(mut report) = serde_json::from_slice::<Report>(&packet.body) else {
            return;
        };
        let result = run_show(&mut command(&self.units), TIMEOUT);
        let mono = clock_gettime(ClockId::CLOCK_MONOTONIC)
            .ok()
            .map(|t| t.num_microseconds());
        report.services = Some(self.parse(result, mono, crate::now()));
        // Host counters already queued must not be discarded to accommodate a new extension.
        if let Ok(body) = serde_json::to_vec(&report) {
            if body.len() <= engicloud_protocol::BODY_LIMIT {
                packet.body = body;
            }
        }
    }

    fn parse(
        &mut self,
        output: Result<String, Reason>,
        mono: Option<i64>,
        now: i64,
    ) -> Vec<ServiceSample> {
        let mut cpu = std::mem::take(&mut self.cpu);
        let blocks = output
            .as_deref()
            .unwrap_or_default()
            .split("\n\n")
            .map(|block| {
                block
                    .lines()
                    .filter_map(|line| line.split_once('='))
                    .collect::<HashMap<_, _>>()
            })
            .collect::<Vec<_>>();
        self.units
            .iter()
            .map(|unit| {
                let unavailable = |reason| ServiceSample {
                    unit: unit.clone(),
                    active_state: if matches!(reason, Reason::Permission | Reason::Systemd) {
                        ActiveState::Unsupported
                    } else {
                        ActiveState::Unknown
                    },
                    reason: Some(reason),
                    ..Default::default()
                };
                // Unit aliases may share an Id. Never assign a partial response by position.
                let Some(props) = blocks.iter().find(|p| {
                    p.get("Id").is_some_and(|id| *id == unit)
                        || p.get("Names")
                            .is_some_and(|s| s.split_ascii_whitespace().any(|name| name == unit))
                }) else {
                    return unavailable(
                        output
                            .as_ref()
                            .err()
                            .copied()
                            .unwrap_or(Reason::Unavailable),
                    );
                };
                let mut sample = properties(unit, props, mono, now);
                if let (Some(at), Some(start), Some(nsec)) =
                    (mono, sample.start_usec, counter(props, "CPUUsageNSec"))
                {
                    if let Some(old) = cpu
                        .remove(unit)
                        .filter(|old| old.start == start && at > old.at)
                    {
                        sample.cpu_percent = nsec
                            .checked_sub(old.nsec)
                            .map(|delta| delta as f64 / ((at - old.at) as f64 * 10.))
                            .filter(|x| *x <= 10_000_000.);
                    }
                    self.cpu.insert(unit.clone(), Cpu { at, start, nsec });
                }
                if sample.valid() {
                    sample
                } else {
                    unavailable(Reason::Unavailable)
                }
            })
            .collect()
    }
}

fn counter(props: &HashMap<&str, &str>, name: &str) -> Option<u64> {
    props
        .get(name)?
        .parse::<u64>()
        .ok()
        .filter(|v| *v != u64::MAX)
}

fn properties(
    unit: &str,
    props: &HashMap<&str, &str>,
    mono: Option<i64>,
    now: i64,
) -> ServiceSample {
    let prop = |name: &str| props.get(name).copied().unwrap_or_default();
    let active_state = match (prop("LoadState"), prop("ActiveState")) {
        ("not-found", _) => ActiveState::NotInstalled,
        ("", _) => ActiveState::Unknown,
        (_, "active") => ActiveState::Active,
        (_, "inactive") => ActiveState::Inactive,
        (_, "failed") => ActiveState::Failed,
        (_, "activating") => ActiveState::Activating,
        (_, "deactivating") => ActiveState::Deactivating,
        (_, "reloading" | "refreshing") => ActiveState::Reloading,
        _ => ActiveState::Unknown,
    };
    let mut sample = ServiceSample {
        unit: unit.into(),
        active_state,
        ..Default::default()
    };
    if active_state == ActiveState::Unknown {
        sample.reason = Some(Reason::Unavailable);
        return sample;
    }
    if active_state == ActiveState::NotInstalled {
        return sample;
    }
    let description = prop("Description")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    let mut end = description.len().min(256);
    while !description.is_char_boundary(end) {
        end -= 1;
    }
    sample.description = (end > 0).then(|| description[..end].to_owned());
    sample.sub_state = (!prop("SubState").is_empty()).then(|| prop("SubState").to_owned());
    sample.enabled = match prop("UnitFileState") {
        "enabled" | "enabled-runtime" => Some(true),
        "disabled" | "masked" | "masked-runtime" => Some(false),
        _ => None,
    };
    let start = |name: &str| {
        prop(name)
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0 && Some(*n) <= mono)
    };
    sample.start_usec =
        start("ExecMainStartTimestampMonotonic").or_else(|| start("ActiveEnterTimestampMonotonic"));
    if matches!(active_state, ActiveState::Active | ActiveState::Reloading) {
        sample.uptime_ms = mono
            .zip(sample.start_usec)
            .map(|(at, start)| (at - start) / 1000);
        sample.started_at = sample
            .uptime_ms
            .and_then(|elapsed| now.checked_sub(elapsed));
    }
    if prop("ExecMainCode") == "1" {
        sample.exit_code = prop("ExecMainStatus").parse().ok();
    }
    sample.n_restarts = prop("NRestarts").parse().ok();
    sample.ram_bytes = counter(props, "MemoryCurrent").filter(|n| *n < (1 << 53));
    sample
}

fn command(units: &[String]) -> Command {
    let mut command = Command::new("/usr/bin/systemctl");
    command
        .env_clear()
        .env("LC_ALL", "C")
        .args([
            "--system",
            "--no-pager",
            "--no-ask-password",
            "show",
            "--all",
            "--property",
            PROPERTIES,
            "--",
        ])
        .args(units);
    command
}

fn drain(pipe: &mut (impl Read + AsFd), bytes: &mut Vec<u8>, limit: usize) -> Result<(), Reason> {
    let mut buf = [0; 4096];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) if bytes.len() + n <= limit => bytes.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            _ => return Err(Reason::Unavailable),
        }
    }
}

fn run_show(command: &mut Command, timeout: Duration) -> Result<String, Reason> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => Reason::Permission,
            io::ErrorKind::NotFound => Reason::Systemd,
            _ => Reason::Unavailable,
        })?;
    let mut read = || -> Result<String, Reason> {
        let mut stdout = child.stdout.take().ok_or(Reason::Unavailable)?;
        let mut stderr = child.stderr.take().ok_or(Reason::Unavailable)?;
        let mut out = Vec::new();
        let mut err = Vec::new();
        for fd in [stdout.as_fd(), stderr.as_fd()] {
            fcntl(fd, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)).map_err(|_| Reason::Unavailable)?;
        }
        loop {
            let done = child.try_wait().map_err(|_| Reason::Unavailable)?.is_some();
            drain(&mut stdout, &mut out, 64 * 1024)?;
            drain(&mut stderr, &mut err, 8192)?;
            if done {
                break;
            }
            if Instant::now() >= deadline {
                return Err(Reason::Timeout);
            }
            thread::sleep(Duration::from_millis(10));
        }
        if out.is_empty() {
            let error = String::from_utf8_lossy(&err).to_ascii_lowercase();
            return Err(
                if error.contains("denied") || error.contains("not permitted") {
                    Reason::Permission
                } else if error.contains("not been booted") || error.contains("connect to bus") {
                    Reason::Systemd
                } else {
                    Reason::Unavailable
                },
            );
        }
        String::from_utf8(out).map_err(|_| Reason::Unavailable)
    };
    let result = read();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ActiveState::*;

    #[test]
    fn restricts_arguments_and_maps_aliases_missing_properties_and_counters() {
        let mut watch = Watch::default();
        for header in [
            "x.service,-p.service",
            "*.service",
            "a.service,a.service",
            "a.service\n",
            "a.service,",
        ] {
            watch.select(Some(header));
            assert!(watch.units.is_empty());
        }
        watch.select(Some("ssh.service,absent.service,other.service"));
        let cmd = command(&watch.units);
        assert_eq!(cmd.get_program(), "/usr/bin/systemctl");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args[3], "show");
        assert_eq!(args[7], "--");
        assert!(!PROPERTIES.contains("Environment"));
        assert!(!PROPERTIES.contains("ExecStart"));
        let data = "Id=absent.service\nLoadState=not-found\nActiveState=inactive\n\nId=sshd.service\nNames=ssh.service sshd.service\nLoadState=loaded\nActiveState=active\nDescription=OpenSSH\nSubState=running\nUnitFileState=enabled\nExecMainStartTimestampMonotonic=1000000\nCPUUsageNSec=500000000\nMemoryCurrent=2048\nNRestarts=2\nExecMainCode=0\nExecMainStatus=0\nEnvironment=ignore-me";
        let samples = watch.parse(Ok(data.into()), Some(3_000_000), 6000);
        assert_eq!(samples[0].active_state, Active);
        assert_eq!(samples[0].started_at, Some(4000));
        assert_eq!(samples[0].uptime_ms, Some(2000));
        assert_eq!(samples[0].enabled, Some(true));
        assert_eq!(samples[0].ram_bytes, Some(2048));
        assert_eq!(samples[0].n_restarts, Some(2));
        assert_eq!(samples[0].cpu_percent, None);
        assert_eq!(samples[0].exit_code, None);
        assert_eq!(samples[1].active_state, NotInstalled);
        assert_eq!(samples[2].active_state, Unknown);
        assert!(!serde_json::to_string(&samples)
            .unwrap()
            .contains("ignore-me"));
        let next = data.replace("500000000", "1000000000");
        assert_eq!(
            watch.parse(Ok(next), Some(4_000_000), 7000)[0].cpu_percent,
            Some(50.)
        );
        assert_eq!(
            watch.parse(Ok(data.into()), Some(5_000_000), 8000)[0].cpu_percent,
            None
        );
        let reboot = data
            .replace("=1000000\n", "=2000000\n")
            .replace("500000000", "2000000000");
        assert_eq!(
            watch.parse(Ok(reboot), Some(6_000_000), 9000)[0].cpu_percent,
            None
        );
        watch.select(None);
        assert!(watch.units.is_empty());
    }

    #[test]
    fn isolated_child_stop_failure_permissions_and_timeout() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mock = dir.path().join("systemctl");
        let mut watch = Watch::default();
        watch.select(Some("test.service"));
        for (state, expected) in [
            ("active", Active),
            ("activating", Activating),
            ("deactivating", Deactivating),
            ("inactive", Inactive),
            ("failed", Failed),
            ("reloading", Reloading),
            ("new", Unknown),
        ] {
            fs_write_mock(&mock,&format!("printf 'Id=test.service\\nLoadState=loaded\\nActiveState={state}\\nExecMainCode=1\\nExecMainStatus=42\\nMemoryCurrent=18446744073709551615\\n'"));
            let out = run_show(&mut Command::new(&mock), TIMEOUT);
            let samples = watch.parse(out, Some(900), 3000);
            assert_eq!(samples[0].active_state, expected);
            assert_eq!(samples[0].ram_bytes, None);
            if expected == Failed {
                assert_eq!(samples[0].exit_code, Some(42));
            }
        }
        fs_write_mock(&mock, "echo 'Access denied' >&2; exit 1");
        let result = run_show(&mut Command::new(&mock), TIMEOUT);
        assert_eq!(result, Err(Reason::Permission));
        assert_eq!(watch.parse(result, None, 0)[0].active_state, Unsupported);
        fs_write_mock(&mock, "exec /bin/sleep 10");
        assert_eq!(
            run_show(&mut Command::new(&mock), Duration::from_millis(30)),
            Err(Reason::Timeout)
        );
        assert_eq!(
            run_show(&mut Command::new(dir.path().join("missing")), TIMEOUT),
            Err(Reason::Systemd)
        );
        fn fs_write_mock(path: &std::path::Path, program: &str) {
            std::fs::write(path, format!("#!/bin/sh\n{program}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
}
