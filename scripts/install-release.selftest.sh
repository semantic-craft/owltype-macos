#!/usr/bin/env bash
# Behavior test for install-release.sh:
# - rejects running as root/UID 0 before modifying the system;
# - fails closed on missing expected SHA-256 for local --pkg, SHA-256 mismatch,
#   Gatekeeper rejection, non-Developer-ID signature, symlink paths, and version mismatch;
# - stages into a mode-0700 directory and re-verifies SHA-256/spctl/pkgutil inside the
#   privileged helper so a post-check TOCTOU swap of the user-owned PKG is rejected;
# - installs via sudo -n or Aqua osascript fallback and verifies live process/version.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$ROOT/scripts/install-release.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/owl-install-release-selftest.XXXXXX")"
trap 'rm -rf "$work"' EXIT

pass=0; fail=0
ok()  { printf 'ok   %s\n' "$1"; pass=$((pass + 1)); }
bad() { printf 'FAIL %s\n' "$1" >&2; fail=$((fail + 1)); }

mocks="$work/mocks"
stage_parent="$work/priv-stage"
mkdir -p "$mocks" "$stage_parent"
log="$work/calls.log"

fake_pkg="$work/Owltype-2.5.9.pkg"
printf 'fake-notarized-pkg-bytes-2.5.9\n' >"$fake_pkg"
good_sha="$(shasum -a 256 "$fake_pkg" | awk '{print tolower($1)}')"
bad_sha="0000000000000000000000000000000000000000000000000000000000000000"

fake_app="$work/InstalledOwltype.app"
mkdir -p "$fake_app/Contents/MacOS"
cat >"$fake_app/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleShortVersionString</key>
  <string>2.5.9</string>
  <key>CFBundleVersion</key>
  <string>2.5.9</string>
</dict>
</plist>
EOF
cat >"$fake_app/Contents/MacOS/Owltype" <<'EOF'
#!/bin/sh
echo "im.owltype.inputmethod.Owltype.Hans"
EOF
chmod +x "$fake_app/Contents/MacOS/Owltype"

# Mock tools
cat >"$mocks/spctl" <<'EOF'
#!/bin/sh
if [ "${MOCK_SPCTL_FAIL:-0}" = "1" ]; then
  echo "$4: rejected" >&2
  exit 3
fi
echo "$4: accepted"
echo "source=Notarized Developer ID"
EOF

cat >"$mocks/pkgutil" <<'EOF'
#!/bin/sh
if [ "${MOCK_PKGUTIL_UNSIGNED:-0}" = "1" ]; then
  echo "Status: unsigned"
  exit 0
fi
echo "Status: signed by a developer certificate issued by Apple for distribution"
echo "    1. Developer ID Installer: Test Maintainer (TEAMID1234)"
EOF

cat >"$mocks/sudo" <<'EOF'
#!/bin/sh
if [ "$1" = "-n" ] && [ "$2" = "true" ]; then
  [ "${MOCK_SUDO_OK:-0}" = "1" ] && exit 0 || exit 1
fi
echo "sudo $1 $2" >> "$MOCK_LOG"
# Simulate a hostile TOCTOU swap right after unprivileged checks and before privileged copy.
if [ -n "${MOCK_TOCTOU_SWAP_TARGET:-}" ]; then
  printf 'attacker-swapped-pkg-bytes\n' > "$MOCK_TOCTOU_SWAP_TARGET"
fi
shift
exec "$@"
EOF

cat >"$mocks/installer" <<'EOF'
#!/bin/sh
# Record installer invocation and verify the staged directory is mode 700.
pkg=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "-pkg" ]; then pkg="$arg"; fi
  prev="$arg"
done
dir_mode="$(stat -f '%Lp' "$(dirname "$pkg")")"
file_mode="$(stat -f '%Lp' "$pkg")"
echo "installer pkg=$pkg dir_mode=$dir_mode file_mode=$file_mode" >> "$MOCK_LOG"
EOF

cat >"$mocks/launchctl" <<'EOF'
#!/bin/sh
echo "${MOCK_MANAGERNAME:-Aqua}"
EOF

cat >"$mocks/osascript" <<'EOF'
#!/bin/sh
# Consume stdin AppleScript and execute the privileged helper directly in offline test.
cat >/dev/null
shift # drop '-'
helper="$1"; shift
echo "osascript invoked" >> "$MOCK_LOG"
exec /bin/sh -c "$helper" _ "$@"
EOF

cat >"$mocks/curl" <<'EOF'
#!/bin/sh
url="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -*) shift ;;
    *) url="$1"; shift ;;
  esac
done
echo "curl $url" >> "$MOCK_LOG"
case "$url" in
  */latest.json)
    cp "$MOCK_LATEST_JSON" "$out"
    ;;
  */Owltype.pkg)
    cp "$MOCK_REMOTE_PKG" "$out"
    ;;
  *)
    echo "unexpected curl url: $url" >&2
    exit 22
    ;;
esac
EOF

cat >"$mocks/check-process.py" <<'EOF'
import os, sys
if os.environ.get("MOCK_PROCESS_FAIL") == "1":
    raise SystemExit("FAIL: stale Owltype process")
print("PASS: PID 99999 maps installed Owltype executable inode 123456")
EOF

cat >"$mocks/check-live.sh" <<'EOF'
#!/bin/sh
echo "live-check $*" >> "$MOCK_LOG"
if [ "${MOCK_LIVE_FAIL:-0}" = "1" ]; then
  echo "RESULT=FAIL"
  exit 1
fi
echo "RESULT=PASS_VERSION_ONLY"
EOF

chmod +x "$mocks"/*

latest_json="$work/latest.json"
cat >"$latest_json" <<EOF
{
  "version": "2.5.9",
  "buildVersion": "2.5.9",
  "cohortId": "f554b733972863c272230d1a3b8afd10f817f51930b6bf0b7bca86a7f3720d1f",
  "artifacts": {
    "installer-pkg": {
      "sha256": "$good_sha",
      "state": "stapled"
    }
  }
}
EOF

run_install() {
  : > "$log"
  OWL_SPCTL_BIN="$mocks/spctl" \
  OWL_PKGUTIL_BIN="$mocks/pkgutil" \
  OWL_SUDO_BIN="$mocks/sudo" \
  OWL_INSTALLER_BIN="$mocks/installer" \
  OWL_LAUNCHCTL_BIN="$mocks/launchctl" \
  OWL_OSASCRIPT_BIN="$mocks/osascript" \
  OWL_CURL_BIN="$mocks/curl" \
  OWL_INSTALLED_APP="$fake_app" \
  OWL_PROCESS_CHECK="$mocks/check-process.py" \
  OWL_LIVE_VERSION_CHECK="$mocks/check-live.sh" \
  OWL_INSTALL_VERIFY_TIMEOUT=1 \
  OWL_PRIVILEGED_STAGE_PARENT="$stage_parent" \
  OWL_TEST_EUID="${OWL_TEST_EUID:-501}" \
  OWL_LATEST_JSON_URL="https://example.invalid/owltype/latest.json" \
  OWL_RELEASES_BASE_URL="https://example.invalid/owltype/releases" \
  MOCK_LOG="$log" \
  MOCK_LATEST_JSON="$latest_json" \
  MOCK_REMOTE_PKG="$fake_pkg" \
  bash "$SCRIPT" "$@"
}

# 1. Fail closed when invoked as root (UID 0).
set +e
out="$(OWL_TEST_EUID=0 run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"without sudo/root"* && ! -s "$log" ]]; then
  ok "rejects root/UID 0 invocation before modifying system"
else
  bad "root rejection failed (rc=$rc out=$out)"
fi

# 2. Fail closed when local --pkg lacks --sha256 and sibling cohort.
set +e
out="$(run_install --pkg "$fake_pkg" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"missing expected SHA-256"* && ! -s "$log" ]]; then
  ok "rejects local --pkg without --sha256 or sibling cohort manifest"
else
  bad "missing-digest rejection failed (rc=$rc out=$out)"
fi

# 3. Fail closed on SHA-256 mismatch before invoking installer.
set +e
out="$(run_install --pkg "$fake_pkg" --sha256 "$bad_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"SHA-256 mismatch"* && ! -s "$log" ]]; then
  ok "rejects SHA-256 mismatch without invoking installer"
else
  bad "SHA-256 mismatch check failed (rc=$rc out=$out log=$(cat "$log"))"
fi

# 4. Fail closed on Gatekeeper rejection.
set +e
out="$(MOCK_SPCTL_FAIL=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"Gatekeeper rejected"* && ! -s "$log" ]]; then
  ok "rejects unnotarized PKG when spctl fails"
else
  bad "Gatekeeper rejection failed (rc=$rc out=$out)"
fi

# 5. Fail closed on unsigned / non-Developer-ID PKG.
set +e
out="$(MOCK_PKGUTIL_UNSIGNED=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"Developer ID Installer"* && ! -s "$log" ]]; then
  ok "rejects package without Developer ID Installer signature"
else
  bad "pkgutil signature rejection failed (rc=$rc out=$out)"
fi

# 6. Fail closed on symlink package path.
ln -s "$fake_pkg" "$work/link.pkg"
set +e
out="$(run_install --pkg "$work/link.pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"symlink"* && ! -s "$log" ]]; then
  ok "rejects symlink package path"
else
  bad "symlink rejection failed (rc=$rc out=$out)"
fi

# 7. Fail closed on version mismatch against latest.json.
set +e
out="$(run_install --version 2.5.10 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"does not match published latest.json version"* ]]; then
  ok "rejects --version mismatch against published latest.json"
else
  bad "version mismatch rejection failed (rc=$rc out=$out)"
fi

# 8. TOCTOU protection: mutating user-owned PKG after pre-checks must be caught in privileged staging.
race_pkg="$work/race-2.5.9.pkg"
cp "$fake_pkg" "$race_pkg"
set +e
out="$(MOCK_SUDO_OK=1 MOCK_TOCTOU_SWAP_TARGET="$race_pkg" run_install --pkg "$race_pkg" --sha256 "$good_sha" --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"staged SHA-256 mismatch"* ]] \
   && ! grep -q "^installer " "$log" \
   && [[ -z "$(ls -A "$stage_parent")" ]]; then
  ok "blocks TOCTOU package swap inside privileged staging and cleans stage dir"
else
  bad "TOCTOU swap protection failed (rc=$rc out=$out log=$(cat "$log") leftover=$(ls -A "$stage_parent"))"
fi

# 9. Aqua GUI elevation path via osascript stages mode-700 copy, verifies, installs, and cleans up.
set +e
out="$(MOCK_SUDO_OK=0 MOCK_MANAGERNAME=Aqua run_install --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc == 0 && "$out" == *"PASS: installed Owltype 2.5.9"* ]] \
   && grep -q "^osascript invoked" "$log" \
   && grep -q "installer pkg=$stage_parent/.owl-install-release-stage..*/Owltype.pkg dir_mode=700 file_mode=600" "$log" \
   && grep -q "^live-check --target-version 2.5.9 " "$log" \
   && [[ -z "$(ls -A "$stage_parent")" ]]; then
  ok "downloads, stages mode-700 copy via Aqua osascript, installs, verifies live process, and cleans up"
else
  bad "Aqua osascript happy path failed (rc=$rc out=$out log=$(cat "$log") leftover=$(ls -A "$stage_parent"))"
fi

# 10. Non-interactive sudo path stages mode-700 copy, verifies, installs, and cleans up.
set +e
out="$(MOCK_SUDO_OK=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc == 0 && "$out" == *"PASS: installed Owltype 2.5.9"* ]] \
   && grep -q "^sudo -n /bin/sh" "$log" \
   && grep -q "installer pkg=$stage_parent/.owl-install-release-stage..*/Owltype.pkg dir_mode=700 file_mode=600" "$log" \
   && grep -q "^live-check --target-version 2.5.9 " "$log" \
   && [[ -z "$(ls -A "$stage_parent")" ]]; then
  ok "installs local verified PKG via non-interactive sudo with mode-700 staging and cleans up"
else
  bad "sudo happy path failed (rc=$rc out=$out log=$(cat "$log") leftover=$(ls -A "$stage_parent"))"
fi

# 11. Headless session without sudo -n fails closed with actionable command.
set +e
out="$(MOCK_SUDO_OK=0 MOCK_MANAGERNAME=Background run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"no non-interactive sudo and no Aqua GUI session"* ]]; then
  ok "fails closed with exact command when neither sudo -n nor Aqua GUI is available"
else
  bad "headless failure check failed (rc=$rc out=$out)"
fi

# 12. Post-install live verification failure must fail the script.
set +e
out="$(MOCK_SUDO_OK=1 MOCK_LIVE_FAIL=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"live IME version verification failed"* ]]; then
  ok "propagates post-install live verification failure"
else
  bad "live verification failure propagation failed (rc=$rc out=$out)"
fi

printf '%d passed, %d failed\n' "$pass" "$fail"
(( fail == 0 ))
