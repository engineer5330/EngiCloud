from contextlib import redirect_stderr
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import publish


class SourceTest(unittest.TestCase):
    def test_unexpected_revision_stops_before_archiving_or_connecting(self):
        with patch.object(sys, 'argv', ['publish.py', '--expect-revision', '2' * 40]), patch.object(
            subprocess, 'run'
        ) as run, patch.object(subprocess, 'check_output', side_effect=['3' * 40, '1' * 40]) as read:
            with self.assertRaisesRegex(SystemExit, 'published source'):
                publish.main()
            self.assertEqual(read.call_count, 2)
            self.assertEqual([call.args[0][:2] for call in run.call_args_list], [['git', 'fetch']])
    def test_invalid_revision_and_rollback_combination_refuse_before_fetch(self):
        for args in (['--expect-revision', 'abc'], ['--expect-revision', '1' * 40, '--rollback']):
            with self.subTest(args=args), patch.object(sys, 'argv', ['publish.py', *args]), patch.object(
                subprocess, 'run'
            ) as run, redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    publish.main()
                self.assertEqual(error.exception.code, 2)
                run.assert_not_called()

    @patch.dict(os.environ, ENGICLOUD_DOMAIN='panel.example.org', ENGICLOUD_SSH_TARGET='demo')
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
                    self.assertEqual(command[-2], 'demo')
                    self.assertTrue(command[-1].endswith(' panel.example.org'))
                    received.append(kwargs['input'])
                    return
                return run(command, **kwargs)

            for args in ([], ['--expect-revision', '1' * 40]):
                with self.subTest(args=args), patch.multiple(publish, HERE=here, REPO=str(repo)), patch.object(
                    sys, 'argv', ['publish.py', *args]
                ), patch.object(subprocess, 'run', invoke):
                    publish.main()
                    self.assertEqual(len(received), 1)
                    with tarfile.open(fileobj=io.BytesIO(received.pop())) as archive:
                        self.assertEqual(archive.extractfile('index.html').read(), b'published')
                        self.assertIn('assets/test.js', archive.getnames())
