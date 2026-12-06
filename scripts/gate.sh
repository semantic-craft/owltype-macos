#!/usr/bin/env bash
# Local merge gate with automatic, full and offline quick modes.
set -euo pipefail

usage() {
  echo "usage: scripts/gate.sh [--auto [--base REF] | --full | --quick | --list-stages]" >&2
  exit 2
}

mode=auto
mode_set=0
list_stages=0
base_args=()
selected=
while (($#)); do
  case "$1" in
    --auto|--full|--quick)
      ((mode_set == 0)) || usage
      mode="${1#--}"
      mode_set=1
      shift ;;
    --base)
      (($# >= 2 && ${#base_args[@]} == 0)) && [[ -n "$2" ]] || usage
      base_args=(--base "$2")
      shift 2 ;;
    --stages)
      (($# >= 2)) && [[ -z "$selected" && -n "$2" ]] || usage
      selected="$2"
      shift 2 ;;
    --list-stages)
      list_stages=1
      shift ;;
    *) usage ;;
  esac
done
if ((${#base_args[@]})); then
  [[ "$mode" == auto && -z "$selected" ]] || usage
fi

root="$(git rev-parse --show-toplevel)"
cd "$root"
if ((list_stages)); then
  python3 scripts/gate_surfaces.py --list-stages
  exit 0
fi
if [[ "${OWL_VERIFICATION_ACTIVE:-}" != 1 ]]; then
  [[ -z "$selected" ]] || usage
  exec python3 scripts/verify.py "$mode" "${base_args[@]+${base_args[@]}}"
fi
if [[ -z "$selected" ]]; then
  ((${#base_args[@]} == 0)) || usage
  case "$mode" in
    quick|full)
      export_gate_list=FULL_STAGES
      [[ "$mode" != quick ]] || export_gate_list=QUICK_STAGES
      selected="$(PYTHONPATH=scripts python3 -c "from gate_surfaces import $export_gate_list; print(','.join($export_gate_list))")" ;;
    *) usage ;;
  esac
fi
[[ "$selected" =~ ^[a-z_]+(,[a-z_]+)*$ ]] || usage
IFS=, read -r -a gate_steps <<<"$selected"
canonical="$(python3 scripts/gate_surfaces.py --list-stages)"
remaining="$selected,"
while IFS= read -r name; do
  if [[ "$remaining" == "$name,"* ]]; then
    remaining="${remaining#*,}"
  fi
done <<<"$canonical"
[[ -z "$remaining" ]] || usage
stage() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
need() { command -v "$1" >/dev/null 2>&1 || { echo "missing: $1 ($2)" >&2; exit 1; }; }
tools() {
  need python3 "python3"
  need gitleaks "brew install gitleaks"
  need trufflehog "brew install trufflehog"
  need swiftlint "brew install swiftlint"
  need xcodegen "brew install xcodegen"
}

# A fresh worktree starts with empty submodule directories and any later stage may read them
# (portable_scripts archives Sparkle/ at its pinned revision), so the checkout is completed
# before the first check. The recorder treats a submodule at its gitlink as unchanged,
# initialized or not, so this stage is never a source change.
submodules() {
  stage "submodules at their pinned revisions"
  local status
  status="$(git submodule status --recursive)"
  if [[ "$status" =~ (^|$'\n')[-+U] ]]; then
    git submodule update --init --recursive
    status="$(git submodule status --recursive)"
    if [[ "$status" =~ (^|$'\n')[-+U] ]]; then
      echo "submodules do not match their pinned revisions" >&2
      return 1
    fi
  fi
}

source_boundary() {
  stage "public source and privacy boundaries"
  bash scripts/check-public-source.sh
  bash scripts/check-public-privacy.selftest.sh
  bash scripts/check-public-source.selftest.sh
  bash scripts/check-ai-off-hot-path.sh
}

navigation() {
  stage "navigation references"
  if [[ "${OWL_GATE_FULL_NAVIGATION:-1}" != 0 ]]; then
    python3 scripts/verify.selftest.py
    python3 scripts/check-navigation.selftest.py
  fi
  python3 scripts/check-navigation.py
}

portable_scripts() {
  stage "portable scripts"
  local script
  for script in action-install.sh scripts/*.sh package/apple_tool_adapter package/make_package package/*.command; do
    bash -n "$script"
  done
  python3 -m py_compile \
    scripts/gate_surfaces.py \
    scripts/owl_distribution.py \
    scripts/owl_bundle.py \
    scripts/check-rust-delivery.py \
    scripts/owl-agent-mcp-licenses.py \
    scripts/merge-pr.py \
    scripts/fetch-msime-others.py \
    scripts/fetch-rerank-models.py \
    scripts/install-reference-dictionary-update.py \
    scripts/msime_pin.py \
    scripts/msime-dictionary-diff.py \
    scripts/finalize-release-bundle.py \
    scripts/inventory-release-bundle.py \
    scripts/release-bundle.selftest.py \
    scripts/release-cohort-state.py \
    scripts/release_source.py \
    scripts/safe-extract-tar.py
  parallel_checks \
    'python3 scripts/gate_surfaces.selftest.py' \
    'python3 scripts/check-rust-delivery.selftest.py' \
    'python3 scripts/fetch-msime-resources.selftest.py' \
    'python3 scripts/fetch-msime-others.selftest.py' \
    'python3 scripts/msime_pin.selftest.py' \
    'python3 scripts/merge-pr.selftest.py' \
    'python3 scripts/msime_pin.py check' \
    'python3 scripts/msime-dictionary-diff.selftest.py' \
    'python3 scripts/fetch-rerank-models.selftest.py' \
    'python3 scripts/test-defaults-isolation.selftest.py' \
    'python3 scripts/pinyin-parity.selftest.py' \
    'python3 scripts/progress-sync.selftest.py' \
    'python3 scripts/release-bundle.selftest.py' \
    'python3 scripts/owl-distribution.selftest.py' \
    'python3 scripts/release-source-archive.selftest.py' \
    'python3 scripts/build-sparkle.selftest.py' \
    'bash scripts/check-live-ime-version.sh --self-test' \
    'python3 scripts/smoke-live.selftest.py' \
    'bash scripts/install-dev.selftest.sh' \
    'bash scripts/install-release.selftest.sh' \
    'bash scripts/pkg-leftovers.selftest.sh' \
    'bash scripts/uninstall-repair.selftest.sh' \
    'bash scripts/live-test.selftest.sh' \
    'bash scripts/clean-dev.selftest.sh' \
    'python3 scripts/check-ime-host-evidence.selftest.py' \
    'xcrun swiftc -typecheck scripts/ime-acceptance-host.swift'
}

secret_policy() {
  stage "secret-finding policy"
  python3 scripts/secret-finding-policy.selftest.py
}

history_scan() {
  stage "reachable history: gitleaks and trufflehog"
  bash scripts/check-secrets.sh
}

licensing() {
  stage "licensing and repository policy files"
  test -s LICENSE.txt
  test -s THIRD_PARTY_NOTICES.md
  test -s PROVENANCE.md
  test -s PRIVACY.md
  test -s SECURITY.md
  test -s rust/crates/chinese-ime-lm/LICENSE
  printf 'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30  rust/crates/chinese-ime-lm/LICENSE\n' |
    shasum -a 256 --check --status
  grep -q 'GPL-3.0' README.md
}

bootstrap_seed() {
  stage "bootstrap and seed"
  make bootstrap
  make owl-seed
}

swift_lint() {
  stage "swiftlint"
  swiftlint
}

release_selftest() {
  stage "release self-test"
  bash scripts/check-release.selftest.sh
}

rust_checks() {
  python3 scripts/msime_pin.py check
  stage "cargo test (Owltype App business core and ABI)"
  cargo test --locked --manifest-path rust/Cargo.toml --package owl-app-core --package owl-msime-ffi
  stage "rust architecture boundary (deslop-please)"
  if command -v deslop-please >/dev/null 2>&1; then
    (cd rust && deslop-please owl-app-core && deslop-please owl-agent-mcp && deslop-please owl-msime-ffi --allow .deslop-please.allow)
  else
    echo "deslop-please is not installed (cargo install deslop-please); rust architecture boundary check skipped." >&2
    exit 1
  fi
  stage "cargo clippy (Owltype-owned Rust crates)"
  cargo clippy --locked --no-deps --manifest-path rust/Cargo.toml \
    --package owl-app-core --package owl-msime-ffi --package owl-agent-mcp \
    --all-targets -- -D warnings
  stage "cargo test (owl-agent-mcp) and helper crate licenses"
  python3 scripts/owl-agent-mcp-licenses.py --check
  cargo test --locked --manifest-path rust/Cargo.toml --package owl-agent-mcp
}

test_index_ready() {
  local store="${1:-build/gate-tests/Index.noindex/DataStore}"
  local units="$store/v5/units" first_entry
  [[ -d "$store" && ! -L "$store" && ! -L "$store/v5" && -d "$units" && ! -L "$units" ]] &&
    first_entry="$(find "$units" -mindepth 1 -maxdepth 1 -type f -print -quit)" &&
    [[ -n "$first_entry" ]]
}

cleanup_gate_index_snapshot() {
  if [[ -n "${test_index_snapshot_root:-}" && -d "$test_index_snapshot_root" ]]; then
    rm -rf -- "$test_index_snapshot_root"
  fi
}

swift_tests() {
  stage "business boundary and Swift tests"
  python3 scripts/check-business-boundary.py
  if [[ ",${selected:-unused_code}," != *,unused_code,* ]]; then
    make test DERIVED_DATA_PATH=build/gate-quick-tests TEST_ONLY=
    return 0
  fi
  local index_nonce
  index_nonce="$(uuidgen)"
  rm -rf build/gate-tests/Index.noindex/DataStore
  make test DERIVED_DATA_PATH=build/gate-tests TEST_ONLY= TEST_INDEX_NONCE="${index_nonce//-/}"
  if ! test_index_ready build/gate-tests/Index.noindex/DataStore; then
    echo "Swift tests did not produce index units in build/gate-tests/Index.noindex/DataStore/v5/units" >&2
    return 1
  fi
  cleanup_gate_index_snapshot
  test_index_snapshot_root="$(mktemp -d "${TMPDIR:-/tmp}/owl-gate-index.XXXXXX")"
  trap cleanup_gate_index_snapshot EXIT
  test_index_snapshot="$test_index_snapshot_root/DataStore"
  cp -cR build/gate-tests/Index.noindex/DataStore "$test_index_snapshot" 2>/dev/null ||
    cp -R build/gate-tests/Index.noindex/DataStore "$test_index_snapshot"
  built_test_index=1
}

builds() {
  stage "release build"
  make release \
    RELEASE_OUTPUT_ROOT=build/gate-release \
    BUILD_SETTINGS="COMPILER_INDEX_STORE_ENABLE=NO SWIFT_COMPILATION_MODE=singlefile SWIFT_ENABLE_BATCH_MODE=NO"
  app="$root/build/gate-release/Build/Products/Release/Owltype.app"
}

# Run independent checks with private temporary directories and ordered output.
parallel_checks() {
  python3 - "$@" <<'PY_POOL'
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def signal_group(proc, signum):
    deadline = time.monotonic() + 0.05
    while True:
        try:
            os.killpg(proc.pid, signum)
            return True
        except ProcessLookupError:
            return False
        except PermissionError:
            proc.poll()
            if signum == 0 or time.monotonic() >= deadline:
                return None
            time.sleep(0.01)


def main(jobs):
    setting = os.environ.get("OWL_GATE_JOBS", "6")
    if setting not in "1 2 3 4 5 6 7 8".split():
        print("ERROR: OWL_GATE_JOBS must be an integer from 1 to 8", file=sys.stderr)
        return 2
    limit = int(setting)
    interrupted = 0

    def on_signal(signum, _frame):
        nonlocal interrupted
        interrupted = 128 + signum

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    running = {}
    complete = {}
    started = reported = result = 0
    cleanup_failed = False
    with tempfile.TemporaryDirectory(prefix="owl-gate.") as directory:
        work = Path(directory)
        try:
            while reported < len(jobs) and not interrupted:
                while started < len(jobs) and len(running) < limit and not interrupted:
                    scratch = work / str(started)
                    scratch.mkdir()
                    env = dict(os.environ, TMPDIR=str(scratch), PYTHONDONTWRITEBYTECODE="1")
                    with (work / f"{started}.log").open("wb") as log:
                        running[started] = subprocess.Popen(
                            ["bash", "-euo", "pipefail", "-c", jobs[started]],
                            stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                            env=env, start_new_session=True,
                        )
                    started += 1
                for index, proc in list(running.items()):
                    status = proc.poll()
                    if status is not None:
                        if signal_group(proc, signal.SIGKILL) is None:
                            cleanup_failed = True
                        complete[index] = status
                        del running[index]
                while reported in complete and not interrupted:
                    status = complete.pop(reported)
                    with (work / f"{reported}.log").open("rb") as log:
                        shutil.copyfileobj(log, sys.stdout.buffer)
                    sys.stdout.buffer.flush()
                    result = result or (status if status >= 0 else 128 - status)
                    reported += 1
                if running and not interrupted:
                    time.sleep(0.02)
        finally:
            signal.signal(signal.SIGINT, signal.SIG_IGN)
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
            # Let fixtures detach disk images and remove their own scratch before forced cleanup.
            for proc in running.values():
                signal_group(proc, signal.SIGTERM)
            deadline = time.monotonic() + 3
            while running and time.monotonic() < deadline:
                for index, proc in list(running.items()):
                    proc.poll()
                    if signal_group(proc, 0) is False:
                        del running[index]
                if running:
                    time.sleep(0.05)
            for proc in running.values():
                if signal_group(proc, signal.SIGKILL) is None:
                    cleanup_failed = True
                    try:
                        proc.kill()
                    except (PermissionError, ProcessLookupError):
                        pass
            deadline = time.monotonic() + 0.25
            for proc in running.values():
                try:
                    proc.wait(timeout=max(0, deadline - time.monotonic()))
                except subprocess.TimeoutExpired:
                    cleanup_failed = True
    if cleanup_failed:
        print("ERROR: could not clean up a parallel gate process group", file=sys.stderr)
    return interrupted or result or int(cleanup_failed)


sys.exit(main(sys.argv[1:]))
PY_POOL
}

release_checks() {
  stage "release gates"
  OWL_APP="$app" bash scripts/check-manifest.sh
  # At this point this gate has built only the App. Explicitly hide any package/installer/DMG left
  # by an older local release so the verdict cannot depend on stale, non-cohort artifacts. The
  # mechanical artifact-chain test below builds and strictly scans all four fresh layers together.
  OWL_APP="$app" \
    OWL_INSTALLER_APP=/nonexistent \
    OWL_PKG=/nonexistent \
    OWL_DMG=/nonexistent \
    bash scripts/check-identity-residual.sh
  OWL_APP="$app" parallel_checks \
    'bash scripts/check-identity-residual.selftest.sh' \
    'bash scripts/release-artifact-chain.selftest.sh "$OWL_APP"' \
    'bash scripts/release-cohort.selftest.sh' \
    'bash scripts/release-cohort-transition.selftest.sh' \
    'python3 scripts/sparkle-key-transition.selftest.py' \
    'bash scripts/release-chain.selftest.sh' \
    'bash scripts/check-secrets.sh --artifacts "$OWL_APP"'
}

unused_code() {
  stage "periphery"
  if [[ "${built_test_index:-0}" != 1 || -z "${test_index_snapshot:-}" ]] ||
      ! test_index_ready "$test_index_snapshot"; then
    echo "Periphery requires a fresh DataStore snapshot from this gate's Swift tests" >&2
    return 1
  fi
  if command -v periphery >/dev/null 2>&1; then
    periphery scan \
      --relative-results \
      --skip-build \
      --index-store-path "$test_index_snapshot"
  else
    echo "periphery is not installed (brew install peripheryapp/periphery/periphery); unused-code scan skipped." >&2
    exit 1
  fi
}

# --- LaunchServices claims on this app's bundle id ---------------------------
#
# Every build of the app registers another bundle claiming the input method's
# identifier. macOS resolves an input method by identifier, so once a build
# claims it too, login can resolve to that build rather than the installed copy:
# the IMK service fails to come up and the system falls through to whatever
# input source comes next. That is the measured cause of "the default input
# method changes after a restart" on this machine, and it regenerates every time
# the gate runs.
#
# This reports and stops there. Sweeping it is `scripts/clean-dev.sh --apply`,
# which removes build products a parallel session may still be using, so it
# stays a deliberate manual act (plan §8.2). Silent when exactly one signed
# bundle claims the id — the shape a clean machine has. The dump scan costs
# ~15s; the identifier comes from the identity manifest, never a second copy.
report_ls_claims() {
  local lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
  [[ -x "$lsregister" ]] || return 0
  # shellcheck source=scripts/owl-identity.sh
  source scripts/owl-identity.sh

  # One record per registration: `path:` opens it, `teamID:` appears only when the
  # bundle is signed with a team, `identifier:` closes it. "-" marks unsigned.
  local rows
  rows="$("$lsregister" -dump 2>/dev/null | awk -v want="$OWL_BUNDLE_ID" '
    /^path:/       { p = $0; sub(/^path:[[:space:]]*/, "", p); sub(/ \(0x[0-9a-f]+\)$/, "", p); t = "" }
    /^teamID:/     { t = $0; sub(/^teamID:[[:space:]]*/, "", t) }
    /^identifier:/ { id = $0; sub(/^identifier:[[:space:]]*/, "", id)
                     if (id == want) printf "%s\t%s\n", (t == "" ? "-" : t), p }
  ')"

  local total=0 unsigned=0 team path
  while IFS=$'\t' read -r team path; do
    [[ -n "$path" ]] || continue
    total=$((total + 1))
    if [[ "$team" == "-" ]]; then unsigned=$((unsigned + 1)); fi
  done <<<"$rows"

  # Healthy: the installed copy alone, signed. Nothing to say.
  if ((total <= 1 && unsigned == 0)); then return 0; fi

  stage "LaunchServices claims on $OWL_BUNDLE_ID"
  if ((unsigned > 0)); then
    printf '  OWL-LS-002  %d claim(s), %d of them unsigned (no teamID)\n' "$total" "$unsigned"
  else
    printf '  OWL-LS-001  %d claim(s); only the installed copy should claim this id\n' "$total"
  fi
  while IFS=$'\t' read -r team path; do
    [[ -n "$path" ]] || continue
    printf '    teamID=%-14s %s\n' "$team" "$path"
  done <<<"$rows"
  printf '  A build claiming this id can be resolved instead of the installed copy\n'
  printf '  at login. To clear it:  scripts/clean-dev.sh --apply\n'
  printf '  Not done here: that removes build products a parallel session may still\n'
  printf '  be using. Warning only — the gate result below is unaffected.\n'
}


progress_check() {
  stage "progress page"
  python3 progress/progress.py check
}

built_test_index=0
for gate_step in "${gate_steps[@]}"; do
  printf 'OWL_GATE_STAGE\t%s\n' "$gate_step"
  "$gate_step"
done
echo "gate: ok (the installed input-method smoke is intentionally not part of the gate on a persistent machine)"
