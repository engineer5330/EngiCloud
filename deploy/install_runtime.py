"""Remote end of runtime.py. Only the operator with SSH access supplies a release."""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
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


def unpack(stream, stage, revision):
    names = set()
    total = 0
    with tarfile.open(fileobj=stream, mode='r|gz') as archive:
        for entry in archive:
            total += entry.size
            if not entry.isfile() or entry.name not in FILES or total > 40 * 1024 * 1024:
                raise ValueError('Unexpected runtime archive entry')
            file = stage / entry.name
            file.parent.mkdir(exist_ok=True)
            with archive.extractfile(entry) as src, file.open('xb') as dst:
                shutil.copyfileobj(src, dst)
            file.chmod(0o755 if entry.name == 'engicloud-core' else 0o644)
            names.add(entry.name)
    if names != FILES or (stage / 'revision.txt').read_text().strip() != revision:
        raise ValueError('Missing file or revision mismatch')
    script = (stage / 'downloads/install.sh').read_text()
    for arch in ('x86_64', 'aarch64'):
        agent = (stage / ('downloads/engicloud-agent-' + arch)).read_bytes()
        if hashlib.sha256(agent).hexdigest() not in script:
            raise ValueError('Installer and agent do not match')


def link(name, release):
    temp = BASE / ('.' + name + '-' + str(os.getpid()))
    temp.symlink_to(release.relative_to(BASE))
    temp.replace(BASE / name)


def check(stage):
    for _ in range(15):
        args = ['curl', '-fsS', '--max-time', '5', '--resolve', 'panel.example.invalid:443:127.0.0.1']
        base = 'https://panel.example.invalid/projects/engicloud/'
        try:
            status = json.loads(subprocess.check_output(args + [base + 'api/v1/session']))
            script = subprocess.check_output(args + [base + 'install/install.sh'])
            if status.get('authenticated') is False and script == (stage / 'downloads/install.sh').read_bytes():
                return
        except (ValueError, subprocess.CalledProcessError):
            pass
        time.sleep(1)
    raise RuntimeError('EngiCloud API or installer did not pass the HTTPS check')


def deploy(revision):
    if not re.fullmatch('[0-9a-f]{40}', revision):
        raise ValueError('Invalid revision')
    os.umask(0o022)
    os.chdir(ROOT)
    private = ROOT / 'private'
    private.mkdir(mode=0o700, exist_ok=True)
    private.chmod(0o700)
    releases = BASE / 'releases'
    releases.mkdir(exist_ok=True, parents=True)
    existing = (BASE / 'current').resolve() if (BASE / 'current').exists() else None
    previous = {name: (ROOT / name).read_bytes() for name in CONFIGS}
    with tempfile.TemporaryDirectory(dir=ROOT) as incoming:
        stage = Path(incoming) / 'runtime'
        stage.mkdir()
        unpack(sys.stdin.buffer, stage, revision)
        target = releases / (revision + '-' + str(time.time_ns()))
        stage.rename(target)
    try:
        link('current', target)
        for name in CONFIGS:
            shutil.copyfile(target / name, ROOT / name)
        subprocess.run(['docker', 'compose', 'config', '--quiet'], check=True)
        if existing and all(previous[name] == (target / name).read_bytes() for name in CONFIGS):
            # Both services mount the whole runtime tree. Core reads the new symlink at startup.
            subprocess.run(['docker', 'compose', 'restart', 'core'], check=True)
        else:
            subprocess.run(['docker', 'compose', 'up', '-d', '--pull', 'never', '--force-recreate',
                            'core', 'static'], check=True)
        check(target)
    except BaseException:
        if existing:
            link('current', existing)
        else:
            subprocess.run(['docker', 'compose', 'rm', '-sf', 'core'], check=False)
            (BASE / 'current').unlink(missing_ok=True)
        for name, data in previous.items():
            (ROOT / name).write_bytes(data)
        subprocess.run(['docker', 'compose', 'up', '-d', '--pull', 'never', '--force-recreate'], check=True)
        raise
    if existing:
        link('previous', existing)
    for old in releases.iterdir():
        if old not in (existing, target) and re.fullmatch('[0-9a-f]{40}-[0-9]+', old.name):
            shutil.rmtree(old)
    print('EngiCloud runtime live:', revision)


if __name__ == '__main__':
    with (ROOT / 'publish.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        deploy(sys.argv[1])
