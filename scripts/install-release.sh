#!/usr/bin/env bash
# install-release.sh — verify and install a notarized Owltype release PKG to
# /Library/Input Methods/Owltype.app, then verify the live installed IME process.
#
# Run as the logged-in macOS user (never under sudo/root), because post-install
# verification inspects the logged-in user's IMK server and input source.
#
# Usage:
#   bash scripts/install-release.sh [--version VERSION] [--latest-url URL] [--dry-run]
#   bash scripts/install-release.sh --pkg /path/to/Owltype.pkg --sha256 HEX [--version VERSION] [--dry-run]
#
# Privilege & TOCTOU boundary:
#   1) Pre-verify SHA-256, Gatekeeper, and Developer ID Installer before prompting.
#   2) Elevate ONLY the staging + install step via `sudo -n` or Aqua `osascript`.
#   3) Inside the privileged context, copy the PKG into a mode-0700 root-owned
#      staging directory and re-verify SHA-256, Gatekeeper, and pkgutil signature
#      on that immutable copy before invoking `/usr/sbin/installer`.
#   4) Verify the installed version and live IME process as the logged-in user.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LATEST_URL="${OWL_LATEST_JSON_URL:-https://downloads.responsay.com/owltype/latest.json}"
RELEASES_BASE_URL="${OWL_RELEASES_BASE_URL:-https://downloads.responsay.com/owltype/releases}"
INSTALLER_BIN="${OWL_INSTALLER_BIN:-/usr/sbin/installer}"
SPCTL_BIN="${OWL_SPCTL_BIN:-/usr/sbin/spctl}"
PKGUTIL_BIN="${OWL_PKGUTIL_BIN:-/usr/sbin/pkgutil}"
OSASCRIPT_BIN="${OWL_OSASCRIPT_BIN:-/usr/bin/osascript}"
LAUNCHCTL_BIN="${OWL_LAUNCHCTL_BIN:-/bin/launchctl}"
SUDO_BIN="${OWL_SUDO_BIN:-/usr/bin/sudo}"
CURL_BIN="${OWL_CURL_BIN:-/usr/bin/curl}"
APP_PATH="${OWL_INSTALLED_APP:-/Library/Input Methods/Owltype.app}"
PROCESS_CHECK="${OWL_PROCESS_CHECK:-$ROOT/scripts/check-installed-process.py}"
LIVE_VERSION_CHECK="${OWL_LIVE_VERSION_CHECK:-$ROOT/scripts/check-live-ime-version.sh}"
VERIFY_TIMEOUT_SECONDS="${OWL_INSTALL_VERIFY_TIMEOUT:-20}"
PRIVILEGED_STAGE_PARENT="${OWL_PRIVILEGED_STAGE_PARENT:-/private/var/root}"

pkg_arg=""
expected_sha256=""
requested_version=""
dry_run=0

usage() {
  cat >&2 <<'EOF'
usage: install-release.sh [--pkg PATH [--sha256 HEX]] [--version VERSION] [--latest-url URL] [--dry-run]
EOF
  exit 64
}

die() {
  printf '[install-release] ERROR: %s\n' "$1" >&2
  exit 1
}

while (($#)); do
  case "$1" in
    --pkg)
      (($# >= 2)) || usage
      pkg_arg="$2"
      shift 2
      ;;
    --sha256)
      (($# >= 2)) || usage
      expected_sha256="$(printf '%s' "$2" | tr '[:upper:]' '[:lower:]')"
      shift 2
      ;;
    --version)
      (($# >= 2)) || usage
      requested_version="$2"
      shift 2
      ;;
    --latest-url)
      (($# >= 2)) || usage
      LATEST_URL="$2"
      shift 2
      ;;
    --dry-run)
      dry_run=1
      shift
      ;;
    -h|--help)
      usage
      ;;
    *)
      usage
      ;;
  esac
done

effective_uid="${OWL_TEST_EUID:-${EUID:-$(id -u)}}"
if [[ "$effective_uid" -eq 0 ]]; then
  die "run as the logged-in macOS user without sudo/root (live IME verification requires the user session)"
fi

if [[ -n "$expected_sha256" ]] && ! [[ "$expected_sha256" =~ ^[0-9a-f]{64}$ ]]; then
  die "invalid --sha256 digest: expected 64 hex characters"
fi

if [[ -n "$requested_version" ]] && ! [[ "$requested_version" =~ ^[0-9]+(\.[0-9]+){1,3}(-[A-Za-z0-9._-]+)?$ ]]; then
  die "invalid --version: $requested_version"
fi

work_dir="$(mktemp -d "${TMPDIR:-/tmp}/owl-install-release.XXXXXX")"
trap 'rm -rf "$work_dir"' EXIT

target_version="$requested_version"
pkg_path=""

if [[ -n "$pkg_arg" ]]; then
  [[ ! -L "$pkg_arg" ]] || die "refusing symlink package path: $pkg_arg"
  [[ -f "$pkg_arg" && -r "$pkg_arg" ]] || die "package file is missing or unreadable: $pkg_arg"
  pkg_path="$(python3 -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "$pkg_arg")"
  [[ ! -L "$pkg_path" ]] || die "resolved package path is a symlink: $pkg_path"
  [[ "$pkg_path" == *.pkg ]] || die "package path must end with .pkg: $pkg_path"
  if [[ -z "$expected_sha256" ]]; then
    cohort_candidate="$(dirname "$pkg_path")/OWLTYPE-RELEASE-COHORT.json"
    if [[ ! -f "$cohort_candidate" ]]; then
      cohort_candidate="$(dirname "$(dirname "$pkg_path")")/release/OWLTYPE-RELEASE-COHORT.json"
    fi
    if [[ -f "$cohort_candidate" ]]; then
      read -r cohort_sha cohort_ver < <(python3 - "$cohort_candidate" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
sha = ((data.get("artifacts") or {}).get("installer-pkg") or {}).get("sha256") or ""
ver = data.get("buildVersion") or data.get("version") or ""
print(sha.lower(), ver)
PY
)
      if [[ -n "$cohort_sha" ]]; then
        expected_sha256="$cohort_sha"
      fi
      if [[ -z "$target_version" && -n "$cohort_ver" ]]; then
        target_version="$cohort_ver"
      fi
    fi
  fi
  if [[ -z "$expected_sha256" ]]; then
    die "missing expected SHA-256 for $pkg_path; pass --sha256 HEX or provide a package alongside OWLTYPE-RELEASE-COHORT.json"
  fi
  if ! [[ "$expected_sha256" =~ ^[0-9a-f]{64}$ ]]; then
    die "invalid cohort SHA-256 digest for $pkg_path"
  fi
else
  latest_json="$work_dir/latest.json"
  "$CURL_BIN" -fsSL "$LATEST_URL" -o "$latest_json" \
    || die "failed to fetch latest release metadata from $LATEST_URL"
  read -r live_version live_sha live_cohort < <(python3 - "$latest_json" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
ver = str(data.get("buildVersion") or data.get("version") or "").strip()
sha = str(((data.get("artifacts") or {}).get("installer-pkg") or {}).get("sha256") or "").strip().lower()
cohort = str(data.get("cohortId") or "").strip()
if not ver or not sha:
    raise SystemExit("latest.json missing buildVersion or artifacts.installer-pkg.sha256")
print(ver, sha, cohort)
PY
) || die "invalid latest.json metadata from $LATEST_URL"

  if [[ -n "$requested_version" && "$live_version" != "$requested_version" ]]; then
    die "requested version $requested_version does not match published latest.json version $live_version"
  fi
  target_version="$live_version"
  if [[ -n "$expected_sha256" && "$expected_sha256" != "$live_sha" ]]; then
    die "provided --sha256 does not match published latest.json digest ($live_sha)"
  fi
  expected_sha256="$live_sha"

  pkg_url="${RELEASES_BASE_URL%/}/${target_version}/Owltype.pkg"
  pkg_path="$work_dir/Owltype-${target_version}.pkg"
  printf '[install-release] downloading Owltype %s (cohort %s)...\n' "$target_version" "${live_cohort:0:12}"
  "$CURL_BIN" -fsSL "$pkg_url" -o "$pkg_path" \
    || die "failed to download release package from $pkg_url"
fi

# Strict safe-path gate before any privileged invocation.
if ! [[ "$pkg_path" =~ ^/[A-Za-z0-9._/@:\ +-]+\.pkg$ ]]; then
  die "refusing unsafe package path: $pkg_path"
fi

actual_sha256="$(shasum -a 256 "$pkg_path" | awk '{print tolower($1)}')"
if [[ "$actual_sha256" != "$expected_sha256" ]]; then
  die "SHA-256 mismatch for $pkg_path (expected $expected_sha256, got $actual_sha256)"
fi

printf '[install-release] verified SHA-256: %s\n' "$actual_sha256"

# Pre-elevation Gatekeeper notarization and Developer ID Installer checks (fail closed).
spctl_out="$("$SPCTL_BIN" -a -vv -t install "$pkg_path" 2>&1)" \
  || die "Gatekeeper rejected $pkg_path: $spctl_out"
if ! printf '%s\n' "$spctl_out" | grep -q 'accepted'; then
  die "Gatekeeper output did not report accepted for $pkg_path: $spctl_out"
fi

sig_out="$("$PKGUTIL_BIN" --check-signature "$pkg_path" 2>&1)" \
  || die "pkgutil signature check failed for $pkg_path: $sig_out"
if ! printf '%s\n' "$sig_out" | grep -q 'Developer ID Installer'; then
  die "package is not signed with a Developer ID Installer certificate: $pkg_path"
fi

printf '[install-release] Gatekeeper and Developer ID Installer signature verified\n'

if ((dry_run)); then
  printf 'DRY_RUN_OK pkg=%s version=%s sha256=%s\n' "$pkg_path" "${target_version:-unknown}" "$actual_sha256"
  exit 0
fi

# Record pre-install facts before replacement begins.
installed_after="$(python3 -c 'import time; print(f"{int(time.time())}")')"
pre_source=""
if [[ -x "$APP_PATH/Contents/MacOS/Owltype" ]]; then
  pre_source="$("$APP_PATH/Contents/MacOS/Owltype" --current-input-source 2>/dev/null || true)"
fi

# Privileged helper: copies the user-supplied PKG into a mode-0700 root-owned staging
# directory and re-verifies SHA-256, Gatekeeper, and Developer ID signature on that
# root-owned copy before invoking installer, eliminating TOCTOU swap races.
privileged_install_script='
set -eu
src_pkg="$1"
want_sha="$2"
installer_bin="$3"
spctl_bin="$4"
pkgutil_bin="$5"
stage_parent="$6"

umask 077
mkdir -p "$stage_parent"
stage_dir="$(mktemp -d "${stage_parent%/}/.owl-install-release-stage.XXXXXX")"
trap '\''rm -rf "$stage_dir"'\'' EXIT
chmod 700 "$stage_dir"

staged_pkg="$stage_dir/Owltype.pkg"
if [ -L "$src_pkg" ] || [ ! -f "$src_pkg" ]; then
  printf "[install-release] ERROR: refusing non-regular or symlink package during staging\n" >&2
  exit 1
fi
cp -P "$src_pkg" "$staged_pkg"
chmod 600 "$staged_pkg"

got_sha="$(/usr/bin/shasum -a 256 "$staged_pkg" | /usr/bin/awk '\''{print tolower($1)}'\'')"
if [ "$got_sha" != "$want_sha" ]; then
  printf "[install-release] ERROR: staged SHA-256 mismatch (expected %s, got %s)\n" "$want_sha" "$got_sha" >&2
  exit 1
fi

spctl_check="$("$spctl_bin" -a -vv -t install "$staged_pkg" 2>&1)"
printf "%s\n" "$spctl_check" | /usr/bin/grep -q "accepted"

sig_check="$("$pkgutil_bin" --check-signature "$staged_pkg" 2>&1)"
printf "%s\n" "$sig_check" | /usr/bin/grep -q "Developer ID Installer"

"$installer_bin" -pkg "$staged_pkg" -target /
'

# Choose sanctioned privilege path (never running the outer script as root).
if "$SUDO_BIN" -n true 2>/dev/null; then
  printf '[install-release] staging and installing via non-interactive sudo...\n'
  "$SUDO_BIN" -n /bin/sh -c "$privileged_install_script" _ \
    "$pkg_path" "$expected_sha256" "$INSTALLER_BIN" "$SPCTL_BIN" "$PKGUTIL_BIN" "$PRIVILEGED_STAGE_PARENT"
elif [[ "$("$LAUNCHCTL_BIN" managername 2>/dev/null || true)" == "Aqua" ]]; then
  printf '[install-release] requesting macOS administrator authorization...\n'
  "$OSASCRIPT_BIN" - \
    "$privileged_install_script" \
    "$pkg_path" \
    "$expected_sha256" \
    "$INSTALLER_BIN" \
    "$SPCTL_BIN" \
    "$PKGUTIL_BIN" \
    "$PRIVILEGED_STAGE_PARENT" <<'APPLESCRIPT'
on run argv
  set helperScript to item 1 of argv
  set pkgPath to item 2 of argv
  set wantSha to item 3 of argv
  set installerBin to item 4 of argv
  set spctlBin to item 5 of argv
  set pkgutilBin to item 6 of argv
  set stageParent to item 7 of argv
  set cmd to "/bin/sh -c " & (quoted form of helperScript) & " _ " & (quoted form of pkgPath) & " " & (quoted form of wantSha) & " " & (quoted form of installerBin) & " " & (quoted form of spctlBin) & " " & (quoted form of pkgutilBin) & " " & (quoted form of stageParent)
  do shell script cmd with administrator privileges
end run
APPLESCRIPT
else
  die "no non-interactive sudo and no Aqua GUI session; run interactively on the Mac: bash scripts/install-release.sh --pkg '$pkg_path' --sha256 '$expected_sha256'"
fi

completed_at="$(python3 -c 'import time; print(f"{time.time():.3f}")')"

if [[ ! -f "$APP_PATH/Contents/Info.plist" ]]; then
  die "installed app Info.plist missing at $APP_PATH/Contents/Info.plist"
fi

disk_version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP_PATH/Contents/Info.plist" 2>/dev/null || true)"
disk_short_version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP_PATH/Contents/Info.plist" 2>/dev/null || true)"
if [[ -n "$target_version" && "$disk_version" != "$target_version" ]]; then
  die "installed CFBundleVersion ($disk_version) does not match target ($target_version)"
fi
if [[ -z "$target_version" ]]; then
  target_version="$disk_version"
fi

# Wait briefly for postinstall's --finish-install to bring up the new IMK server.
deadline=$((SECONDS + VERIFY_TIMEOUT_SECONDS))
process_ok=0
last_process_out=""
while true; do
  if last_process_out="$(python3 -B "$PROCESS_CHECK" 2>&1)"; then
    process_ok=1
    break
  fi
  if ((SECONDS >= deadline)); then
    break
  fi
  sleep 0.5
done

if ((process_ok == 0)); then
  die "live process check failed after installation: $last_process_out"
fi
printf '%s\n' "$last_process_out"

live_args=(
  --target-version "$target_version"
  --installed-after "$installed_after"
  --completed-at "$completed_at"
)
if [[ -n "$pre_source" ]]; then
  live_args+=(--expect-selected "$pre_source")
fi

bash "$LIVE_VERSION_CHECK" "${live_args[@]}" \
  || die "live IME version verification failed for Owltype $target_version"

printf 'PASS: installed Owltype %s (build %s) to %s and verified live process\n' \
  "${disk_short_version:-$target_version}" "$disk_version" "$APP_PATH"
