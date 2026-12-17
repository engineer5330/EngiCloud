import io
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import publish


class SourceTest(unittest.TestCase):
    def test_site_archive_uses_release_root_without_local_files(self):
        with tempfile.TemporaryDirectory() as base:
            repo = Path(base)
            here = repo / 'deploy'
            here.mkdir()
            (here / 'activate.py').write_text('# receiver')
            (repo / 'assets').mkdir()
            (repo / 'assets' / 'test.js').write_text('export {}')
            (repo / 'revision.txt').write_text('1' * 40)
            (repo / 'index.html').write_text('published')
            for args in [
                ['init', '-q', '-b', 'site'],
                ['add', 'assets', 'index.html', 'revision.txt'],
                ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', 'commit', '-qm', 'test'],
            ]:
                subprocess.run(['git', *args], cwd=repo, check=True)
            (repo / 'index.html').write_text('unpublished')
            received = []
            run = subprocess.run

            def invoke(command, **kwargs):
                if command[0] == 'ssh':
                    received.append(kwargs['input'])
                    return
                return run(command, **kwargs)

            with patch.multiple(publish, HERE=here, REPO=str(repo)), patch.object(
                sys, 'argv', ['publish.py']
            ), patch.object(subprocess, 'run', invoke):
                publish.main()
            with tarfile.open(fileobj=io.BytesIO(received[0])) as archive:
                self.assertEqual(archive.extractfile('index.html').read(), b'published')
                self.assertIn('assets/test.js', archive.getnames())
