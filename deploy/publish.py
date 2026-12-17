"""Publish an already built site branch via the operator's existing Git and SSH access."""

import argparse
from pathlib import Path
import re
import shlex
import subprocess

REPO = 'https://github.com/engineer5330/EngiCloud.git'
HERE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--rollback', action='store_true', help='Swap current and previous deployments')
    args = parser.parse_args()
    payload = b''
    action = 'rollback'
    if not args.rollback:
        subprocess.run(['git', 'fetch', '--no-tags', REPO, 'refs/heads/site'], cwd=HERE.parent, check=True)
        commit = subprocess.check_output(['git', 'rev-parse', 'FETCH_HEAD'], cwd=HERE.parent, text=True).strip()
        action = subprocess.check_output(['git', 'show', commit + ':revision.txt'], cwd=HERE.parent,
                                         text=True).strip()
        if not re.fullmatch('[0-9a-f]{40}', action):
            raise SystemExit('Expected a release produced by Publish EngiCloud')
        payload = subprocess.check_output(['git', 'archive', '--format=tar.gz', commit,
                                           'index.html', 'assets', 'revision.txt'], cwd=HERE.parent)
        print(f'Publishing EngiCloud {action}', flush=True)

    installer = (HERE / 'activate.py').read_text()
    command = shlex.join(['python3', '-c', installer, action])
    subprocess.run(['ssh', '-o', 'ConnectTimeout=20', 'example-host', command], input=payload, check=True)


if __name__ == '__main__':
    main()
