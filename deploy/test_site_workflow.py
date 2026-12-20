"""Exercise the publication steps against a local repository with only file transport."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from textwrap import dedent
import unittest


WORKFLOW = (Path(__file__).resolve().parents[1] / '.github/workflows/publish.yml').read_text()


def script(name):
    step = WORKFLOW.split(f'      - name: {name}\n', 1)[1].split('\n      - ', 1)[0]
    return dedent(step.split('        run: |\n', 1)[1])


class SiteWorkflowTest(unittest.TestCase):
    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.repo, env=self.env, text=True).strip()

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.repo = self.root / 'source'
        self.repo.mkdir()
        self.env = dict(PATH=os.defpath, HOME=str(self.root), GIT_CONFIG_NOSYSTEM='1',
                        GIT_ALLOW_PROTOCOL='file', GITHUB_REPOSITORY='test/engicloud',
                        RUNNER_TEMP=str(self.root), GITHUB_OUTPUT=str(self.root / 'output'))
        self.git('init', '-q', '-b', 'main', '--object-format=sha1')
        self.git('config', '--global', f'url.{self.repo}.insteadOf', 'https://github.com/test/engicloud.git')
        self.git('config', 'user.name', 'Test')
        self.git('config', 'user.email', 'test@example.org')
        self.git('commit', '--allow-empty', '-qm', 'source')
        self.env['GITHUB_SHA'] = self.git('rev-parse', 'main')

        self.dist = self.repo / 'web/dist'
        (self.dist / 'assets').mkdir(parents=True)
        (self.dist / 'assets/app.js').write_text('export {}')
        (self.dist / 'index.html').write_text('site')
        subprocess.run(['bash', '-c', script('Identify the static tree')], cwd=self.dist,
                       env=self.env, check=True)
        self.assertFalse((self.dist / '.git').exists())
        self.assertEqual(self.git('diff', '--cached', '--name-only'), '')
        output = (self.root / 'output').read_text().strip()
        self.assertRegex(output, r'^tree=[a-f0-9]{40}$')
        self.env['EXPECTED_TREE'] = output.removeprefix('tree=')

    def publish(self, name):
        folder = shutil.copytree(self.dist, self.root / name)
        command = 'gh() { :; }\n' + script('Publish the verified static tree')
        return subprocess.run(['bash', '-c', command], cwd=folder, env=self.env,
                              text=True, capture_output=True)

    def test_published_tree_matches_job_name_and_replaces_old_assets(self):
        self.assertIn('tree: ${{ steps.site.outputs.tree }}', WORKFLOW)
        self.assertIn('  publish:\n    name: publish ${{ needs.build.outputs.tree }}\n', WORKFLOW)
        self.assertIn('EXPECTED_TREE: ${{ needs.build.outputs.tree }}', WORKFLOW)
        self.git('switch', '-qc', 'site')
        (self.repo / 'assets').mkdir()
        (self.repo / 'assets/old.js').write_text('old')
        self.git('add', 'assets')
        self.git('commit', '-qm', 'old release')
        old = self.git('rev-parse', 'site')
        self.git('switch', '-q', 'main')
        result = self.publish('download')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('rev-parse', 'site^'), old)
        self.assertEqual(self.git('rev-parse', 'site^{tree}'), self.env['EXPECTED_TREE'])
        self.assertEqual(self.git('show', 'site:revision.txt'), self.env['GITHUB_SHA'])
        self.assertEqual(self.git('ls-tree', '-r', '--name-only', 'site').splitlines(),
                         ['assets/app.js', 'index.html', 'revision.txt'])

    def test_first_publication_and_retry_keep_one_commit(self):
        result = self.publish('first')
        self.assertEqual(result.returncode, 0, result.stderr)
        first = self.git('rev-parse', 'site')
        self.assertEqual(self.git('rev-parse', 'site^{tree}'), self.env['EXPECTED_TREE'])
        result = self.publish('retry')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.git('rev-parse', 'site'), first)

    def test_changed_download_cannot_publish(self):
        (self.dist / 'assets/app.js').write_text('modified')
        result = self.publish('changed')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('does not match the build', result.stdout)
        self.assertEqual(self.git('branch', '--list', 'site'), '')
