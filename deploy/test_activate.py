import io
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import activate

OLD = 'a' * 40
NEW = 'b' * 40


def bundle(extra=None):
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode='w:gz') as archive:
        files = {
            'index.html': b'<script src="/projects/engicloud/assets/main.js"></script>',
            'assets/main.js': b'export {}',
            'revision.txt': NEW.encode(),
        }
        files.update(extra or {})
        for name, value in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(value)
            archive.addfile(info, io.BytesIO(value))
    data.seek(0)
    return data


class PublishTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve() / 'live'
        self.releases = self.root / 'releases'
        (self.releases / OLD).mkdir(parents=True)
        (self.root / 'current').symlink_to('releases/' + OLD)
        overrides = patch.multiple(activate, ROOT=self.root, RELEASES=self.releases)
        overrides.start()
        self.addCleanup(overrides.stop)

    def publish(self):
        activate.activate(NEW, 'panel.example.org', bundle())

    @patch.object(activate, 'check')
    def test_publish_and_rollback(self, check):
        self.publish()
        self.assertEqual((self.root / 'current').resolve().name, NEW)
        activate.activate('rollback', 'panel.example.org')
        self.assertEqual((self.root / 'current').resolve().name, OLD)
        self.assertEqual(check.call_count, 2)

    @patch.object(activate, 'check', side_effect=RuntimeError('bad response'))
    def test_failed_verification_restores_prior_release(self, _check):
        with self.assertRaises(RuntimeError):
            self.publish()
        self.assertEqual((self.root / 'current').resolve().name, OLD)

    @patch.object(activate, 'check')
    def test_reused_release_requires_every_asset_to_match(self, check):
        self.publish()
        activate.activate('rollback', 'panel.example.org')
        (self.releases / NEW / 'assets/main.js').write_bytes(b'changed')
        with self.assertRaisesRegex(ValueError, 'different content'):
            self.publish()
        self.assertEqual((self.root / 'current').resolve().name, OLD)
        self.assertEqual(check.call_count, 2)

    def test_rejects_unexpected_files_and_broken_asset_paths(self):
        for override in [{'../file': b''}, {'.env': b''}, {'assets/probe.sh':b''},
                         {'index.html': b'<script src="/assets/main.js"></script>'},
                         {'revision.txt': OLD.encode()}]:
            with self.subTest(override=override), tempfile.TemporaryDirectory() as d:
                with self.assertRaises(ValueError):
                    activate.unpack(bundle(override), Path(d), NEW)


if __name__ == '__main__':
    unittest.main()
