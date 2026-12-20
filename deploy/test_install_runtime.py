from contextlib import closing
import hashlib
import io
from pathlib import Path
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import install_runtime


class RuntimeArchiveTest(unittest.TestCase):
    revision = "a" * 40

    def make_schema40(self, db, path):
        key = path.with_name('instance.key')
        key.write_bytes(bytes(range(32)))
        key.chmod(0o600)
        db.executescript('PRAGMA user_version=40; CREATE TABLE instance_key (fingerprint TEXT)')
        db.execute('INSERT INTO instance_key VALUES (?)', (hashlib.sha256(key.read_bytes()).hexdigest(),))
        db.commit()
        return key

    def test_excludes_deployment_host_ipv4_and_ipv6(self):
        interfaces = b'[{"addr_info":[{"local":"192.0.2.2"},{"local":"2001:db8:0:0::1"}]}]'
        with patch.object(install_runtime.subprocess, 'check_output', return_value=interfaces):
            self.assertEqual(install_runtime.host_addresses(), ['192.0.2.2', '2001:db8::1'])
        with patch.object(subprocess, 'check_output', return_value=b'[]'), self.assertRaises(ValueError):
            install_runtime.host_addresses()

    def test_worker_check_does_not_trust_a_stale_socket(self):
        with patch.object(install_runtime.socket, 'socket') as factory:
            client = factory.return_value.__enter__.return_value
            client.connect.side_effect = ConnectionRefusedError
            self.assertFalse(install_runtime.worker_ready())
            client.connect.side_effect = None
            self.assertTrue(install_runtime.worker_ready())

    def test_migration_detection_reads_wal_without_creating_a_database(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'core.sqlite3'
            self.assertIsNone(install_runtime.database_version(path))
            self.assertFalse(path.exists())
            with closing(sqlite3.connect(path)) as db:
                db.execute('PRAGMA journal_mode=WAL')
                db.execute('PRAGMA wal_autocheckpoint=0')
                self.assertIsNone(install_runtime.database_version(path))
                db.execute('CREATE TABLE servers (id TEXT)')
                self.assertEqual(install_runtime.database_version(path), 0)
                db.execute('PRAGMA user_version=31')
                self.assertEqual(install_runtime.database_version(path), 31)
                self.make_schema40(db, path)
                self.assertEqual(install_runtime.database_version(path), 40)
                for unsupported in (32, 41):
                    db.execute(f'PRAGMA user_version={unsupported}')
                    with self.assertRaises(ValueError):
                        install_runtime.database_version(path)

    def test_schema40_requires_its_private_key_even_for_rollback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / 'core.sqlite3'
            (root / 'schema-version').write_text('40')
            with closing(sqlite3.connect(path)) as db:
                db.execute('CREATE TABLE servers (id TEXT)')
                key = self.make_schema40(db, path)
                self.assertTrue(install_runtime.can_restart(root, path))
                key.chmod(0o640)
                self.assertFalse(install_runtime.can_restart(root, path))
                key.chmod(0o600)
                key.write_bytes(bytes(32))
                self.assertFalse(install_runtime.can_restart(root, path))
                moved = key.rename(root / 'lost')
                self.assertFalse(install_runtime.can_restart(root, path))
                moved.write_bytes(bytes(range(32)))
                key.symlink_to(moved)
                self.assertFalse(install_runtime.can_restart(root, path))

    def test_incomplete_existing_instance_stops_before_switch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base = root / 'runtime'
            release = base / 'releases/previous'
            release.mkdir(parents=True)
            (base / 'current').symlink_to(release)
            for name in install_runtime.CONFIGS:
                (root / name).write_text('previous')
            path = root / 'private/core.sqlite3'
            with patch.multiple(install_runtime, ROOT=root, BASE=base,
                                host_addresses=lambda: ['192.0.2.2']), \
                    patch.object(install_runtime.os, 'chdir'), patch.object(install_runtime.os, 'umask'), \
                    patch.object(subprocess, 'run') as command:
                with self.assertRaisesRegex(ValueError, 'no usable database'):
                    install_runtime.deploy(self.revision)
                self.assertFalse(path.exists())
                with closing(sqlite3.connect(path)) as db:
                    db.execute('CREATE TABLE servers (id TEXT)')
                    key = self.make_schema40(db, path)
                key.write_bytes(bytes(32))
                with self.assertRaisesRegex(ValueError, 'does not match'):
                    install_runtime.deploy(self.revision)
                command.assert_not_called()
            self.assertEqual((base / 'current').resolve(), release)

    @patch.object(sys, 'argv', ['install_runtime.py', revision, 'panel.example.org'])
    @patch.object(install_runtime, 'worker_ready', return_value=True)
    @patch.object(install_runtime, 'time')
    @patch.object(subprocess, 'check_output')
    def test_only_migration_can_delay_the_api_check(self, request, clock, worker):
        clock.monotonic.side_effect = lambda: clock.sleep.call_count
        unavailable = subprocess.CalledProcessError(22, 'curl')
        session = b'{"authenticated":false}'
        protocol = b'{"protocol":2}'
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp)
            (stage / 'downloads').mkdir()
            (stage / 'downloads/install.sh').write_bytes(b'installer')
            request.side_effect = [unavailable] * 16 + [session, protocol, b'installer']
            install_runtime.check(stage, migration_wait=30)
            worker.assert_called_once()
            for wait, attempts in [(0, 15), (30, 30)]:
                clock.sleep.reset_mock()
                request.side_effect = [unavailable] * (attempts + 1)
                with self.assertRaises(RuntimeError):
                    install_runtime.check(stage, migration_wait=wait)
                self.assertEqual(clock.sleep.call_count, attempts)
            for invalid in [(protocol, b'wrong installer'), (b'{"protocol":1}', b'installer')]:
                clock.sleep.reset_mock()
                request.side_effect = [session, *invalid] * 16
                with self.assertRaises(RuntimeError):
                    install_runtime.check(stage, migration_wait=3600)
                self.assertEqual(clock.sleep.call_count, 15)

    def payload(self, *, extra=None, bad_agent=False, swapped=False):
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as tar:
            files = {name: name.encode() for name in install_runtime.FILES}
            files["revision.txt"] = self.revision.encode()
            script = (Path(__file__).resolve().parents[1] / 'agent/install.sh').read_text()
            arches = ['x86_64', 'aarch64']
            if swapped:
                arches.reverse()
            for marker, arch in zip(['@AMD64@', '@ARM64@'], arches):
                digest = hashlib.sha256(files['downloads/engicloud-agent-' + arch]).hexdigest()
                script = script.replace(marker, digest)
            files["downloads/install.sh"] = script.replace('@ENGICLOUD_DOMAIN@', 'example.org').encode()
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

    def test_only_a_verified_release_is_marked_for_reuse(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base = root / 'runtime'
            for name in install_runtime.CONFIGS:
                (root / name).write_text('previous')
            path = root / 'private/core.sqlite3'

            def finish(stage, wait):
                self.assertEqual(wait, 0)
                self.assertFalse((stage / 'schema-version').exists())
                with closing(sqlite3.connect(path)) as db:
                    db.execute('CREATE TABLE servers (id TEXT)')
                    self.make_schema40(db, path)

            with patch.multiple(install_runtime, ROOT=root, BASE=base,
                                host_addresses=lambda: ['192.0.2.2', '2001:db8::1'],
                                check=finish), \
                    patch.object(sys, 'stdin', SimpleNamespace(buffer=self.payload())), \
                    patch.object(install_runtime.os, 'chdir'), patch.object(install_runtime.os, 'umask'), \
                    patch.object(subprocess, 'run'):
                install_runtime.deploy(self.revision)
            self.assertTrue(install_runtime.can_restart(base / 'current', path))
            self.assertEqual((base / 'current/schema-version').read_text(), '40')
            addresses = root / 'ssh-ipc/host-addresses'
            self.assertEqual(addresses.read_text(), '192.0.2.2,2001:db8::1')
            self.assertEqual(addresses.stat().st_mode & 0o777, 0o600)

    def test_failed_upgrade_rolls_back_only_runtime(self):
        for before, after, marked, restart in [
                (0, 0, None, True), (0, 0, 31, False), (0, 31, None, False), (0, 40, None, False),
                (31, 31, None, False), (31, 31, 31, True), (31, 40, 31, False),
                (40, 40, 31, False), (40, 40, None, False), (40, 40, 40, True)]:
            with self.subTest(before=before, after=after, marked=marked):
                self.check_rollback(before, after, marked, restart)

    def check_rollback(self, before, after, marked, restart):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            base = root / 'runtime'
            old = base / 'releases/previous'
            old.mkdir(parents=True)
            if marked:
                (old / 'schema-version').write_text(str(marked))
            (base / 'current').symlink_to(old)
            for name in install_runtime.CONFIGS:
                (root / name).write_text('old ssh-worker:')
            (root / 'private').mkdir()
            path = root / 'private/core.sqlite3'
            snapshot = root / 'private/backups/snapshot.sqlite3'
            snapshot.parent.mkdir()
            snapshot.write_bytes(b'untouched')
            with closing(sqlite3.connect(path)) as db:
                db.execute('CREATE TABLE servers (id TEXT)')
                db.execute(f'PRAGMA user_version={before}')
                if before == 40:
                    self.make_schema40(db, path)

            def fail_after_migration(stage, wait):
                self.assertEqual(wait, 120 if before < 40 else 0)
                self.assertEqual((base / 'current').resolve(), stage)
                with closing(sqlite3.connect(path)) as db:
                    if before < 40 and after == 40:
                        self.make_schema40(db, path)
                    db.executescript(f"PRAGMA user_version={after}; INSERT INTO servers VALUES ('kept')")
                raise RuntimeError('failed check')

            def docker(args, check):
                self.assertTrue(check)
                if 'rm' in args:
                    self.assertNotEqual((base / 'current').resolve(), old)
                    self.assertEqual(args[-3:], ['-sf', 'core', 'ssh-worker'])

            with patch.multiple(install_runtime, ROOT=root, BASE=base, host_addresses=lambda: [],
                                check=fail_after_migration), \
                    patch.object(sys, 'stdin', SimpleNamespace(buffer=self.payload())), \
                    patch.object(install_runtime.os, 'chdir'), patch.object(install_runtime.os, 'umask'), \
                    patch.object(subprocess, 'run', side_effect=docker) as command:
                with self.assertRaisesRegex(RuntimeError, 'failed check' if restart else 'remain stopped'):
                    install_runtime.deploy(self.revision, migration_wait=120)
                self.assertEqual([c.args[0][2] for c in command.call_args_list],
                                 ['config', 'up', 'rm', 'up'])
                final = command.call_args.args[0]
                if restart:
                    self.assertEqual(final[-1], '--force-recreate')
                else:
                    self.assertEqual(final[-2:], ['--no-deps', 'static'])
            self.assertEqual((base / 'current').resolve(), old)
            for name in install_runtime.CONFIGS:
                self.assertEqual((root / name).read_text(), 'old ssh-worker:')
            with closing(sqlite3.connect(path)) as db:
                self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (after,))
                self.assertEqual(db.execute('SELECT id FROM servers').fetchone(), ('kept',))
            self.assertEqual(snapshot.read_bytes(), b'untouched')
            if after == 40:
                self.assertEqual((root / 'private/instance.key').read_bytes(), bytes(range(32)))

    def test_rollback_requires_a_readable_database(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / 'core.sqlite3'
            (root / 'schema-version').write_text('31')
            self.assertFalse(install_runtime.can_restart(root, path))
            path.write_bytes(b'unreadable database')
            self.assertFalse(install_runtime.can_restart(root, path))

    def test_rejects_unexpected_files_and_mismatched_releases(self):
        for data, revision in [(self.payload(extra="../other"), self.revision),
                               (self.payload(bad_agent=True), self.revision),
                               (self.payload(swapped=True), self.revision),
                               (self.payload(), "b" * 40)]:
            with tempfile.TemporaryDirectory() as directory, self.assertRaises(ValueError):
                install_runtime.unpack(data, Path(directory), revision)

    def test_archive_size_limit(self):
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(install_runtime, 'MAX_RUNTIME_BYTES', 1), self.assertRaises(ValueError):
            install_runtime.unpack(self.payload(), Path(directory), self.revision)
