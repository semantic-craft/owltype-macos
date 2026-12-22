# cloud

## Overview
The `cloud` module exposes shared, I/O-free cloud candidate protocol primitives for host runtimes via `candidates` and re-exports the child `provider` submodule. It defines request timeout budgets (`2000` ms), monotonic generation-based request deduplication (`CloudCandidateState`), an in-memory positive/negative `TranslationCache` with negative-entry TTL, and Google Input Tools URL construction and JSON response parsing.

## Interface
- [mod.rs:candidates] Public submodule exposing cloud candidate protocol, state, and cache primitives.
- [candidates.rs:provider] Wildcard re-export (`pub use provider::*`) surfacing the child `candidates/` module's public items.
- [candidates.rs:CONNECT_TIMEOUT_MS] Public `u64` constant set to `2000` ms for cloud request connect timeout.
- [candidates.rs:REQUEST_TIMEOUT_MS] Public `u64` constant set to `2000` ms for cloud request total timeout.
- [candidates.rs:TranslationCache] Public in-memory positive/negative translation cache (`new(Duration) -> Self`, `get(&mut self, &str) -> Option<Option<String>>`, `remember(&mut self, String, Option<String>)`).
- [candidates.rs:CloudCandidateState] Public debounced request generation tracker (`#[derive(Debug, Default)]`, `update(&mut self, bool, &str) -> Option<(u64, String)>`, `apply(&self, u64, &str) -> Option<String>`).
- [candidates.rs:build_google_url] Public function `(input: &str, japanese: bool) -> Option<String>` building a Google Input Tools HTTPS request URL.
- [candidates.rs:parse_google_response] Public function `(response: &[u8]) -> Option<String>` parsing and validating a Google Input Tools JSON response payload.
- `candidates/`: [`./candidates/README.md`](./candidates/README.md) - Implements configuration validation, HTTP request descriptor building, response parsing, and process-local caching for cloud input candidates without performing network calls.

## Invariants
- [candidates.rs:valid_cloud_input] Rejects empty strings and any text failing `crate::text::is_bounded_text(input, 256)` (`MAX_INPUT = 256`); enforced by `build_google_url` and `CloudCandidateState::update`.
- [candidates.rs:CloudCandidateState::update] Clears `self.input` unconditionally on entry and returns `None` without wrapping if `self.generation == u64::MAX`, ensuring exhausted request IDs cannot be reused or applied.
- [candidates.rs:CloudCandidateState::apply] Accepts a candidate only when `generation == self.generation`, `!self.input.is_empty()`, `!candidate.is_empty()`, and `crate::text::is_bounded_text(candidate, 512)` (`MAX_CANDIDATE = 512`).
- [candidates.rs:TranslationCache::remember] Clears both `positive` and `negative` maps before inserting whenever `positive.len() + negative.len() >= 4096` (`MAX_CACHE_ENTRIES = 4096`).
- [candidates.rs:TranslationCache::get] Returns cached positive strings without expiration, whereas negative entries expire when `expires <= Instant::now()` and are lazily removed on lookup.
- [candidates.rs:parse_google_response] Rejects byte slices larger than `262144` bytes (`MAX_RESPONSE = 256 * 1024`), requires JSON root `[0] == "SUCCESS"` and string at `[1][0][1][0]`, trims whitespace, and enforces non-empty `crate::text::is_bounded_text(candidate, 512)`.
- [candidates.rs:build_google_url] Selects `itc=ja-t-i0-und` when `japanese` is true or `itc=zh-t-i0-pinyin` otherwise, and percent-encodes all non-`crate::text::is_ascii_uri_unreserved` bytes via `[candidates.rs:urlencoding]`.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-client-core`
