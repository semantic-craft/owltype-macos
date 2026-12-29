#!/usr/bin/env python3
"""Run a focused check or the existing gate and retain a local verification receipt."""
from __future__ import annotations

import argparse
from collections.abc import Sequence
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

from gate_surfaces import ALL_STAGES, FULL_STAGES, QUICK_STAGES, discover_and_plan, with_optional_stages


ROOT = Path(__file__).resolve().parent.parent
EMPTY_DIFF_SHA256 = hashlib.sha256(b'').hexdigest()
HEAD_RE = re.compile(r'[0-9a-f]{40}')
LIMITS = ['installed input-method acceptance', 'credential-gated Live suites',
          'signing, notarization and remote publication']


def snapshot(root=ROOT, pinned=None):
    """Describe the checkout at root; a submodule that matches its gitlink is 'pinned'."""
    def git(*args):
        return subprocess.check_output(['git', '--no-replace-objects', *args], cwd=root)

    untracked = {}
    for raw in git('ls-files', '--others', '--exclude-standard', '-z').split(b'\0'):
        if not raw:
            continue
        name = os.fsdecode(raw)
        path = root / name
        info = path.lstat()
        entry = untracked[name] = {'mode': info.st_mode}
        if stat.S_ISLNK(info.st_mode):
            entry['sha256'] = hashlib.sha256(os.fsencode(os.readlink(path))).hexdigest()
        elif stat.S_ISREG(info.st_mode):
            entry['sha256'] = hashlib.sha256(path.read_bytes()).hexdigest()
        elif stat.S_ISDIR(info.st_mode) and (path / '.git').exists():
            entry['checkout'] = snapshot(path)
        else:
            entry['mtime_ns'] = info.st_mtime_ns
            entry['ctime_ns'] = info.st_ctime_ns
    submodules = {}
    for entry in git('ls-files', '--stage', '-z').split(b'\0'):
        if not entry.startswith(b'160000 '):
            continue
        metadata, name = entry.split(b'\t', 1)
        name = os.fsdecode(name)
        path = root / name
        # The gate initializes submodules at their gitlinks. An uninitialized submodule cannot
        # differ from its gitlink, so it records like a clean initialized one and the
        # initialization is not a source change; any other state is recorded in full.
        submodules[name] = (snapshot(path, metadata.split()[1].decode())
                            if (path / '.git').exists() else 'pinned')
    state = {
        'head': git('rev-parse', 'HEAD').decode().strip(),
        'status': git('status', '--porcelain=v1', '--untracked-files=all', '--ignore-submodules=none')
        .decode('utf-8', errors='surrogateescape'),
        'tracked_diff_sha256': hashlib.sha256(git('diff', 'HEAD', '--binary', '--no-ext-diff',
                                                '--no-textconv', '--ignore-submodules=none')).hexdigest(),
        'untracked_sha256': untracked,
        'submodules': submodules,
    }
    if pinned is not None and state == {
            'head': pinned, 'status': '', 'tracked_diff_sha256': EMPTY_DIFF_SHA256,
            'untracked_sha256': {}, 'submodules': dict.fromkeys(submodules, 'pinned')}:
        return 'pinned'
    return state


def is_clean_snapshot(state: dict) -> bool:
    if not isinstance(state, dict):
        return False
    head = state.get('head')
    untracked = state.get('untracked_sha256')
    submodules = state.get('submodules')
    return (
        isinstance(head, str)
        and HEAD_RE.fullmatch(head) is not None
        and state.get('status') == ''
        and isinstance(untracked, dict)
        and not untracked
        and state.get('tracked_diff_sha256') == EMPTY_DIFF_SHA256
        and isinstance(submodules, dict)
        and all(value == 'pinned' for value in submodules.values())
    )


def _covers_stages(stages, required_stages: Sequence[str]) -> bool:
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
    return all(actual.get(name) == 'passed' for name in required_stages)


def find_clean_stage_receipt(
    evidence_dir: Path,
    live_snapshot: dict,
    required_stages: Sequence[str],
) -> Path | None:
    if (not required_stages
            or any(stage not in ALL_STAGES for stage in required_stages)
            or not is_clean_snapshot(live_snapshot)):
        return None
    found = []
    for result in evidence_dir.glob('*/result.json'):
        try:
            data = json.loads(result.read_text(encoding='utf-8'))
        except (OSError, ValueError):
            continue
        if not isinstance(data, dict):
            continue
        if (data.get('status') != 'passed'
                or data.get('source_unchanged') is not True
                or data.get('before') != live_snapshot
                or data.get('after') != live_snapshot
                or not _covers_stages(data.get('gate_stages'), required_stages)):
            continue
        finished_at = data.get('finished_at')
        stamp = finished_at if isinstance(finished_at, str) else ''
        found.append((stamp, result.parent.name, result.parent))
    if not found:
        return None
    return max(found, key=lambda item: (item[0], item[1]))[2]


def resolve_evidence_dir(parser: argparse.ArgumentParser) -> Path:
    evidence = Path(os.environ.get('OWL_VERIFICATION_DIR',
                    str(Path.home() / 'Library/Caches/Owltype/verification'))).expanduser().resolve()
    if evidence == ROOT or ROOT in evidence.parents:
        parser.error('OWL_VERIFICATION_DIR must be outside the checkout to survive build cleanup')
    return evidence


UI_TEST_SUITES = frozenset({'OwlSettingsUITests'})


def is_ui_test(selection):
    return selection.partition('/')[0] in UI_TEST_SUITES


def plan(scope, tests, gate_stages=()):
    python = sys.executable
    if scope == 'distribution':
        return [[python, 'scripts/owl-distribution.selftest.py'],
                [python, 'scripts/check-installed-process.py', '--self-test'],
                ['bash', 'scripts/release-chain.selftest.sh']]
    if scope == 'swift':
        unit = [test for test in tests if not is_ui_test(test)]
        ui = [test for test in tests if is_ui_test(test)]
        commands = []
        if unit:
            commands.append(['make', 'test', 'DERIVED_DATA_PATH=build/focused-tests',
                             'TEST_ONLY=' + ' '.join(unit)])
        if ui:
            if not unit:
                commands.append(['make', 'deps'])
            commands.append(['xcodebuild', 'test', '-project', 'Owltype.xcodeproj',
                             '-scheme', 'OwltypeUITests', '-destination', 'platform=macOS',
                             '-derivedDataPath', 'build/settings-ui-audit', '-parallel-testing-enabled', 'NO',
                             'OWL_SETTINGS_PREVIEW_SUFFIX=.settingspreview',
                             'CODE_SIGN_IDENTITY=-',
                             *[f'-only-testing:OwltypeUITests/{test}' for test in ui]])
        return commands
    return [['bash', 'scripts/gate.sh', '--stages', ','.join(gate_stages)]]


def routing_summary(routing):
    lines = [
        "Matched surfaces: " + (', '.join(routing['surfaces']) or 'none'),
        f"Changed files count: {len(routing['changed_files'])}",
        "Skipped stages: " + (', '.join(routing['stages_skipped']) or 'none'),
    ]
    if routing['escalated_to_full']:
        reason = routing['escalation_reason'].replace('\n', r'\n').replace('\r', r'\r')
        lines.append(f"Escalated to full: {reason}")
    return lines


def save(folder, receipt):
    temporary = folder / 'result.json.tmp'
    temporary.write_text(json.dumps(receipt, indent=2, ensure_ascii=True) + '\n')
    temporary.replace(folder / 'result.json')
    lines = [f"Verification: {receipt['status']}", '',
             f"Scope: {receipt['scope']}",
             f"Commit: {receipt['before']['head']}",
             f"Worktree initially dirty: {bool(receipt['before']['status'])}",
             f"Source unchanged at end: {receipt.get('source_unchanged', 'pending')}",
             f"Started (UTC): {receipt['started_at']}",
             f"Elapsed seconds: {receipt.get('elapsed_seconds', 'pending')}"]
    if 'routing' in receipt:
        lines += ['', *routing_summary(receipt['routing'])]
    lines += ['', 'Commands:', '']
    for step in receipt['steps']:
        lines.append(f"- {step['status']}: `{shlex.join(step['command'])}` "
                     f"({step.get('elapsed_seconds', 'pending')} s; "
                     f"exit {step.get('exit_code', 'pending')}; {step['log']})")
    lines += ['', 'Not covered:', ''] + ['- ' + item for item in receipt['not_covered']]
    if 'gate_stages' in receipt:
        lines += ['', 'Gate stages:', ''] + [
            f"- {item['name']}: {item['status']} ({item.get('elapsed_seconds', 'pending')} s)"
            for item in receipt['gate_stages']]
    lines += ['', 'Local evidence; review before sharing. A dirty-tree result is not a PR-head gate.']
    summary = ('\n'.join(lines) + '\n').encode('utf-8', errors='backslashreplace').decode('utf-8')
    (folder / 'summary.md').write_text(summary, encoding='utf-8')


def ensure_virtual_stage():
    try:
        kumiki = shutil.which('kumiki') or str(Path.home() / '.local/bin/kumiki')
        subprocess.run([kumiki, 'stage', 'ensure'], timeout=5, check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired):
        pass  # AppKit centers the window if the requested display is unavailable.


def run_step(command, log, on_line):
    env = {**os.environ, 'OWL_VERIFICATION_ACTIVE': '1'}
    if command[:2] == ['xcodebuild', 'test'] and 'OwltypeUITests' in command:
        ensure_virtual_stage()
        env['TEST_RUNNER_OWL_TEST_DISPLAY_NAME'] = os.environ.get('OWL_TEST_DISPLAY_NAME', 'Kumiki Virtual Stage')
    with log.open('wb') as output:
        process = subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE,
                                   stderr=subprocess.STDOUT, start_new_session=True, env=env)

        def signal_group(signum):
            deadline = time.monotonic() + 0.5
            while True:
                try:
                    os.killpg(process.pid, signum)
                    return
                except PermissionError:
                    # Darwin can reject signals while the group leader is exiting.
                    process.poll()
                    if time.monotonic() >= deadline:
                        raise
                    time.sleep(0.01)

        step_raised = False
        try:
            for line in process.stdout:
                output.write(line)
                output.flush()
                sys.stdout.buffer.write(line)
                sys.stdout.buffer.flush()
                on_line(line)
            return process.wait()
        except BaseException:
            step_raised = True
            raise
        finally:
            # The leader may exit before its children; clean the group, not just wait().
            cleanup_denied = False
            try:
                try:
                    signal_group(signal.SIGTERM)
                except PermissionError:
                    pass
                # The gate's worker pool needs time for its own TERM/KILL cleanup.
                deadline = time.monotonic() + (5 if command[:2] == ['bash', 'scripts/gate.sh'] else 2)
                while time.monotonic() < deadline:
                    process.poll()
                    try:
                        signal_group(0)
                    except PermissionError:
                        pass
                    time.sleep(0.05)
                signal_group(signal.SIGKILL)
            except ProcessLookupError:
                pass
            except PermissionError:
                cleanup_denied = True
                if not step_raised:
                    raise
            finally:
                try:
                    process.wait(timeout=0.5 if cleanup_denied else None)
                except subprocess.TimeoutExpired:
                    pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('scope', choices=['distribution', 'swift', 'quick', 'full', 'auto', 'check-receipt'])
    parser.add_argument('--base', metavar='REF', help='comparison ref for auto')
    parser.add_argument('--test', action='append', default=[], metavar='CLASS[/METHOD]',
                        help='required for swift; repeat to select more tests')
    parser.add_argument('--stage', action='append', default=[], metavar='STAGE',
                        help='required for check-receipt; repeat to require multiple stages')
    parser.add_argument('--dry-run', action='store_true', help='print commands; create no receipt')
    args = parser.parse_args()
    if args.base is not None and args.scope != 'auto':
        parser.error('--base is only supported with auto')
    if (args.scope == 'swift') != bool(args.test):
        parser.error('swift requires --test; other scopes do not accept --test')
    if (args.scope == 'check-receipt') != bool(args.stage):
        parser.error('check-receipt requires --stage; other scopes do not accept --stage')
    unknown_stages = [stage for stage in args.stage if stage not in ALL_STAGES]
    if unknown_stages:
        parser.error('unknown stage: ' + ', '.join(unknown_stages))
    if args.scope == 'check-receipt' and args.dry_run:
        parser.error('--dry-run is not supported with check-receipt')
    if args.scope == 'check-receipt':
        evidence = resolve_evidence_dir(parser)
        try:
            live = snapshot()
        except (OSError, subprocess.CalledProcessError) as error:
            print(f'no reusable receipt: snapshot failed: {error}', file=sys.stderr)
            return 1
        if not is_clean_snapshot(live):
            print('no reusable receipt: worktree is not clean', file=sys.stderr)
            return 1
        matched = find_clean_stage_receipt(evidence, live, args.stage)
        if matched is not None:
            print(matched.resolve())
            return 0
        stages_label = ', '.join(dict.fromkeys(args.stage))
        print(f'no clean passed receipt covers {stages_label} at {live["head"]}', file=sys.stderr)
        return 1
    if any(not re.fullmatch(r'[A-Za-z_][A-Za-z_0-9]*(/[A-Za-z_][A-Za-z_0-9]*)?', name)
           for name in args.test):
        parser.error('--test must be CLASS or CLASS/METHOD')
    for selection in args.test:
        suite, _, method = selection.partition('/')
        sources = [path.read_text() for path in (ROOT / 'tests').rglob('*.swift')
                   if re.search(r'\b(?:class|extension)\s+' + re.escape(suite) + r'\b', path.read_text())]
        if not sources or (method and (not method.startswith('test') or not any(re.search(r'\bfunc\s+' + re.escape(method) + r'\s*\(', source)
                                             for source in sources))):
            parser.error(f'unknown test: {selection}')
        if f'-skip-testing:OwltypeTests/{suite}' in (ROOT / 'Makefile').read_text():
            parser.error(f'{suite} is excluded by the offline test contract')
    before = None if args.dry_run else snapshot()
    routing = discover_and_plan(ROOT, base_ref=args.base) if args.scope == 'auto' else None
    scope = routing['scope'] if routing else args.scope
    gate_stages = {'quick': QUICK_STAGES, 'full': FULL_STAGES}.get(scope, ())
    if routing:
        gate_stages = routing['stages_planned']
    if gate_stages:
        gate_stages = with_optional_stages(
            gate_stages,
            include_unused_code=os.environ.get('OWL_GATE_UNUSED_CODE') == '1',
        )
    commands = plan(args.scope, args.test, gate_stages)
    if args.dry_run:
        if routing:
            print(f"Scope: {scope}")
            print('\n'.join(routing_summary(routing)))
        for command in commands:
            print(shlex.join(command))
        return 0

    evidence = resolve_evidence_dir(parser)
    caller_umask = os.umask(0o077)
    evidence.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix=datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%SZ-')
                                  + scope + '-', dir=evidence))
    os.umask(caller_umask)
    receipt = {
        'schema_version': 1, 'scope': scope, 'status': 'running',
        'started_at': datetime.now(timezone.utc).isoformat(), 'before': before,
        'not_covered': LIMITS + ([] if scope == 'full' else ['full merge gate']),
        'steps': [{'command': command, 'status': 'not-run', 'log': f'{i:02}.log'}
                  for i, command in enumerate(commands, 1)],
    }
    if routing:
        receipt['routing'] = routing
    if gate_stages:
        receipt['gate_stages'] = [{'name': name, 'status': 'not-run'} for name in gate_stages]
    if args.scope == 'swift' and not any(map(is_ui_test, args.test)):
        receipt['not_covered'].append('interactive Settings UI (OwltypeUITests scheme)')
    gate_index = -1
    gate_started = 0

    def finish_stage(status):
        if gate_index >= 0:
            receipt['gate_stages'][gate_index].update(
                status=status, elapsed_seconds=round(time.monotonic() - gate_started, 3))

    def on_line(line):
        nonlocal gate_index, gate_started
        if 'gate_stages' not in receipt or not line.startswith(b'OWL_GATE_STAGE\t'):
            return
        parts = line.decode('utf-8', errors='replace').rstrip('\r\n').split('\t', 1)
        if len(parts) != 2 or not parts[1]:
            raise ValueError('empty gate stage marker')
        name = parts[1]
        finish_stage('passed')
        gate_index += 1
        if gate_index >= len(receipt['gate_stages']) or receipt['gate_stages'][gate_index]['name'] != name:
            raise ValueError(f'unexpected gate stage: {name}')
        gate_started = time.monotonic()
        receipt['gate_stages'][gate_index]['status'] = 'running'
        save(folder, receipt)

    save(folder, receipt)
    print(f'Verification evidence: {folder}', flush=True)
    started = time.monotonic()
    code = 0
    def interrupted(_signum, _frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, interrupted)
    try:
        for step in receipt['steps']:
            step['status'] = 'running'
            save(folder, receipt)
            step_started = time.monotonic()
            try:
                code = run_step(step['command'], folder / step['log'], on_line)
                if code == 0 and 'gate_stages' in receipt and gate_index != len(receipt['gate_stages']) - 1:
                    raise ValueError('gate exited without executing all planned stages')
                if code == 0 and args.scope == 'swift':
                    text = (folder / step['log']).read_text(errors='replace')
                    ui_step = step['command'][0] == 'xcodebuild'
                    target = 'OwltypeUITests' if ui_step else 'OwltypeTests'
                    executed = re.findall(r"Test Case '-\[" + target + r"\.(\w+) (\w+)\]' passed", text)
                    missing = [selection for selection in args.test if is_ui_test(selection) == ui_step
                               and not any(selection == suite or selection == f'{suite}/{method}'
                                           for suite, method in executed)]
                    if missing:
                        step['unverified_tests'] = missing
                        print('No passing XCTest cases for: ' + ', '.join(missing), file=sys.stderr)
                        code = 1
            except KeyboardInterrupt:
                code = 130
            except (OSError, ValueError) as error:
                print(str(error), file=sys.stderr)
                step['error'] = str(error)
                code = 127
            step.update(exit_code=code, elapsed_seconds=round(time.monotonic() - step_started, 3),
                        status='passed' if code == 0 else 'interrupted' if code == 130 else 'failed')
            finish_stage(step['status'])
            save(folder, receipt)
            if code:
                break
        receipt['status'] = 'passed' if code == 0 else 'interrupted' if code == 130 else 'failed'
    except KeyboardInterrupt:
        receipt['status'] = 'interrupted'
        code = 130
    finally:
        receipt['elapsed_seconds'] = round(time.monotonic() - started, 3)
        receipt['finished_at'] = datetime.now(timezone.utc).isoformat()
        try:
            receipt['after'] = snapshot()
            receipt['source_unchanged'] = receipt['before'] == receipt['after']
            if not receipt['source_unchanged']:
                receipt['status'] = 'source-changed'
                code = code or 1
        except (OSError, subprocess.CalledProcessError) as error:
            receipt['status'] = 'snapshot-failed'
            receipt['error'] = str(error)
            code = code or 1
        save(folder, receipt)
        print(f"Verification {receipt['status']}: {folder / 'summary.md'}", flush=True)
    return code if code >= 0 else 128 - code


if __name__ == '__main__':
    raise SystemExit(main())
