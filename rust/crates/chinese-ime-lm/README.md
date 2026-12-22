# chinese-ime-lm

## Overview
`rust/crates/chinese-ime-lm` houses the Chinese IME candidate reranking implementation under `src`. It provides the `SentenceModel` transformer language model and the stateful KV-cached `Reranker` for scoring IME candidates. Model parameters are handled by the `Weights` in-memory safetensors weight reader, with computation backed by Apple Accelerate math bindings.

## Subdirectories & Boundaries
- `src`: [`./src/README.md`](./src/README.md) - `rust/crates/chinese-ime-lm/src` implements the transformer language model (`SentenceModel`), stateful KV-cached candidate reranker (`Reranker`), in-memory safetensors weight reader (`Weights`), and Apple Accelerate math bindings for Chinese IME candidate reranking.
