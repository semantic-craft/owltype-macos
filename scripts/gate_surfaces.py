#!/usr/bin/env python3
"""Plan the local merge gate from repository-relative paths."""
from __future__ import annotations

import argparse
from collections.abc import Sequence
import json
import os
from pathlib import Path
import stat
import subprocess


FULL_STAGES = (
    'tools', 'submodules', 'source_boundary', 'portable_scripts',
    'history_scan', 'licensing', 'bootstrap_seed', 'swift_lint',
    'rust_checks', 'swift_tests', 'builds', 'release_checks',
    'report_ls_claims', 'progress_check',
)
ALL_STAGES = (
    'tools', 'submodules', 'source_boundary', 'portable_scripts',
    'history_scan', 'licensing', 'bootstrap_seed', 'swift_lint',
    'rust_checks', 'swift_tests', 'builds', 'release_checks',
    'unused_code', 'report_ls_claims', 'progress_check',
)
QUICK_STAGES = tuple(stage for stage in FULL_STAGES
                     if stage not in {'builds', 'release_checks', 'progress_check'})
FLOOR = frozenset({'tools', 'submodules', 'source_boundary', 'history_scan', 'licensing'})
SWIFT_STAGES = frozenset({'bootstrap_seed', 'swift_lint', 'swift_tests', 'report_ls_claims'})
SURFACE_STAGES = {
    'docs': frozenset(),
    'swift': SWIFT_STAGES,
    'rust': SWIFT_STAGES | {'rust_checks'},
    'scripts': frozenset({'portable_scripts'}),
}
FULL_PATHS = frozenset({
    'Makefile', 'action-install.sh', '.swiftlint.yml', '.gitleaks.toml', '.periphery.yml',
    '.gitmodules', 'Sparkle',
    'scripts/gate.sh', 'scripts/gate_surfaces.py', 'scripts/verify.py', 'scripts/merge-pr.py',
    'scripts/owl-identity.sh', 'scripts/owl-seed.sh', 'scripts/preinstall', 'scripts/postinstall',
    'scripts/owl-agent-mcp-licenses.py',
    'resources/Info.plist', 'resources/InfoPlist.xcstrings', 'resources/Owltype.entitlements',
    'resources/rerank-models.lock.json',
    'rust/crates/chinese-ime-lm/LICENSE', 'rust/plugins/phrase_table/LICENSE',
    'scripts/msime_pin.py', 'scripts/check-artifact-secrets.sh', 'scripts/check-secrets.sh',
})
FULL_PREFIXES = (
    'package/', 'installer/', 'patches/', 'data/', 'Sparkle/', 'Owltype.xcodeproj/',
    'licenses/', 'resources/licenses/', 'rust/resources/licenses/',
    'scripts/release', 'scripts/check-release', 'scripts/check-manifest',
    'scripts/owl_distribution', 'scripts/owl_bundle', 'scripts/finalize-release-bundle',
    'scripts/inventory-release-bundle', 'scripts/create-source-archive',
    'scripts/build-', 'scripts/check-published-release', 'scripts/check-rust-delivery',
    'scripts/check-staged-pkg', 'scripts/install-release', 'scripts/normalize-package-scan',
    'scripts/resource_publish', 'scripts/safe-extract-tar', 'scripts/sparkle-key-transition',
    'scripts/stable-sign-identity', 'scripts/verify-sparkle-eddsa',
    'scripts/fetch-msime-', 'scripts/fetch-rerank-', 'scripts/secret-finding-policy',
)


def with_optional_stages(stages: Sequence[str], *, include_unused_code: bool = False) -> list[str]:
    required = set(stages)
    if include_unused_code and 'swift_tests' in required:
        required.add('unused_code')
    return [stage for stage in ALL_STAGES if stage in required]
DOCS_PATHS = frozenset({
    'README.md', 'README.en.md', 'CHANGELOG.md', 'AGENTS.md', 'CONTRIBUTING.md', 'PRIVACY.md',
    'PROVENANCE.md', 'SECURITY.md', 'CODE_OF_CONDUCT.md', 'THIRD_PARTY_NOTICES.md', 'LICENSE.txt',
})


def surface_for(path: str) -> str | None:
    if '\0' in path or any(part in ('', '.', '..') for part in path.split('/')):
        return None
    if path in FULL_PATHS or path.startswith(FULL_PREFIXES):
        return 'full'
    if (path in {'Info.plist', 'docs/agents/business-ownership.json'}
            or path.startswith(('sources/', 'tests/', 'resources/', 'Assets.xcassets/'))):
        return 'swift'
    if path.startswith('progress/') and path.endswith('.py'):
        return 'scripts'
    if path in DOCS_PATHS or path.startswith(('docs/', 'progress/')):
        return 'docs'
    if path.startswith(('rust/', 'include/')):
        return 'rust'
    if path.startswith(('scripts/', '.githooks/')):
        return 'scripts'
    return None


def plan_for_files(files: Sequence[str], *, force_full: bool = False) -> dict:
    paths = sorted(set(files))
    classified = [(path, surface_for(path)) for path in paths]
    matched = {surface for _, surface in classified}
    surfaces = [surface for surface in SURFACE_STAGES if surface in matched]
    reason = next((f'unclassified path: {path}' for path, surface in classified if surface is None), None)
    if reason is None:
        reason = next((f'force-full path: {path}' for path, surface in classified if surface == 'full'), None)
    if not paths:
        reason = 'empty diff'

    full = force_full or reason is not None
    required = set(FULL_STAGES if full else FLOOR)
    for surface in surfaces:
        required.update(SURFACE_STAGES[surface])
    if any(path.startswith('progress/') for path in paths):
        required.add('progress_check')
    return {
        'scope': 'full' if full else 'scoped',
        'surfaces': surfaces,
        'escalated_to_full': not force_full and full,
        'escalation_reason': None if force_full else reason,
        'stages_planned': [stage for stage in FULL_STAGES if stage in required],
        'stages_skipped': [stage for stage in FULL_STAGES if stage not in required],
    }


def git_output(root: Path, *args: str) -> bytes:
    return subprocess.check_output(['git', '--no-replace-objects', *args], cwd=root,
                                   stderr=subprocess.DEVNULL)


def raw_diff_paths(root: Path, *revisions: str) -> tuple[set[str], set[str]]:
    """Return changed paths and the subset whose old or new mode is non-regular."""
    output = git_output(root, 'diff', '--raw', '-z', '--no-renames', '--no-relative',
                        '--no-ext-diff', '--ignore-submodules=none', *revisions, '--')
    allowed_modes = {b'000000', b'100644', b'100755'}
    paths, non_regular = set(), set()
    if not output:
        return paths, non_regular
    fields = output.split(b'\0')
    if fields[-1] or len(fields) % 2 != 1:
        raise ValueError('incomplete raw git diff')
    for header, name in zip(fields[0:-1:2], fields[1:-1:2]):
        parts = header.split()
        if not name or len(parts) != 5 or not parts[0].startswith(b':') or parts[4] == b'U':
            raise ValueError('unexpected raw git diff entry')
        path = os.fsdecode(name)
        paths.add(path)
        if parts[0][1:] not in allowed_modes or parts[1] not in allowed_modes:
            non_regular.add(path)
    return paths, non_regular


def discover_changed_files(root: Path, base_ref: str | None = None) -> dict:
    """Collect committed, staged, unstaged and non-ignored untracked paths."""
    def git(*args):
        return git_output(root, *args)

    result = {'base_ref': base_ref, 'base_oid': None, 'merge_base': None, 'head': None,
              'changed_files': [], 'escalated_to_full': True, 'escalation_reason': None}
    phase = 'resolve base ref'
    try:
        resolved_ref = base_ref
        if base_ref is None:
            refs = git('for-each-ref', '--format=%(refname)', 'refs/remotes/origin/main').splitlines()
            if b'refs/remotes/origin/main' in refs:
                resolved_ref, result['base_ref'] = 'refs/remotes/origin/main', 'origin/main'
            else:
                resolved_ref, result['base_ref'] = 'refs/heads/main', 'main'
        resolved = subprocess.run(
            ['git', '--no-replace-objects', '-c', 'core.warnAmbiguousRefs=true',
             'rev-parse', '--verify', '--end-of-options',
             resolved_ref + '^{commit}'], cwd=root, capture_output=True, check=True,
            env={**os.environ, 'LC_ALL': 'C'},
        )
        if b' is ambiguous' in resolved.stderr:
            raise ValueError('ambiguous base ref')
        base = resolved.stdout.decode().strip()
        result['base_oid'] = base
        phase = 'resolve HEAD'
        head = git('rev-parse', '--verify', 'HEAD^{commit}').decode().strip()
        result['head'] = head
        phase = 'resolve merge base'
        bases = git('merge-base', '--all', base, head).decode().splitlines()
        if len(bases) != 1:
            result['escalation_reason'] = 'no unique merge base'
            return result
        merge_base = bases[0]
        result['merge_base'] = merge_base

        phase = 'discover changed files'
        # Disabling rename detection yields separate deletion and addition paths.
        committed, non_regular = raw_diff_paths(root, f'{merge_base}...{head}')
        staged, staged_non_regular = raw_diff_paths(root, '--cached', head)
        unstaged, unstaged_non_regular = raw_diff_paths(root)
        untracked = {os.fsdecode(path) for path in git('ls-files', '--others', '--exclude-standard', '-z')
                     .split(b'\0') if path}
        non_regular |= staged_non_regular | unstaged_non_regular
        non_regular.update(path for path in untracked if not stat.S_ISREG((root / path).lstat().st_mode))
        result['changed_files'] = sorted(committed | staged | unstaged | untracked)
        if non_regular:
            result['escalation_reason'] = f'non-regular file mode: {min(non_regular)}'
        elif merge_base == head:
            result['escalation_reason'] = 'HEAD is the merge base'
        elif not committed:
            result['escalation_reason'] = 'empty committed diff'
        else:
            result['escalated_to_full'] = False
    except (OSError, ValueError, subprocess.CalledProcessError):
        result['escalation_reason'] = f'could not {phase}'
    return result


def discover_and_plan(root: Path, base_ref: str | None = None) -> dict:
    discovery = discover_changed_files(root, base_ref)
    force_full = discovery['escalated_to_full']
    plan = plan_for_files(discovery['changed_files'], force_full=force_full)
    if force_full:
        plan.update(escalated_to_full=True, escalation_reason=discovery['escalation_reason'])
    return {**discovery, **plan}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base', metavar='REF')
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument('--list-stages', action='store_true')
    parser.add_argument('--list-all-stages', action='store_true')
    args = parser.parse_args()
    if args.list_all_stages:
        print('\n'.join(ALL_STAGES))
    elif args.list_stages:
        print('\n'.join(FULL_STAGES))
    else:
        print(json.dumps(discover_and_plan(args.root, args.base), indent=2))


if __name__ == '__main__':
    main()
