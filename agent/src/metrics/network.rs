use super::{speed, text, Extra};
use engicloud_protocol::{Interface, Report};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
};

fn addresses() -> HashMap<String, Vec<IpAddr>> {
    let mut result = HashMap::<_, Vec<_>>::new();
    if let Ok(addrs) = nix::ifaddrs::getifaddrs() {
        for iface in addrs {
            if let Some(addr) = iface.address {
                let ip = addr
                    .as_sockaddr_in()
                    .map(|a| IpAddr::V4(a.ip()))
                    .or_else(|| addr.as_sockaddr_in6().map(|a| a.ip().to_canonical()));
                if let Some(ip) = ip {
                    result.entry(iface.interface_name).or_default().push(ip);
                }
            }
        }
    }
    result
}

fn local_ip(hex: &str) -> Option<IpAddr> {
    // /proc/net/tcp{,6} prints addresses as native-endian 32-bit words.
    let bytes = |s| u32::from_str_radix(s, 16).ok().map(u32::to_ne_bytes);
    match hex.len() {
        8 => Some(Ipv4Addr::from(bytes(hex)?).into()),
        32 if hex.is_ascii() => {
            let mut octets = [0; 16];
            for (i, word) in octets.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                word.copy_from_slice(&bytes(&hex[i * 8..(i + 1) * 8])?);
            }
            Some(Ipv6Addr::from(octets).to_canonical())
        }
        _ => None,
    }
}

const STATES: [(&str, &str); 6] = [
    ("01", "tcpEstablished"),
    ("02", "tcpSynSent"),
    ("03", "tcpSynReceived"),
    ("06", "tcpTimeWait"),
    ("08", "tcpCloseWait"),
    ("0A", "tcpListen"),
];

#[derive(Default)]
struct Tcp {
    states: Extra,
    established: HashMap<IpAddr, u64>,
}

impl Tcp {
    fn table(&mut self, stream: impl BufRead) -> io::Result<()> {
        for (_, key) in STATES {
            self.states.entry(key.into()).or_default();
        }
        self.states.entry("tcpTotal".into()).or_default();
        for row in stream.lines().skip(1) {
            let line = row?;
            let mut fields = line.split_whitespace();
            let Some((hex, _)) = fields.nth(1).and_then(|s| s.split_once(':')) else {
                continue;
            };
            let Some(state) = fields.nth(1) else { continue };
            *self.states.get_mut("tcpTotal").unwrap() += 1.;
            let state = if state == "0C" { "03" } else { state }; // TCP_NEW_SYN_RECV
            if let Some((_, key)) = STATES.iter().find(|(code, _)| *code == state) {
                *self.states.get_mut(*key).unwrap() += 1.;
            }
            if state == "01" {
                if let Some(n) = local_ip(hex).and_then(|ip| self.established.get_mut(&ip)) {
                    *n += 1;
                }
            }
        }
        Ok(())
    }

    fn read(addrs: &HashMap<String, Vec<IpAddr>>) -> io::Result<Self> {
        let mut result = Self {
            // Keep a counter per local address, not per connection or peer.
            established: addrs.values().flatten().map(|ip| (*ip, 0)).collect(),
            ..Default::default()
        };
        for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
            match File::open(path) {
                Ok(file) => result.table(BufReader::new(file))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(result)
    }
}

fn routes(ipv4: &str, ipv6: &str) -> HashSet<String> {
    let mut defaults = HashSet::new();
    let up = |s| u32::from_str_radix(s, 16).is_ok_and(|flags| flags & 0x201 == 1); // UP, !REJECT
    for line in ipv4.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() >= 8 && fields[1] == "00000000" && fields[7] == "00000000" && up(fields[3])
        {
            defaults.insert(fields[0].to_owned());
        }
    }
    for line in ipv6.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() >= 10
            && fields[1] == "00"
            && fields[0] == "00000000000000000000000000000000"
            && up(fields[8])
        {
            defaults.insert(fields[9].to_owned());
        }
    }
    defaults
}

fn eligible(name: &str) -> bool {
    name != "lo"
        && ![
            "docker", "veth", "virbr", "br-", "cni", "podman", "flannel", "lxcbr",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn counted_routes(mut names: HashSet<String>) -> HashSet<String> {
    // Count the routed layer only, never both a bridge/bond/VLAN and its ports.
    names.retain(|n| eligible(n) && !Path::new("/sys/class/net").join(n).join("master").exists());
    for upper in names.clone() {
        if let Ok(entries) = fs::read_dir(Path::new("/sys/class/net").join(upper)) {
            for entry in entries.flatten() {
                if let Some(lower) = entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_prefix("lower_"))
                {
                    names.remove(lower);
                }
            }
        }
    }
    names
}

fn interface(line: &str) -> Option<Interface> {
    let (name, rest) = line.rsplit_once(':')?;
    let fields: Vec<_> = rest.split_whitespace().collect();
    let field = |i: usize| fields.get(i)?.parse::<u64>().ok();
    Some(Interface {
        name: name.trim().into(),
        rx_bytes: Some(field(0)?),
        tx_bytes: Some(field(8)?),
        errors: field(2)?.saturating_add(field(10)?),
        dropped: Some(field(3)?.saturating_add(field(11)?)),
        ..Default::default()
    })
}

pub(super) struct Network {
    interfaces: Vec<Interface>,
    states: Extra,
}

impl Network {
    pub(super) fn read() -> Self {
        let addrs = addresses();
        let tcp = Tcp::read(&addrs).unwrap_or_default();
        let counted = counted_routes(routes(
            &text("/proc/net/route"),
            &text("/proc/net/ipv6_route"),
        ));
        let mut interfaces: Vec<_> = text("/proc/net/dev")
            .lines()
            .filter_map(interface)
            .map(|mut iface| {
                if let Some(ips) = addrs.get(&iface.name) {
                    iface.ip = ips
                        .iter()
                        .find(|ip| ip.is_ipv4())
                        .or(ips.first())
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    iface.connections = ips.iter().filter_map(|ip| tcp.established.get(ip)).sum();
                }
                iface.counted = Some(counted.contains(&iface.name));
                iface.if_index = nix::net::if_::if_nametoindex(iface.name.as_str()).ok();
                iface
            })
            .collect();
        interfaces.sort_by_key(|n| {
            (
                n.counted != Some(true),
                !eligible(&n.name),
                n.ip.is_empty(),
                n.name == "lo",
            )
        });
        interfaces.truncate(256);
        Self {
            interfaces,
            states: tcp.states,
        }
    }

    pub(super) fn collect(&self, prev: &Self, secs: f64, report: &mut Report) {
        report.extra.extend(self.states.clone());
        report.interfaces = self.interfaces.clone();
        report.ip = self
            .interfaces
            .iter()
            .find(|n| !n.ip.is_empty() && n.name != "lo")
            .map(|n| n.ip.clone())
            .unwrap_or_default();
        for iface in &mut report.interfaces {
            let before = prev
                .interfaces
                .iter()
                .find(|old| old.name == iface.name && old.if_index == iface.if_index);
            if let Some(old) = before {
                iface.rx = iface
                    .rx_bytes
                    .zip(old.rx_bytes)
                    .and_then(|(n, o)| speed(n, o, secs));
                iface.tx = iface
                    .tx_bytes
                    .zip(old.tx_bytes)
                    .and_then(|(n, o)| speed(n, o, secs));
            }
            if iface.counted == Some(true) {
                report.rx_bytes = report
                    .rx_bytes
                    .saturating_add(iface.rx_bytes.unwrap_or_default());
                report.tx_bytes = report
                    .tx_bytes
                    .saturating_add(iface.tx_bytes.unwrap_or_default());
                if before.is_some_and(|old| old.counted == Some(true)) {
                    report.rx += iface.rx.unwrap_or_default();
                    report.tx += iface.tx.unwrap_or_default();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_stack_defaults_do_not_include_docker_or_loopback() {
        let mut names = routes("eth0 00000000 00000000 0003 0 0 0 00000000\neth1 00000000 00000000 0001 0 0 0 000000FF",
            "00000000000000000000000000000000 00 x 00 x 0 0 0 00000003 eth0\n00000000000000000000000000000000 00 x 00 x 0 0 0 00000001 ens1");
        names.retain(|n| eligible(n));
        assert_eq!(names, HashSet::from(["eth0".into(), "ens1".into()]));
        for n in ["lo", "docker0", "br-a1234", "veth12", "virbr0", "cni0"] {
            assert!(!eligible(n))
        }
        assert!(routes("", "").is_empty());
    }

    #[test]
    fn traffic_uses_individual_counters_and_respects_replaced_adapters() {
        let snapshot = |bytes: u64, index| {
            let mut main =
                interface(&format!("eth0: {bytes} 10 1 2 0 0 0 0 20 12 3 4 0 0 0 0")).unwrap();
            main.counted = Some(true);
            main.if_index = Some(index);
            let mut bridge = main.clone();
            bridge.name = "docker0".into();
            bridge.counted = Some(false);
            Network {
                interfaces: vec![main, bridge],
                states: Extra::new(),
            }
        };
        let mut r = Report::default();
        let cur = snapshot(10_000_000, 1);
        cur.collect(&snapshot(0, 1), 5., &mut r);
        assert_eq!((r.rx, r.rx_bytes), (2., 10_000_000));
        assert_eq!(
            (r.interfaces[0].errors, r.interfaces[0].dropped),
            (4, Some(6))
        );
        assert_eq!(r.interfaces[1].rx, Some(2.));
        for old in [snapshot(20_000_000, 1), snapshot(0, 2)] {
            let mut r = Report::default();
            cur.collect(&old, 5., &mut r);
            assert_eq!(r.interfaces[0].rx, None);
            assert_eq!(r.rx, 0.);
        }
    }

    #[test]
    fn tcp_counts_states_without_exporting_remote_addresses() {
        let mut tcp = Tcp::default();
        assert!(tcp.states.is_empty());
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        tcp.established.insert(ip, 0);
        tcp.table(&b"header\n0: 0100007F:12 x 01\n1: 0100007F:12 x 06\n"[..])
            .unwrap();
        tcp.table(
            &b"header\n2: 0000000000000000FFFF00000100007F:12 x 01\n3: 00000000:13 x 0A\n"[..],
        )
        .unwrap();
        assert_eq!(tcp.states["tcpTotal"], 4.);
        assert_eq!(tcp.states["tcpEstablished"], 2.);
        assert_eq!(tcp.established[&ip], 2);
        assert_eq!(tcp.states["tcpTimeWait"], 1.);
        assert_eq!(tcp.states["tcpListen"], 1.);
        assert_eq!(tcp.states["tcpCloseWait"], 0.);
    }
}
