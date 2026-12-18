"""Publish an already built site branch via the operator's existing Git and SSH access."""

import argparse
from pathlib import Path
import re
import shlex
import subprocess

import settings

REPO = 'origin'
HERE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--expect-revision', metavar='SHA',
                      help='Require the full source commit SHA before activating the site')
    mode.add_argument('--rollback', action='store_true', help='Swap current and previous deployments')
    args = parser.parse_args()
    if args.expect_revision is not None and not re.fullmatch('[0-9a-f]{40}', args.expect_revision):
        parser.error('Expected a full lowercase source commit SHA')
    payload = b''
    action = 'rollback'
    if not args.rollback:
        subprocess.run(['git', 'fetch', '--no-tags', REPO, 'refs/heads/site'], cwd=HERE.parent, check=True)
        commit = subprocess.check_output(['git', 'rev-parse', 'FETCH_HEAD'], cwd=HERE.parent, text=True).strip()
        action = subprocess.check_output(['git', 'show', commit + ':revision.txt'], cwd=HERE.parent,
                                         text=True).strip()
        if not re.fullmatch('[0-9a-f]{40}', action):
            raise SystemExit('Expected a release produced by Publish EngiCloud')
        if args.expect_revision is not None and action != args.expect_revision:
            raise SystemExit(f'Expected {args.expect_revision} but the published source is {action}')
        payload = subprocess.check_output(['git', 'archive', '--format=tar.gz', commit,
                                           'index.html', 'assets', 'revision.txt'], cwd=HERE.parent)
        print(f'Publishing EngiCloud {action}', flush=True)

    installer = (HERE / 'activate.py').read_text()
    command = shlex.join(['python3', '-c', installer, action, settings.domain()])
    subprocess.run(['ssh', '-o', 'ConnectTimeout=20', settings.name('ENGICLOUD_SSH_TARGET'), command], input=payload, check=True)


if __name__ == '__main__':
    main()
