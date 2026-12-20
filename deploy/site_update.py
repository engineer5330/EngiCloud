"""One request from Core over a private systemd socket. No credentials or shell input."""

import fcntl
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import activate
import settings

REPO = 'engineer5330/EngiCloud'
REMOTE = f'https://github.com/{REPO}.git'
GIT_ENV = {'PATH': '/usr/bin:/bin', 'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': '/dev/null',
           'GIT_TERMINAL_PROMPT': '0', 'GIT_ALLOW_PROTOCOL': 'https'}
SHA = re.compile('[0-9a-f]{40}')
PANEL = ('web', 'package.json', 'pnpm-lock.yaml', 'pnpm-workspace.yaml', '.github/workflows/publish.yml')
CORE = ('core', 'protocol', 'Cargo.toml', 'Cargo.lock', 'deploy/Caddyfile', 'deploy/compose.yaml')


def revision(value):
    if not isinstance(value, str) or not SHA.fullmatch(value):
        raise ValueError('Invalid revision')
    return value


def github(path):
    # Fixed public repository. Do not use curl credentials or follow redirects.
    response = subprocess.check_output([
        'curl', '-q', '-fsS', '--max-time', '10', '--max-filesize', '2097152',
        '-H', 'Accept: application/vnd.github+json', f'https://api.github.com/repos/{REPO}/{path}'
    ], stdin=subprocess.DEVNULL)
    return json.loads(response)


def verified(source, tree):
    """Match the exact static tree to the successful publication for this source SHA."""
    runs = github(f'actions/runs?branch=main&head_sha={source}&per_page=30')['workflow_runs']
    latest = {}
    for run in runs:
        if (run['head_sha'] == source and run['head_branch'] == 'main'
                and run['event'] in ('push', 'workflow_dispatch')
                and run['head_repository']['full_name'] == REPO):
            latest.setdefault(run['path'], run)
    for name in ('checks', 'publish'):
        run = latest.get(f'.github/workflows/{name}.yml')
        if not run or run['conclusion'] != 'success':
            return False
        run_id = int(run['id'])
        jobs = github(f'actions/runs/{run_id}/jobs')['jobs']
        passed = {job['name'] for job in jobs if job['conclusion'] == 'success'}
        required = {'verify'} if name == 'checks' else {'build', 'publish ' + tree}
        if not required.issubset(passed):
            return False
    return True


def git(repo, *args):
    # A fresh bare repository never checks out or executes code from either branch.
    return subprocess.check_output(
        ['git', '-c', 'http.followRedirects=false', *args], cwd=repo,
        env=GIT_ENV, stdin=subprocess.DEVNULL, timeout=10,
    )


def ref(repo, name):
    return revision(git(repo, 'rev-parse', '--verify', name).decode().strip())


def entries(repo, commit, paths):
    result = git(repo, 'ls-tree', commit, '--', *paths).splitlines()
    if len(result) != len(paths):
        raise ValueError('Incomplete source tree')
    return result


def installed():
    release = (activate.ROOT / 'current').resolve(strict=True)
    if release.parent != activate.RELEASES or release.name != (release / 'revision.txt').read_text().strip():
        raise ValueError('Unexpected live release')
    return revision(release.name)


def inspect(repo, request, current):
    git(repo, 'init', '-q', '--bare', '--template=', '--initial-branch=local')
    git(repo, 'fetch', '-q', '--no-tags', '--depth=1', REMOTE, 'refs/heads/site:refs/heads/site')
    site = ref(repo, 'refs/heads/site')
    source = revision(git(repo, 'show', site + ':revision.txt').decode().strip())
    candidate = dict(current=current, revision=source, site=site)
    if request['action'] == 'apply' and any(request[k] != v for k, v in candidate.items()):
        return dict(status='stale')
    # Fetch commit history and tree identities, not the full history of source files.
    git(repo, 'fetch', '-q', '--no-tags', '--filter=blob:none', REMOTE, 'refs/heads/main:refs/heads/main')
    main = ref(repo, 'refs/heads/main')
    if (git(repo, 'merge-base', current, source).decode().strip() != current
            or git(repo, 'merge-base', source, main).decode().strip() != source
            or entries(repo, source, PANEL) != entries(repo, main, PANEL)):
        return dict(status='pending', **candidate)
    if current == source:
        return dict(status='current', **candidate)
    if not verified(source, ref(repo, site + '^{tree}')):
        return dict(status='pending', **candidate)
    runtime = revision((activate.ROOT.parent / 'runtime/current/revision.txt').read_text().strip())
    if runtime != source and entries(repo, runtime, CORE) != entries(repo, source, CORE):
        return dict(status='requiresCore', **candidate)
    return dict(status='available', **candidate)


def update(request):
    apply = request.get('action') == 'apply'
    if apply:
        if set(request) != {'action', 'current', 'revision', 'site'}:
            raise ValueError('Unexpected fields')
        for key in ('current', 'revision', 'site'):
            revision(request[key])
    elif request != {'action': 'check'}:
        raise ValueError('Unexpected request')

    with (activate.ROOT.parent / 'publish.lock').open('a') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return dict(status='busy')
        current = installed()
        if apply and request['current'] != current:
            return dict(status='stale')
        with tempfile.TemporaryDirectory() as repo:
            result = inspect(repo, request, current)
            if not apply or result['status'] != 'available':
                return result
            site = result['site']
            bundle = git(repo, 'archive', '--format=tar.gz', site, 'index.html', 'assets', 'revision.txt')
            heads = git(repo, 'ls-remote', '--refs', REMOTE, 'refs/heads/site', 'refs/heads/main')
            expected = {site + '\trefs/heads/site', ref(repo, 'refs/heads/main') + '\trefs/heads/main'}
            if set(heads.decode().splitlines()) != expected or current != installed():
                return dict(status='stale')
            try:
                live = activate.activate(result['revision'], settings.domain(), io.BytesIO(bundle))
            except (Exception, SystemExit):
                return dict(status='failed')
            return dict(status='updated', current=live, revision=live, site=site)


def respond(stream):
    try:
        line = stream.readline(1025)
        if len(line) <= 1024 and line.endswith(b'\n'):
            request = json.loads(line)
            if isinstance(request, dict):
                return update(request)
    except Exception:
        # The IPC response must not expose command output or filesystem details.
        pass
    return dict(status='unavailable')


if __name__ == '__main__':
    print(json.dumps(respond(sys.stdin.buffer)), flush=True)
