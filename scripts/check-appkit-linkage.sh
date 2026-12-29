#!/usr/bin/env bash
set -euo pipefail

for binary in "$@"; do
  links="$(otool -L "$binary")"
  if [[ "$links" == *SwiftUI.framework/* ]]; then
    echo "$binary: SwiftUI framework linkage is forbidden" >&2
    exit 1
  fi
done
