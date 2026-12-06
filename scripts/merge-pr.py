#!/usr/bin/env python3
"""Squash-merge a pull request only when a passed gate receipt covers its exact head.

    python3 scripts/merge-pr.py <number>

Verification receipts live under OWL_VERIFICATION_DIR (default
~/Library/Caches/Owltype/verification). A scoped receipt must cover the stages required
by GitHub's changed files. Both kinds require clean and unchanged source on the PR head.
"""
from __future__ import annotations

import argparse
from collections.abc import Sequence
import json
import os
import re
import subprocess
import sys
from pathlib import Path

from gate_surfaces import FULL_STAGES, git_output, plan_for_files, raw_diff_paths


REPO_ROOT = Path(__file__).resolve().parent.parent


def verification_dir() -> Path:
    return Path(os.environ.get('OWL_VERIFICATION_DIR',
                               str(Path.home() / 'Library/Caches/Owltype/verification'))).expanduser()


def covers_stages(stages, required: Sequence[str]) -> bool:
    if not isinstance(stages, list):
        return False
    actual = {}
    for stage in stages:
        if not isinstance(stage, dict):
            return False
        name = stage.get('name')
        if not isinstance(name, str) or name in actual:
            return False
        actual[name] = stage.get('status')
    return all(actual.get(name) == 'passed' for name in required)


def verified_local_merge_base(base_oid: str, head_oid: str, pr_files: Sequence[str]) -> str | None:
    if not pr_files or not all(re.fullmatch(r'[0-9a-f]{40}', oid) for oid in (base_oid, head_oid)):
        return None
    try:
        if any(git_output(REPO_ROOT, 'cat-file', '-t', oid).strip() != b'commit' for oid in (base_oid, head_oid)):
            return None
        bases = git_output(REPO_ROOT, 'merge-base', '--all', base_oid, head_oid).decode().splitlines()
        if len(bases) != 1:
            return None
        changed, non_regular = raw_diff_paths(REPO_ROOT, f'{bases[0]}...{head_oid}')
    except (OSError, ValueError, subprocess.CalledProcessError):
        return None
    return bases[0] if not non_regular and changed == set(pr_files) else None


def passing_receipt(root: Path, head: str, pr_files: Sequence[str] | None = None, *,
                    base_oid: str | None = None) -> Path | None:
    """Find the newest clean, unchanged receipt covering this PR head."""
    routing = plan_for_files(pr_files) if pr_files else None
    found = []
    merge_base_checked = False
    local_merge_base = None
    for result in root.glob('*/result.json'):
        try:
            data = json.loads(result.read_text(encoding='utf-8'))
        except (OSError, ValueError):
            continue
        if not isinstance(data, dict):
            continue
        before, after = data.get('before'), data.get('after')
        if (data.get('status') != 'passed' or data.get('source_unchanged') is not True
                or not all(isinstance(state, dict) and state.get('head') == head and state.get('status') == ''
                           for state in (before, after))):
            continue
        scope = data.get('scope')
        if scope == 'full':
            if not covers_stages(data.get('gate_stages'), FULL_STAGES):
                continue
        elif (scope == 'scoped' and base_oid and pr_files and routing and routing['scope'] == 'scoped'
              and covers_stages(data.get('gate_stages'), routing['stages_planned'])):
            if not merge_base_checked:
                local_merge_base = verified_local_merge_base(base_oid, head, pr_files)
                merge_base_checked = True
            recorded = data.get('routing')
            if (local_merge_base is None or not isinstance(recorded, dict)
                    or recorded.get('merge_base') != local_merge_base or recorded.get('head') != head):
                continue
        else:
            continue
        finished_at = data.get('finished_at')
        found.append((finished_at if isinstance(finished_at, str) else '', result.parent))
    return max(found)[1] if found else None


def gh(*args: str) -> str:
    return subprocess.run(['gh', *args], check=True, capture_output=True, text=True).stdout


def fetch_pr_files(repo: str, number: int, expected_count: int) -> list[str] | None:
    # GitHub caps this endpoint at 3,000 entries. Compare with the independent PR count
    # before adding rename sources, which are not separate entries in the API response.
    if type(expected_count) is not int or not 0 < expected_count <= 3000:
        return None
    try:
        pages = json.loads(gh('api', f'repos/{repo}/pulls/{number}/files?per_page=100',
                              '--paginate', '--slurp'))
    except (ValueError, OSError, subprocess.CalledProcessError):
        return None
    if not isinstance(pages, list) or not all(isinstance(page, list) for page in pages):
        return None

    filenames = set()
    previous = set()
    for entry in (entry for page in pages for entry in page):
        if not isinstance(entry, dict):
            return None
        filename, status = entry.get('filename'), entry.get('status')
        if not isinstance(filename, str) or not filename or filename in filenames:
            return None
        filenames.add(filename)
        if status in ('renamed', 'copied'):
            old = entry.get('previous_filename')
            if not isinstance(old, str) or not old or old == filename:
                return None
            previous.add(old)
        elif status not in ('added', 'removed', 'modified', 'changed', 'unchanged'):
            return None
    return sorted(filenames | previous) if len(filenames) == expected_count else None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('number', type=int)
    parser.add_argument('--dry-run', action='store_true', help='find the receipt, do not merge')
    args = parser.parse_args(argv)

    def pr_view(repo):
        fields = 'headRefOid,baseRefOid,baseRefName,state,changedFiles'
        view = json.loads(gh('pr', 'view', str(args.number), '--repo', repo, '--json', fields))
        if (not isinstance(view, dict) or not isinstance(view.get('state'), str)
                or not isinstance(view.get('baseRefName'), str) or not view['baseRefName']
                or not all(isinstance(view.get(key), str) and re.fullmatch(r'[0-9a-f]{40}', view[key])
                           for key in ('headRefOid', 'baseRefOid'))):
            raise ValueError('invalid PR metadata')
        return view

    try:
        repo = gh('repo', 'view', '--json', 'nameWithOwner', '--jq', '.nameWithOwner').strip()
        if not re.fullmatch(r'[\w.-]+/[\w.-]+', repo):
            raise ValueError('invalid repository name')
        view = pr_view(repo)
        if view['state'] != 'OPEN':
            print(f'merge-pr: #{args.number} is {view["state"]}', file=sys.stderr)
            return 1
        pr_files = fetch_pr_files(repo, args.number, view.get('changedFiles'))
        if view != pr_view(repo):
            print(f'merge-pr: refusing #{args.number}: PR changed while reading its files', file=sys.stderr)
            return 1
    except (ValueError, OSError, subprocess.CalledProcessError):
        print(f'merge-pr: refusing #{args.number}: could not verify PR metadata', file=sys.stderr)
        return 1

    head = view['headRefOid']
    root = verification_dir()
    receipt = passing_receipt(root, head, pr_files, base_oid=view['baseRefOid'])
    if receipt is None:
        detail = 'PR file list unavailable or incomplete; a full receipt is required. ' if not pr_files else ''
        print(f'merge-pr: refusing #{args.number}: no passed gate receipt covering head {head} '
              f'under {root}. {detail}Run scripts/gate.sh --full on that exact commit.', file=sys.stderr)
        return 1
    print(f'merge-pr: #{args.number} head {head} gate receipt {receipt / "summary.md"}')
    if args.dry_run:
        return 0
    # gh offers --match-head-commit only. Comparing both PR views around file discovery
    # and binding a scoped receipt to the verified merge base are the client-side base checks.
    subprocess.run(['gh', 'pr', 'merge', str(args.number), '--repo', repo, '--squash', '--delete-branch',
                    '--match-head-commit', head], check=True)
    return 0


if __name__ == '__main__':
    sys.exit(main())
