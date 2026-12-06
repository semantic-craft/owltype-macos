#!/usr/bin/env python3
"""Exercise verification receipts through the CLI in disposable Git repositories."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

from gate_surfaces import FULL_STAGES, QUICK_STAGES, plan_for_files


class VerificationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='owl-verify-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / 'repo'
        self.root.mkdir()
        (self.root / 'scripts').mkdir()
        for name in ('verify.py', 'gate_surfaces.py'):
            shutil.copy(Path(__file__).with_name(name), self.root / 'scripts' / name)
        (self.root / '.gitignore').write_text('__pycache__/\n')
        for name in ('check-navigation.py', 'check-navigation.selftest.py'):
            (self.root / 'scripts' / name).write_text('print("checked")\n')
        self.git('init', '-q')
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@users.noreply.github.com',
                 'commit', '-qm', 'fixture')
        self.records = Path(self.temp.name) / 'records'

    def add_submodule(self):
        upstream = Path(self.temp.name) / 'upstream'
        upstream.mkdir()
        (upstream / 'vendored.txt').write_text('vendored\n')
        for command in (['init', '-q'], ['add', '.'], ['commit', '-qm', 'vendored']):
            subprocess.check_call(['git', '-c', 'user.name=Fixture',
                                   '-c', 'user.email=fixture@users.noreply.github.com', *command],
                                  cwd=upstream)
        self.git('-c', 'protocol.file.allow=always', 'submodule', 'add', '--quiet', str(upstream), 'vendor')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@users.noreply.github.com',
                 'commit', '-qm', 'vendor submodule')

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True).strip()

    def run_check(self, *arguments, env=None):
        result = subprocess.run(
            [sys.executable, str(self.root / 'scripts/verify.py'), *(arguments or ('navigation',))],
            cwd=self.root, env={**os.environ, 'OWL_VERIFICATION_DIR': str(self.records), **(env or {})},
            capture_output=True, text=True,
        )
        receipts = list(self.records.glob('*/result.json'))
        self.assertEqual(len(receipts), 1, result.stdout + result.stderr)
        return result, json.loads(receipts[0].read_text()), receipts[0].parent

    def test_success_records_revision_commands_logs_and_limits(self):
        result, receipt, folder = self.run_check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(receipt['status'], 'passed')
        self.assertEqual(receipt['before']['head'], self.git('rev-parse', 'HEAD'))
        self.assertTrue(receipt['source_unchanged'])
        self.assertEqual([step['exit_code'] for step in receipt['steps']], [0, 0])
        self.assertIn('installed input-method acceptance', receipt['not_covered'])
        self.assertIn('checked', (folder / '01.log').read_text())
        self.assertTrue((folder / 'summary.md').is_file())

    def test_failed_command_keeps_exit_status_and_marks_remaining_checks_not_run(self):
        (self.root / 'scripts/check-navigation.selftest.py').write_text('raise SystemExit(7)\n')
        result, receipt, _ = self.run_check()
        self.assertEqual(result.returncode, 7)
        self.assertEqual(receipt['status'], 'failed')
        self.assertEqual(receipt['steps'][1]['status'], 'not-run')

    def test_edit_during_check_cannot_be_reported_as_pass(self):
        (self.root / 'scripts/check-navigation.py').write_text(
            'from pathlib import Path\nPath("new-source.txt").write_text("changed")\n')
        result, receipt, _ = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(receipt['status'], 'source-changed')
        self.assertFalse(receipt['source_unchanged'])

    def test_submodule_initialization_during_check_is_not_a_source_change(self):
        self.add_submodule()
        self.git('submodule', 'deinit', '--force', '--', 'vendor')
        self.assertFalse((self.root / 'vendor/.git').exists())
        (self.root / 'scripts/check-navigation.py').write_text(
            'import subprocess\nsubprocess.run(["git", "-c", "protocol.file.allow=always", '
            '"submodule", "update", "--init", "--recursive"], check=True)\n')
        result, receipt, _ = self.run_check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(receipt['status'], 'passed')
        self.assertTrue((self.root / 'vendor/.git').exists())
        self.assertEqual(receipt['before']['submodules'], {'vendor': 'pinned'})
        self.assertEqual(receipt['after']['submodules'], {'vendor': 'pinned'})

    def test_edit_inside_a_submodule_during_check_is_a_source_change(self):
        self.add_submodule()
        (self.root / 'scripts/check-navigation.py').write_text(
            'from pathlib import Path\nPath("vendor/vendored.txt").write_text("changed")\n')
        result, receipt, _ = self.run_check()
        self.assertEqual(result.returncode, 1)
        self.assertEqual(receipt['status'], 'source-changed')
        self.assertEqual(receipt['before']['submodules'], {'vendor': 'pinned'})
        self.assertEqual(receipt['after']['submodules']['vendor']['status'], ' M vendored.txt\n')

    def test_unknown_swift_selection_is_rejected_before_building(self):
        result = subprocess.run(
            [sys.executable, str(self.root / 'scripts/verify.py'), 'swift', '--test', 'MissingTests'],
            cwd=self.root, capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn('unknown test', result.stderr)

    def test_runner_preserves_command_umask_and_keeps_receipts_private(self):
        (self.root / 'scripts/check-navigation.py').write_text('import os\nprint(oct(os.umask(0)))\n')
        current = os.umask(0)
        os.umask(current)
        result, _, folder = self.run_check()
        self.assertEqual(result.returncode, 0)
        self.assertEqual((folder / '02.log').read_text().strip(), oct(current))
        self.assertEqual(folder.stat().st_mode & 0o777, 0o700)

    def test_mixed_swift_selection_requires_evidence_for_each_case(self):
        (self.root / 'tests').mkdir()
        (self.root / 'tests/FixtureTests.swift').write_text(
            'class FixtureTests { func testOne() {} func testTwo() {} }')
        (self.root / 'Makefile').write_text('# fixture\n')
        adapters = Path(self.temp.name) / 'bin'
        adapters.mkdir()
        adapter = adapters / 'make'
        adapter.write_text("#!/bin/sh\necho \"Test Case '-[OwltypeTests.FixtureTests testOne]' passed (0.01 seconds).\"\n")
        adapter.chmod(0o755)
        result, receipt, _ = self.run_check(
            'swift', '--test', 'FixtureTests/testOne', '--test', 'FixtureTests/testTwo',
            env={'PATH': str(adapters) + os.pathsep + os.environ['PATH']})
        self.assertEqual(result.returncode, 1)
        self.assertEqual(receipt['steps'][0]['unverified_tests'], ['FixtureTests/testTwo'])

    def test_swift_dispatches_settings_ui_to_its_own_scheme_and_checks_its_receipt(self):
        (self.root / 'tests').mkdir()
        (self.root / 'tests/OwlSettingsUITests.swift').write_text(
            'class OwlSettingsUITests { func testNavigation() {} }')
        (self.root / 'Makefile').write_text('# fixture\n')
        adapters = Path(self.temp.name) / 'bin'
        adapters.mkdir()
        make = adapters / 'make'
        make.write_text('#!/bin/sh\ntest "$1" = deps\n')
        make.chmod(0o755)
        xcodebuild = adapters / 'xcodebuild'
        xcodebuild.write_text(
            '#!/bin/sh\n'
            'case "$*" in *"-scheme OwltypeUITests"*"-only-testing:OwltypeUITests/OwlSettingsUITests/testNavigation") '
            """echo "Test Case '-[OwltypeUITests.OwlSettingsUITests testNavigation]' passed (0.01 seconds)." ;; """
            '*) exit 9 ;; esac\n')
        xcodebuild.chmod(0o755)
        result, receipt, _ = self.run_check(
            'swift', '--test', 'OwlSettingsUITests/testNavigation',
            env={'PATH': str(adapters) + os.pathsep + os.environ['PATH']})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual([step['status'] for step in receipt['steps']], ['passed', 'passed'])

    def fake_gate(self):
        (self.root / 'scripts/gate.sh').write_text(
            '#!/bin/bash\nset -eu\n[[ "$1" == --stages ]]\n'
            'IFS=, read -ra stages <<<"$2"\n'
            'for stage in "${stages[@]}"; do printf "OWL_GATE_STAGE\\t%s\\n" "$stage"; done\n'
            'printf "Full navigation: %s\\n" "$OWL_GATE_FULL_NAVIGATION"\n')
        self.git('add', '.')
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@users.noreply.github.com',
                 'commit', '-qm', 'fake gate')
        self.git('branch', 'base')

    def commit_path(self, name):
        path = self.root / name
        path.parent.mkdir(exist_ok=True)
        path.write_text('print("fixture")\n')
        self.git('add', name)
        self.git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@users.noreply.github.com',
                 'commit', '-qm', name)

    def test_auto_records_a_clean_scoped_receipt_and_passes_exact_stages(self):
        self.fake_gate()
        self.commit_path('docs/overview.md')
        expected = plan_for_files(['docs/overview.md'])
        result, receipt, folder = self.run_check('auto', '--base', 'base')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(receipt['scope'], 'scoped')
        self.assertEqual(receipt['before']['status'], '')
        self.assertTrue(receipt['source_unchanged'])
        self.assertEqual(receipt['routing']['changed_files'], ['docs/overview.md'])
        self.assertEqual(receipt['routing']['stages_skipped'], expected['stages_skipped'])
        self.assertEqual([stage['name'] for stage in receipt['gate_stages']], expected['stages_planned'])
        self.assertTrue(all(stage['status'] == 'passed' for stage in receipt['gate_stages']))
        self.assertIn('Full navigation: 0', result.stdout)
        summary = (folder / 'summary.md').read_text()
        for line in ('Matched surfaces: docs', 'Changed files count: 1', 'Skipped stages:'):
            self.assertIn(line, summary)

    def test_auto_scripts_request_full_navigation(self):
        self.fake_gate()
        self.commit_path('scripts/check-navigation.py')
        result, receipt, _ = self.run_check('auto', '--base', 'base')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(receipt['scope'], 'scoped')
        self.assertIn('Full navigation: 1', result.stdout)

    def test_auto_records_full_scope_for_an_untracked_embedded_checkout(self):
        self.fake_gate()
        self.commit_path('docs/guide.md')
        checkout = self.root / 'docs/embedded'
        checkout.mkdir()
        subprocess.run(['git', 'init', '-q', str(checkout)], check=True)
        (checkout / 'README.md').write_text('nested checkout')
        subprocess.run(['git', '-C', str(checkout), 'add', '.'], check=True)
        subprocess.run(['git', '-C', str(checkout), '-c', 'user.name=Fixture',
                        '-c', 'user.email=fixture@users.noreply.github.com',
                        'commit', '-qm', 'nested'], check=True)
        result, receipt, _ = self.run_check('auto', '--base', 'base')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(receipt['scope'], 'full')
        self.assertTrue(receipt['source_unchanged'])
        self.assertIn('non-regular file mode: docs/embedded', receipt['routing']['escalation_reason'])

    def test_auto_with_missing_base_records_a_full_receipt(self):
        self.fake_gate()
        result, receipt, _ = self.run_check('auto', '--base', 'nonexistent')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(receipt['scope'], 'full')
        self.assertTrue(receipt['routing']['escalated_to_full'])
        self.assertEqual([stage['name'] for stage in receipt['gate_stages']], list(FULL_STAGES))
        self.assertIn('Full navigation: 1', result.stdout)

    def test_quick_keeps_both_product_checks_and_lint(self):
        self.fake_gate()
        result, receipt, _ = self.run_check('quick')
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(receipt['scope'], 'quick')
        self.assertEqual([stage['name'] for stage in receipt['gate_stages']], list(QUICK_STAGES))
        for name in ('swift_tests', 'rust_checks', 'swift_lint'):
            self.assertIn(name, QUICK_STAGES)

    def test_missing_stage_marker_fails_receipt(self):
        self.fake_gate()
        (self.root / 'scripts/gate.sh').write_text('printf "OWL_GATE_STAGE\\ttools\\n"\n')
        result, receipt, _ = self.run_check('full')
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(receipt['status'], 'failed')
        self.assertIn('without executing all planned stages', result.stderr)

    def test_empty_gate_marker_fails_with_a_receipt(self):
        self.fake_gate()
        (self.root / 'scripts/gate.sh').write_text('printf "OWL_GATE_STAGE\\t\\n"\n')
        result, receipt, _ = self.run_check('full')
        self.assertEqual(result.returncode, 127)
        self.assertEqual(receipt['status'], 'failed')
        self.assertEqual(receipt['steps'][0]['error'], 'empty gate stage marker')
        self.assertIn('empty gate stage marker', result.stderr)

    def test_periphery_requires_a_nonempty_index_from_this_run(self):
        gate = Path(__file__).with_name('gate.sh').read_text()
        definitions = gate[gate.index('test_index_ready()'):gate.index('builds()')]
        definitions += gate[gate.index('unused_code()'):gate.index('# --- LaunchServices')]
        old = self.root / 'build/Index.noindex/DataStore'
        old.mkdir(parents=True)
        (old / 'stale').touch()
        index = self.root / 'build/gate-tests/Index.noindex/DataStore'
        index.mkdir(parents=True)
        def run(body):
            return subprocess.run(
                ['bash', '-euc', 'stage() { :; }; periphery() { printf "%s\\n" "$*"; }; '
                 'python3() { :; }; make() { :; }; ' + definitions + body],
                cwd=self.root, capture_output=True, text=True)
        self.assertNotEqual(run('unused_code').returncode, 0)
        self.assertNotEqual(run('swift_tests').returncode, 0)
        self.assertNotEqual(run('built_test_index=1; unused_code').returncode, 0)
        (index / 'fresh').touch()
        self.assertNotEqual(run('unused_code').returncode, 0)
        result = run('swift_tests; unused_code')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('--index-store-path build/gate-tests/Index.noindex/DataStore', result.stdout)

    def test_gate_initializes_submodules_before_any_check_reads_the_tree(self):
        shutil.copy(Path(__file__).with_name('gate.sh'), self.root / 'scripts/gate.sh')
        for mode in ([], ['--quick']):
            stages = subprocess.check_output(['bash', 'scripts/gate.sh', '--list-stages', *mode],
                                             cwd=self.root, text=True).split()
            self.assertEqual(stages, list(FULL_STAGES))
            self.assertEqual(stages[:2], ['tools', 'submodules'], stages)

    def test_gate_failure_records_completed_failed_and_unrun_stages(self):
        shutil.copy(Path(__file__).with_name('gate.sh'), self.root / 'scripts/gate.sh')
        (self.root / 'scripts/check-public-source.sh').write_text('exit 9\n')
        adapters = Path(self.temp.name) / 'bin'
        adapters.mkdir()
        for name in ('gitleaks', 'trufflehog', 'swiftlint', 'xcodegen'):
            adapter = adapters / name
            adapter.write_text('#!/bin/sh\nexit 0\n')
            adapter.chmod(0o755)
        result, receipt, _ = self.run_check('full', env={'PATH': str(adapters) + os.pathsep + os.environ['PATH']})
        self.assertEqual(result.returncode, 9)
        stages = receipt['gate_stages']
        failed = [stage['name'] for stage in stages].index('source_boundary')
        self.assertEqual({stage['status'] for stage in stages[:failed]}, {'passed'})
        self.assertEqual(stages[failed]['status'], 'failed')
        self.assertTrue(all(stage['status'] == 'not-run' for stage in stages[failed + 1:]))
        self.assertGreaterEqual(stages[failed]['elapsed_seconds'], 0)

    def parallel_fixture(self):
        gate = Path(__file__).with_name('gate.sh').read_text()
        definitions = Path(self.temp.name) / 'gate-functions.sh'
        definitions.write_text(gate[gate.index('\nparallel_checks()'):gate.index('\nrelease_checks()')])
        scratch = Path(self.temp.name) / 'scratch'
        scratch.mkdir()
        return definitions, scratch

    def test_parallel_gate_replays_logs_in_order_and_returns_first_failure(self):
        definitions, scratch = self.parallel_fixture()
        result = subprocess.run(
            ['bash', '-c', 'source "$1"; parallel_checks "$2" "$3" "$4"',
             'parallel fixture', str(definitions),
             'for _ in {1..100}; do [[ ! -f peer-ready ]] || break; sleep 0.02; done; '
             '[[ -f peer-ready ]]; echo "first check failed" >&2; exit 17',
             'echo "second check stdout"; echo "second check failed" >&2; touch peer-ready; exit 23',
             'echo "third check passed"'],
            cwd=self.root, env={**os.environ, 'OWL_VERIFICATION_ACTIVE': '1', 'TMPDIR': str(scratch)},
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=10)
        self.assertEqual(result.returncode, 17, result.stdout)
        self.assertEqual(result.stdout.splitlines(), [
            'first check failed', 'second check stdout', 'second check failed', 'third check passed',
        ])
        self.assertEqual(list(scratch.iterdir()), [])

    def test_parallel_pool_replenishes_workers_and_isolates_scratch(self):
        definitions, scratch = self.parallel_fixture()
        jobs = [
            'echo "$TMPDIR"; touch "$TMPDIR/private"; '
            'for _ in {1..100}; do [[ ! -f next-ready ]] || break; sleep 0.02; done; '
            '[[ -f next-ready ]]',
            'echo "$TMPDIR"; [[ ! -e "$TMPDIR/private" ]]; touch "$TMPDIR/private"',
            'echo "$TMPDIR"; [[ ! -e "$TMPDIR/private" ]]; touch next-ready',
            *['echo "$TMPDIR"; [[ ! -e "$TMPDIR/private" ]]'] * 6,
        ]
        result = subprocess.run(
            ['bash', '-c', 'source "$1"; shift; parallel_checks "$@"', 'pool fixture',
             str(definitions), *jobs],
            cwd=self.root, env={**os.environ, 'OWL_GATE_JOBS': '2', 'TMPDIR': str(scratch)},
            capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        directories = [Path(line) for line in result.stdout.splitlines()]
        self.assertEqual([directory.name for directory in directories], list(map(str, range(len(jobs)))))
        self.assertEqual(len(set(directories)), len(jobs))
        self.assertEqual(list(scratch.iterdir()), [])

    def test_parallel_gate_interrupt_allows_job_cleanup_traps(self):
        definitions, scratch = self.parallel_fixture()
        process = subprocess.Popen(
            ['bash', '-c', 'source "$1"; parallel_checks "$2"', 'pool cleanup fixture',
             str(definitions), "trap 'touch cleaned; exit 143' TERM; touch ready; sleep 60"],
            cwd=self.root, env={**os.environ, 'TMPDIR': str(scratch)},
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        try:
            deadline = time.monotonic() + 5
            while not (self.root / 'ready').exists() and time.monotonic() < deadline:
                time.sleep(0.02)
            self.assertTrue((self.root / 'ready').exists())
            os.killpg(process.pid, signal.SIGTERM)
            process.communicate(timeout=10)
            self.assertTrue((self.root / 'cleaned').exists())
            self.assertEqual(list(scratch.iterdir()), [])
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.communicate()

    def test_parallel_gate_interrupt_stops_descendants_and_cleans_scratch(self):
        definitions, scratch = self.parallel_fixture()
        exited_leader_pidfile = Path(self.temp.name) / 'exited-leader-child.pid'
        running_pidfile = Path(self.temp.name) / 'parallel-child.pid'
        def child_script(pidfile):
            return (
                'import os,signal,time; from pathlib import Path; '
                'signal.signal(signal.SIGTERM,signal.SIG_IGN); '
                f'Path({str(pidfile)!r}).write_text(str(os.getpid())); time.sleep(60)'
            )
        process = subprocess.Popen(
            ['bash', '-c', 'source "$1"; parallel_checks "$2" "$3"',
             'parallel interrupt fixture', str(definitions),
             f'{sys.executable} -c {child_script(exited_leader_pidfile)!r} & '
             f'for _ in {{1..100}}; do [[ ! -s {str(exited_leader_pidfile)!r} ]] || break; sleep 0.02; done; '
             'echo "leader-done"',
             f'{sys.executable} -c {child_script(running_pidfile)!r}'],
            cwd=self.root, env={**os.environ, 'OWL_VERIFICATION_ACTIVE': '1', 'TMPDIR': str(scratch)},
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        pids = []
        try:
            deadline = time.monotonic() + 10
            while (not exited_leader_pidfile.exists() or not running_pidfile.exists()) and time.monotonic() < deadline:
                time.sleep(0.05)
            self.assertTrue(exited_leader_pidfile.exists())
            self.assertTrue(running_pidfile.exists())
            pids = [int(exited_leader_pidfile.read_text()), int(running_pidfile.read_text())]
            # Wait for job 0's shell to exit and be reaped (replaying its log) before interrupting job 1.
            self.assertEqual(process.stdout.readline().strip(), 'leader-done')
            os.killpg(process.pid, signal.SIGTERM)
            process.communicate(timeout=10)
            self.assertIn(process.returncode, (-signal.SIGTERM, 143))
            self.assertEqual(list(scratch.iterdir()), [])
            deadline = time.monotonic() + 3
            for pid in pids:
                while time.monotonic() < deadline:
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        break
                    time.sleep(0.05)
                else:
                    self.fail(f'parallel check descendant {pid} survived interruption')
        finally:
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.communicate()
            elif process.stdout is not None:
                process.stdout.close()
            for pid in pids:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass

    def test_interrupt_stops_descendants_even_when_leader_exits_first(self):
        pidfile = Path(self.temp.name) / 'child.pid'
        child = ('import os,signal,time; from pathlib import Path; '
                 'signal.signal(signal.SIGTERM,signal.SIG_IGN); '
                 f'Path({str(pidfile)!r}).write_text(str(os.getpid())); time.sleep(60)')
        (self.root / 'scripts/check-navigation.selftest.py').write_text(
            f'import subprocess,sys\nsubprocess.Popen([sys.executable,"-c",{child!r}]).wait()\n')
        process = subprocess.Popen(
            [sys.executable, str(self.root / 'scripts/verify.py'), 'navigation'],
            cwd=self.root, env={**os.environ, 'OWL_VERIFICATION_DIR': str(self.records)},
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        pid = None
        try:
            deadline = time.monotonic() + 10
            while not pidfile.exists() and time.monotonic() < deadline:
                time.sleep(0.05)
            self.assertTrue(pidfile.exists())
            pid = int(pidfile.read_text())
            process.terminate()
            process.communicate(timeout=10)
            self.assertEqual(process.returncode, 130)
            receipt = json.loads(next(self.records.glob('*/result.json')).read_text())
            self.assertEqual(receipt['status'], 'interrupted')
            deadline = time.monotonic() + 3
            while time.monotonic() < deadline:
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.05)
            else:
                self.fail('check descendant survived interruption')
        finally:
            if process.poll() is None:
                process.kill()
                process.communicate()
            if pid is not None:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass


if __name__ == '__main__':
    unittest.main()
