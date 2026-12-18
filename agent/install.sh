#!/bin/sh
# Rendered with the release's agent digests by deploy/runtime.sh.
set -eu
base=https://@ENGICLOUD_DOMAIN@/projects/engicloud
case "$base" in *@*) echo 'Installer requires deployment configuration' >&2; exit 1 ;; esac
test "$(id -u)" = 0 || { echo 'Run as root' >&2; exit 1; }
test "$(uname)" = Linux && test -d /run/systemd/system || { echo 'Linux with systemd required' >&2; exit 1; }
version=$(systemctl --version | awk 'NR==1 {print $2}')
test "$version" -ge 247 || { echo 'systemd 247 or newer required' >&2; exit 1; }
case "$(uname -m)" in
  x86_64) arch=x86_64; digest=@AMD64@ ;;
  aarch64|arm64) arch=aarch64; digest=@ARM64@ ;;
  *) echo 'Supported architectures: x86_64, aarch64' >&2; exit 1 ;;
esac
unit=/etc/systemd/system/engicloud-agent.service
bin=/usr/local/bin/engicloud-agent
dir=/etc/engicloud-agent
if [ -e "$dir/key" ] || [ -e "$unit" ] || [ -e "$bin" ]; then
  echo 'EngiCloud Agent is already installed. Refusing to replace it.' >&2
  exit 1
fi
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsS --max-time 90 "$base/install/engicloud-agent-$arch" -o "$work/agent"
printf '%s  %s\n' "$digest" "$work/agent" | sha256sum -c - >/dev/null
cat > "$work/unit" <<UNIT
[Unit]
Description=EngiCloud Agent
After=network-online.target
Wants=network-online.target

[Service]
DynamicUser=yes
LoadCredential=key:$dir/key
ExecStart=$bin run $base/api/v1
Restart=on-failure
RestartPreventExitStatus=77
RestartSec=15
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
CapabilityBoundingSet=
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK
LockPersonality=yes
MemoryDenyWriteExecute=yes
UMask=0077

[Install]
WantedBy=multi-user.target
UNIT
install -d -m 0700 "$dir"
install -m 0755 "$work/agent" "$bin"
if ! "$bin" enroll "$base/api/v1" >"$work/key"; then
  rm -f "$bin"
  exit 1
fi
install -m 0600 "$work/key" "$dir/key"
install -m 0644 "$work/unit" "$unit"
systemctl daemon-reload
systemctl enable --now engicloud-agent.service
systemctl is-active engicloud-agent.service
