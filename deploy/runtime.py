"""Install a locally built or GitHub Actions runtime in the existing site deployment."""

from pathlib import Path
import io
import os
import re
import shlex
import subprocess
import sys
import tarfile

import install_runtime
import settings

HERE = Path(__file__).resolve().parent
PAYLOAD = ('engicloud-core', 'downloads/install.sh', 'downloads/engicloud-agent-x86_64',
           'downloads/engicloud-agent-aarch64', 'revision.txt')


def add_template(archive, path, name, values):
    content = path.read_bytes()
    for key, value in values.items():
        marker = f'@{key}@'.encode()
        if content.count(marker) != 1:
            raise SystemExit(f'Expected one {marker.decode()} in {name}')
        content = content.replace(marker, value.encode())
    item = tarfile.TarInfo(name)
    item.size = len(content)
    archive.addfile(item, io.BytesIO(content))


def create_archive(path, domain, network):
    try:
        install_runtime.verify_agents(path)
    except ValueError as error:
        raise SystemExit(str(error)) from error
    fields = {'ENGICLOUD_DOMAIN': domain}
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode='w:gz', format=tarfile.USTAR_FORMAT) as archive:
        for name in PAYLOAD:
            if name == 'downloads/install.sh':
                add_template(archive, path / name, name, fields)
            else:
                archive.add(path / name, arcname=name, recursive=False)
        add_template(archive, HERE / 'Caddyfile', 'Caddyfile', fields)
        add_template(archive, HERE / 'compose.yaml', 'compose.yaml',
                     dict(fields, ENGICLOUD_PROXY_NETWORK=network))
        if sum(item.size for item in archive.getmembers()) > install_runtime.MAX_RUNTIME_BYTES:
            raise SystemExit('Runtime archive exceeds the unpacked size limit')
    return buf.getvalue()


def main():
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent / 'target/runtime'
    revision = (path / 'revision.txt').read_text().strip()
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise SystemExit('Invalid release revision')
    domain = settings.domain()
    host = settings.name('ENGICLOUD_SSH_TARGET')
    network = settings.name('ENGICLOUD_PROXY_NETWORK')
    payload = create_archive(path, domain, network)
    remote = (HERE / 'install_runtime.py').read_text()
    args = ['python3', '-c', remote, revision, domain]
    timeout = os.environ.get('ENGICLOUD_MIGRATION_TIMEOUT_SECONDS')
    if timeout is not None:
        args.append(str(install_runtime.migration_timeout(timeout)))
    command = shlex.join(args)
    subprocess.run(['ssh', '-o', 'ConnectTimeout=20', host, command], input=payload, check=True)


if __name__ == '__main__':
    main()
