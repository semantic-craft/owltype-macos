#!/usr/bin/env bash
# install-release.sh — verify and install a notarized Owltype release PKG to
# /Library/Input Methods/Owltype.app, then verify the live installed IME process.
#
# Usage:
#   bash scripts/install-release.sh [--version VERSION] [--latest-url URL] [--dry-run]
#   bash scripts/install-release.sh --pkg /path/to/Owltype.pkg [--sha256 HEX] [--version VERSION] [--dry-run]
#
# Privilege path:
#   1) Direct /usr/sbin/installer when already root.
#   2) Non-interactive `sudo -n` when available.
#   3) Native macOS administrator/Touch ID prompt via `osascript` in an Aqua GUI session.
#   4) Fail closed with the exact command otherwise.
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
if [[ -n "$expected_sha256" && "$actual_sha256" != "$expected_sha256" ]]; then
  die "SHA-256 mismatch for $pkg_path (expected $expected_sha256, got $actual_sha256)"
fi

printf '[install-release] verified SHA-256: %s\n' "$actual_sha256"

# Gatekeeper notarization and Developer ID Installer signature checks (fail closed).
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

# Choose sanctioned privilege path.
if [[ "${OWL_FORCE_NONROOT:-0}" != "1" && "${EUID:-$(id -u)}" -eq 0 ]]; then
  printf '[install-release] installing as root...\n'
  "$INSTALLER_BIN" -pkg "$pkg_path" -target /
elif "$SUDO_BIN" -n true 2>/dev/null; then
  printf '[install-release] installing via non-interactive sudo...\n'
  "$SUDO_BIN" -n "$INSTALLER_BIN" -pkg "$pkg_path" -target /
elif [[ "$("$LAUNCHCTL_BIN" managername 2>/dev/null || true)" == "Aqua" ]]; then
  printf '[install-release] requesting macOS administrator authorization...\n'
  "$OSASCRIPT_BIN" - "$pkg_path" "$INSTALLER_BIN" <<'APPLESCRIPT'
on run argv
  set pkgPath to item 1 of argv
  set installerBin to item 2 of argv
  do shell script (quoted form of installerBin) & " -pkg " & (quoted form of pkgPath) & " -target /" with administrator privileges
end run
APPLESCRIPT
else
  die "no non-interactive sudo and no Aqua GUI session; run on the Mac: sudo $INSTALLER_BIN -pkg '$pkg_path' -target /"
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
