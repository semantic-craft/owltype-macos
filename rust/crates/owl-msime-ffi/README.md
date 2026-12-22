# owl-msime-ffi

## Overview
The `rust/crates/owl-msime-ffi` directory combines the C ABI contract definitions in `include` with the C-ABI FFI implementation in `src`. Specifically, `include` declares FFI types, opaque session handles, IME and rerank functions, and owl-app transport entrypoints. Meanwhile, `src` implements this FFI layer to expose thread-confined `OwlMsimeSession` IME runtime orchestration, candidate and punctuation overlays, asynchronous neural reranking, and versioned `owl_app_core` JSON RPC bridges.

## Subdirectories & Boundaries
- `include`: [`./include/README.md`](./include/README.md) - C ABI contract header declaring FFI types, opaque session handles, IME/rerank functions, and owl-app transport entrypoints for `owl-msime-ffi`.
- `src`: [`./src/README.md`](./src/README.md) - `rust/crates/owl-msime-ffi/src` implements the C-ABI FFI layer for `owl-msime-ffi`, exposing thread-confined `OwlMsimeSession` IME runtime orchestration, candidate and punctuation overlays, asynchronous neural reranking, and versioned `owl_app_core` JSON RPC bridges.
