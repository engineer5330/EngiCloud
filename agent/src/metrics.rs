use anyhow::{Context, Result};
use engicloud_protocol::{Drive, Interface, Report, System};
use nix::sys::statvfs::statvfs;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    time::Instant,
};

fn text(path: &str) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn item(data: &str, key: &str, sep: char) -> String {
    data.lines()
        .filter_map(|line| line.split_once(sep))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().trim_matches('"').to_owned())
        .unwrap_or_default()
}
fn num(s: &str) -> u64 {
    s.split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}
fn numbers(s: &str) -> Vec<u64> {
    s.split_whitespace().map(num).collect()
}
fn percent(part: f64, all: f64) -> f64 {
    if all <= 0.0 {
        0.0
    } else {
        (100.0 * part / all).clamp(0.0, 100.0)
    }
}
fn speed(v: u64, old: u64, elapsed: f64) -> f64 {
    v.saturating_sub(old) as f64 / elapsed / 1e6
}

#[derive(Default)]
struct Device {
    read: u64,
    write: u64,
    ops: u64,
}
pub struct Counters {
    at: Instant,
    idle: u64,
    total: u64,
    rx: u64,
    tx: u64,
    devices: HashMap<String, Device>,
    net: Vec<Interface>,
}

fn addresses() -> HashMap<String, String> {
    let mut result = HashMap::new();
    if let Ok(addrs) = nix::ifaddrs::getifaddrs() {
        for iface in addrs {
            if let Some(addr) = iface.address {
                if let Some(v4) = addr.as_sockaddr_in() {
                    result.insert(iface.interface_name, v4.ip().to_string());
                } else if let Some(v6) = addr.as_sockaddr_in6() {
                    result
                        .entry(iface.interface_name)
                        .or_insert(v6.ip().to_string());
                }
            }
        }
    }
    result
}
fn connections() -> HashMap<String, u64> {
    let mut counts = HashMap::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for l in text(path).lines().skip(1) {
            let mut words = l.split_whitespace();
            let Some((hex, _)) = words.nth(1).and_then(|s| s.split_once(':')) else {
                continue;
            };
            if words.nth(1) != Some("01") {
                continue;
            }
            let bytes: Vec<u8> = hex
                .as_bytes()
                .as_chunks::<8>()
                .0
                .iter()
                .filter_map(|s| u32::from_str_radix(std::str::from_utf8(s).ok()?, 16).ok())
                .flat_map(u32::to_ne_bytes)
                .collect();
            let ip = match bytes.len() {
                4 => std::net::Ipv4Addr::from(<[u8; 4]>::try_from(bytes).unwrap()).to_string(),
                16 => std::net::Ipv6Addr::from(<[u8; 16]>::try_from(bytes).unwrap())
                    .to_canonical()
                    .to_string(),
                _ => continue,
            };
            *counts.entry(ip).or_default() += 1;
        }
    }
    counts
}

impl Counters {
    pub fn read() -> Result<Self> {
        let at = Instant::now();
        let stat = fs::read_to_string("/proc/stat")?;
        let cpu = numbers(
            stat.lines()
                .next()
                .context("no cpu")?
                .trim_start_matches("cpu"),
        );
        anyhow::ensure!(cpu.len() >= 5, "incomplete cpu counters");
        let mut rx = 0;
        let mut tx = 0;
        let mut net = vec![];
        let addrs = addresses();
        let tcp = connections();
        let mut routes: HashSet<String> = text("/proc/net/route")
            .lines()
            .filter_map(|s| {
                let mut cols = s.split_whitespace();
                let name = cols.next()?;
                (cols.next()? == "00000000").then(|| name.to_owned())
            })
            .collect();
        if routes.is_empty() {
            routes.extend(addrs.keys().filter(|n| n.as_str() != "lo").cloned());
        }
        for line in text("/proc/net/dev").lines().skip(2) {
            let Some((name, rest)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim();
            let fields = numbers(rest);
            if fields.len() < 11 {
                continue;
            }
            if routes.contains(name) {
                rx += fields[0];
                tx += fields[8];
            }
            let Some(ip) = addrs.get(name) else { continue };
            net.push(Interface {
                name: name.into(),
                ip: ip.clone(),
                connections: *tcp.get(ip).unwrap_or(&0),
                errors: fields[2] + fields[10],
            });
        }
        net.sort_by_key(|n| (!routes.contains(&n.name), n.name == "lo"));
        let mut devices = HashMap::new();
        for line in text("/proc/diskstats").lines() {
            let f: Vec<_> = line.split_whitespace().collect();
            if f.len() >= 11 {
                devices.insert(
                    format!("{}:{}", f[0], f[1]),
                    Device {
                        read: num(f[5]) * 512,
                        write: num(f[9]) * 512,
                        ops: num(f[3]) + num(f[7]),
                    },
                );
            }
        }
        Ok(Self {
            at,
            idle: cpu[3] + cpu[4],
            total: cpu.iter().take(8).sum(),
            rx,
            tx,
            net,
            devices,
        })
    }
}
fn drives(current: &Counters, prev: &Counters, secs: f64) -> Vec<Drive> {
    let mut seen = HashSet::new();
    let mut result = vec![];
    for line in text("/proc/self/mountinfo").lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let f: Vec<_> = left.split_whitespace().collect();
        let fields: Vec<_> = right.split_whitespace().collect();
        if f.len() < 5 || fields.len() < 2 {
            continue;
        }
        let (id, mount, fs, name) = (f[2], f[4].replace("\\040", " "), fields[0], fields[1]);
        if mount != "/"
            && (!name.starts_with("/dev/")
                || fs == "squashfs"
                || mount.starts_with("/var/lib/docker/"))
        {
            continue;
        }
        if seen.contains(id) {
            continue;
        }
        let Ok(stat) = statvfs(Path::new(&mount)) else {
            continue;
        };
        seen.insert(id);
        let factor = stat.fragment_size() as f64 / 1e9;
        let capacity = stat.blocks() as f64 * factor;
        let used = stat.blocks().saturating_sub(stat.blocks_free()) as f64 * factor;
        let mut d = Drive {
            name: name.trim_start_matches("/dev/").into(),
            mount,
            fs: fs.into(),
            capacity,
            used,
            ..Default::default()
        };
        if let (Some(a), Some(b)) = (prev.devices.get(id), current.devices.get(id)) {
            d.read = speed(b.read, a.read, secs);
            d.write = speed(b.write, a.write, secs);
            d.iops = (b.ops.saturating_sub(a.ops) as f64 / secs).round() as u64;
        }
        result.push(d);
    }
    result
}
pub fn sample(prev: &Counters, c: &Counters) -> Result<Report> {
    let secs = c.at.duration_since(prev.at).as_secs_f64().max(0.001);
    let all = c.total.saturating_sub(prev.total);
    let busy = all.saturating_sub(c.idle.saturating_sub(prev.idle));
    let mem = fs::read_to_string("/proc/meminfo")?;
    let mb = |k| num(&item(&mem, k, ':')) as f64 * 1024.0 / 1e9;
    let ram = mb("MemTotal");
    let swap = mb("SwapTotal");
    let cpuinfo = text("/proc/cpuinfo");
    let drives = drives(c, prev, secs);
    let capacity: f64 = drives.iter().map(|d| d.capacity).sum();
    let used = drives.iter().map(|d| d.used).sum();
    let mut model = item(&cpuinfo, "model name", ':');
    if model.is_empty() {
        model = std::env::consts::ARCH.into();
    }
    let zone = text("/etc/timezone");
    let zone = if zone.is_empty() {
        fs::read_link("/etc/localtime")
            .ok()
            .and_then(|p| {
                p.to_str()?
                    .split_once("zoneinfo/")
                    .map(|(_, s)| s.to_string())
            })
            .unwrap_or_else(|| "UTC".into())
    } else {
        zone
    };
    let virtualization = text("/sys/class/dmi/id/product_name");
    Ok(Report {
        os: item(&text("/etc/os-release"), "PRETTY_NAME", '='),
        arch: std::env::consts::ARCH.into(),
        model,
        cores: cpuinfo
            .lines()
            .filter(|l| l.starts_with("processor"))
            .count()
            .max(1) as u32,
        frequency: item(&cpuinfo, "cpu MHz", ':')
            .parse::<f64>()
            .unwrap_or_default()
            / 1000.,
        ram,
        capacity,
        ip: c.net.first().map(|n| n.ip.clone()).unwrap_or_default(),
        uptime: (text("/proc/uptime")
            .split_whitespace()
            .next()
            .unwrap_or("0")
            .parse::<f64>()?
            * 1000.) as u64,
        cpu: percent(busy as f64, all as f64),
        memory: percent(ram - mb("MemAvailable"), ram),
        disk: percent(used, capacity),
        load: text("/proc/loadavg")
            .split_whitespace()
            .next()
            .unwrap_or("0")
            .parse()?,
        swap: percent(swap - mb("SwapFree"), swap),
        read: drives.iter().map(|d| d.read).sum(),
        write: drives.iter().map(|d| d.write).sum(),
        rx: speed(c.rx, prev.rx, secs),
        tx: speed(c.tx, prev.tx, secs),
        rx_bytes: c.rx,
        tx_bytes: c.tx,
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
            zone,
        },
        interfaces: c.net.clone(),
        drives,
    })
}
#[test]
fn rates_and_reset() {
    assert_eq!(speed(10_000_000, 0, 5.), 2.);
    assert_eq!(speed(0, 123, 1.), 0.);
    assert_eq!(percent(50., 100.), 50.);
    assert_eq!(percent(1., 0.), 0.);
}
