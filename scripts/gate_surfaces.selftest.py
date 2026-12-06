#!/usr/bin/env python3
"""Exercise the gate policy and Git path discovery without external services."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from gate_surfaces import FULL_STAGES, discover_and_plan, plan_for_files


class PlanTests(unittest.TestCase):
    def test_docs_have_the_floor_and_progress_validation_when_needed(self):
        self.assertEqual(plan_for_files(['docs/guide.md', 'README.en.md'])['stages_planned'],
                         ['tools', 'submodules', 'source_boundary', 'navigation',
                          'history_scan', 'licensing'])
        plan = plan_for_files(['progress/progress.json'])
        self.assertEqual(plan['surfaces'], ['docs'])
        self.assertIn('progress_check', plan['stages_planned'])

    def test_swift_and_rust_keep_product_checks(self):
        for path in ('sources/App.swift', 'tests/Fixture.swift', 'resources/file',
                     'Assets.xcassets/icon', 'Info.plist',
                     'docs/agents/business-ownership.json'):
            with self.subTest(path=path):
                swift = plan_for_files([path])
                self.assertEqual(swift['surfaces'], ['swift'])
                self.assertEqual(set(swift['stages_planned']) - set(plan_for_files(['README.md'])['stages_planned']),
                                 {'bootstrap_seed', 'swift_lint', 'swift_tests', 'unused_code', 'report_ls_claims'})
        for path in ('include/owl.h', 'rust/Cargo.lock'):
            rust = plan_for_files([path])
            self.assertEqual(rust['surfaces'], ['rust'])
            self.assertEqual(set(rust['stages_planned']) - set(swift['stages_planned']), {'rust_checks'})

    def test_scripts_activate_portable_and_secret_checks(self):
        for path in ('.githooks/pre-commit', 'scripts/check-navigation.py',
                     'scripts/verify.selftest.py', 'scripts/gate_surfaces.selftest.py'):
            plan = plan_for_files([path])
            self.assertEqual(plan['surfaces'], ['scripts'])
            self.assertIn('portable_scripts', plan['stages_planned'])
            self.assertNotIn('secret_policy', plan['stages_planned'])
        for path in ('progress/progress.py', 'progress/sync.py'):
            plan = plan_for_files([path])
            self.assertEqual(plan['surfaces'], ['scripts'])
            self.assertIn('portable_scripts', plan['stages_planned'])
            self.assertIn('progress_check', plan['stages_planned'])
        for path in ('scripts/secret-finding-policy.py', 'scripts/check-secrets.sh',
                     'scripts/check-artifact-secrets.sh'):
            self.assertIn('secret_policy', plan_for_files([path])['stages_planned'])

    def test_gate_and_release_paths_force_full_even_with_docs(self):
        for path in ('Makefile', 'action-install.sh', '.swiftlint.yml', '.gitleaks.toml',
                     '.periphery.yml', '.gitmodules',
                     'Sparkle', 'package/tool', 'installer/file', 'patches/fix', 'data/file',
                     'scripts/gate.sh', 'scripts/gate_surfaces.py', 'scripts/verify.py',
                     'scripts/merge-pr.py', 'scripts/release.sh', 'scripts/check-release.selftest.sh',
                     'scripts/check-manifest.sh', 'scripts/check-identity-residual.sh',
                     'scripts/owl_distribution.py', 'scripts/owl_bundle.py',
                     'scripts/finalize-release-bundle.py', 'scripts/inventory-release-bundle.py',
                     'scripts/create-source-archive.sh', 'scripts/build-rust-ffi.sh',
                     'scripts/check-published-release.sh', 'resources/Info.plist',
                     'resources/InfoPlist.xcstrings',
                     'resources/Owltype.entitlements', 'Owltype.xcodeproj/project.pbxproj',
                     'licenses/wubi86-jidian.LICENSE', 'rust/crates/chinese-ime-lm/LICENSE',
                     'scripts/check-business-boundary.py',
                     'scripts/owl-agent-mcp-licenses.py'):
            with self.subTest(path=path):
                plan = plan_for_files(['README.md', path])
                self.assertEqual(plan['scope'], 'full')
                self.assertTrue(plan['escalated_to_full'])
                self.assertEqual(plan['stages_planned'], list(FULL_STAGES))
                self.assertEqual(plan['stages_skipped'], [])

    def test_seed_and_artifact_secret_inputs_require_full_gate(self):
        for path in ('licenses/Unlicense.txt', 'resources/licenses/file',
                     'rust/resources/licenses/file', 'resources/rerank-models.lock.json',
                     'rust/plugins/phrase_table/LICENSE', 'scripts/msime_pin.py',
                     'scripts/fetch-msime-resources.py', 'scripts/fetch-rerank-models.py',
                     'scripts/check-artifact-secrets.sh', 'scripts/check-secrets.sh',
                     'scripts/secret-finding-policy.py', 'scripts/secret-finding-policy.selftest.py',
                     'scripts/secret-finding-policy-extra.py'):
            with self.subTest(path=path):
                plan = plan_for_files([path])
                self.assertEqual(plan['stages_planned'], list(FULL_STAGES))
                self.assertEqual(plan['escalation_reason'], f'force-full path: {path}')

    def test_empty_unknown_and_invalid_paths_fail_closed(self):
        self.assertTrue(plan_for_files([])['escalated_to_full'])
        for path in ('mystery/file', 'scripts', 'docs/../Makefile', '/docs/index.md',
                     'docs/', 'docs//file', ''):
            plan = plan_for_files(['docs/file', path])
            self.assertEqual(plan['scope'], 'full')
            self.assertEqual(plan['escalation_reason'], f'unclassified path: {path}')
        explicit = plan_for_files(['README.md'], force_full=True)
        self.assertEqual(explicit['scope'], 'full')
        self.assertFalse(explicit['escalated_to_full'])

    def test_combined_plan_is_a_canonical_ordered_union(self):
        files = ['docs/file', 'sources/file', 'rust/file', 'scripts/check-navigation.py', 'progress/report']
        plan = plan_for_files(files)
        self.assertEqual(plan, plan_for_files(list(reversed(files)) + files))
        self.assertEqual(plan['surfaces'], ['docs', 'swift', 'rust', 'scripts'])
        self.assertEqual(set(plan['stages_planned']),
                         set().union(*(plan_for_files([path])['stages_planned'] for path in files)))
        for key in ('stages_planned', 'stages_skipped'):
            self.assertEqual(plan[key], [stage for stage in FULL_STAGES if stage in plan[key]])


class DiscoveryTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='owl-gate-surfaces-')
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.git('init', '-qb', 'main')
        self.git('config', 'user.name', 'Fixture')
        self.git('config', 'user.email', 'fixture@users.noreply.github.com')
        self.write('Makefile', 'fixture')
        self.write('.gitignore', 'ignored/\n')
        self.commit('base')
        self.git('switch', '-qc', 'topic')

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.root, text=True).strip()

    def write(self, name, data='fixture'):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data)

    def commit(self, message):
        self.git('add', '.')
        self.git('commit', '-qm', message)

    def test_origin_main_preferred_and_missing_base_fails_closed(self):
        self.write('docs/guide')
        self.commit('docs')
        self.git('update-ref', 'refs/remotes/origin/main', 'main')
        self.git('branch', '-f', 'main', 'HEAD')
        plan = discover_and_plan(self.root)
        self.assertEqual(plan['base_ref'], 'origin/main')
        self.assertEqual(plan['changed_files'], ['docs/guide'])
        self.assertEqual(plan['scope'], 'scoped')
        self.assertNotEqual(plan['merge_base'], self.git('rev-parse', 'HEAD'))
        for base in ('does-not-exist', '--all'):
            plan = discover_and_plan(self.root, base_ref=base)
            self.assertEqual(plan['scope'], 'full')
            self.assertTrue(plan['escalated_to_full'])

    def test_head_at_merge_base_and_empty_committed_diff_escalate(self):
        self.assertEqual(discover_and_plan(self.root)['scope'], 'full')
        self.git('commit', '--allow-empty', '-qm', 'empty')
        self.write('docs/dirty')
        self.assertEqual(discover_and_plan(self.root)['scope'], 'full')

    def test_uses_merge_base_not_the_tip_of_a_diverged_main(self):
        self.git('switch', '-q', 'main')
        self.write('Makefile', 'main change')
        self.commit('main only')
        self.git('switch', '-q', 'topic')
        self.write('docs/guide')
        self.commit('docs')
        plan = discover_and_plan(self.root)
        self.assertEqual(plan['scope'], 'scoped')
        self.assertEqual(plan['changed_files'], ['docs/guide'])

    def test_default_base_uses_qualified_refs_despite_same_name_tags(self):
        self.git('update-ref', 'refs/remotes/origin/main', 'refs/heads/main')
        self.write('Makefile', 'build change')
        self.commit('build')
        self.git('tag', 'main')
        self.git('tag', 'origin/main')
        self.write('docs/guide')
        self.commit('docs')
        plan = discover_and_plan(self.root)
        self.assertEqual(plan['changed_files'], ['Makefile', 'docs/guide'])
        self.assertEqual(plan['scope'], 'full')
        self.git('update-ref', '-d', 'refs/remotes/origin/main')
        self.assertEqual(discover_and_plan(self.root)['changed_files'], ['Makefile', 'docs/guide'])
        ambiguous = discover_and_plan(self.root, 'main')
        self.assertEqual(ambiguous['scope'], 'full')
        self.assertEqual(ambiguous['escalation_reason'], 'could not resolve base ref')

    def test_rename_counts_old_and_new_paths_without_quote_ambiguity(self):
        name = 'docs/target with tab\tand newline\n.md'
        self.write(name)
        self.git('mv', 'Makefile', name + '.old')
        self.commit('move')
        plan = discover_and_plan(self.root, 'main')
        self.assertEqual(plan['scope'], 'full')
        self.assertEqual(plan['changed_files'], ['Makefile', name, name + '.old'])

    def test_docs_symlink_escalates_when_untracked_staged_committed_or_removed(self):
        self.write('docs/guide')
        self.commit('docs')
        path = self.root / 'docs/link'
        path.symlink_to('guide')
        def assert_full():
            plan = discover_and_plan(self.root)
            self.assertEqual(plan['scope'], 'full')
            self.assertEqual(plan['escalation_reason'], 'non-regular file mode: docs/link')
        assert_full()
        self.git('add', 'docs/link')
        assert_full()
        self.commit('link')
        assert_full()
        path.unlink()
        path.write_text('now regular')
        assert_full()

    def test_unstaged_docs_typechange_escalates(self):
        self.write('docs/guide')
        self.commit('docs')
        path = self.root / 'docs/guide'
        path.unlink()
        path.symlink_to('elsewhere')
        plan = discover_and_plan(self.root)
        self.assertEqual(plan['scope'], 'full')
        self.assertEqual(plan['escalation_reason'], 'non-regular file mode: docs/guide')

    def test_dirty_changes_include_both_index_and_worktree_and_untracked(self):
        self.write('docs/guide')
        self.commit('docs')
        self.write('Makefile', 'index')
        self.git('add', 'Makefile')
        self.write('Makefile', 'fixture')  # A net-tree diff would miss this staged edit.
        self.write('sources/untracked.swift')
        self.write('ignored/file')
        os.unlink(self.root / 'docs/guide')
        plan = discover_and_plan(self.root)
        self.assertEqual(plan['changed_files'], ['Makefile', 'docs/guide', 'sources/untracked.swift'])
        self.assertEqual(plan['scope'], 'full')


if __name__ == '__main__':
    unittest.main()
