"""Local Git, synthetic Actions metadata and an isolated copy of the release layout."""

import fcntl
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import activate
import site_update as updater


class SiteUpdateTest(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.repo, text=True,
                                       env=updater.GIT_ENV).strip()

    def commit(self):
        self.git('add', '-A')
        self.git('commit', '-qm', 'fixture')
        return self.git('rev-parse', 'HEAD')

    def write(self, name, content):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        home = Path(temp.name).resolve()
        self.repo = home / 'repo'
        self.repo.mkdir()
        self.live = home / 'live'
        self.releases = self.live / 'releases'
        for change in (
            patch.multiple(activate, ROOT=self.live, RELEASES=self.releases),
            patch.dict(os.environ, ENGICLOUD_DOMAIN='panel.example.org'),
            patch.dict(updater.GIT_ENV, GIT_ALLOW_PROTOCOL='file'),
            patch.object(updater, 'REMOTE', self.repo.as_uri()),
            patch.object(updater, 'github', side_effect=self.github),
        ):
            change.start()
            self.addCleanup(change.stop)
        self.git('init', '-q', '-b', 'main')
        self.git('config', 'user.name', 'Fixture')
        self.git('config', 'user.email', 'fixture@example.org')
        self.git('config', 'uploadpack.allowFilter', 'true')
        for path in updater.CORE + updater.PANEL:
            if path in ['web', 'core', 'protocol']:
                path += '/fixture'
            self.write(path, 'old')
        self.old = self.commit()
        self.write('web/fixture', 'new')
        self.new = self.commit()
        self.git('switch', '-q', '--orphan', 'site')
        self.write('assets/main.js', 'export {}')
        self.write('revision.txt', self.new + '\n')
        self.write('index.html', '<script src="/projects/engicloud/assets/main.js"></script>')
        self.site = self.commit()
        self.tree = self.git('rev-parse', 'site^{tree}')
        self.git('switch', '-q', 'main')
        self.old_path = self.releases / self.old
        self.old_path.mkdir(parents=True)
        (self.old_path / 'revision.txt').write_text(self.old)
        (self.live / 'current').symlink_to('releases/' + self.old)
        self.runtime = home / 'runtime/current/revision.txt'
        self.runtime.parent.mkdir(parents=True)
        self.runtime.write_text(self.old)
        self.apply = dict(action='apply', current=self.old, revision=self.new, site=self.site)
        self.jobs = {1: ['verify'], 2: ['build', 'publish ' + self.tree]}

    def github(self, path):
        if path == f'actions/runs?branch=main&head_sha={self.new}&per_page=30':
            return dict(workflow_runs=[
                dict(head_sha=self.new, head_branch='main', event='push', conclusion='success',
                     head_repository=dict(full_name=updater.REPO), id=i, path=f'.github/workflows/{name}.yml')
                for i, name in enumerate(['checks', 'publish'], 1)
            ])
        run = int(path.split('/')[2])
        return dict(jobs=[dict(name=name, conclusion='success') for name in self.jobs[run]])

    def request(self, payload=None):
        line = json.dumps(payload or dict(action='check')).encode() + b'\n'
        return updater.respond(io.BytesIO(line))

    @patch.object(activate, 'check')
    def test_verified_update_works_after_docs_commit_and_preserves_runtime(self, check):
        self.write('README.md', 'docs')
        self.commit()
        self.assertEqual(self.request(), dict(status='available', current=self.old,
                                               revision=self.new, site=self.site))
        self.assertEqual(updater.installed(), self.old)
        self.assertEqual(self.request(self.apply), dict(status='updated', current=self.new,
                                                        revision=self.new, site=self.site))
        check.assert_called_once_with(self.releases / self.new, 'panel.example.org')
        self.assertEqual(self.request()['status'], 'current')
        self.assertEqual(self.request(self.apply)['status'], 'stale')
        self.assertEqual((self.live / 'previous').resolve(), self.old_path)
        self.assertEqual(self.runtime.read_text(), self.old)
        self.assertEqual((self.live / 'current/assets/main.js').read_text(), 'export {}')

    @patch.object(activate, 'check', side_effect=RuntimeError('origin failed'))
    def test_failed_health_check_restores_old_site(self, check):
        self.assertEqual(self.request(self.apply), dict(status='failed'))
        check.assert_called_once()
        self.assertEqual(updater.installed(), self.old)

    @patch.object(activate, 'check')
    def test_cleanup_error_does_not_report_a_failed_switch(self, _check):
        (self.releases / ('f' * 40)).write_text('unexpected')
        with patch.object(activate.sys, 'stderr', io.StringIO()) as log:
            self.assertEqual(self.request(self.apply)['status'], 'updated')
            self.assertIn('clean up', log.getvalue())
        self.assertEqual(updater.installed(), self.new)
        self.assertEqual((self.live / 'previous').resolve(), self.old_path)

    def test_reject_changed_approval_busy_and_malformed_input(self):
        for field in ('site', 'revision', 'current'):
            self.assertEqual(self.request({**self.apply, field: 'a' * 40}), dict(status='stale'))
        with (self.live.parent / 'publish.lock').open('a') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.assertEqual(self.request(self.apply), dict(status='busy'))
        with patch.object(updater, 'git') as git:
            for payload in (dict(action='apply'), dict(action='check', url='https://example.org'),
                            dict(self.apply, site='main'), dict(self.apply, currentPassword='invalid')):
                self.assertEqual(self.request(payload), dict(status='unavailable'))
            for line in (b'invalid\n', b'{}', b' ' * 1025 + b'\n'):
                self.assertEqual(updater.respond(io.BytesIO(line)), dict(status='unavailable'))
            git.assert_not_called()

    def test_reject_unverified_or_different_build_and_newer_ui(self):
        for run, invalid in [(1, []), (2, ['build', 'publish ' + 'a' * 40])]:
            with patch.dict(self.jobs, {run: invalid}):
                self.assertEqual(self.request(self.apply)['status'], 'pending')
        self.write('web/fixture', 'not built yet')
        self.commit()
        self.assertEqual(self.request(self.apply)['status'], 'pending')
        self.assertEqual(updater.installed(), self.old)

    def test_incompatible_runtime_and_github_error_are_safe(self):
        self.write('core/fixture', 'changed')
        self.runtime.write_text(self.commit())
        self.assertEqual(self.request(self.apply)['status'], 'requiresCore')
        with patch.object(updater, 'github', side_effect=TimeoutError('sensitive details')):
            self.assertEqual(self.request(self.apply), dict(status='unavailable'))
        self.assertEqual(updater.installed(), self.old)

    def test_site_moves_during_verification(self):
        def move(*args):
            self.git('switch', '-q', 'site')
            self.write('assets/main.js', 'other')
            self.commit()
            return True

        with patch.object(updater, 'verified', side_effect=move):
            self.assertEqual(self.request(self.apply), dict(status='stale'))
        self.assertEqual(updater.installed(), self.old)
