#!/usr/bin/env bash

set -euo pipefail

sparkle_version="2.6.2"

sparkle_archive="Sparkle-${sparkle_version}.tar.xz"
sparkle_archive_sha256="2300a7dc2545a4968e54621b7f351d388ddf1a5cb49e79f6c99e9a09d826f5e8"
sparkle_download_url="https://github.com/sparkle-project/Sparkle/releases/download/${sparkle_version}/${sparkle_archive}"

verify_archive() {
  local expected="$1"
  local file="$2"
  echo "${expected}  ${file}" | shasum -a 256 --check
}

verify_tools() {
  [[ -x download/bin/sign_update && -x download/bin/generate_keys ]] &&
    shasum -a 256 --check --status <<'SUMS'
91ee60ba86cf3e1ce91b047d2c3f4ddb3c9cdb083940dc4e83633bc1bf70e14a  download/bin/sign_update
2aadea261b1e02d739ba6573af4ba75a6e723ee2c195b6920b2f384f1d567521  download/bin/generate_keys
SUMS
}

mkdir -p download Frameworks
archive="download/${sparkle_archive}"
if [[ ! -f "$archive" ]] || ! verify_archive "$sparkle_archive_sha256" "$archive"; then
  if [[ "${OWLTYPE_NO_DOWNLOAD:-0}" == "1" ]]; then
    echo "missing or corrupt cached archive: $archive" >&2
    exit 1
  fi
  temporary_archive="$(mktemp "download/.${sparkle_archive}.XXXXXX")"
  trap 'rm -f "$temporary_archive"' EXIT
  curl --fail --location --output "$temporary_archive" "$sparkle_download_url"
  verify_archive "$sparkle_archive_sha256" "$temporary_archive"
  mv -f "$temporary_archive" "$archive"
  trap - EXIT
fi

stamp="download/.sparkle-archive.sha256"
if [[ ! -f "$stamp" || "$(<"$stamp")" != "$sparkle_archive_sha256" ]] || ! verify_tools; then
  rm -f "$stamp"
  tar -xJf "$archive" -C download
  verify_tools || { echo "invalid Sparkle signing tools after extraction" >&2; exit 1; }
  printf '%s\n' "$sparkle_archive_sha256" > "$stamp"
fi

if [[ ! -d Sparkle/Sparkle.xcodeproj || ! -e Sparkle/.git ]] ||
   ! sparkle_head="$(git -C Sparkle rev-parse --verify HEAD)" ||
   ! sparkle_pin="$(git rev-parse --verify :Sparkle)" ||
   [[ "$sparkle_head" != "$sparkle_pin" ]]; then
  git submodule update --init --recursive Sparkle
fi
python3 scripts/build-sparkle.py

echo "Owltype build dependencies are ready."
