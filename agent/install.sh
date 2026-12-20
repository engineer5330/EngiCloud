#!/bin/sh
# Rendered with the release's agent digests by deploy/runtime.sh.
set -eu
umask 077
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
exec 9>/run/engicloud-agent-install.lock
flock -n 9 || { echo 'Installation already in progress' >&2; exit 1; }
service=engicloud-agent.service
unit=/etc/systemd/system/engicloud-agent.service
bin=/usr/local/bin/engicloud-agent
dir=/etc/engicloud-agent
upgrade=no
active=no
if [ "$#" = 1 ] && [ "$1" = --upgrade ]; then
  upgrade=yes
  # Never attach an existing credential to another installation or API.
  if ! { [ -d "$dir" ] && [ ! -L "$dir" ] &&
    [ -f "$dir/key" ] && [ ! -L "$dir/key" ] &&
    [ -f "$unit" ] && [ ! -L "$unit" ] && [ -x "$bin" ] && [ ! -L "$bin" ] &&
    [ "$(stat -c %u:%a "$dir/key")" = 0:600 ] &&
    awk 'NR!=1 || length!=64 || /[^a-fA-F0-9]/ {exit 1} END {if (NR!=1) exit 1}' "$dir/key" &&
    grep -Fxq "ExecStart=$bin run $base/api/v1" "$unit" &&
    grep -Fxq "LoadCredential=key:$dir/key" "$unit"; }; then
    echo 'Missing or conflicting service identity. Installation unchanged.' >&2
    exit 1
  fi
  if systemctl is-active --quiet "$service"; then active=yes; fi
elif [ "$#" != 0 ]; then
  echo 'Usage: install.sh [--upgrade]' >&2
  exit 1
elif [ -L "$dir" ] || [ -e "$dir/key" ] || [ -L "$dir/key" ] ||
     [ -e "$unit" ] || [ -L "$unit" ] || [ -e "$bin" ] || [ -L "$bin" ]; then
  echo 'Existing or partial installation. Verify ownership before using --upgrade.' >&2
  exit 1
fi

# Each rename stays on its destination filesystem, including on a separate /usr.
work=$(mktemp -d "$(dirname "$bin")/.engicloud.XXXXXX")
units=
rollback=no
cleanup() {
  result=$?
  trap - EXIT
  if [ "$rollback" = yes ]; then
    echo 'Upgrade failed. Restoring previous service.' >&2
    mv -f "$work/old" "$bin"
    mv -f "$units/old" "$unit"
    systemctl daemon-reload
    if [ "$active" = yes ]; then systemctl restart "$service"; fi
  fi
  rm -rf "$work"
  if [ -n "$units" ]; then rm -rf "$units"; fi
  exit "$result"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
units=$(mktemp -d "$(dirname "$unit")/.engicloud.XXXXXX")
curl --proto '=https' -fsS --max-time 90 "$base/install/engicloud-agent-$arch" -o "$work/agent"
printf '%s  %s\n' "$digest" "$work/agent" | sha256sum -c - >/dev/null
chmod 0755 "$work/agent"
cat > "$units/new" <<UNIT
[Unit]
Description=EngiCloud Agent
After=network-online.target
Wants=network-online.target

[Service]
DynamicUser=yes
StateDirectory=engicloud-agent
StateDirectoryMode=0700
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
MemoryMax=96M
UMask=0077

[Install]
WantedBy=multi-user.target
UNIT
chmod 0644 "$units/new"
if [ "$upgrade" = yes ]; then
  "$work/agent" check "$base/api/v1"
  cp -p "$bin" "$work/old"
  cp -p "$unit" "$units/old"
  rollback=yes
else
  install -d -m 0700 "$dir"
  # enroll exclusively creates the credential; no key on stdout or in argv.
  if ! "$work/agent" enroll "$base/api/v1" "$dir/key"; then
    if [ -f "$dir/key" ] && [ ! -s "$dir/key" ]; then rm -f "$dir/key"; fi
    exit 1
  fi
fi
mv -f "$work/agent" "$bin"
mv -f "$units/new" "$unit"
systemctl daemon-reload
if [ "$upgrade" = no ]; then
  systemctl enable --now "$service"
  systemctl is-active --quiet "$service"
elif [ "$active" = yes ]; then
  systemctl restart "$service"
  systemctl is-active --quiet "$service"
fi
rollback=no
