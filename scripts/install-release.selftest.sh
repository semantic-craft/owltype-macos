#!/usr/bin/env bash
# Behavior test for install-release.sh:
# - fails closed on SHA-256 mismatch, Gatekeeper rejection, non-Developer-ID signature,
#   symlink/unsafe package paths, and version mismatch against latest.json;
# - installs via sudo -n when available and falls back to osascript in an Aqua session;
# - verifies post-install live process and version checks and propagates their failures.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$ROOT/scripts/install-release.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/owl-install-release-selftest.XXXXXX")"
trap 'rm -rf "$work"' EXIT

pass=0; fail=0
ok()  { printf 'ok   %s\n' "$1"; pass=$((pass + 1)); }
bad() { printf 'FAIL %s\n' "$1" >&2; fail=$((fail + 1)); }

mocks="$work/mocks"
mkdir -p "$mocks"
log="$work/calls.log"

fake_pkg="$work/Owltype-2.5.9.pkg"
printf 'fake-notarized-pkg-bytes-2.5.9\n' >"$fake_pkg"
fake_pkg_real="$(python3 -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$fake_pkg")"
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
echo "sudo $*" >> "$MOCK_LOG"
shift
exec "$@"
EOF

cat >"$mocks/installer" <<'EOF'
#!/bin/sh
echo "installer $*" >> "$MOCK_LOG"
EOF

cat >"$mocks/launchctl" <<'EOF'
#!/bin/sh
echo "${MOCK_MANAGERNAME:-Aqua}"
EOF

cat >"$mocks/osascript" <<'EOF'
#!/bin/sh
# Consume stdin AppleScript and record the argv passed after '-'
cat >/dev/null
echo "osascript $*" >> "$MOCK_LOG"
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
  OWL_FORCE_NONROOT=1 \
  OWL_LATEST_JSON_URL="https://example.invalid/owltype/latest.json" \
  OWL_RELEASES_BASE_URL="https://example.invalid/owltype/releases" \
  MOCK_LOG="$log" \
  MOCK_LATEST_JSON="$latest_json" \
  MOCK_REMOTE_PKG="$fake_pkg" \
  bash "$SCRIPT" "$@"
}

# 1. Fail closed on SHA-256 mismatch before invoking installer.
set +e
out="$(run_install --pkg "$fake_pkg" --sha256 "$bad_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"SHA-256 mismatch"* && ! -s "$log" ]]; then
  ok "rejects SHA-256 mismatch without invoking installer"
else
  bad "SHA-256 mismatch check failed (rc=$rc out=$out log=$(cat "$log"))"
fi

# 2. Fail closed on Gatekeeper rejection.
set +e
out="$(MOCK_SPCTL_FAIL=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"Gatekeeper rejected"* && ! -s "$log" ]]; then
  ok "rejects unnotarized PKG when spctl fails"
else
  bad "Gatekeeper rejection failed (rc=$rc out=$out)"
fi

# 3. Fail closed on unsigned / non-Developer-ID PKG.
set +e
out="$(MOCK_PKGUTIL_UNSIGNED=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"Developer ID Installer"* && ! -s "$log" ]]; then
  ok "rejects package without Developer ID Installer signature"
else
  bad "pkgutil signature rejection failed (rc=$rc out=$out)"
fi

# 4. Fail closed on symlink package path.
ln -s "$fake_pkg" "$work/link.pkg"
set +e
out="$(run_install --pkg "$work/link.pkg" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"symlink"* && ! -s "$log" ]]; then
  ok "rejects symlink package path"
else
  bad "symlink rejection failed (rc=$rc out=$out)"
fi

# 5. Fail closed on version mismatch against latest.json.
set +e
out="$(run_install --version 2.5.10 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"does not match published latest.json version"* ]]; then
  ok "rejects --version mismatch against published latest.json"
else
  bad "version mismatch rejection failed (rc=$rc out=$out)"
fi

# 6. Aqua GUI elevation path via osascript when sudo -n is unavailable.
set +e
out="$(MOCK_SUDO_OK=0 MOCK_MANAGERNAME=Aqua run_install --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc == 0 && "$out" == *"PASS: installed Owltype 2.5.9"* ]] \
   && grep -q "^osascript - .*Owltype-2.5.9.pkg " "$log" \
   && grep -q "^live-check --target-version 2.5.9 " "$log"; then
  ok "downloads, verifies, installs via Aqua osascript fallback, and verifies live process"
else
  bad "Aqua osascript happy path failed (rc=$rc out=$out log=$(cat "$log"))"
fi

# 7. Non-interactive sudo path when sudo -n succeeds.
set +e
out="$(MOCK_SUDO_OK=1 run_install --pkg "$fake_pkg" --sha256 "$good_sha" --version 2.5.9 2>&1)"; rc=$?
set -e
if [[ $rc == 0 && "$out" == *"PASS: installed Owltype 2.5.9"* ]] \
   && grep -qF "sudo -n $mocks/installer -pkg $fake_pkg_real -target /" "$log" \
   && grep -q "^live-check --target-version 2.5.9 " "$log"; then
  ok "installs local verified PKG via non-interactive sudo and runs live verification"
else
  bad "sudo happy path failed (rc=$rc out=$out log=$(cat "$log"))"
fi

# 8. Headless session without sudo -n fails closed with actionable command.
set +e
out="$(MOCK_SUDO_OK=0 MOCK_MANAGERNAME=Background run_install --pkg "$fake_pkg" --sha256 "$good_sha" 2>&1)"; rc=$?
set -e
if [[ $rc != 0 && "$out" == *"no non-interactive sudo and no Aqua GUI session"* ]]; then
  ok "fails closed with exact command when neither sudo -n nor Aqua GUI is available"
else
  bad "headless failure check failed (rc=$rc out=$out)"
fi

# 9. Post-install live verification failure must fail the script.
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
