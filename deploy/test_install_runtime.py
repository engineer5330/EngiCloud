import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import install_runtime


class RuntimeArchiveTest(unittest.TestCase):
    revision = "a" * 40

    def test_excludes_deployment_host_ipv4_and_ipv6(self):
        interfaces = b'[{"addr_info":[{"local":"192.0.2.2"},{"local":"2001:db8:0:0::1"}]}]'
        with patch.object(install_runtime.subprocess, 'check_output', return_value=interfaces):
            self.assertEqual(install_runtime.host_addresses(), ['192.0.2.2', '2001:db8::1'])

    def test_worker_check_does_not_trust_a_stale_socket(self):
        with patch.object(install_runtime.socket, 'socket') as factory:
            client = factory.return_value.__enter__.return_value
            client.connect.side_effect = ConnectionRefusedError
            self.assertFalse(install_runtime.worker_ready())
            client.connect.side_effect = None
            self.assertTrue(install_runtime.worker_ready())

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
