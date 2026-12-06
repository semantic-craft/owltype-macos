#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
HOME_DIR="${HOME:-}"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME_DIR/.cargo}"
RUSTUP_HOME_DIR="${RUSTUP_HOME:-$HOME_DIR/.rustup}"

if (($#)); then
  echo "usage: scripts/build-rust-ffi.sh" >&2
  exit 2
fi

export MACOSX_DEPLOYMENT_TARGET="14.0"
export RUSTFLAGS="--remap-path-prefix=$REPO_ROOT=. --remap-path-prefix=$HOME_DIR=/build --remap-path-prefix=$CARGO_HOME_DIR=/cargo --remap-path-prefix=$RUSTUP_HOME_DIR=/rustup"
export CFLAGS="-ffile-prefix-map=$REPO_ROOT=. -ffile-prefix-map=$HOME_DIR=/build -ffile-prefix-map=$CARGO_HOME_DIR=/cargo"

manifest_path="$REPO_ROOT/rust/Cargo.toml"
target_dir="$REPO_ROOT/rust/target"
if [[ "${OWLTYPE_RUST_FFI_LOCKED:-0}" != "1" ]]; then
  mkdir -p "$target_dir"
  OWLTYPE_RUST_FFI_LOCKED=1 exec /usr/bin/lockf -k -t 1800 \
    "$target_dir/.owl-rust-ffi-build.lock" bash "$0"
fi
mkdir -p "$REPO_ROOT/lib" "$REPO_ROOT/include" "$REPO_ROOT/bin"

rust_target="aarch64-apple-darwin"
cargo build \
  --locked \
  --manifest-path "$manifest_path" \
  --package owl-msime-ffi \
  --release \
  --target "$rust_target"
cargo build \
  --locked \
  --manifest-path "$manifest_path" \
  --package owl-agent-mcp \
  --bin owltype-mcp \
  --release \
  --target "$rust_target"
python3 - "$REPO_ROOT" "$target_dir/$rust_target/release" <<'PYEOF'
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

root, cargo_output = map(Path, sys.argv[1:])
stamp = cargo_output / ".owl-rust-ffi-verified.json"
home_prefix = b"/" + b"Users/"
strip_on_path = shutil.which("strip")
if strip_on_path is None:
    sys.exit("[build-rust-ffi] ERROR: strip not found on PATH")
strip = Path(strip_on_path).resolve(strict=True)
if strip == Path("/usr/bin/strip"):
    strip = Path(subprocess.check_output(["xcrun", "--find", "strip"], text=True).strip()).resolve(strict=True)
recipe = {
    "script_sha256": hashlib.sha256((root / "scripts/build-rust-ffi.sh").read_bytes()).hexdigest(),
    "strip_path": str(strip),
    "strip_sha256": hashlib.sha256(strip.read_bytes()).hexdigest(),
}
try:
    previous = json.loads(stamp.read_text())
except (OSError, ValueError):
    previous = None
if not isinstance(previous, dict) or previous.get("recipe") != recipe:
    previous = {}


def identity(path):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(info.st_mode):
        return None
    return [info.st_dev, info.st_ino, info.st_mode, info.st_size, info.st_mtime_ns, info.st_ctime_ns]


def publish(source, destination, data, old, new):
    if old is not None and stat.S_IMODE(old[2]) == stat.S_IMODE(new[2]) and destination.read_bytes() == data:
        return
    source.chmod(stat.S_IMODE(new[2]))
    source.replace(destination)


def verify_artifact(source, destination):
    # Cargo can republish a fresh target under a new inode without rebuilding.
    source_info = identity(source)
    source_data = source.read_bytes()
    source_digest = hashlib.sha256(source_data).hexdigest()
    destination_info = identity(destination)
    cached = previous.get(destination.name)
    if (isinstance(cached, dict) and cached.get("source_sha256") == source_digest
            and cached.get("source_mode") == source_info[2]
            and cached.get("output") == destination_info and destination_info
            and isinstance(cached.get("sha256"), str) and len(cached["sha256"]) == 64):
        return cached
    with tempfile.TemporaryDirectory(dir=destination.parent) as work:
        staging = Path(work) / destination.name
        if source.suffix == ".a":
            data = source_data.replace(home_prefix + b"runner/", b"/build/runner/")
            staging.write_bytes(data)
        else:
            staging.write_bytes(source_data)
            subprocess.run([str(strip), "-x", str(staging)], check=True)
            data = staging.read_bytes()
        if home_prefix in data:
            sys.exit(f"[build-rust-ffi] ERROR: home path prefix found in {source}")
        publish(staging, destination, data, destination_info, source_info)
    print(f"[build-rust-ffi] verified zero home-path strings in {destination} ({len(data)} bytes)")
    return {"source_sha256": source_digest, "source_mode": source_info[2],
            "output": identity(destination), "sha256": hashlib.sha256(data).hexdigest()}


current = {"recipe": recipe}
for destination in (root / "lib/libowl_msime_ffi.a", root / "bin/owltype-mcp"):
    current[destination.name] = verify_artifact(cargo_output / destination.name, destination)

header = root / "include/owl_msime_ffi.h"
source_header = root / "rust/crates/owl-msime-ffi/include/owl_msime_ffi.h"
header_bytes = source_header.read_bytes()
header_info = identity(header)
if header_info is None or header.read_bytes() != header_bytes:
    with tempfile.TemporaryDirectory(dir=header.parent) as work:
        staged_header = Path(work) / header.name
        staged_header.write_bytes(header_bytes)
        publish(staged_header, header, header_bytes, header_info, identity(source_header))

if current != previous:
    with tempfile.TemporaryDirectory(dir=stamp.parent) as work:
        staged_stamp = Path(work) / stamp.name
        staged_stamp.write_text(json.dumps(current, sort_keys=True) + "\n")
        os.replace(staged_stamp, stamp)
PYEOF
