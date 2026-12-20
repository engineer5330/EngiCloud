"""Validate and switch a static release while the caller holds publish.lock."""

import filecmp
import fcntl
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = (Path.home() / 'engicloud' / 'live').resolve()
RELEASES = ROOT / 'releases'
PREFIX = '/projects/engicloud/'
ALLOWED = re.compile(r'(?:index\.html|revision\.txt|assets/[A-Za-z0-9_.-]+\.(?:js|css|svg|woff2))')


def unpack(stream, folder, revision):
    total = 0
    with tarfile.open(fileobj=stream, mode='r|gz') as archive:
        for entry in archive:
            if entry.isdir() and entry.name == 'assets':
                continue
            total += entry.size
            if not entry.isfile() or not ALLOWED.fullmatch(entry.name) or total > 32 * 1024 * 1024:
                raise ValueError('Unexpected release file or size')
            path = folder / entry.name
            path.parent.mkdir(exist_ok=True)
            with archive.extractfile(entry) as content, path.open('xb') as output:
                shutil.copyfileobj(content, output)
    if (folder / 'revision.txt').read_text().strip() != revision:
        raise ValueError('Revision mismatch')
    html = (folder / 'index.html').read_text()
    urls = re.findall(r'(?:href|src)="([^"]+)"', html)
    if not any(url.endswith('.js') for url in urls):
        raise ValueError('No JavaScript entry')
    for url in urls:
        name = url.removeprefix(PREFIX)
        if not url.startswith(PREFIX) or not ALLOWED.fullmatch(name) or not (folder / name).is_file():
            raise ValueError('Missing or incorrectly prefixed asset')


def link(name, destination):
    temp = ROOT / ('.' + name + '-' + str(os.getpid()))
    temp.symlink_to(destination.relative_to(ROOT))
    temp.replace(ROOT / name)


def check(folder, domain):
    html = (folder / 'index.html').read_bytes()
    script = re.search(rb'src="(/projects/engicloud/assets/[\w.-]+\.js)"', html)
    if not script:
        raise ValueError('Missing script')
    asset = script.group(1).decode()
    for url, expected in [(PREFIX, html), (PREFIX+'servers/de-01', html),
                          (asset, (folder / asset.removeprefix(PREFIX)).read_bytes())]:
        result = subprocess.check_output([
            'curl', '-q', '-fsS', '--noproxy', '*', '--max-time', '15', '--resolve', f'{domain}:443:127.0.0.1',
            f'https://{domain}' + url
        ])
        if result != expected:
            raise RuntimeError('Origin returned an unexpected response for ' + url)


def same_files(stage, target):
    if target.is_symlink() or not target.is_dir():
        return False
    paths = {p.relative_to(stage) for p in stage.rglob('*')}
    if paths != {p.relative_to(target) for p in target.rglob('*')}:
        return False
    for name in paths:
        saved = target / name
        if saved.is_symlink():
            return False
        if (stage / name).is_dir():
            if not saved.is_dir():
                return False
        elif not saved.is_file() or not filecmp.cmp(stage / name, saved, shallow=False):
            return False
    return True


def activate(revision, domain, stream=None):
    os.umask(0o022)
    previous = (ROOT / 'current').resolve(strict=True)
    if previous.parent != RELEASES:
        raise ValueError('Unknown current deployment')
    if revision == 'rollback':
        target = (ROOT / 'previous').resolve(strict=True)
        if target.parent != RELEASES:
            raise ValueError('Unknown previous deployment')
    else:
        if not re.fullmatch('[0-9a-f]{40}', revision):
            raise ValueError('Expected a commit SHA')
        target = RELEASES / revision
        with tempfile.TemporaryDirectory(dir=ROOT.parent) as incoming:
            stage = Path(incoming) / 'site'
            stage.mkdir()
            unpack(stream, stage, revision)
            if not target.exists():
                stage.rename(target)
            elif not same_files(stage, target):
                raise ValueError('Revision already exists with different content')
    if target != previous:
        link('current', target)
    try:
        check(target, domain)
        if target != previous:
            link('previous', previous)
    except BaseException:
        link('current', previous)
        raise
    if target != previous:
        try:
            for folder in RELEASES.iterdir():
                if folder not in (previous, target) and re.fullmatch('[a-f0-9]{40}', folder.name):
                    shutil.rmtree(folder)
        except OSError:
            # The switch and health checks already succeeded. Retry cleanup next time.
            print('Could not clean up an older site release', file=sys.stderr)
    return target.name


if __name__ == '__main__':
    with (ROOT.parent / 'publish.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        print('EngiCloud live:', activate(sys.argv[1], sys.argv[2], sys.stdin.buffer))
