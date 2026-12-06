#!/usr/bin/env python3
"""Offline checks of exact-head merge receipts and GitHub path evidence."""
import importlib.util
import json
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from gate_surfaces import FULL_STAGES, plan_for_files

spec = importlib.util.spec_from_file_location('merge_pr', Path(__file__).with_name('merge-pr.py'))
merge_pr = importlib.util.module_from_spec(spec)
spec.loader.exec_module(merge_pr)

HEAD = 'a' * 40
BASE = 'c' * 40
REPO = 'semantic-craft/owltype-macos'
DOCS = ['docs/README.md']
OTHER = 'b' * 40


def passed_stages(names):
    return [{'name': name, 'status': 'passed'} for name in names]


def receipt(root: Path, name: str, **overrides) -> None:
    data = {'scope': 'full', 'status': 'passed', 'before': {'head': HEAD, 'status': ''},
            'after': {'head': HEAD, 'status': ''}, 'source_unchanged': True, 'finished_at': name,
            'gate_stages': passed_stages(FULL_STAGES)}
    for key, value in overrides.items():
        data[key] = value
    if data['scope'] == 'scoped':
        data.setdefault('routing', {'merge_base': BASE, 'head': HEAD})
    (root / name).mkdir()
    (root / name / 'result.json').write_text(json.dumps(data), encoding='utf-8')


class PassingReceiptTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        verify_tree = patch.object(merge_pr, 'verified_local_merge_base', return_value=BASE)
        self.addCleanup(verify_tree.stop)
        self.verify_tree = verify_tree.start()

    def tearDown(self):
        self.tmp.cleanup()

    def test_passed_clean_full_gate_on_the_head_counts(self):
        receipt(self.root, '1')
        receipt(self.root, '2')
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD), self.root / '2')

    def test_full_receipt_requires_every_passed_stage(self):
        receipt(self.root, 'missing')
        result = self.root / 'missing' / 'result.json'
        data = json.loads(result.read_text())
        del data['gate_stages']
        result.write_text(json.dumps(data))
        receipt(self.root, 'partial', gate_stages=passed_stages(FULL_STAGES[:-1]))
        receipt(self.root, 'failed-stage', gate_stages=[
            *passed_stages(FULL_STAGES[:-1]), {'name': FULL_STAGES[-1], 'status': 'failed'}
        ])
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD))

    def test_scoped_receipt_must_cover_the_actual_pr(self):
        stages = [{'name': name, 'status': 'passed'}
                  for name in plan_for_files(DOCS)['stages_planned']]
        receipt(self.root, 'docs', scope='scoped', gate_stages=stages)
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD, DOCS, base_oid=BASE), self.root / 'docs')
        for paths in (None, [], ['sources/App.swift'], ['rust/Cargo.lock'], ['scripts/gate.sh'],
                      ['scripts/check-navigation.py'], ['progress/progress.json'], ['other']):
            with self.subTest(paths=paths):
                self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, paths, base_oid=BASE))

    def test_scoped_validates_passed_status_unique_stages_and_clean_tree(self):
        paths = ['sources/App.swift']
        stages = [{'name': name, 'status': 'passed'}
                  for name in plan_for_files(paths)['stages_planned']]
        receipt(self.root, 'missing', scope='scoped', gate_stages=stages[:-1])
        for status in ('failed', 'not-run', 'skipped'):
            receipt(self.root, status, scope='scoped',
                    gate_stages=[*stages[:-1], {**stages[-1], 'status': status}])
        receipt(self.root, 'duplicate', scope='scoped', gate_stages=[*stages, stages[-1]])
        receipt(self.root, 'malformed', scope='scoped', gate_stages=['tools'])
        receipt(self.root, 'dirty-after', scope='scoped', gate_stages=stages,
                after={'head': HEAD, 'status': ' M sources/App.swift'})
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, paths, base_oid=BASE))
        receipt(self.root, 'valid', scope='scoped', gate_stages=stages)
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD, paths, base_oid=BASE), self.root / 'valid')

    def test_scoped_receipt_requires_matching_routing_head_and_merge_base(self):
        stages = passed_stages(plan_for_files(DOCS)['stages_planned'])
        for number, routing in enumerate((None, {}, ['malformed'], {'head': HEAD},
                                          {'head': HEAD, 'merge_base': OTHER},
                                          {'head': OTHER, 'merge_base': BASE})):
            receipt(self.root, str(number), scope='scoped', gate_stages=stages, routing=routing)
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, DOCS, base_oid=BASE))

    def test_unverified_tree_requires_full_receipt(self):
        receipt(self.root, 'scoped', scope='scoped',
                gate_stages=passed_stages(plan_for_files(DOCS)['stages_planned']))
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, DOCS))
        self.verify_tree.return_value = None
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, DOCS, base_oid=BASE))
        receipt(self.root, 'full')
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD, DOCS, base_oid=BASE),
                         self.root / 'full')

    def test_anything_else_is_refused(self):
        receipt(self.root, 'failed', status='failed')
        receipt(self.root, 'focused', scope='swift')
        receipt(self.root, 'other-head', before={'head': OTHER, 'status': ''}, after={'head': OTHER})
        receipt(self.root, 'moved', after={'head': OTHER})
        receipt(self.root, 'dirty', before={'head': HEAD, 'status': ' M sources/x.swift\n'})
        receipt(self.root, 'changed', source_unchanged=False)
        (self.root / 'broken').mkdir()
        (self.root / 'broken' / 'result.json').write_text('{', encoding='utf-8')
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD))


class GitHubFilesTests(unittest.TestCase):
    @staticmethod
    def entry(path, status='modified', **extra):
        return {'filename': path, 'status': status, **extra}

    def test_paginated_files_include_the_old_path_of_a_rename(self):
        pages = [[self.entry('docs/guide')], [self.entry('docs/tool', 'renamed',
                                                        previous_filename='scripts/release.sh')]]
        with patch.object(merge_pr, 'gh', return_value=json.dumps(pages)) as gh:
            self.assertEqual(merge_pr.fetch_pr_files(REPO, 1, 2),
                             ['docs/guide', 'docs/tool', 'scripts/release.sh'])
        gh.assert_called_once_with('api', f'repos/{REPO}/pulls/1/files?per_page=100',
                                  '--paginate', '--slurp')

    def test_missing_truncated_or_malformed_file_lists_are_unavailable(self):
        for count, pages in ((2, [[self.entry('docs/only-page')]]),
                             (2, [[self.entry('docs/repeated')], [self.entry('docs/repeated')]]),
                             (1, [[self.entry('docs/new', 'renamed')]]),
                             (1, [[self.entry('docs/new', 'unknown')]]),
                             (1, [self.entry('docs/flat-not-pages')]),
                             (1, 'bad JSON'), (0, [[]]), (3001, [[]])):
            with self.subTest(count=count, pages=pages):
                payload = pages if isinstance(pages, str) else json.dumps(pages)
                with patch.object(merge_pr, 'gh', return_value=payload):
                    self.assertIsNone(merge_pr.fetch_pr_files(REPO, 1, count))

    def test_cli_refuses_undercovered_or_moved_pr_and_accepts_scoped_dry_run(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stages = [{'name': name, 'status': 'passed'}
                      for name in plan_for_files(DOCS)['stages_planned']]
            receipt(root, 'docs', scope='scoped', gate_stages=stages)
            view = {'state': 'OPEN', 'headRefOid': HEAD, 'baseRefOid': BASE,
                    'baseRefName': 'main', 'changedFiles': 1}
            for files, latest, status in (([self.entry(DOCS[0])], view, 0),
                                          ([self.entry('sources/App.swift')], view, 1),
                                          ([], view, 1),
                                          ([self.entry(DOCS[0])], {**view, 'baseRefOid': OTHER}, 1),
                                          ([self.entry(DOCS[0])], {**view, 'baseRefName': 'release'}, 1)):
                with self.subTest(files=files, latest=latest):
                    with (patch.object(merge_pr, 'verification_dir', return_value=root),
                          patch.object(merge_pr, 'gh', side_effect=[
                              REPO, json.dumps(view), json.dumps([files]), json.dumps(latest)]) as gh,
                          patch.object(merge_pr, 'verified_local_merge_base', return_value=BASE),
                          patch.object(merge_pr.subprocess, 'run') as run,
                          patch('builtins.print')):
                        self.assertEqual(merge_pr.main(['1', '--dry-run']), status)
                        run.assert_not_called()
                        fields = gh.call_args_list[1].args[-1].split(',')
                        self.assertIn('baseRefName', fields)


class LocalTreeTests(unittest.TestCase):
    def test_requires_known_commits_exact_paths_and_regular_modes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def git(*args):
                return subprocess.check_output(
                    ['git', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                     *args], cwd=root, text=True).strip()
            git('init', '-q')
            path = root / DOCS[0]
            path.parent.mkdir()
            path.write_text('docs')
            git('add', '.')
            git('commit', '-qm', 'base')
            base = git('rev-parse', 'HEAD')
            path.write_text('regular edit')
            git('add', '.')
            git('commit', '-qm', 'regular edit')
            regular_head = git('rev-parse', 'HEAD')
            path.unlink()
            path.symlink_to('elsewhere')
            git('add', '.')
            git('commit', '-qm', 'change type')
            symlink_head = git('rev-parse', 'HEAD')
            with patch.object(merge_pr, 'REPO_ROOT', root):
                verify_tree = merge_pr.verified_local_merge_base
                self.assertEqual(verify_tree(base, regular_head, DOCS), base)
                self.assertIsNone(verify_tree(base, regular_head, [*DOCS, 'docs/missing']))
                self.assertIsNone(verify_tree(OTHER, regular_head, DOCS))
                self.assertIsNone(verify_tree(base, OTHER, DOCS))
                self.assertIsNone(verify_tree(base, symlink_head, DOCS))
                self.assertIsNone(verify_tree(symlink_head, regular_head, []))
                records = root / 'receipts'
                records.mkdir()
                receipt(records, 'scoped', scope='scoped',
                        before={'head': symlink_head, 'status': ''}, after={'head': symlink_head, 'status': ''},
                        routing={'head': symlink_head, 'merge_base': base},
                        gate_stages=passed_stages(plan_for_files(DOCS)['stages_planned']))
                self.assertIsNone(merge_pr.passing_receipt(records, symlink_head, DOCS, base_oid=base))


if __name__ == '__main__':
    unittest.main()
