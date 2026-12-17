import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest

import install_runtime


class RuntimeArchiveTest(unittest.TestCase):
    revision = "a" * 40

    def payload(self, *, extra=None, bad_agent=False):
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as tar:
            files = {name: name.encode() for name in install_runtime.FILES}
            files["revision.txt"] = self.revision.encode()
            files["downloads/install.sh"] = b" ".join(
                hashlib.sha256(data).hexdigest().encode()
                for name, data in files.items() if "agent-" in name
            )
            if extra:
                files[extra] = b"unexpected"
            if bad_agent:
                files["downloads/engicloud-agent-aarch64"] = b"different release"
            for name, data in files.items():
                item = tarfile.TarInfo(name)
                item.size = len(data)
                tar.addfile(item, io.BytesIO(data))
        archive.seek(0)
        return archive

    def test_only_core_is_executable(self):
        with tempfile.TemporaryDirectory() as directory:
            stage = Path(directory)
            install_runtime.unpack(self.payload(), stage, self.revision)
            self.assertEqual((stage / "engicloud-core").stat().st_mode & 0o777, 0o755)
            self.assertEqual((stage / "downloads/install.sh").stat().st_mode & 0o777, 0o644)

    def test_rejects_unexpected_files_and_mismatched_releases(self):
        for data, revision in [(self.payload(extra="../other"), self.revision),
                               (self.payload(bad_agent=True), self.revision),
                               (self.payload(), "b" * 40)]:
            with tempfile.TemporaryDirectory() as directory, self.assertRaises(ValueError):
                install_runtime.unpack(data, Path(directory), revision)
