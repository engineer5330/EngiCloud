import hashlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import runtime
import settings

EXAMPLE = dict(ENGICLOUD_DOMAIN='Panel.example.org', ENGICLOUD_SSH_TARGET='demo',
               ENGICLOUD_PROXY_NETWORK='demo-proxy')


class SettingsTest(unittest.TestCase):
    def test_backup_policy_is_resolved_only_for_core_on_the_host(self):
        defaults = {'HOURS': 24, 'DAYS': 7, 'LIMIT': 7, 'RESERVE_MB': 512, 'MAX_MB': 10000}
        values = dict(ENGICLOUD_DOMAIN='panel.example.org', ENGICLOUD_PROXY_NETWORK='demo-proxy')
        data = io.BytesIO()
        with patch.dict(os.environ, ENGICLOUD_BACKUP_HOURS='17'), tarfile.open(fileobj=data, mode='w') as tar:
            runtime.add_template(tar, runtime.HERE / 'compose.yaml', 'compose.yaml', values)
        data.seek(0)
        with tarfile.open(fileobj=data) as tar:
            compose = tar.extractfile('compose.yaml').read().decode()
        core, others = compose.split('\n  ssh-worker:\n')
        env = core.split('    environment:\n')[1].split('    volumes:\n')[0]
        for suffix, default in defaults.items():
            key = 'ENGICLOUD_BACKUP_' + suffix
            self.assertIn(f'      {key}: "${{{key}:-{default}}}"', env.splitlines())
        self.assertIn('      SQLITE_TMPDIR: /data', env.splitlines())
        self.assertIn('      - ./private:/data', core.splitlines())
        self.assertNotIn('ENGICLOUD_BACKUP_', others)
        self.assertNotIn('./private:', others)
        worker, static = others.split('\n  static:\n')
        self.assertIn('ENGICLOUD_DOMAIN: &domain "panel.example.org"', env)
        self.assertIn('ENGICLOUD_HOST_ADDRESSES: /ipc/host-addresses', env)
        self.assertIn('ENGICLOUD_DOMAIN: *domain', worker)
        self.assertIn('ENGICLOUD_SSH_HOST_ADDRESSES: /ipc/host-addresses', worker)
        self.assertIn('      - ./ssh-ipc:/ipc:ro', core.splitlines())
        self.assertIn('      - ./site-ipc:/site-ipc:ro', core.splitlines())
        self.assertIn('ENGICLOUD_SITE_UPDATE_SOCKET: /site-ipc/update.sock', env)
        self.assertNotIn('site-ipc', others)
        self.assertNotIn('/ipc', static)
        self.assertIn('    networks: [internal, core-outbound]', core.splitlines())
        self.assertIn('    networks: [ssh-outbound]', worker.splitlines())
        self.assertNotIn('ports:', compose)

    def test_rejects_unsafe_inputs(self):
        for value in ('', '29', '7201', '-1', '300;id', '45m', '30\n'):
            with self.assertRaises(SystemExit):
                runtime.install_runtime.migration_timeout(value)
        for host in ('', '-oProxyCommand=id', 'user@host', 'demo server', 'host;id'):
            with patch.dict(os.environ, ENGICLOUD_SSH_TARGET=host), self.assertRaises(SystemExit):
                settings.name('ENGICLOUD_SSH_TARGET')
        for value in ('', 'example.org/extra', 'user@example.org', 'a..b', 'a.b:80', 'a.b\n', 'a.$b'):
            with patch.dict(os.environ, ENGICLOUD_DOMAIN=value), self.assertRaises(SystemExit):
                settings.domain()

    @patch.dict(os.environ, EXAMPLE)
    def test_renders_only_the_private_archive(self):
        os.environ.pop('ENGICLOUD_MIGRATION_TIMEOUT_SECONDS', None)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'downloads').mkdir()
            (root / 'revision.txt').write_text('a' * 40)
            (root / 'engicloud-core').write_bytes(b'core')
            script = (runtime.HERE.parent / 'agent/install.sh').read_text()
            for arch, marker in [('x86_64', '@AMD64@'), ('aarch64', '@ARM64@')]:
                (root / 'downloads' / ('engicloud-agent-' + arch)).write_bytes(arch.encode())
                script = script.replace(marker, hashlib.sha256(arch.encode()).hexdigest())
            source = root / 'downloads/install.sh'
            source.write_text(script)
            with patch.object(sys, 'argv', ['runtime.py', tmp]), patch.object(subprocess, 'run') as send:
                runtime.main()
                cmd = send.call_args.args[0]
                self.assertEqual(cmd[-2], 'demo')
                self.assertTrue(cmd[-1].endswith(' panel.example.org'))
                data = send.call_args.kwargs['input']
                with patch.dict(os.environ, ENGICLOUD_MIGRATION_TIMEOUT_SECONDS='7200'):
                    runtime.main()
                    self.assertTrue(send.call_args.args[0][-1].endswith(' panel.example.org 7200'))
                with patch.dict(os.environ, ENGICLOUD_MIGRATION_TIMEOUT_SECONDS='7201'):
                    with self.assertRaises(SystemExit):
                        runtime.main()
                with patch.object(runtime.install_runtime, 'MAX_RUNTIME_BYTES', 1):
                    with self.assertRaisesRegex(SystemExit, 'size limit'):
                        runtime.main()
                self.assertEqual(send.call_count, 2)
            self.assertEqual(source.read_text(), script)
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                for name in ['downloads/install.sh', 'compose.yaml', 'Caddyfile']:
                    content = archive.extractfile(name).read()
                    self.assertIn(b'panel.example.org', content)
                    self.assertNotIn(b'@ENGICLOUD_', content)
                    if name == 'compose.yaml':
                        self.assertIn(b'demo-proxy', content)
                    if name == 'downloads/install.sh':
                        subprocess.run(['sh', '-n'], input=content, check=True)
                        self.assertIn(b'base=https://panel.example.org/projects/engicloud', content)
            amd = hashlib.sha256(b'x86_64').hexdigest()
            arm = hashlib.sha256(b'aarch64').hexdigest()
            swapped = script.replace(amd, '@AMD64@').replace(arm, amd).replace('@AMD64@', arm)
            with patch.object(sys, 'argv', ['runtime.py', tmp]), patch.object(subprocess, 'run') as send:
                for invalid in (swapped, 'unconfigured script'):
                    source.write_text(invalid)
                    with self.assertRaises(SystemExit):
                        runtime.main()
                send.assert_not_called()
