"""Run the live Playwright suite against a fresh local Core, without an SSH worker."""

import os
from pathlib import Path
import subprocess
import tempfile


def main():
    root = Path(__file__).resolve().parents[1]
    env = os.environ.copy()
    for key in ('ENGICLOUD_URL', 'ENGICLOUD_SSH_SOCKET'):
        env.pop(key, None)
    with tempfile.TemporaryDirectory(prefix='engicloud-e2e-') as data:
        env.update(ENGICLOUD_TEST_DATA=data, ENGICLOUD_MANAGED_CORE='1')
        return subprocess.run(
            ['pnpm', '--dir', 'web', 'exec', 'playwright', 'test', 'core.spec.ts'],
            cwd=root, env=env,
        ).returncode


if __name__ == '__main__':
    raise SystemExit(main())
