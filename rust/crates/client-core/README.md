# client-core

## Overview
`Cargo.toml` defines the `msime-client-core` crate metadata, workspace inheritance, and serialization/hashing/URL dependencies. `build.rs` prepares OpenCC static build assets at compile time by locating a Python interpreter, executing `scripts/fetch_opencc.py` relative to the workspace root, and exporting the resolved directory path to rustc via `MSIME_OPENCC_DIR`.

## Interface
- [Cargo.toml:msime-client-core] Crate manifest defining package `msime-client-core` with workspace-inherited `version`, `edition`, `license`, `repository`, `rust-version`, and `lints`.
- [Cargo.toml:dependencies] Declares runtime dependencies `hex = "0.4"`, `url = "2.5"`, and workspace-inherited `serde`, `serde_json`, `sha2`.
- [build.rs:MSIME_OPENCC_DIR] Compile-time environment variable exported to rustc via `cargo:rustc-env=MSIME_OPENCC_DIR={directory}` from `scripts/fetch_opencc.py` stdout.
- [build.rs:MSIME_PYTHON] Optional environment variable overriding the Python interpreter executable candidates (`python3`, `python`).
- [build.rs:MSIME_OPENCC_SOURCE_DIR] Environment variable monitored via `cargo:rerun-if-env-changed` for OpenCC build input resolution.
- [build.rs:MSIME_OPENCC_OFFLINE] Environment variable monitored via `cargo:rerun-if-env-changed` for offline OpenCC fetch control.
- [build.rs:CARGO_NET_OFFLINE] Cargo environment variable monitored via `cargo:rerun-if-env-changed`.
- `src/`: [`./src/README.md`](./src/README.md) - Core shared client types, input-validation predicates, punctuation routing/correction state machines, translation gloss span parsing, and OpenCC-compatible Chinese conversion for `msime-client-core`.

## Invariants
- [build.rs:main] Resolves workspace root as `CARGO_MANIFEST_DIR/../..` and requires canonicalization to succeed.
- [build.rs:main] Tries `MSIME_PYTHON` (if set) or `["python3", "python"]`, skipping only `ErrorKind::NotFound` and exit code `9009`, and panics if no Python interpreter succeeds.
- [build.rs:main] Asserts `scripts/fetch_opencc.py` exits successfully and returns a valid UTF-8 directory path on stdout.

## Side Effects
- [build.rs:main] Executes external Python subprocess `scripts/fetch_opencc.py` during Cargo build to prepare/fetch OpenCC build inputs on the build host.
- [build.rs:main] Emits Cargo rerun-tracking directives (`cargo:rerun-if-changed` for OpenCC lock/scripts/license files and the resolved output directory, plus `cargo:rerun-if-env-changed`) and sets `cargo:rustc-env=MSIME_OPENCC_DIR`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-client-core`
