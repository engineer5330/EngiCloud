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
    def test_rejects_unsafe_inputs(self):
        for host in ('', '-oProxyCommand=id', 'user@host', 'demo server', 'host;id'):
            with patch.dict(os.environ, ENGICLOUD_SSH_TARGET=host), self.assertRaises(SystemExit):
                settings.name('ENGICLOUD_SSH_TARGET')
        for value in ('', 'example.org/extra', 'user@example.org', 'a..b', 'a.b:80', 'a.b\n', 'a.$b'):
            with patch.dict(os.environ, ENGICLOUD_DOMAIN=value), self.assertRaises(SystemExit):
                settings.domain()

    @patch.dict(os.environ, EXAMPLE)
    def test_renders_only_the_private_archive(self):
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
            source.write_text('unconfigured script')
            with patch.object(sys, 'argv', ['runtime.py', tmp]), patch.object(subprocess, 'run') as send:
                with self.assertRaises(SystemExit):
                    runtime.main()
                send.assert_not_called()
