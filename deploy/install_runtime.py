"""Remote end of runtime.py. Only the operator with SSH access supplies a release."""

from contextlib import closing
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import shutil
import socket
import sqlite3
import stat
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = Path.home() / 'engicloud'
BASE = ROOT / 'runtime'
CONFIGS = ('compose.yaml', 'Caddyfile')
FILES = {'engicloud-core', 'downloads/install.sh', 'downloads/engicloud-agent-x86_64',
         'downloads/engicloud-agent-aarch64', 'revision.txt', *CONFIGS}
SCHEMA_VERSION = 40
MAX_RUNTIME_BYTES = 40 * 1024 * 1024
DEFAULT_MIGRATION_WAIT = 3600


def migration_timeout(value):
    if not re.fullmatch(r'[0-9]{2,4}', value) or not 30 <= int(value) <= 7200:
        raise SystemExit('ENGICLOUD_MIGRATION_TIMEOUT_SECONDS must be between 30 and 7200')
    return int(value)


def verify_key(db, path):
    # A SQLite snapshot alone is insufficient for a schema 40 restart.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as key:
        meta = os.fstat(fd)
        if (not stat.S_ISREG(meta.st_mode) or stat.S_IMODE(meta.st_mode) != 0o600
                or meta.st_size != 32 or meta.st_nlink != 1):
            raise ValueError('Invalid instance.key format or permissions')
        fingerprint = hashlib.sha256(key.read(32)).hexdigest()
    if db.execute('SELECT fingerprint FROM instance_key LIMIT 2').fetchall() != [(fingerprint,)]:
        raise ValueError('Instance key does not match this database')


def database_version(path):
    # Match Core's upgrade guard. A read-only connection includes committed WAL pages.
    if not path.exists():
        return None
    with closing(sqlite3.connect(path.as_uri() + '?mode=ro', uri=True)) as db:
        version, = db.execute('PRAGMA user_version').fetchone()
        if version > SCHEMA_VERSION:
            raise ValueError('Database requires a newer Core')
        if version not in (0, 31, SCHEMA_VERSION):
            raise ValueError('Unknown database version')
        if version == SCHEMA_VERSION:
            verify_key(db, path.with_name('instance.key'))
        if db.execute("SELECT 1 FROM sqlite_master WHERE name='servers'").fetchone():
            return version
        if version:
            raise ValueError('Incomplete database')
        return None


def can_restart(release, path):
    # Trust only releases that passed the check for this schema, including
    # on repeated attempts after an interrupted upgrade. Legacy Core used 0.
    if not release:
        return False
    try:
        version = database_version(path)
        marker = release / 'schema-version'
        if version == 0:
            return not marker.exists()
        return version is not None and marker.read_text() == str(version)
    except (OSError, ValueError, sqlite3.Error):
        return False


def verify_agents(stage):
    lines = [line.strip() for line in (stage / 'downloads/install.sh').read_text().splitlines()]
    for branch, arch in [('x86_64', 'x86_64'), ('aarch64|arm64', 'aarch64')]:
        agent = (stage / ('downloads/engicloud-agent-' + arch)).read_bytes()
        digest = hashlib.sha256(agent).hexdigest()
        matches = [line for line in lines if line.startswith(branch + ')')]
        if matches != [f'{branch}) arch={arch}; digest={digest} ;;']:
            raise ValueError(f'Installer and {arch} agent do not match')


def unpack(stream, stage, revision):
    names = set()
    total = 0
    with tarfile.open(fileobj=stream, mode='r|gz') as archive:
        for entry in archive:
            total += entry.size
            if not entry.isfile() or entry.name not in FILES or total > MAX_RUNTIME_BYTES:
                raise ValueError('Unexpected runtime archive entry')
            file = stage / entry.name
            file.parent.mkdir(exist_ok=True)
            with archive.extractfile(entry) as src, file.open('xb') as dst:
                shutil.copyfileobj(src, dst)
            file.chmod(0o755 if entry.name == 'engicloud-core' else 0o644)
            names.add(entry.name)
    if names != FILES or (stage / 'revision.txt').read_text().strip() != revision:
        raise ValueError('Missing file or revision mismatch')
    verify_agents(stage)


def link(name, release):
    temp = BASE / ('.' + name + '-' + str(os.getpid()))
    temp.symlink_to(release.relative_to(BASE))
    temp.replace(BASE / name)


def host_addresses():
    interfaces = json.loads(subprocess.check_output(['ip', '-j', 'address', 'show']))
    addresses = {str(ipaddress.ip_address(addr['local'])) for interface in interfaces
                 for addr in interface['addr_info'] if 'local' in addr}
    if not addresses:
        raise ValueError('Cannot determine deployment host addresses')
    return sorted(addresses)


def worker_ready():
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(1)
        try:
            client.connect(str(ROOT / 'ssh-ipc/ssh.sock'))
            return True
        except OSError:
            return False


def check(stage, migration_wait=0):
    domain = sys.argv[2]
    deadline = time.monotonic() + migration_wait if migration_wait else None
    attempts = 15
    while attempts and (deadline is None or time.monotonic() < deadline):
        args = ['curl', '-fsS', '--max-time', '5', '--resolve', f'{domain}:443:127.0.0.1']
        base = f'https://{domain}/projects/engicloud/'
        try:
            status = json.loads(subprocess.check_output(args + [base + 'api/v1/session']))
            # The first API response ends the upgrade grace period. An installer
            # mismatch or a failed worker still gets the ordinary short check.
            deadline = None
            protocol = json.loads(subprocess.check_output(args + [base + 'api/v1/agent/protocol']))
            script = subprocess.check_output(args + [base + 'install/install.sh'])
            if (isinstance(status, dict) and status.get('authenticated') is False
                    and isinstance(protocol, dict) and protocol.get('protocol') == 2
                    and worker_ready()
                    and script == (stage / 'downloads/install.sh').read_bytes()):
                return
        except (ValueError, subprocess.CalledProcessError):
            pass
        if deadline is None:
            attempts -= 1
        time.sleep(1)
    raise RuntimeError('EngiCloud API, installer or SSH worker did not pass startup checks')


def deploy(revision, migration_wait=DEFAULT_MIGRATION_WAIT):
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise ValueError('Invalid revision')
    os.umask(0o022)
    os.chdir(ROOT)
    private = ROOT / 'private'
    private.mkdir(mode=0o700, exist_ok=True)
    private.chmod(0o700)
    ipc = ROOT / 'ssh-ipc'
    ipc.mkdir(mode=0o700, exist_ok=True)
    ipc.chmod(0o700)
    # The optional site updater is reachable from Core only, never from the SSH worker.
    updates = ROOT / 'site-ipc'
    updates.mkdir(mode=0o700, exist_ok=True)
    updates.chmod(0o700)
    # Both containers need to exclude the host's public interfaces, which
    # are not visible on their isolated Docker bridges.
    with tempfile.NamedTemporaryFile('w', dir=ipc, delete=False) as out:
        out.write(','.join(host_addresses()))
    Path(out.name).replace(ipc / 'host-addresses')
    releases = BASE / 'releases'
    releases.mkdir(exist_ok=True, parents=True)
    existing = (BASE / 'current').resolve() if (BASE / 'current').exists() else None
    previous = {name: (ROOT / name).read_bytes() for name in CONFIGS}
    database = private / 'core.sqlite3'
    version = database_version(database)
    if existing and version is None:
        raise ValueError('Existing runtime has no usable database')
    if version is None or version == SCHEMA_VERSION:
        migration_wait = 0
    with tempfile.TemporaryDirectory(dir=ROOT) as incoming:
        stage = Path(incoming) / 'runtime'
        stage.mkdir()
        unpack(sys.stdin.buffer, stage, revision)
        target = releases / (revision + '-' + str(time.time_ns()))
        stage.rename(target)
    switched = False
    try:
        for name in CONFIGS:
            shutil.copyfile(target / name, ROOT / name)
        subprocess.run(['docker', 'compose', 'config', '--quiet'], check=True)
        link('current', target)
        switched = True
        if existing and all(previous[name] == (target / name).read_bytes() for name in CONFIGS):
            # Core and the isolated SSH worker must use the same protocol revision.
            subprocess.run(['docker', 'compose', 'up', '-d', '--pull', 'never', '--force-recreate',
                            'ssh-worker', 'core'], check=True)
        else:
            subprocess.run(['docker', 'compose', 'up', '-d', '--pull', 'never', '--force-recreate',
                            'core', 'ssh-worker', 'static'], check=True)
        check(target, migration_wait)
        if database_version(database) != SCHEMA_VERSION:
            raise RuntimeError('Core did not activate the expected schema')
        (target / 'schema-version').write_text(str(SCHEMA_VERSION))
    except BaseException:
        if switched:
            # Stop writers before inspecting the final WAL state or changing
            # the executable behind a container with restart: unless-stopped.
            subprocess.run(['docker', 'compose', 'rm', '-sf', 'core', 'ssh-worker'], check=True)
            if existing:
                link('current', existing)
            else:
                (BASE / 'current').unlink(missing_ok=True)
        for name, data in previous.items():
            (ROOT / name).write_bytes(data)
        if switched:
            restart = ['docker', 'compose', 'up', '-d', '--pull', 'never', '--force-recreate']
            if not can_restart(existing, database):
                subprocess.run(restart + ['--no-deps', 'static'], check=True)
                raise RuntimeError('Runtime files restored. Core and SSH worker remain stopped. '
                                   'Verify database compatibility before restarting.')
            subprocess.run(restart, check=True)
        raise
    if existing:
        link('previous', existing)
    for old in releases.iterdir():
        if old not in (existing, target) and re.fullmatch('[0-9a-f]{40}-[0-9]+', old.name):
            shutil.rmtree(old)
    print('EngiCloud runtime live:', revision)


if __name__ == '__main__':
    import fcntl

    with (ROOT / 'publish.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        wait = migration_timeout(sys.argv[3]) if len(sys.argv) > 3 else DEFAULT_MIGRATION_WAIT
        deploy(sys.argv[1], wait)
