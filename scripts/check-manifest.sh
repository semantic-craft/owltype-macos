#!/usr/bin/env bash
# Gate 2 — Manifest consistency. Asserts the built/installed Owltype.app Info.plist
# identity fields equal the canonical constants in owl-identity.sh, so a stray
# rename (connection name, source id, icon) can never ship silently.
#
# Read-only. Resolves an app the same way check-identity-residual.sh does; if none
# is present it notes and skips (source trees carry unresolved $(VAR) placeholders,
# so this gate is inherently a built-app gate — release.sh runs it after `make release-artifacts`).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# shellcheck source=scripts/owl-identity.sh
. "$ROOT/scripts/owl-identity.sh"

APP="${OWL_APP:-}"
if [[ -z "$APP" ]]; then
  for cand in "$ROOT/build/Build/Products/Release/Owltype.app" "$OWL_INSTALL_PATH" "$HOME/Library/Input Methods/Owltype.app"; do
    if [[ -d "$cand" ]]; then APP="$cand"; break; fi
  done
fi
if [[ -z "$APP" || ! -d "$APP" ]]; then
  printf 'note: no built/installed Owltype.app to check; skipping manifest gate\n'
  exit 0
fi

PLIST="$APP/Contents/Info.plist"
[[ -f "$PLIST" ]] || { printf 'FAIL: %s has no Info.plist\n' "$APP" >&2; exit 1; }
printf '== manifest gate: %s ==\n' "$APP"

fail=0
plb() { /usr/libexec/PlistBuddy -c "Print :$1" "$PLIST" 2>/dev/null; }

assert_eq() {
  local label="$1" key="$2" expected="$3"
  local actual; actual="$(plb "$key")"
  if [[ "$actual" == "$expected" ]]; then
    printf 'PASS: %s = %s\n' "$label" "$actual"
  else
    printf 'FAIL: %s = %q (expected %q)\n' "$label" "$actual" "$expected" >&2
    fail=1
  fi
}

C='ComponentInputModeDict:tsInputModeListKey'

assert_eq "CFBundleIdentifier"        "CFBundleIdentifier"        "$OWL_BUNDLE_ID"
assert_eq "CFBundleName"              "CFBundleName"              "$OWL_PRODUCT_NAME_ZH"
assert_eq "CFBundleExecutable"        "CFBundleExecutable"        "Owltype"
assert_eq "InputMethodConnectionName" "InputMethodConnectionName" "$OWL_CONNECTION"
assert_eq "TISInputSourceID"          "TISInputSourceID"          "$OWL_BUNDLE_ID"

# CFBundleIconFile: normalize away a trailing .icns (Xcode stores the base name in
# built apps, the source plist keeps the extension) before comparing.
icon_actual="$(plb CFBundleIconFile)"; icon_actual="${icon_actual%.icns}"
if [[ "$icon_actual" == "$OWL_ICON_FILE" ]]; then
  printf 'PASS: CFBundleIconFile = %s\n' "$icon_actual"
else
  printf 'FAIL: CFBundleIconFile = %q (expected %q)\n' "$icon_actual" "$OWL_ICON_FILE" >&2
  fail=1
fi

assert_eq "Hans TISInputSourceID" "$C:$OWL_SOURCE_ID_HANS:TISInputSourceID" "$OWL_SOURCE_ID_HANS"
assert_eq "Hant TISInputSourceID" "$C:$OWL_SOURCE_ID_HANT:TISInputSourceID" "$OWL_SOURCE_ID_HANT"

if /usr/libexec/PlistBuddy -c "Print :NSMicrophoneUsageDescription" "$PLIST" >/dev/null 2>&1; then
  printf 'FAIL: NSMicrophoneUsageDescription must not be present in %s\n' "$PLIST" >&2
  fail=1
else
  printf 'PASS: NSMicrophoneUsageDescription absent\n'
fi

for mode in "$OWL_SOURCE_ID_HANS" "$OWL_SOURCE_ID_HANT"; do
  assert_eq "$mode menuIcon"    "$C:$mode:tsInputModeMenuIconFileKey"          "$OWL_MENU_ICON"
  assert_eq "$mode altMenuIcon" "$C:$mode:tsInputModeAlternateMenuIconFileKey" "$OWL_MENU_ICON"
done

for language in en zh-Hans zh-Hant; do
  PLIST="$APP/Contents/Resources/$language.lproj/InfoPlist.strings"
  if [[ ! -f "$PLIST" ]]; then
    printf 'FAIL: missing localized names: %s\n' "$PLIST" >&2
    fail=1
    continue
  fi
  case "$language" in
    en) name="Owltype" ;;
    zh-Hans) name="$OWL_PRODUCT_NAME_ZH" ;;
    zh-Hant) name="法墨輸入法" ;;
  esac
  for key in CFBundleDisplayName CFBundleName "$OWL_BUNDLE_ID"; do
    assert_eq "$language $key" "$key" "$name"
  done
  assert_eq "$language Hans label" "$OWL_SOURCE_ID_HANS" "$OWL_PRODUCT_NAME_ZH"
  assert_eq "$language Hant label" "$OWL_SOURCE_ID_HANT" "法墨輸入法"
done

if (( fail )); then
  printf 'FAIL: Owltype manifest consistency gate\n' >&2
  exit 1
fi
printf 'PASS: Owltype manifest consistency gate\n'
