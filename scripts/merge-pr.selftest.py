#!/usr/bin/env python3
"""Offline checks of exact-head merge receipts and GitHub path evidence."""
import importlib.util
import json
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from gate_surfaces import plan_for_files

spec = importlib.util.spec_from_file_location('merge_pr', Path(__file__).with_name('merge-pr.py'))
merge_pr = importlib.util.module_from_spec(spec)
spec.loader.exec_module(merge_pr)

HEAD = 'a' * 40
BASE = 'c' * 40
REPO = 'semantic-craft/owltype-macos'
DOCS = ['docs/README.md']
OTHER = 'b' * 40


def receipt(root: Path, name: str, **overrides) -> None:
    data = {'scope': 'full', 'status': 'passed', 'before': {'head': HEAD, 'status': ''},
            'after': {'head': HEAD, 'status': ''}, 'source_unchanged': True, 'finished_at': name}
    for key, value in overrides.items():
        data[key] = value
    (root / name).mkdir()
    (root / name / 'result.json').write_text(json.dumps(data), encoding='utf-8')


class PassingReceiptTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_passed_clean_full_gate_on_the_head_counts(self):
        receipt(self.root, '1')
        receipt(self.root, '2')
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD), self.root / '2')

    def test_scoped_receipt_must_cover_the_actual_pr(self):
        stages = [{'name': name, 'status': 'passed'}
                  for name in plan_for_files(DOCS)['stages_planned']]
        receipt(self.root, 'docs', scope='scoped', gate_stages=stages)
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD, DOCS), self.root / 'docs')
        for paths in (None, [], ['sources/App.swift'], ['rust/Cargo.lock'], ['scripts/gate.sh'],
                      ['scripts/check-navigation.py'], ['progress/progress.json'], ['other']):
            with self.subTest(paths=paths):
                self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, paths))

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
        self.assertIsNone(merge_pr.passing_receipt(self.root, HEAD, paths))
        receipt(self.root, 'valid', scope='scoped', gate_stages=stages)
        self.assertEqual(merge_pr.passing_receipt(self.root, HEAD, paths), self.root / 'valid')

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
            view = {'state': 'OPEN', 'headRefOid': HEAD, 'baseRefOid': BASE, 'changedFiles': 1}
            for files, latest, status in (([self.entry(DOCS[0])], view, 0),
                                          ([self.entry('sources/App.swift')], view, 1),
                                          ([], view, 1),
                                          ([self.entry(DOCS[0])], {**view, 'baseRefOid': OTHER}, 1)):
                with self.subTest(files=files, latest=latest):
                    with (patch.object(merge_pr, 'verification_dir', return_value=root),
                          patch.object(merge_pr, 'gh', side_effect=[
                              REPO, json.dumps(view), json.dumps([files]), json.dumps(latest)]),
                          patch.object(merge_pr.subprocess, 'run') as run,
                          patch('builtins.print')):
                        self.assertEqual(merge_pr.main(['1', '--dry-run']), status)
                        run.assert_not_called()


if __name__ == '__main__':
    unittest.main()
