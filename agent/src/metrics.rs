mod disks;
mod network;

use anyhow::{ensure, Context, Result};
use engicloud_protocol::{Report, System, PROTOCOL};
use nix::unistd::{sysconf, SysconfVar};
use std::{collections::BTreeMap, fs, time::Instant};

type Extra = BTreeMap<String, f64>;

fn text(path: &str) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn item<'a>(data: &'a str, key: &str, sep: char) -> Option<&'a str> {
    data.lines()
        .filter_map(|line| line.split_once(sep))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().trim_matches('"'))
}

fn percent(part: f64, all: f64) -> f64 {
    if all <= 0.0 {
        0.0
    } else {
        (100.0 * part / all).clamp(0.0, 100.0)
    }
}

fn speed(now: u64, old: u64, secs: f64) -> Option<f64> {
    Some(now.checked_sub(old)? as f64 / secs / 1e6)
}

#[derive(Default)]
struct Vm {
    swap_in: Option<u64>,
    swap_out: Option<u64>,
    oom: Option<u64>,
}

impl Vm {
    fn parse(data: &str) -> Self {
        let counter = |key| item(data, key, ' ')?.parse().ok();
        Self {
            swap_in: counter("pswpin"),
            swap_out: counter("pswpout"),
            oom: counter("oom_kill"),
        }
    }

    fn collect(&self, old: &Self, page: Option<i64>, secs: f64, extra: &mut Extra) {
        let delta = |now: Option<u64>, before: Option<u64>| now?.checked_sub(before?);
        if let Some(n) = delta(self.oom, old.oom) {
            extra.insert("oom".into(), n as f64);
        }
        if let Some(size) = page.filter(|s| *s > 0) {
            for (key, value) in [
                ("swapIn", delta(self.swap_in, old.swap_in)),
                ("swapOut", delta(self.swap_out, old.swap_out)),
            ] {
                if let Some(pages) = value {
                    extra.insert(key.into(), pages as f64 * size as f64 / secs / 1e6);
                }
            }
        }
    }
}

fn cpu_times(data: &str) -> Result<Vec<u64>> {
    let mut cols = data
        .lines()
        .next()
        .context("no CPU totals")?
        .split_whitespace();
    ensure!(cols.next() == Some("cpu"), "missing CPU totals");
    // guest and guest_nice are already accounted for in user and nice.
    let values = cols
        .take(8)
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()?;
    ensure!(values.len() >= 4, "incomplete CPU totals");
    Ok(values)
}

fn cpu(old: &[u64], now: &[u64], extra: &mut Extra) -> Result<f64> {
    ensure!(old.len() == now.len(), "CPU counters changed");
    // Linux explicitly allows iowait to decrease. Omit a reset component.
    let deltas: Vec<_> = now
        .iter()
        .zip(old)
        .map(|(n, o)| n.checked_sub(*o))
        .collect();
    let total = deltas.iter().flatten().map(|n| *n as f64).sum::<f64>();
    ensure!(total > 0., "no CPU interval");
    let value = |i: usize| deltas.get(i).copied().flatten().map(|v| v as f64);
    let idle = value(3).context("CPU counter reset")?;
    let wait = value(4);
    let system = value(2).map(|s| s + value(5).unwrap_or_default() + value(6).unwrap_or_default());
    for (key, part) in [
        ("cpuUser", value(0).zip(value(1)).map(|(u, n)| u + n)),
        ("cpuSystem", system),
        ("cpuIdle", Some(idle)),
        ("cpuIoWait", wait),
        ("cpuSteal", value(7)),
    ] {
        if let Some(v) = part {
            extra.insert(key.into(), percent(v, total));
        }
    }
    Ok(percent(total - idle - wait.unwrap_or_default(), total))
}

fn memory(data: &str, extra: &mut Extra) -> Result<()> {
    for (name, key) in [
        ("MemTotal", "ramTotal"),
        ("MemAvailable", "ramAvailable"),
        ("MemFree", "ramFree"),
        ("Cached", "ramCached"),
        ("Buffers", "ramBuffers"),
        ("SwapTotal", "swapTotal"),
        ("SwapFree", "swapFree"),
    ] {
        if let Some(kib) =
            item(data, name, ':').and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
        {
            extra.insert(key.into(), kib as f64 * 1024. / 1e9);
        }
    }
    let total = *extra.get("ramTotal").context("missing RAM size")?;
    let available = *extra.get("ramAvailable").context("missing available RAM")?;
    ensure!(total > 0. && available <= total, "invalid memory counters");
    extra.insert("ramUsed".into(), total - available);
    if let (Some(total), Some(free)) = (extra.get("swapTotal"), extra.get("swapFree")) {
        if free <= total {
            extra.insert("swapUsed".into(), total - free);
        }
    }
    Ok(())
}

fn pressure(data: &str) -> Option<f64> {
    let some = data.lines().find_map(|line| line.strip_prefix("some "))?;
    let v: f64 = some
        .split_whitespace()
        .find_map(|s| s.strip_prefix("avg10="))?
        .parse()
        .ok()?;
    (0.0..=100.0).contains(&v).then_some(v)
}

pub struct Counters {
    at: Instant,
    sampled_at: i64,
    cpu: Vec<u64>,
    vm: Vm,
    net: network::Network,
    devices: disks::Devices,
}

impl Counters {
    pub fn read() -> Result<Self> {
        Ok(Self {
            at: Instant::now(),
            sampled_at: crate::now(),
            cpu: cpu_times(&fs::read_to_string("/proc/stat")?)?,
            vm: Vm::parse(&text("/proc/vmstat")),
            net: network::Network::read(),
            devices: disks::devices(&text("/proc/diskstats")),
        })
    }
}

fn timezone() -> String {
    let zone = text("/etc/timezone");
    if !zone.is_empty() {
        return zone;
    }
    fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            p.to_str()?
                .split_once("zoneinfo/")
                .map(|(_, s)| s.to_string())
        })
        .unwrap_or_else(|| "UTC".into())
}

pub fn sample(prev: &Counters, current: &Counters) -> Result<Report> {
    let secs = current.at.duration_since(prev.at).as_secs_f64().max(0.001);
    let mut extra = Extra::new();
    let cpu = cpu(&prev.cpu, &current.cpu, &mut extra)?;
    memory(&fs::read_to_string("/proc/meminfo")?, &mut extra)?;
    current.vm.collect(
        &prev.vm,
        sysconf(SysconfVar::PAGE_SIZE).ok().flatten(),
        secs,
        &mut extra,
    );
    for (key, path) in [
        ("psiCpu", "/proc/pressure/cpu"),
        ("psiMemory", "/proc/pressure/memory"),
        ("psiIo", "/proc/pressure/io"),
    ] {
        if let Some(v) = pressure(&text(path)) {
            extra.insert(key.into(), v);
        }
    }
    for (key, v) in ["load1", "load5", "load15"]
        .into_iter()
        .zip(text("/proc/loadavg").split_whitespace())
    {
        if let Ok(n) = v.parse::<f64>() {
            if n.is_finite() && n >= 0. {
                extra.insert(key.into(), n);
            }
        }
    }
    let cpuinfo = text("/proc/cpuinfo");
    let drives = disks::drives(&prev.devices, &current.devices, secs);
    let capacity = drives.iter().map(|d| d.capacity).sum();
    let used = drives.iter().map(|d| d.used).sum();
    let model = item(&cpuinfo, "model name", ':')
        .or_else(|| item(&cpuinfo, "Hardware", ':'))
        .unwrap_or(std::env::consts::ARCH);
    let virtualization = text("/sys/class/dmi/id/product_name");
    let boot_id = text("/proc/sys/kernel/random/boot_id");
    let swap = extra.get("swapTotal").copied().unwrap_or_default();
    let mut report = Report {
        protocol: Some(PROTOCOL),
        services: Some(Vec::new()),
        sampled_at: Some(current.sampled_at),
        boot_id: (!boot_id.is_empty()).then_some(boot_id),
        os: item(&text("/etc/os-release"), "PRETTY_NAME", '=')
            .unwrap_or_default()
            .into(),
        arch: std::env::consts::ARCH.into(),
        model: model.into(),
        cores: cpuinfo
            .lines()
            .filter(|l| l.starts_with("processor"))
            .count()
            .max(1) as u32,
        frequency: item(&cpuinfo, "cpu MHz", ':')
            .and_then(|mhz| mhz.parse::<f64>().ok())
            .unwrap_or_default()
            / 1000.,
        ram: extra["ramTotal"],
        capacity,
        uptime: (text("/proc/uptime")
            .split_whitespace()
            .next()
            .context("no uptime")?
            .parse::<f64>()?
            * 1000.) as u64,
        cpu,
        memory: percent(extra["ramUsed"], extra["ramTotal"]),
        disk: percent(used, capacity),
        load: *extra.get("load1").context("no load average")?,
        swap: percent(extra.get("swapUsed").copied().unwrap_or_default(), swap),
        read: drives.iter().map(|d| d.read).sum(),
        write: drives.iter().map(|d| d.write).sum(),
        system: System {
            hostname: text("/proc/sys/kernel/hostname"),
            kernel: text("/proc/sys/kernel/osrelease"),
            virtualization: if virtualization.is_empty() {
                "—".into()
            } else {
                virtualization
            },
            swap,
            agent: env!("CARGO_PKG_VERSION").into(),
            zone: timezone(),
        },
        drives,
        extra,
        ..Default::default()
    };
    current.net.collect(&prev.net, secs, &mut report);
    ensure!(report.valid(), "invalid local metrics");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_breakdown_excludes_guest_counts() {
        let now = cpu_times("cpu 10 5 15 37 8 2 3 20 10 5").unwrap();
        let mut extra = Extra::new();
        assert_eq!(cpu(&[0; 8], &now, &mut extra).unwrap(), 55.);
        assert_eq!(extra["cpuSystem"], 20.);
        assert_eq!(extra["cpuUser"], 15.);
        assert_eq!(extra["cpuIoWait"], 8.);
        assert_eq!(extra["cpuSteal"], 20.);
        assert_eq!(extra["cpuIdle"], 37.);
        extra.clear();
        cpu(&[0; 4], &[20, 0, 5, 75], &mut extra).unwrap();
        assert!(!extra.contains_key("cpuIoWait"));
        assert!(!extra.contains_key("cpuSteal"));
    }

    #[test]
    fn optional_fields_resets_and_native_page_size() {
        let mut extra = Extra::new();
        memory(
            "MemTotal: 2000000 kB\nMemAvailable: 1000000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB",
            &mut extra,
        )
        .unwrap();
        assert_eq!(extra["ramUsed"], 1.024);
        assert_eq!(extra["swapUsed"], 0.);
        assert!(!extra.contains_key("ramFree"));
        let before = Vm::parse("oom_kill 1\npswpin 20\npswpout 4");
        let after = Vm::parse("oom_kill 3\npswpin 10\npswpout 9");
        after.collect(&before, Some(65536), 5., &mut extra);
        assert_eq!(extra["oom"], 2.);
        assert_eq!(extra["swapOut"], 0.065536);
        assert!(!extra.contains_key("swapIn"));
        extra.clear();
        before.collect(&after, None, 5., &mut extra);
        assert!(extra.is_empty());
        assert_eq!(pressure("full avg10=11.1"), None);
        assert_eq!(pressure("some avg10=nan"), None);
        assert_eq!(pressure("some avg10=2.52 avg60=1.64 total=56"), Some(2.52));
    }
}
