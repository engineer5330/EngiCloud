"""Install a locally built or GitHub Actions runtime in the existing site deployment."""

from pathlib import Path
import io
import re
import shlex
import subprocess
import sys
import tarfile

HERE = Path(__file__).resolve().parent
PAYLOAD = ('engicloud-core', 'downloads/install.sh', 'downloads/engicloud-agent-x86_64',
           'downloads/engicloud-agent-aarch64', 'revision.txt')


def main():
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent / 'target/runtime'
    revision = (path / 'revision.txt').read_text().strip()
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise SystemExit('Invalid release revision')
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode='w:gz', format=tarfile.USTAR_FORMAT) as archive:
        for name in PAYLOAD:
            archive.add(path / name, arcname=name, recursive=False)
        for name in ('compose.yaml', 'Caddyfile'):
            archive.add(HERE / name, arcname=name, recursive=False)
    remote = (HERE / 'install_runtime.py').read_text()
    command = shlex.join(['python3', '-c', remote, revision])
    subprocess.run(['ssh', '-o', 'ConnectTimeout=20', 'example-host', command], input=buf.getvalue(), check=True)


if __name__ == '__main__':
    main()
