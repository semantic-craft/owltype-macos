# input-runtime

## Overview
`rust/crates/input-runtime` implements the `msime-input-runtime` host orchestration layer above `msime_engine` through its `src` subdirectory. It manages action dispatch alongside candidate presentation and reranking. In addition, it handles asynchronous external provider I/O and runtime boundary DTOs.

## Subdirectories & Boundaries
- `src`: [`./src/README.md`](./src/README.md) - `rust/crates/input-runtime/src` implements the `msime-input-runtime` host orchestration layer above `msime_engine`, managing action dispatch, candidate presentation and reranking, asynchronous external provider I/O, and runtime boundary DTOs.
