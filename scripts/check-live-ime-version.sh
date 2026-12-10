#!/bin/bash
# Read-only: no install, registration, selection, launch, or service restart.
set -euo pipefail
script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 -B "$script_dir/check-live-ime-version.py" "$@"
