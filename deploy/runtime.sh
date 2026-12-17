#!/bin/sh
# Build on a workstation or in CI. No development tools are needed on the host.
set -eu
cd "$(dirname "$0")/.."
out=target/runtime
mkdir -p "$out/downloads"
cargo build --locked --release --workspace --target x86_64-unknown-linux-musl
cargo build --locked --release -p engicloud-agent --target aarch64-unknown-linux-musl
cp target/x86_64-unknown-linux-musl/release/engicloud-core "$out/"
for arch in x86_64 aarch64; do
  cp "target/$arch-unknown-linux-musl/release/engicloud-agent" "$out/downloads/engicloud-agent-$arch"
done
python3 - "$out" <<'PY'
import hashlib, pathlib, sys
directory = pathlib.Path(sys.argv[1]) / 'downloads'
script = pathlib.Path('agent/install.sh').read_text()
for field, arch in [('@AMD64@', 'x86_64'), ('@ARM64@', 'aarch64')]:
    script = script.replace(field, hashlib.sha256((directory / ('engicloud-agent-' + arch)).read_bytes()).hexdigest())
(directory / 'install.sh').write_text(script)
PY
sh -n "$out/downloads/install.sh"
git rev-parse HEAD > "$out/revision.txt"
