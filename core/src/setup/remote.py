"""Fixed Ubuntu operations bundled with the SSH worker. All inputs arrive on stdin.

When installed locally on a managed VPS, only the firewall hook and the recovery
timer are callable. No SSH credential or invitation is written into this source.
"""
import fcntl
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path("/etc/engicloud-setup")
POLICY = ROOT / "firewall.json"
GUARD = ROOT / "pending"
HOOK = ROOT / "docker.py"
DROPIN = Path("/etc/systemd/system/docker.service.d/80-engicloud.conf")
SSH_CONFIG = Path("/etc/ssh/sshd_config.d/00-engicloud.conf")
SSH_MAIN = Path("/etc/ssh/sshd_config")
SSH_PASSWORD = {"PasswordAuthentication no", "KbdInteractiveAuthentication no"}
SSH_ROOT = "PermitRootLogin no"
AGENT_KEY = Path("/etc/engicloud-agent/key")
AGENT_UNIT = Path("/etc/systemd/system/engicloud-agent.service")
DOCKER_SOURCE = Path("/etc/apt/sources.list.d/engicloud-docker.sources")
DOCKER_KEY = Path("/etc/apt/keyrings/engicloud-docker.asc")
UPDATES = Path("/etc/apt/apt.conf.d/99-engicloud-security")
UPDATE_POLICY = ('APT::Periodic::Enable "1";\nAPT::Periodic::Update-Package-Lists "1";\n'
                 'APT::Periodic::Unattended-Upgrade "1";\nUnattended-Upgrade::Automatic-Reboot "false";\n')
UFW_FILES = [Path("/etc/ufw/user.rules"), Path("/etc/ufw/user6.rules")]
TIMER = "engicloud-access-rollback"
PACKAGE_UNIT = "engicloud-packages.service"
BOOT_UNIT = Path("/etc/systemd/system/engicloud-restore-access.service")
UFW_CONFIG = [*UFW_FILES, Path("/etc/default/ufw"), Path("/etc/ufw/ufw.conf"),
              Path("/etc/ufw/before.rules"), Path("/etc/ufw/before6.rules"),
              Path("/etc/ufw/after.rules"), Path("/etc/ufw/after6.rules")]
CHAIN = "ENGICLOUD-DOCKER"
ENV = dict(PATH="/usr/sbin:/usr/bin:/sbin:/bin", LC_ALL="C",
           DEBIAN_FRONTEND="noninteractive", HOME="/root", NEEDRESTART_MODE="l")


class Failure(Exception):
    pass


def require(condition, error):
    if not condition:
        raise Failure(error)


def run(*args, check=True, data=None, seconds=15, error="interrupted"):
    try:
        result = subprocess.run(args, env=ENV, cwd="/", input=data,
                                stdin=subprocess.DEVNULL if data is None else None,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                timeout=seconds)
    except (OSError, subprocess.TimeoutExpired) as exc:
        if check:
            raise Failure(error) from exc
        return ""
    if check:
        require(result.returncode == 0, error)
    return result.stdout.decode(errors="replace").strip()


def active(name):
    return run("systemctl", "is-active", name, check=False) == "active"


def write(path, contents, mode=0o600):
    path.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        f.write(contents.encode() if isinstance(contents, str) else contents)
        os.fchmod(f.fileno(), mode)
        os.fsync(f.fileno())
    os.replace(f.name, path)


def digest(files):
    h = hashlib.sha256()
    for path in sorted(files):
        h.update(str(path).encode() + b"\0")
        if path.is_file():
            h.update(hashlib.sha256(path.read_bytes()).digest())
    return h.hexdigest()


def platform_info():
    require(os.geteuid() == 0, "privileges")
    values = {}
    for line in Path("/etc/os-release").read_text().splitlines():
        key, _, val = line.partition("=")
        values[key] = val.strip('"')
    version = values.get("VERSION_ID")
    arch = run("dpkg", "--print-architecture", error="unsupported")
    require(values.get("ID") == "ubuntu" and version in ("22.04", "24.04")
            and arch in ("amd64", "arm64") and Path("/run/systemd/system").is_dir(),
            "unsupported")
    return version, arch


def ssh_port():
    # SSH_CONNECTION is expanded by the SSH login shell before sudo resets env.
    parts = sys.argv[1].split()
    require(len(parts) == 4 and parts[-1].isdigit(), "access")
    port = int(parts[-1])
    require(0 < port <= 65535, "access")
    return port


def ssh_status():
    # Match blocks can override global settings. Only take responsibility for
    # the standard Ubuntu include layout, and never overwrite an unrelated file.
    custom = SSH_CONFIG.is_symlink() or not SSH_MAIN.is_file()
    include = False
    for path in [SSH_MAIN, *SSH_CONFIG.parent.glob("*.conf")]:
        if not path.is_file():
            return True, False, False
        lines = path.read_text(errors="replace").splitlines()
        if path == SSH_CONFIG and set(lines) - SSH_PASSWORD - {SSH_ROOT}:
            custom = True
        for line in lines:
            entry = re.split(r"[\s=]+", line.partition("#")[0].strip(), maxsplit=1)
            if entry[0].lower() == "match":
                custom = True
            if entry[0].lower() == "include":
                if path == SSH_MAIN and entry[1:] == [str(SSH_CONFIG.parent / "*.conf")]:
                    include = True
                else:
                    custom = True
    effective = set(run("/usr/sbin/sshd", "-T", check=False).splitlines())
    if (custom or not include or f"port {ssh_port()}" not in effective
            or not active("ssh.service")):
        return True, False, False
    return False, all(line.lower() in effective for line in SSH_PASSWORD), SSH_ROOT.lower() in effective


def ufw_enabled():
    if not shutil.which("ufw"):
        return False
    # A timeout must never turn an active policy into an "inactive" backup.
    status = run("ufw", "status", error="firewall").partition("\n")[0]
    require(status in ("Status: active", "Status: inactive"), "firewall")
    return status == "Status: active"


def firewall_digest():
    return digest(UFW_CONFIG)


def live_rules_match(port, rules):
    # UFW's status reads the saved configuration. Verify the actual kernel
    # chains as well, including after restoring an already active firewall.
    allowed = [dict(port=port, protocol="tcp", source="any"), *rules]
    for binary, chain, family in (("iptables", "ufw-user-input", 4),
                                  ("ip6tables", "ufw6-user-input", 6)):
        if "-P INPUT DROP" not in run(binary, "-w", "5", "-S", "INPUT", check=False).splitlines():
            return False
        expected = set()
        for rule in allowed:
            source = rule["source"]
            if source != "any":
                network = ipaddress.ip_network(source)
                if network.version != family:
                    continue
                source = str(network)
            expected.add((rule["protocol"], rule["port"], source))
        entries = run(binary, "-w", "5", "-S", chain, check=False).splitlines()
        if not entries or entries[0] != "-N " + chain:
            return False
        for entry in entries[1:]:
            match = re.fullmatch(rf"-A {chain} (?:-s (\S+) )?-p (tcp|udp) -m \2 "
                                 r"--dport (\d+) -j ACCEPT", entry)
            if not match:
                return False
            source, protocol, number = match.groups()
            key = (protocol, int(number), str(ipaddress.ip_network(source)) if source else "any")
            if key not in expected:
                return False
            expected.remove(key)
        if expected:
            return False
    return True


def policy():
    if not POLICY.exists():
        return {}
    try:
        saved = json.loads(POLICY.read_text())
        valid_rules(saved["rules"], saved["ssh"])
        require(isinstance(saved["ssh"], int) and 1 <= saved["ssh"] <= 65535, "invalid")
        return saved
    except (OSError, ValueError, TypeError, KeyError, Failure):
        # A damaged record must not prevent read-only diagnosis.
        return {}


def port_list(value):
    if value == "any":
        return value
    if len(value) > 90 or not re.fullmatch(r"\d+(?::\d+)?(?:,\d+(?::\d+)?)*", value):
        raise ValueError()
    for part in value.split(","):
        bounds = list(map(int, part.split(":")))
        if not 0 < bounds[0] <= bounds[-1] <= 65535:
            raise ValueError()
    return value


def address(value, family):
    if value == "any":
        return value
    network = ipaddress.ip_network(value)
    if network.version != family:
        raise ValueError()
    if not network.prefixlen:
        return "any"
    ip = network.network_address
    if ip.is_unspecified or ip.is_multicast or getattr(ip, "ipv4_mapped", None):
        raise ValueError()
    return str(ip) if network.num_addresses == 1 else str(network)


def ufw_entry(line, family):
    fields = line.partition(" comment=")[0].split()[3:]
    if len(fields) not in (6, 7, 8, 9):
        raise ValueError()
    action, proto, ports, dst, sport, src = fields[:6]
    way = fields[-1] if len(fields) in (7, 9) else "in"
    direction = way.split("_")[0]
    if action.startswith("route:"):
        direction, action = "route", action[6:]
    action = action.split("_")[0]
    if action not in ("allow", "deny", "reject", "limit") or direction not in ("in", "out", "route"):
        raise ValueError()
    return dict(family=family, action=action, protocol=proto if proto in ("any", "tcp", "udp") else "other",
                ports=port_list(ports), source=address(src, family), destination=address(dst, family),
                direction=direction, scoped="_" in way or sport != "any", kernel=False)


def input_entry(line, family):
    # Summarize only safe fields. Never return raw comments, chain names or commands.
    args = line.partition(" --comment ")[0].split()

    def flag(name, default="any"):
        return args[args.index(name)+1] if name in args else default

    try:
        protocol = flag("-p")
        action = {"ACCEPT": "allow", "DROP": "deny", "REJECT": "reject"}.get(flag("-j"), "other")
        return dict(family=family, action=action,
                    protocol=protocol if protocol in ("any", "tcp", "udp") else "other",
                    ports=port_list(flag("--dport", flag("--dports"))),
                    source=address(flag("-s"), family), destination=address(flag("-d"), family),
                    direction="in", scoped=True, kernel=True)
    except (ValueError, IndexError):
        return dict(family=family, action="other", protocol="other", ports="any",
                    source="any", destination="any", direction="in", scoped=True, kernel=True)


def tuple_matches(entry, lines):
    # The tuple is the UFW display record. Reject undisclosed or contradictory
    # filter rules, including hidden rules inserted beneath an otherwise valid tuple.
    prefix = "ufw" if entry["family"] == 4 else "ufw6"
    direction = {"in": "input", "out": "output", "route": "forward"}[entry["direction"]]
    required = {"allow": "ACCEPT", "deny": "DROP", "reject": "REJECT",
                "limit": prefix + "-user-limit-accept"}[entry["action"]]
    found = []
    for line in lines:
        if not line.startswith(f"-A {prefix}-user-{direction} ") or " ! " in line:
            return False
        raw = input_entry(line, entry["family"])
        if any(raw[key] != entry[key] for key in ("source", "destination", "ports")):
            return False
        if entry["protocol"] != "any" and raw["protocol"] != entry["protocol"]:
            return False
        if not entry["scoped"] and re.search(r" (?:-[io]|--sports?) ", line):
            return False
        jump = re.search(r" -j (\S+)", line)
        target = jump[1] if jump else ""
        if target == required:
            found.append(raw["protocol"])
        elif target == f"{prefix}-user-logging-{direction}":
            continue
        elif not (entry["action"] == "limit" and target in ("", prefix + "-user-limit")
                  and "-m recent" in line):
            return False
    if entry["protocol"] == "any" and entry["ports"] != "any":
        return sorted(found) == ["tcp", "udp"]
    return found == [entry["protocol"]]


def read_ufw():
    entries = []
    for path, family in zip(UFW_FILES, (4, 6)):
        if not path.exists():
            continue
        if path.stat().st_size > 512 * 1024:
            return entries, "incomplete"
        rules = path.read_text(errors="replace").splitlines()
        if (rules.count("### RULES ###") != 1 or rules.count("### END RULES ###") > 1
                or rules.count("*filter") != 1 or rules.count("COMMIT") != 1):
            return entries, "customUfw"
        current, block, inside = None, [], False
        for line in rules:
            if line == "### RULES ###":
                inside = True
            elif line.startswith("### tuple ### ") or line == "### END RULES ###":
                if not inside or (current and not tuple_matches(current, block)):
                    return entries, "customUfw"
                if line == "### END RULES ###":
                    current, inside = None, False
                    continue
                if len(entries) >= 96:
                    return entries, "incomplete"
                try:
                    current = ufw_entry(line, family)
                except ValueError:
                    return entries, "customUfw"
                entries.append(current)
                block = []
            elif re.match(r"^-A ufw6?-user-(input|output|forward) ", line):
                if not current:
                    return entries, "customUfw"
                block.append(line)
            elif line and not line.startswith(("#", ":", "*filter", "COMMIT")) and not re.match(
                    r"^-[AI] ufw6?-(?:user-limit|(?:before|after|user)-logging-|logging-)", line):
                return entries, "customUfw"
        if current:
            return entries, "customUfw"
    return entries, None


def kernel_rules():
    # Keep the exact order of the active user chains. Counters aren't included in -S.
    result = {}
    for binary, prefix in (("iptables", "ufw"), ("ip6tables", "ufw6")):
        lines = run(binary, "-w", "5", "-S", error="firewall").splitlines()
        require(any(line.startswith("-P INPUT ") for line in lines), "firewall")
        for chain in ("INPUT", prefix + "-user-input", prefix + "-user-output", prefix + "-user-forward"):
            result[prefix, chain] = [r for r in lines if r.startswith(
                ("-A " + chain + " ", "-P " + chain + " "))]
    return result


def kernel_digest(kernel):
    return hashlib.sha256(json.dumps(sorted(kernel.items())).encode()).hexdigest()


def normalized(line):
    # Compare UFW's iptables-restore lines to the canonical iptables -S form.
    # Ignore only option order, implicit defaults and informational app comments.
    line = re.sub(r'''-m comment --comment (?:"[^"]*"|'[^']*'|\S+)''', '', line)
    line = re.sub(r' -m (tcp|udp) ', ' ', line)
    line = re.sub(r' --name DEFAULT --mask [\da-f.:]+ --rsource', '', line)
    line = re.sub(r' --reject-with (icmp-port-unreachable|icmp6-port-unreachable)', '', line)
    line = re.sub(r'([\d.]+\.[\d.]+)/32(?= |$)|([a-f0-9:]*:[a-f0-9:]+)/128(?= |$)', r'\1\2', line)
    return sorted(re.findall(r'(?:^|\s)(!|-{1,2}[\w-]+(?: [^ -]\S*)?)', line))


def disk_matches(kernel):
    for file, prefix in zip(UFW_FILES, ("ufw", "ufw6")):
        if not file.is_file():
            return False
        lines = file.read_text().splitlines()
        for suffix in ("input", "output", "forward"):
            chain = prefix + "-user-" + suffix
            expected = [normalized(r) for r in lines if r.startswith("-A " + chain + " ")]
            if expected != [normalized(r) for r in kernel[prefix, chain]]:
                return False
    return True


def firewall_proof(kernel, enabled):
    # Independent of unrelated apt updates and Docker's own forwarding chains.
    return hashlib.sha256((digest([*UFW_CONFIG, POLICY, HOOK, DROPIN]) +
                           kernel_digest(kernel) + str(enabled)).encode()).hexdigest()


def admits_ssh(entries, port, peer):
    ssh = dict(port=port, protocol="tcp", source="any")
    restrictions = [e for e in entries if applies(e, ssh)]
    if not restrictions:
        return True  # A fresh policy will add an explicit SSH permission.
    for entry in restrictions:
        if applies(entry, dict(ssh, source=peer)):
            return (entry["action"] in ("allow", "limit") and not entry["scoped"]
                    and entry["destination"] == "any" and entry["protocol"] != "other")
    return False


def audit_firewall(saved, port, enabled):
    reasons = []
    entries, issue = read_ufw()
    if issue:
        reasons.append(issue)
    if not enabled and entries:
        peer = sys.argv[1].split()[0]
        if not admits_ssh(entries, port, peer):
            reasons.append("sshRestricted")
    if active("firewalld"):
        reasons.append("firewalld")
    if active("nftables"):
        reasons.append("nftables")
    if any(line not in {f"table {family} {table}" for family in ("ip", "ip6")
                        for table in ("filter", "nat", "raw", "mangle")}
           for line in run("nft", "list", "tables", check=False).splitlines()):
        reasons.append("nftTables")
    settings = Path("/etc/default/ufw")
    if settings.exists():
        text = settings.read_text()
        if not re.search(r'(?m)^IPV6="?yes"?\s*$', text):
            reasons.append("ipv6Off")
        if not re.search(r'(?m)^MANAGE_BUILTINS="?no"?\s*$', text):
            reasons.append("customUfw")
        if any(not re.search(rf'(?m)^DEFAULT_{name}_POLICY="?{value}"?\s*$', text)
               for name, value in (("INPUT", "DROP"), ("OUTPUT", "ACCEPT"), ("FORWARD", "DROP"))):
            reasons.append("defaultsChanged")
    for path in UFW_CONFIG[4:] + [Path("/etc/ufw/before.init"), Path("/etc/ufw/after.init")]:
        original = Path("/usr/share/ufw") / path.name
        if path.exists() and (not original.is_file() or path.read_bytes() != original.read_bytes()):
            reasons.append("customUfw")
    if any(p.is_symlink() for p in [*UFW_CONFIG, POLICY, HOOK, DROPIN]):
        reasons.append("customUfw")
    if (enabled and (not settings.exists() or any(not f.exists() for f in UFW_FILES))
            or not shutil.which("ufw") and any(f.exists() for f in UFW_FILES)):
        reasons.append("customUfw")
    if not saved:
        if POLICY.exists():
            reasons.append("invalidPolicy")
        if HOOK.exists() or DROPIN.exists():
            reasons.append("hookChanged")
        if enabled or entries:
            reasons.append("existingUfw" if enabled else "inactiveRules")
    else:
        if not enabled or saved.get("digest") != firewall_digest():
            reasons.append("policyChanged")
        if saved.get("ssh") != port:
            reasons.append("sshChanged")
        if saved.get("hook") != digest([HOOK, DROPIN]):
            reasons.append("hookChanged")
    kernel = {}
    try:
        kernel = kernel_rules()
        for prefix, family in (("ufw", 4), ("ufw6", 6)):
            rules = kernel[prefix, "INPUT"]
            if not enabled and "-P INPUT ACCEPT" not in rules:
                reasons.append("inputChain")
            if enabled and ("defaultsChanged" not in reasons and "-P INPUT DROP" not in rules
                            or f"-A INPUT -j {prefix}-before-input" not in rules):
                reasons.append("kernelChanged")
            if not saved and run("iptables" if family == 4 else "ip6tables",
                                 "-S", CHAIN, check=False):
                reasons.append("hookChanged")
            for line in rules:
                if line.startswith("-A INPUT") and not re.fullmatch(
                        rf"-A INPUT -j {prefix}-(?:before-logging|before|after-logging|after|reject|track)-input", line):
                    reasons.append("inputChain")
                    if len(entries) < 96:
                        entries.append(input_entry(line, family))
                    else:
                        reasons.append("incomplete")
        if enabled:
            if not disk_matches(kernel):
                reasons.append("kernelChanged")
            elif saved and "policyChanged" not in reasons:
                if "kernel" in saved:
                    if saved["kernel"] != kernel_digest(kernel):
                        reasons.append("kernelChanged")
                elif not live_rules_match(saved["ssh"], saved["rules"]):
                    reasons.append("kernelChanged")
    except Failure:
        if enabled or shutil.which("iptables") or shutil.which("ip6tables"):
            reasons.append("unreadable")
    return dict(entries=entries, reasons=list(dict.fromkeys(reasons)),
                inherited=bool(saved.get("inherited"))), firewall_proof(kernel, enabled)


def check_firewall(mode, proof):
    saved, port, enabled = policy(), ssh_port(), ufw_enabled()
    audit, current = audit_firewall(saved, port, enabled)
    require(current == proof, "changed")
    supported = {"existingUfw", "inactiveRules", "policyChanged", "sshChanged"}
    if mode == "replace":
        supported.update(("defaultsChanged", "sshRestricted"))
    require(mode in ("merge", "replace") and not set(audit["reasons"]) - supported,
            "firewallConflict")
    return audit


def installed(name):
    return run("dpkg-query", "-W", "-f=" + chr(36) + "{Status}", name, check=False) == "install ok installed"


def socket_snapshot():
    # Local socket inventory only. Never probe a remote port or return a
    # process name, command line, interface or private bind address.
    found = set()
    for line in run("ss", "-H", "-lntu", error="unsupported").splitlines():
        columns = line.split()
        proto = columns[0]
        host, number = columns[4].rsplit(":", 1)
        address = host.strip("[]").split("%")[0]
        if address != "*" and ipaddress.ip_address(address).is_loopback:
            continue
        if proto == "udp" and number in ("68", "546"):
            continue
        found.add((int(number), proto))
    return [dict(port=number, protocol=proto) for number, proto in sorted(found)]


def listeners():
    snapshot = socket_snapshot()
    # ss includes unconnected UDP clients. Give short-lived requests a
    # chance to close, then use the complete latest snapshot, including
    # every new port. Never exempt an entire high port range.
    if any(entry["protocol"] == "udp" for entry in snapshot):
        time.sleep(1)
        return socket_snapshot()
    return snapshot


def update_status():
    conf = run("apt-config", "dump", error="packages")
    origins = set(re.findall(r'(?m)^Unattended-Upgrade::Allowed-Origins:: "(.*?)";$', conf))
    base = "${distro_id}:${distro_codename}"
    security = base + "-security"
    supported = {base, security, "${distro_id}ESMApps:${distro_codename}-apps-security",
                 "${distro_id}ESM:${distro_codename}-infra-security"}
    present = installed("unattended-upgrades")
    conflict = (bool(origins - supported) or (present and security not in origins)
                or "Unattended-Upgrade::Origins-Pattern::" in conf
                or (UPDATES.exists() and UPDATES.read_text() != UPDATE_POLICY)
                or UPDATES.is_symlink())
    enabled = present and all(f'APT::Periodic::{name} "1";' in conf for name in
                              ("Unattended-Upgrade", "Update-Package-Lists"))
    enabled &= 'APT::Periodic::Enable "0";' not in conf
    enabled &= active("apt-daily.timer") and active("apt-daily-upgrade.timer")
    return bool(enabled), conflict


def docker_info():
    version = compose = ""
    conflict = False
    public = set()
    if shutil.which("docker"):
        version = run("docker", "version", "--format", "{{.Server.Version}}", check=False)
        compose = run("docker", "compose", "version", "--short", check=False)
        if not version:
            conflict = True
        else:
            for line in run("docker", "ps", "--format", "{{.Ports}}").splitlines():
                # Ranges require explicit handling instead of silently omitting ports.
                if re.search(r":\d+-\d+->", line):
                    conflict = True
                for port in re.findall(r":(\d+)->", line):
                    public.add(int(port))
            networks = run("docker", "network", "ls", "--format", "{{.ID}}").splitlines()
            if networks:
                configs = run("docker", "network", "inspect", "--format", "{{json .}}", *networks)
                for line in configs.splitlines():
                    net = json.loads(line)
                    conflict |= net["Driver"] not in ("bridge", "host", "null")
                    opts = net.get("Options") or {}
                    name = opts.get("com.docker.network.bridge.name", "docker0")
                    conflict |= name != "docker0" and not re.fullmatch("br-[a-f0-9]{12}", name)
                    conflict |= any(("gateway_mode" in k and v != "nat")
                                    or "trusted_host_interfaces" in k for k, v in opts.items())
    daemon = Path("/etc/docker/daemon.json")
    if daemon.exists():
        config = json.loads(daemon.read_text())
        conflict |= (config.get("iptables") is False or config.get("ip6tables") is False
                     or config.get("firewall-backend", "iptables") != "iptables"
                     or config.get("allow-direct-routing", False))
    if (Path("/var/lib/docker/containers").is_dir() and not version
            and any(Path("/var/lib/docker/containers").iterdir())):
        conflict = True
    return version, compose, sorted(public), bool(conflict)


def inspect():
    release, arch = platform_info()
    require(not active(PACKAGE_UNIT), "busy")
    require(shutil.disk_usage("/").free >= 500 * 1024**2, "noSpace")
    port = ssh_port()
    saved = policy()
    version, compose, public, conflict = docker_info()
    other_packages = any(installed(name) for name in
                         ("docker.io", "docker-compose", "docker-compose-v2", "docker-doc",
                          "podman-docker", "containerd", "runc"))
    custom_sources = any("download.docker.com" in f.read_text(errors="replace")
                         for f in [Path("/etc/apt/sources.list"), *Path("/etc/apt/sources.list.d").glob("*")]
                         if f != DOCKER_SOURCE and f.is_file() and f.suffix in (".sources", ".list"))
    agent = any(f.exists() for f in (AGENT_KEY, AGENT_UNIT, Path("/usr/local/bin/engicloud-agent")))
    agent_hash = ""
    if AGENT_KEY.is_file() and active("engicloud-agent"):
        key = AGENT_KEY.read_bytes().strip()
        if re.fullmatch(b"[a-f0-9]{64}", key):
            agent_hash = hashlib.sha256(key).hexdigest()
    updates_enabled, update_conflict = update_status()
    ssh_conflict, password_disabled, root_disabled = ssh_status()
    enabled = ufw_enabled()
    audit, proof = audit_firewall(saved, port, enabled)
    firewall_conflict = bool(audit["reasons"])
    if conflict:
        audit["reasons"].append("dockerNetwork")
    unverified_ports = bool(public) and (not saved or firewall_conflict)
    if unverified_ports:
        audit["reasons"].append("dockerPublished")
    facts = dict(release=release, arch=arch, sshPort=port, updatesEnabled=updates_enabled,
                 sshConflict=ssh_conflict, passwordDisabled=password_disabled, rootDisabled=root_disabled,
                 listeners=listeners(), updateConflict=update_conflict,
                 reboot=Path("/var/run/reboot-required").exists(), ufw=enabled,
                 rules=saved.get("rules", []), docker=version, compose=compose, published=public,
                 dockerGuard=bool(saved and version and check_chains(saved["rules"])),
                 firewallConflict=firewall_conflict, firewallAudit=audit,
                 networkConflict=conflict or unverified_ports,
                 packageConflict=not (version and compose) and
                    (other_packages or custom_sources or conflict or bool(public)),
                 agent=agent)
    state = digest([Path("/etc/machine-id"), SSH_MAIN, *SSH_CONFIG.parent.glob("*.conf"),
                    Path("/etc/docker/daemon.json"), POLICY, DOCKER_SOURCE, DOCKER_KEY,
                    Path("/var/lib/dpkg/status"), AGENT_UNIT, *UFW_CONFIG, UPDATES])
    return dict(facts=facts, stateHash=state, agentHash=agent_hash, firewallHash=proof, pending=GUARD.exists(),
                accessHash=digest([SSH_CONFIG, POLICY, HOOK, DROPIN]))


def packages(*args, seconds=1200):
    # The SSH command waits for a transient unit. A lost connection or a
    # deadline kills only the waiter, never dpkg mid-transaction. No secrets
    # or user arguments are passed to systemd. Do not forward package output.
    run("systemd-run", "--quiet", "--wait", "--collect", "--service-type=exec",
        "--unit=" + PACKAGE_UNIT, "--property=StandardOutput=null", "--property=StandardError=null",
        *(f"--setenv={k}={v}" for k, v in ENV.items()), *args, seconds=seconds, error="packages")


def apt(*args):
    packages("/usr/bin/apt-get", "-q", "-y", "--no-remove", "-o", "DPkg::Lock::Timeout=120",
             "-o", "Dpkg::Options::=--force-confold", *args)


def refresh():
    if shutil.which("cloud-init"):
        status = run("cloud-init", "status", "--wait", seconds=120, check=False)
        require(re.search(r"(?m)^status: (done|disabled)$", status), "packages")
    apt("-o", "APT::Update::Error-Mode=any", "update")


def updates():
    require(not update_status()[1], "updateConflict")
    refresh()
    apt("install", "unattended-upgrades")
    require(not update_status()[1], "updateConflict")
    write(UPDATES, UPDATE_POLICY, 0o644)
    require('Unattended-Upgrade::Automatic-Reboot "false";' in run("apt-config", "dump"), "packages")
    run("systemctl", "enable", "--now", "apt-daily.timer", "apt-daily-upgrade.timer",
        seconds=60, error="packages")
    packages("/usr/bin/unattended-upgrade", seconds=2100)
    require(update_status() == (True, False), "packages")


def docker():
    release, arch = platform_info()
    require(not inspect()["facts"]["packageConflict"], "packageConflict")
    refresh()
    apt("install", "ca-certificates", "curl")
    key = run("curl", "-fsS", "--max-time", "30", "https://download.docker.com/linux/ubuntu/gpg",
              seconds=35, error="docker") + "\n"
    require(hashlib.sha256(key.encode()).hexdigest() ==
            "1500c1f56fa9e26b9b8f42452a553675796ade0807cdce11975eb98170b3a570", "docker")
    suite = {"22.04": "jammy", "24.04": "noble"}[release]
    write(DOCKER_KEY, key, 0o644)
    write(DOCKER_SOURCE, f"Types: deb\nURIs: https://download.docker.com/linux/ubuntu\n"
          f"Suites: {suite}\nComponents: stable\nArchitectures: {arch}\nSigned-By: {DOCKER_KEY}\n", 0o644)
    refresh()
    apt("install", "docker-ce", "docker-ce-cli", "containerd.io", "docker-buildx-plugin",
        "docker-compose-plugin")
    run("systemctl", "enable", "--now", "docker.service", seconds=60, error="docker")
    run("docker", "info", error="docker")
    run("docker", "compose", "version", error="docker")


def valid_rules(rules, ssh):
    require(len(rules) <= 32, "invalid")
    for rule in rules:
        require(isinstance(rule, dict) and set(rule) == {"port", "protocol", "source"}, "invalid")
        port, proto, source = rule["port"], rule["protocol"], rule["source"]
        require(isinstance(source, str) and re.fullmatch(r"any|[a-fA-F0-9:./]+", source), "invalid")
        require(isinstance(port, int) and 1 <= port <= 65535 and proto in ("tcp", "udp")
                and not (proto == "tcp" and port in (ssh, 2375, 2376)), "invalid")
        if source != "any":
            net = ipaddress.ip_network(source)
            require(net.prefixlen and not net.network_address.is_unspecified
                    and not net.network_address.is_multicast, "invalid")


def docker_rules(rules, family):
    # Only forwarded traffic destined for Docker bridges. Preserve replies,
    # container egress and Docker's own network isolation and published-port checks.
    lines = [["-i", "docker+", "-j", "RETURN"], ["-i", "br-+", "-j", "RETURN"],
             ["-m", "conntrack", "--ctstate", "ESTABLISHED,RELATED", "-j", "RETURN"]]
    for rule in rules:
        src = rule["source"]
        if src != "any" and ipaddress.ip_network(src).version != family:
            continue
        prefix = [] if src == "any" else ["-s", src]
        lines.append([*prefix, "-p", rule["protocol"], "-m", "conntrack", "--ctstate", "DNAT",
                      "--ctorigdstport", str(rule["port"]), "-j", "RETURN"])
    return lines + [["-o", "docker+", "-j", "DROP"], ["-o", "br-+", "-j", "DROP"]]


def chains():
    for binary, family in (("iptables", 4), ("ip6tables", 6)):
        forward = run(binary, "-w", "5", "-S", "FORWARD", error="firewall")
        first = next((r for r in forward.splitlines() if r.startswith("-A ")
                      and r != f"-A FORWARD -j {CHAIN}"), "")
        parent = "DOCKER-USER" if first == "-A FORWARD -j DOCKER-USER" else "FORWARD"
        yield binary, family, parent


def check_chains(rules):
    for binary, family, parent in chains():
        jumps = run(binary, "-w", "5", "-S", parent, error="firewall").splitlines()
        entries = run(binary, "-w", "5", "-S", CHAIN, check=False).splitlines()
        expected = docker_rules(rules, family)
        if (next((r for r in jumps if r.startswith("-A ")), "") != f"-A {parent} -j {CHAIN}"
                or len(entries) != len(expected) + 1):
            return False
        try:
            for rule in expected:
                run(binary, "-w", "5", "-C", CHAIN, *rule, error="firewall")
        except Failure:
            return False
    return True


def apply_chains(rules):
    valid_rules(rules, 0)
    for binary, family, parent in chains():
        # Replace just our chain atomically. Never flush a system or Docker chain.
        commands = ["*filter", f":{CHAIN} - [0:0]", f"-F {CHAIN}"]
        for rule in docker_rules(rules, family):
            commands.append(f"-A {CHAIN} " + " ".join(rule))
        for name in ("FORWARD", "DOCKER-USER"):
            current = run(binary, "-w", "5", "-S", name, check=False).splitlines()
            for _ in range(current.count(f"-A {name} -j {CHAIN}")):
                commands.append(f"-D {name} -j {CHAIN}")
        commands.extend([f"-I {parent} 1 -j {CHAIN}", "COMMIT"])
        run(binary + "-restore", "--wait", "5", "--noflush",
            data=("\n".join(commands) + "\n").encode(), error="firewall")
    require(check_chains(rules), "firewall")


def clear_chains():
    for binary, _, _ in chains():
        if not run(binary, "-w", "5", "-S", CHAIN, check=False):
            continue
        for name in ("FORWARD", "DOCKER-USER"):
            run(binary, "-w", "5", "-D", name, "-j", CHAIN, check=False)
        run(binary, "-w", "5", "-F", CHAIN, error="firewall")
        run(binary, "-w", "5", "-X", CHAIN, error="firewall")


def ufw_rule(rule, delete=False):
    command = ["ufw"]
    if delete:
        command.append("delete")
    run(*command, "allow", "proto", rule["protocol"], "from", rule["source"],
        "to", "any", "port", str(rule["port"]), "comment", "EngiCloud",
        seconds=35, error="firewall")


def applies(entry, rule):
    if entry["direction"] != "in" or entry["protocol"] not in ("any", "other", rule["protocol"]):
        return False
    if rule["source"] != "any" and ipaddress.ip_network(rule["source"]).version != entry["family"]:
        return False
    if entry["ports"] != "any":
        spans = [list(map(int, item.split(":"))) for item in entry["ports"].split(",")]
        if not any(lo[0] <= rule["port"] <= lo[-1] for lo in spans):
            return False
    return (entry["source"] == "any" or rule["source"] == "any" or
            ipaddress.ip_network(rule["source"]).overlaps(ipaddress.ip_network(entry["source"])))


def merge_additions(entries, rules, port, enabled):
    ssh = dict(port=port, protocol="tcp", source="any")
    additions = {4: [], 6: []}
    # A running UFW already admitted this SSH connection. In particular, never
    # append an unrestricted SSH allow to a source-restricted or rate-limited one.
    if not enabled and not any(applies(e, ssh) for e in entries):
        additions = {4: [ssh], 6: [ssh]}
    for rule in rules:
        matches = [e for e in entries if applies(e, rule)]
        require(all(e["action"] == "allow" and not e["scoped"] and e["destination"] == "any"
                    and e["protocol"] != "other" and e["source"] == address(rule["source"], e["family"])
                    for e in matches), "firewallConflict")
        for family in (4, 6):
            if rule["source"] != "any" and ipaddress.ip_network(rule["source"]).version != family:
                continue
            if not any(e["family"] == family for e in matches):
                additions[family].append(rule)
    require(len(entries) + sum(map(len, additions.values())) <= 96, "firewallConflict")
    return additions


def render_allow(rule, family):
    # Write only the standard UFW tuple and matching filter entry. Both inputs
    # have already passed the same port and source checks as the CLI path.
    any_ip, prefix = ("0.0.0.0/0", "ufw") if family == 4 else ("::/0", "ufw6")
    proto, port = rule["protocol"], rule["port"]
    src = address(rule["source"], family)
    match = "" if src == "any" else " -s " + src
    return (f"\n### tuple ### allow {proto} {port} {any_ip} any {any_ip if src == 'any' else src} in"
            f" comment=456e6769436c6f7564\n-A {prefix}-user-input -p {proto} --dport {port}{match} -j ACCEPT\n")


def migrate_ufw(mode, audit, rules, port):
    enabled = ufw_enabled()
    merging = mode == "merge"
    if merging:
        additions = merge_additions(audit["entries"], rules, port, enabled)
    else:
        requested = [dict(port=port, protocol="tcp", source="any"), *rules]
        additions = {v: [r for r in requested if r["source"] == "any" or
                         ipaddress.ip_network(r["source"]).version == v] for v in (4, 6)}
    # Stage SSH and both families before one reload. Never call reset, disable
    # or flush, and never replace Ubuntu's before/after chains or logging policy.
    for path, family in zip(UFW_FILES, (4, 6)):
        if merging and not additions[family]:
            continue
        original = path.read_text()
        head, sep, body = original.partition("### RULES ###\n")
        require(bool(sep), "firewallConflict")
        previous, end, footer = body.partition("### END RULES ###")
        if not end:
            previous, footer = "", body
        block = previous if merging else ""
        block += "".join(render_allow(r, family) for r in additions[family])
        write(path, head + sep + block + "\n### END RULES ###\n" + footer, path.stat().st_mode & 0o777)
    if "defaultsChanged" in audit["reasons"]:
        require(not merging, "firewallConflict")
        defaults()
    if not enabled:
        run("ufw", "--force", "enable", seconds=60, error="firewall")
    elif not merging or any(additions.values()):
        run("ufw", "reload", seconds=60, error="firewall")
    require(ufw_enabled(), "firewall")
    current = kernel_rules()
    require(disk_matches(current) and all("-P INPUT DROP" in current[p, "INPUT"]
                                          for p in ("ufw", "ufw6")), "firewall")
    if merging:
        final, issue = read_ufw()
        require(not issue, "firewall")
        for family in (4, 6):
            expected = [e for e in audit["entries"] if e["family"] == family]
            expected += [ufw_entry(render_allow(r, family).splitlines()[1], family)
                         for r in additions[family]]
            require([e for e in final if e["family"] == family] == expected, "firewall")
    else:
        require(live_rules_match(port, rules), "firewall")


def defaults():
    run("ufw", "default", "deny", "incoming", seconds=45, error="firewall")
    run("ufw", "default", "deny", "routed", seconds=45, error="firewall")
    run("ufw", "default", "allow", "outgoing", seconds=45, error="firewall")


def firewall(params):
    saved, port, rules = policy(), ssh_port(), params["rules"]
    valid_rules(rules, port)
    state = guard_state(params["id"])
    mode = params["mode"]
    require(state["firewall"] and mode == state["mode"] and port == params["port"], "changed")
    version, _, public, conflict = docker_info()
    audit = check_firewall(mode, state["proof"])
    require(not conflict and not (public and (not saved or audit["reasons"])), "networkConflict")
    # The timer must not undo an administrator's edit that caused this
    # precondition to fail before EngiCloud even started writing.
    state["started"] = True
    write(GUARD / "state", json.dumps(state))
    inherited = False
    if audit["reasons"] or audit["inherited"]:
        migrate_ufw(mode, audit, rules, port)
        inherited = mode == "merge"
    else:
        # For a new host or a fully managed policy, use UFW's incremental CLI.
        if not saved:
            ufw_rule(dict(port=port, protocol="tcp", source="any"))
        for rule in saved.get("rules", []):
            if rule not in rules:
                require(mode == "replace", "firewallConflict")
                ufw_rule(rule, delete=True)
        for rule in rules:
            if rule not in saved.get("rules", []):
                ufw_rule(rule)
        if not saved:
            defaults()
            run("ufw", "--force", "enable", seconds=60, error="firewall")
        require(ufw_enabled() and live_rules_match(port, rules), "firewall")
    if version:
        write(HOOK, program)
        write(DROPIN, f"[Service]\nExecStartPost=/usr/bin/python3 -I {HOOK} --docker\n", 0o644)
        run("systemctl", "daemon-reload", seconds=40, error="firewall")
        apply_chains(rules)
    write(POLICY, json.dumps(dict(ssh=port, rules=rules, digest=firewall_digest(), inherited=inherited,
                                  kernel=kernel_digest(kernel_rules()), hook=digest([HOOK, DROPIN]))))


def harden(params):
    # Only restrict logins. A future run must never undo previously enabled protections.
    require(not ssh_status()[0], "sshConflict")
    lines = SSH_CONFIG.read_text().splitlines() if SSH_CONFIG.exists() else []
    if params["password"]:
        lines.extend(sorted(SSH_PASSWORD))
    if params["root"]:
        lines.append(SSH_ROOT)
    write(SSH_CONFIG, "\n".join(dict.fromkeys(lines)) + "\n", 0o644)
    run("/usr/sbin/sshd", "-t", error="access")
    effective = run("/usr/sbin/sshd", "-T", error="access").splitlines()
    require(all(line.lower() in effective for line in lines), "access")
    run("systemctl", "reload", "ssh.service", error="access")


def arm(params):
    require(not GUARD.exists() and not BOOT_UNIT.exists(), "busy")
    if params["hardening"]:
        require(not ssh_status()[0], "sshConflict")
    proof = params["proof"]
    if params["firewall"]:
        check_firewall(params["mode"], proof)
        if not shutil.which("ufw"):
            require(not any(path.exists() for path in UFW_FILES), "firewallConflict")
            refresh()
            apt("install", "ufw")
            # Installing a missing UFW may add only a clean, inactive policy.
            audit, proof = audit_firewall(policy(), ssh_port(), ufw_enabled())
            require(not audit["reasons"] and not audit["entries"] and not ufw_enabled(), "changed")
        require(all(entry in params["listeners"] for entry in listeners()), "changed")
        check_firewall(params["mode"], proof)
    paths = []
    if params["firewall"]:
        paths += [*UFW_CONFIG, POLICY, HOOK, DROPIN]
    if params["hardening"]:
        paths.append(SSH_CONFIG)
    with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
        # Move an independent subdirectory, leaving the temporary parent empty.
        stage = Path(tmp) / "pending"
        stage.mkdir(mode=0o700)
        for n, path in enumerate(paths):
            require(not path.is_symlink(), "firewallConflict")
            if path.exists():
                shutil.copy2(path, stage / str(n))
        write(stage / "state", json.dumps(dict(id=params["id"], files=list(map(str, paths)),
              active=params["firewall"] and ufw_enabled(), firewall=params["firewall"],
              hardening=params["hardening"], mode=params["mode"], proof=proof,
              started=not params["firewall"],
              kernel=kernel_digest(kernel_rules()) if params["firewall"] else "")))
        write(stage / "restore.py", program)
        stage.rename(GUARD)
    try:
        # Transient systemd timers do not survive reboot. If the host reboots
        # before commit, restore the same local snapshot during the next boot.
        write(BOOT_UNIT, f"""[Unit]
Description=Restore unconfirmed EngiCloud access settings after restart
ConditionPathExists={GUARD}/state
After=ufw.service ssh.service docker.service
[Service]
Type=oneshot
ExecStart=/usr/bin/python3 -I {GUARD}/restore.py --restore
[Install]
WantedBy=multi-user.target
""", 0o644)
        run("systemctl", "enable", BOOT_UNIT.name, seconds=60, error="access")
        run("systemd-run", "--quiet", "--unit=" + TIMER, "--on-active=240s",
            "--timer-property=AccuracySec=1s", "/usr/bin/python3", "-I",
            str(GUARD / "restore.py"), "--restore", error="access")
        require(active(TIMER + ".timer"), "access")
    except Failure:
        run("systemctl", "stop", TIMER + ".timer", check=False)
        disarm()
        raise


def disarm():
    run("systemctl", "disable", BOOT_UNIT.name, check=False)
    BOOT_UNIT.unlink(missing_ok=True)
    shutil.rmtree(GUARD)


def guard_state(job=None):
    require(GUARD.is_dir(), "unknown")
    state = json.loads((GUARD / "state").read_text())
    require(job is None or state["id"] == job, "unknown")
    return state


def restore(job=None):
    state = guard_state(job)
    if not state.get("started", True):
        if job:
            run("systemctl", "stop", TIMER + ".timer", check=False)
        disarm()
        return
    failures = []
    if state["firewall"] and not state["active"]:
        run("ufw", "--force", "disable", seconds=None, check=False)
    for n, filename in enumerate(state["files"]):
        source, path = GUARD / str(n), Path(filename)
        if source.exists():
            write(path, source.read_bytes(), source.stat().st_mode & 0o777)
        else:
            path.unlink(missing_ok=True)
    if state["hardening"]:
        try:
            run("/usr/sbin/sshd", "-t", error="access")
            run("systemctl", "reload-or-restart", "ssh.service", error="access")
        except Failure as exc:
            failures.append(exc)
    if state["firewall"]:
        if state["active"]:
            # A full reload rebuilds INPUT for both families. Never kill it
            # halfway through. The worker bounds its wait independently.
            if not ufw_enabled():
                run("ufw", "--force", "enable", seconds=None, error="firewall")
            # The snapshot belongs to this job, even when no EngiCloud policy
            # existed before it. Verify the original kernel order after reload.
            run("ufw", "reload", seconds=None, error="firewall")
            require(kernel_digest(kernel_rules()) == state["kernel"], "firewall")
        require(ufw_enabled() == state["active"], "firewall")
        if state["active"]:
            require(firewall_proof(kernel_rules(), True) == state["proof"], "firewall")
        if HOOK.exists():
            apply_chains(policy()["rules"])
        else:
            clear_chains()
        run("systemctl", "daemon-reload", seconds=40, error="firewall")
    if failures:
        raise failures[0]
    if job:
        run("systemctl", "stop", TIMER + ".timer", check=False)
    disarm()


def agent(params):
    domain = params.get("domain", "")
    label = r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?"
    require(len(domain) <= 253 and re.fullmatch(rf"{label}(?:\.{label})+", domain), "agent")
    token = params["token"]
    require(re.fullmatch("[a-f0-9]{64}", token), "invalid")
    if not shutil.which("curl"):
        refresh()
        apt("install", "ca-certificates", "curl")
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "installer"
        run("curl", "-fsS", "--max-time", "45", "-o", str(path),
            f"https://{domain}/projects/engicloud/install/install.sh", seconds=50, error="agent")
        require(hashlib.sha256(path.read_bytes()).hexdigest() == params["sha256"], "agent")
        run("/bin/sh", str(path), data=(token + "\n").encode(), seconds=140, error="agent")


def perform(params):
    platform_info()
    op = params["op"]
    if op == "inspect":
        return inspect()
    if op == "reconnect":
        return {}
    ROOT.mkdir(mode=0o700, exist_ok=True)
    with (ROOT / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if op != "restore":
            require(not active(PACKAGE_UNIT), "busy")
        if op in ("updates", "docker", "agent"):
            require(not GUARD.exists(), "busy")
            if op == "updates":
                updates()
            elif op == "docker":
                docker()
            else:
                agent(params)
        elif op == "arm":
            arm(params)
        elif op == "restore":
            restore(params.get("id"))
        elif op in ("firewall", "hardening", "commit"):
            guard_state(params["id"])
            require(active(TIMER + ".timer"), "access")
            if op == "firewall":
                firewall(params)
            elif op == "hardening":
                harden(params)
            else:
                run("systemctl", "stop", TIMER + ".timer", error="access")
                disarm()
        else:
            raise Failure("invalid")
    return {}


if __name__ == "__main__":
    os.environ.clear()
    os.environ.update(ENV)
    if "request" in globals():
        try:
            print(json.dumps(perform(request)))
        except Failure as failure:
            print(json.dumps({"error": str(failure)}))
        except Exception:
            print(json.dumps({"error": "interrupted"}))
    elif sys.argv[1:] == ["--restore"]:
        perform({"op": "restore"})
    elif sys.argv[1:] == ["--docker"]:
        apply_chains(policy()["rules"])
    else:
        sys.exit(2)
