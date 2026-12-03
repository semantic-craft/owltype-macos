#!/usr/bin/env python3
"""Replay one public input trace through pinned MSIME Host API and OwlRustEngine.

Build the current Owl test host with `make test TEST_ONLY=OwlRustEngineTests/testExportPinyinParityTrace`.
Then supply its .xctestrun, the reference library and resources explicitly. Exit 1 means
semantic differences, 2 means invalid/incomplete evidence. No installed app is launched.
"""
import argparse
from contextlib import contextmanager
import os
import ctypes as C
import hashlib
import json
from pathlib import Path
import plistlib
import shutil
import signal
import subprocess
import sys
import tempfile
import uuid

ROOT = Path(__file__).resolve().parent.parent


def prepare_registrations(root):
    override = os.environ.get("CLEANUP_APP_REGISTRATIONS", "").strip()
    candidates = [
        override,
        shutil.which("cleanup-app-registrations") or "",
        str(Path.home() / ".local/bin/cleanup-app-registrations"),
    ]
    cmd = next((c for c in candidates if c and os.access(c, os.X_OK)), None)
    if cmd is None:
        raise RuntimeError("cleanup-app-registrations not found on PATH or ~/.local/bin")
    result = subprocess.run([cmd, str(root)], capture_output=True, text=True, check=False)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip() or f"exit {result.returncode}"
        raise RuntimeError(detail)
FIELDS = ('event', 'consumed', 'input', 'preedit', 'caret', 'page', 'page_size',
          'has_more', 'highlighted', 'candidates', 'commit')
REFERENCE_MODEL_PREFERENCES = {'neural_keyboard': False, 'neural_desktop': False}
INPUT_SCHEMES = {
    'quanpin': ('quanpin', 'rime_ice', {}),
    'wubi86': ('wubi', 'wubi86_jidian', {'wubi_profile': 'wubi86', 'wubi_mixed_pinyin': False}),
    'wubi86-mixed': ('wubi', 'wubi86_jidian_pinyin', {'wubi_profile': 'wubi86', 'wubi_mixed_pinyin': True}),
    'wubi98': ('wubi', 'wubi98', {'wubi_profile': 'wubi98', 'wubi_mixed_pinyin': False}),
    'wubi98-mixed': ('wubi', 'wubi98_pinyin', {'wubi_profile': 'wubi98', 'wubi_mixed_pinyin': True}),
}
COMMANDS = {'backspace': 0, 'commit': 2, 'cancel': 3, 'left': 4, 'right': 5,
            'home': 6, 'end': 7, 'delete': 8, 'next-page': 100, 'previous-page': 101,
            'ctrl-left': 13, 'shift-left': 13, 'ctrl-right': 14, 'shift-right': 14, 'ctrl-backspace': 12}


def sha256(path):
    with Path(path).open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def differences(reference, owl):
    result = []
    a, b = reference['steps'], owl['steps']
    if not a or not b:
        result.append({'field': 'empty_trace', 'reference': len(a), 'owl': len(b)})
    for name, steps in [('reference', a), ('owl', b)]:
        for index, step in enumerate(steps):
            missing = sorted(set(FIELDS) - step.keys())
            if missing:
                result.append({'field': 'incomplete_step', 'side': name, 'step': index, 'missing': missing})
            for field, expected in step.get('event', {}).get('expect', {}).items():
                if field not in FIELDS or step.get(field) != expected:
                    result.append({'field': 'fixture_expectation', 'side': name, 'step': index,
                                   'observation': field, 'expected': expected, 'actual': step.get(field)})
    if len(a) != len(b):
        result.append({'field': 'step_count', 'reference': len(a), 'owl': len(b)})
    for index, (left, right) in enumerate(zip(a, b)):
        for field in FIELDS:
            if left.get(field) != right.get(field):
                result.append({'step': index, 'field': field,
                               'reference': left.get(field), 'owl': right.get(field)})
    return result


class Reference:
    def __init__(self, library):
        self.lib = C.CDLL(str(library))
        self.free = self.bind('string_free', [C.c_void_p], None)

    def bind(self, name, arguments, result=C.c_void_p):
        function = getattr(self.lib, 'msime_client_' + name)
        function.argtypes, function.restype = arguments, result
        return function

    def call(self, name, arguments, *values):
        pointer = self.bind(name, arguments)(*values)
        if not pointer:
            raise ValueError(f'{name} returned null')
        try:
            response = json.loads(C.string_at(pointer))
        finally:
            self.free(pointer)
        if not response.get('ok', False):
            raise ValueError(f'{name} failed: {response}')
        return response['value']

    def replay(self, resources, state, events, profile="native-mac-host", scheme="quanpin"):
        request = json.dumps({'resources': str(resources), 'state_root': str(state)}).encode()
        options = self.call('prepare_host', [C.c_char_p, C.c_size_t], request, len(request))
        # macOS requests these host capabilities after prepare_host; they are not
        # persisted preferences. Keep raw-host-api available to reproduce old traces.
        if profile == "native-mac-host":
            options.update(phrase_preedit=True, korean_romaja=True, quick_phrase_candidates=True)
            options['preferences']['sentence_association'].update(REFERENCE_MODEL_PREFERENCES)
        elif profile != "raw-host-api":
            raise ValueError(f"unsupported reference profile: {profile}")
        reference_scheme, _, preferences = INPUT_SCHEMES[scheme]
        options['preferences'].update(scheme=reference_scheme, **preferences)
        request = json.dumps(options).encode()
        handle = self.call('create', [C.c_char_p, C.c_size_t], request, len(request))['session']
        steps, views = [], []
        try:
            self.call('focus', [C.c_uint64, C.c_bool], handle, True)
            revision = 0
            for event in events:
                op = event['op']
                self.bind('key', [C.c_uint64, C.c_uint32], C.c_uint32)(handle, 0 if op == 'character' else 0x80)
                if op == 'quick-phrases':
                    revision += 1
                    options['preferences']['mixed_input']['quick_phrase'] = event['enabled']
                    snapshot = json.dumps(dict(format_version=1, revision=revision,
                                               preferences=options['preferences'])).encode()
                    self.call('update_preferences', [C.c_uint64, C.c_char_p, C.c_size_t],
                              handle, snapshot, len(snapshot))
                    response = {'handled': True, 'commit': None,
                                'view': self.call('view', [C.c_uint64], handle)}
                elif op == 'schema':
                    revision += 1
                    preferences = options['preferences']
                    preferences['scheme'] = event.get('reference_scheme', 'shuangpin')
                    preferences['shuangpin_profile'] = event.get('profile', 'xiaohe')
                    for name in ('wubi_profile', 'wubi_mixed_pinyin'):
                        if name in event:
                            preferences[name] = event[name]
                    if 'custom_profile' in event:
                        preferences['shuangpin_custom_profile'] = event['custom_profile']
                    preferences['navigation']['left_right'] = event.get('left_right', True)
                    snapshot = json.dumps(dict(format_version=1, revision=revision,
                                               preferences=preferences)).encode()
                    self.call('update_preferences', [C.c_uint64, C.c_char_p, C.c_size_t],
                              handle, snapshot, len(snapshot))
                    response = {'handled': True, 'commit': None,
                                'view': self.call('view', [C.c_uint64], handle)}
                elif op == 'character':
                    response = self.call('character', [C.c_uint64, C.c_uint8, C.c_bool],
                                         handle, ord(event['value']), False)
                elif op == 'command':
                    command = COMMANDS[event['value']]
                    # InputController.mm:8942: native shuangpin with candidate-arrow
                    # navigation disabled uses runtime segment actions, even inside a pair.
                    if (profile == 'native-mac-host'
                            and options['preferences']['scheme'] == 'shuangpin'
                            and not options['preferences']['navigation']['left_right']
                            and event['value'] in ('left', 'right')):
                        command = 13 if event['value'] == 'left' else 14
                    response = self.call('command', [C.c_uint64, C.c_uint32], handle, command)
                elif op in ('select', 'remove'):
                    view = self.call('view', [C.c_uint64], handle)
                    candidate = view['candidates'][event['index']]
                    identity = candidate['id']
                    response = self.call('select' if op == 'select' else 'remove_candidate', [C.c_uint64, C.c_uint64, C.c_size_t],
                                         handle, identity['generation'], identity['index'])
                elif op == 'restart':
                    self.call('focus', [C.c_uint64, C.c_bool], handle, False)
                    self.call('destroy', [C.c_uint64], handle)
                    handle = self.call('create', [C.c_char_p, C.c_size_t], request, len(request))['session']
                    self.call('focus', [C.c_uint64, C.c_bool], handle, True)
                    response = {'handled': True, 'commit': None,
                                'view': self.call('view', [C.c_uint64], handle)}
                else:
                    raise ValueError(f'unsupported event {event}')
                view = response['view']
                views.append(view)
                candidates = view['candidates']
                steps.append({'event': event, 'consumed': response['handled'],
                              'input': view['editing_text'], 'preedit': view.get('phrase_prefix', '') + view['preedit'],
                              'caret': view['caret_position'], 'page': view['page'],
                              'page_size': view['page_size'],
                              'has_more': view['page'] + 1 < view['page_count'],
                              'highlighted': next((i for i, c in enumerate(candidates) if c['highlighted']), 0),
                              'candidates': [c['text'] for c in candidates], 'commit': response['commit']})
        finally:
            self.call('destroy', [C.c_uint64], handle)
        return {'options': options, 'preferences': options['preferences'], 'steps': steps, 'raw_views': views}


def restart_phases(events):
    phases = [[]]
    for event in events:
        if event['op'] == 'restart' and phases[-1]:
            phases.append([])
        phases[-1].append(event)
    return phases


def reference_replay(library, resources, state, events, profile, scheme="quanpin", update=None):
    # A fresh interpreter per restart proves recovery from disk, beyond in-process caches.
    traces = []
    if update:
        # The fixed Host API reads a newer dictionary only from its own installed update.
        state.mkdir(parents=True, exist_ok=True)
        shutil.copytree(update / 'dictionary-updates', state / 'dictionary-updates', symlinks=True)
    worker = """import importlib.util,json,sys
from pathlib import Path
sys.path.insert(0,str(Path(sys.argv[1]).parent))
spec=importlib.util.spec_from_file_location('parity',sys.argv[1])
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
request=json.loads(sys.stdin.read())
trace=module.Reference(request['library']).replay(Path(request['resources']),Path(request['state']),request['events'],request['profile'],request['scheme'])
sys.stdout.write(json.dumps(trace,ensure_ascii=False))
"""
    for phase in restart_phases(events):
        request = dict(library=str(library), resources=str(resources), state=str(state),
                       events=phase, profile=profile, scheme=scheme)
        result = subprocess.run([sys.executable, '-c', worker, str(Path(__file__).resolve())],
                                input=json.dumps(request), capture_output=True, text=True,
                                check=True, timeout=120)
        traces.append(json.loads(result.stdout))
    output = traces[-1]
    output['steps'] = [step for trace in traces for step in trace['steps']]
    output['raw_views'] = [view for trace in traces for view in trace['raw_views']]
    output['process_runs'] = len(traces)
    loaded = {Path(trace['options']['resources']) for trace in traces}
    generations = (state / 'dictionary-updates' / 'generations').resolve()
    if update and not all(path.resolve().parent == generations for path in loaded):
        raise ValueError(f'reference did not load the installed dictionary update: {sorted(map(str, loaded))}')
    return output


def verify_dictionary_update(update, release, required):
    """The update state the Host API installed must select the pinned release with pinned bytes."""
    installed = json.loads((update / 'dictionary-updates' / 'installed.json').read_text())
    active = installed['active']
    if active['version'] != release:
        raise ValueError(f'reference dictionary update is {active["version"]}, not the pinned {release}')
    folders = [path for path in (update / 'dictionary-updates' / 'generations').iterdir() if path.is_dir()]
    matching = [folder for folder in folders
                if all((folder / name).is_file() and sha256(folder / name) == digest for name, digest in required.items())]
    if not matching:
        raise ValueError('no installed reference generation matches the pinned dictionary digests')


def source_identity():
    def git(*args):
        return subprocess.check_output(['git', *args], cwd=ROOT)
    untracked = {}
    for raw in git('ls-files', '--others', '--exclude-standard', '-z').split(b'\0'):
        if raw:
            path = ROOT / raw.decode()
            untracked[str(path.relative_to(ROOT))] = sha256(path)
    return {'head': git('rev-parse', 'HEAD').decode().strip(),
            'status': git('status', '--porcelain').decode(),
            'diff_sha256': hashlib.sha256(git('diff', 'HEAD', '--binary')).hexdigest(),
            'untracked_sha256': untracked}


@contextmanager
def owned_owl_build(requested):
    """Build only in our disposable tree; never remove caller-supplied data.

    Keep trace/identity JSON in --output. Unregister exact main/nested bundles
    before removal and recheck delayed claims using the existing safety boundary.
    If a running process or unregister failure prevents cleanup, retain the tree.
    """
    root = Path(tempfile.mkdtemp(prefix='owl-pinyin-parity-build-')).resolve()
    (root / '.owl-parity-owned.json').write_text(json.dumps({'purpose': 'pinyin-parity-build'}))
    handlers = {}
    def interrupt(signum, _frame):
        raise SystemExit(128 + signum)
    try:
        for signum in (signal.SIGTERM, signal.SIGHUP):
            handlers[signum] = signal.signal(signum, interrupt)
        yield root / 'Build/Products' / requested.name
    finally:
        for signum, handler in handlers.items():
            signal.signal(signum, handler)
        prepare_registrations(root)
        shutil.rmtree(root)
        prepare_registrations(root)


def build_owl(xctestrun):
    if xctestrun.parent.name != 'Products' or xctestrun.parent.parent.name != 'Build':
        raise ValueError('xctestrun must be in the chosen derived-data Build/Products directory')
    before = source_identity()
    commands = [
        ['bash', 'scripts/build-rust-ffi.sh'],
        ['xcodebuild', '-project', 'Owltype.xcodeproj', '-scheme', 'Owltype',
         '-configuration', 'Debug', '-derivedDataPath', str(xctestrun.parent.parent.parent),
         'CODE_SIGNING_ALLOWED=YES', 'CODE_SIGN_IDENTITY=-', 'build-for-testing']]
    for command in commands:
        subprocess.run(command, cwd=ROOT, check=True, timeout=600)
    if source_identity() != before:
        raise ValueError('source changed during the Owl build')
    document = plistlib.loads(xctestrun.read_bytes())
    targets = document['TestConfigurations'][0]['TestTargets']
    target = next(t for t in targets if t['BlueprintName'] == 'OwltypeTests')
    host = Path(target['TestHostPath'].replace('__TESTROOT__', str(xctestrun.parent)))
    bundle = Path(target['TestBundlePath'].replace('__TESTHOST__', str(host)))
    return {'source': before, 'commands': commands,
            'host_sha256': sha256(host / 'Contents/MacOS/Owltype'),
            'test_bundle_sha256': sha256(bundle / 'Contents/MacOS/OwltypeTests'),
            'rust_archive_sha256': sha256(ROOT / 'lib/libowl_msime_ffi.a')}


def owl_replay_once(xctestrun, request, output):
    if output.exists():
        output.unlink()
    document = plistlib.loads(xctestrun.read_bytes())
    targets = document.get('TestConfigurations', [{}])[0].get('TestTargets', [])
    if not targets:
        targets = [value for value in document.values() if isinstance(value, dict) and 'TestBundlePath' in value]
    if not targets:
        raise ValueError('xctestrun has no test targets')
    for target in targets:
        target.setdefault('EnvironmentVariables', {}).update(
            OWL_PINYIN_PARITY_REQUEST=str(request), OWL_PINYIN_PARITY_OUTPUT=str(output))
    # __TESTROOT__ references stay relative to the original Products directory.
    with tempfile.NamedTemporaryFile(suffix='.xctestrun', dir=xctestrun.parent) as temporary:
        temporary.write(plistlib.dumps(document)); temporary.flush()
        subprocess.run(['xcodebuild', 'test-without-building', '-xctestrun', temporary.name,
                        '-destination', 'platform=macOS',
                        '-only-testing:OwltypeTests/OwlRustEngineTests/testExportPinyinParityTrace'],
                       cwd=ROOT, check=True, timeout=300)
    if not output.is_file():
        raise ValueError('Owl test did not export a trace (rebuild the current test host)')
    trace = json.loads(output.read_text())
    requested = json.loads(request.read_text())
    if requested.get('schema') and trace.get('configuration', {}).get('schema') != requested['schema']:
        raise ValueError('Owl export used a different input scheme')
    if trace.get('run_id') != requested['run_id']:
        raise ValueError('Owl export belongs to a different replay')
    return trace


def owl_replay(xctestrun, request, output):
    original = json.loads(request.read_text())
    traces = []
    try:
        for phase in restart_phases(original['events']):
            request.write_text(json.dumps(dict(original, events=phase)))
            traces.append(owl_replay_once(xctestrun, request, output))
    finally:
        request.write_text(json.dumps(original))
    result = traces[-1]
    result['steps'] = [step for trace in traces for step in trace['steps']]
    result['process_runs'] = len(traces)
    output.write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n')
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--reference-library', type=Path, required=True)
    parser.add_argument('--reference-resources', type=Path, required=True)
    parser.add_argument('--reference-build-receipt', type=Path,
                        help='build.json from build-pinyin-reference.py; omit for the pinned historical build')
    parser.add_argument('--reference-profile', choices=('native-mac-host', 'raw-host-api'),
                        default='native-mac-host', help='pinned macOS host capabilities or bare API defaults')
    parser.add_argument('--scheme', choices=tuple(INPUT_SCHEMES),
                        help='input scheme; defaults to the trace scheme, then quanpin')
    parser.add_argument('--reference-dictionary-update', type=Path,
                        help='state directory from install-reference-dictionary-update.py; required when the '
                             'pinned dictionary is newer than the dictionary compiled into the reference')
    parser.add_argument('--owl-resources', type=Path, default=ROOT / 'data/owl-rime')
    parser.add_argument('--xctestrun', type=Path, required=True,
                        help='expected xctestrun filename; build uses a separate owned temporary directory')
    parser.add_argument('--trace', type=Path, action='append', help='repeat to share one owned build; every trace gets fresh state')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    baseline = json.loads((ROOT / 'tests/fixtures/pinyin-parity/baseline.json').read_text())
    traces = args.trace or [ROOT / 'tests/fixtures/pinyin-parity/tadefangjian.json']
    trace_documents = [json.loads(trace.read_text()) for trace in traces]
    schemes = [args.scheme or document.get('scheme', 'quanpin') for document in trace_documents]
    if any(scheme not in INPUT_SCHEMES for scheme in schemes):
        parser.error('unsupported trace scheme')
    library_hash = sha256(args.reference_library)
    if args.reference_build_receipt:
        receipt = json.loads(args.reference_build_receipt.read_text())
        if not (receipt.get('upstream_commit') == baseline['upstream_commit']
                and receipt.get('source_clean') is True
                and receipt.get('build') == baseline['reference_build']
                and receipt.get('builder_sha256') == sha256(ROOT / 'scripts/build-pinyin-reference.py')
                and receipt.get('library_sha256') == library_hash):
            parser.error('reference build receipt does not match the pinned source, builder and library')
    elif library_hash != baseline['reference_library_sha256']:
        parser.error('reference library differs from historical build; use build-pinyin-reference.py and its receipt')
    required_resources = dict(baseline['resources'])
    if any(scheme.startswith('wubi') for scheme in schemes):
        required_resources.update(baseline['wubi_resources'])
    # The reference's bundled resources must match the dictionary lock compiled into it. When the
    # pin is newer, the pinned bytes reach the reference only through its installed update.
    bundled_resources = baseline.get('engine_lock_resources', required_resources)
    for name, expected in bundled_resources.items():
        if sha256(args.reference_resources / name) != expected:
            parser.error(f'reference resource differs from the reference dictionary lock: {name}')
    update = None
    if 'engine_lock_resources' in baseline:
        if not args.reference_dictionary_update:
            parser.error('the pinned dictionary is newer than the reference lock; pass --reference-dictionary-update')
        update = args.reference_dictionary_update.resolve()
        release = json.loads((ROOT / 'rust/msime-source.json').read_text())['resources']['release']
        verify_dictionary_update(update, release, required_resources)
    if len({trace.stem for trace in traces}) != len(traces):
        parser.error('batch trace filenames must have unique stems')
    outputs = [args.output / trace.stem if len(traces) > 1 else args.output for trace in traces]
    for output in outputs:
        output.mkdir(parents=True, exist_ok=True)
        (output / 'comparison.json').unlink(missing_ok=True)
    results = []
    with owned_owl_build(args.xctestrun) as xctestrun:
        build = build_owl(xctestrun)
        for trace, document, scheme, output in zip(traces, trace_documents, schemes, outputs):
            events = document['events']
            with tempfile.TemporaryDirectory(prefix='owl-pinyin-parity-') as state:
                state = Path(state).resolve()
                reference = reference_replay(args.reference_library.resolve(), args.reference_resources.resolve(), state / 'reference', events, args.reference_profile, scheme, update)
                request = output.resolve() / 'owl-request.json'
                request.write_text(json.dumps({'run_id': str(uuid.uuid4()), 'events': events, 'resources': str(args.owl_resources.resolve()),
                                               'state_root': str(state / 'owl'), 'schema': INPUT_SCHEMES[scheme][1], 'page_size': reference['preferences']['candidate_page_size']}))
                owl = owl_replay(xctestrun, request, output.resolve() / 'owl.json')
            results.append((trace, scheme, output, events, reference, owl))
    if source_identity() != build['source']:
        raise ValueError('source changed during replay')
    failed = False
    for trace, scheme, output, events, reference, owl in results:
        diff = differences(reference, owl)
        if len(owl['steps']) != len(events) or len(reference['steps']) != len(events):
            raise ValueError('trace did not replay every requested input event')
        result = {'baseline': baseline, 'reference': reference, 'owl': owl,
                  'differences': diff, 'equal': not diff,
                  'owl_build': build, 'owned_build_cleanup_verified': True,
                  'configuration_contract': {'reference': args.reference_profile,
                      'reference_host_capabilities': {
                          'source': 'platforms/macos/src/input/InputController.mm:7015-7033 MSIMESessionOptions',
                          'upstream_commit': baseline['upstream_commit'],
                          'overrides': ({'phrase_preedit': True, 'korean_romaja': True, 'quick_phrase_candidates': True}
                                        if args.reference_profile == 'native-mac-host' else {})},
                      'reference_preference_overrides': ({'sentence_association': REFERENCE_MODEL_PREFERENCES}
                          if args.reference_profile == 'native-mac-host' else {}),
                      'owl': 'empty isolated defaults, requested input scheme, equal page size; explicit schema events retained in trace',
                      'scheme': scheme,
                      'forced_equal': [f'initial_schema={INPUT_SCHEMES[scheme][0]}/{INPUT_SCHEMES[scheme][1]}',
                                       f'page_size={reference["preferences"]["candidate_page_size"]}',
                                       'explicit schema/profile/custom-table/navigation events']},
                  'trace_sha256': sha256(trace), 'owl_resources': {
                      p.name: sha256(p) for p in sorted((args.owl_resources / 'msime').glob('*')) if p.is_file()}}
        (output / 'comparison.json').write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n')
        print(json.dumps({'equal': not diff, 'differences': len(diff), 'output': str(output)}, ensure_ascii=False))
        failed = failed or bool(diff)
    return int(failed)


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except (ValueError, KeyError, OSError, AttributeError, subprocess.SubprocessError) as error:
        print(f'Incomplete parity evidence: {error}', file=sys.stderr)
        raise SystemExit(2)
