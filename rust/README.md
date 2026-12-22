# rust

## Overview
Under `crates`, Owltype organizes its core Rust crates for Chinese IME decoding and neural reranking, pure-Rust application state orchestration, C-ABI FFI bridging, path trust verification, and JSON-RPC/MCP agent tooling. The `shared` subdirectory defines cross-component contracts under `contracts`, providing the Owl Agent Bridge JSON-RPC 2.0 contract (`agent-bridge`) and the version-5 Chinese punctuation mapping contract (`punctuation`). Supporting the build process, `scripts` contains Python scripts that fetch, retry, and cryptographically verify pinned OpenCC input files against `resources/opencc.lock.json`.

## Subdirectories & Boundaries
- `crates`: [`./crates/README.md`](./crates/README.md) - `rust/crates` contains Owltype's core Rust crates spanning Chinese IME decoding and neural reranking, pure-Rust application state orchestration, C-ABI FFI bridging, path trust verification, and JSON-RPC/MCP agent tooling.
- `scripts`: [`./scripts/README.md`](./scripts/README.md) - Build-time Python scripts that fetch, retry, and cryptographically verify pinned OpenCC input files against resources/opencc.lock.json.
- `shared`: [`./shared/README.md`](./shared/README.md) - The `rust/shared` directory hosts shared cross-component contract definitions under `contracts`, including the Owl Agent Bridge JSON-RPC 2.0 contract (`agent-bridge`) and the version-5 Chinese punctuation mapping contract (`punctuation`).
