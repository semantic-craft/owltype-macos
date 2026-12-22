# stroke

## Overview
The `stroke` module implements read-only five-stroke (`hspnz`) plus wildcard (`x`) character input composition for `msime-engine`. It maps between ASCII stroke keys and preedit stroke glyphs, builds `QueryRequest` state for the session, and queries `LanguageDictionary` (`msime-stroke.db`) to return deduplicated single-character candidates ordered with exact matches before completions and positive-weight entries before zero/non-positive-weight entries.

## Interface
- [mod.rs:scheme] Public submodule `pub mod scheme;` and re-exports `[mod.rs:StrokeCandidate]` and `[mod.rs:StrokeScheme]` from `scheme`.
- [mod.rs:STROKES] `pub const STROKES: &str = "hspnz"` defining the five stroke key bytes (horizontal, vertical, left-falling, dot/right-falling, turning).
- [mod.rs:WILDCARD] `pub const WILDCARD: u8 = b'x'` and `[mod.rs:MAX_STROKES]` `pub const MAX_STROKES: usize = 64` defining the wildcard key and maximum stroke sequence length.
- [mod.rs:is_stroke] `pub const fn is_stroke(key: u8) -> bool` and `[mod.rs:is_key]` `pub const fn is_key(key: u8) -> bool` checking stroke keys and stroke-or-wildcard keys.
- [mod.rs:glyph] `pub const fn glyph(key: u8) -> Option<char>` and `[mod.rs:key_of_glyph]` `pub const fn key_of_glyph(glyph: char) -> Option<u8>` mapping between ASCII stroke/wildcard keys and display glyphs (`一丨丿丶乛＊`).
- [scheme.rs:EXACT_LIMIT] `pub const EXACT_LIMIT: usize = 200` and `[scheme.rs:COMPLETION_LIMIT]` `pub const COMPLETION_LIMIT: usize = 100` bounding dictionary query rows.
- [scheme.rs:StrokeCandidate] `pub struct StrokeCandidate { pub text: String, pub weight: i64, pub key: String }` representing a single-character stroke candidate and its full stroke code.
- [scheme.rs:StrokeScheme] `pub struct StrokeScheme` with `pub` methods `new`, `reset`, `handle_key`, `set_raw_input`, `input`, `is_empty`, `glyphs`, `glyphs_into`, `build_request`, `build_request_into`, `preedit`, `candidates`, and `pub(crate)` method `candidates_into`.
- [scheme.rs:StrokeQueryBuffer] `pub(crate) struct StrokeQueryBuffer` holding reusable `LanguageEntry` buffers for dictionary queries across `candidates_into` calls.

## Invariants
- [mod.rs:is_stroke] matches only `b'h' | b's' | b'p' | b'n' | b'z'`, `[mod.rs:is_key]` accepts `is_stroke(key) || key == WILDCARD`, and `[mod.rs:glyph]`/`[mod.rs:key_of_glyph]` form a bijection over `'一'`, `'丨'`, `'丿'`, `'丶'`, `'乛'`, and `'＊'`.
- [scheme.rs:StrokeScheme::handle_key] appends stroke keys, appends `[mod.rs:WILDCARD]` only when `!self.input.is_empty()`, pops the last byte on `SchemeKey::Backspace`, and leaves `input` unchanged on all other `SchemeKey` variants.
- [scheme.rs:StrokeScheme::push] enforces `self.input.len() < MAX_STROKES` (64), dropping excess keys; `[scheme.rs:StrokeScheme::set_raw_input]` accepts ASCII keys via `[mod.rs:is_key]` or glyphs via `[mod.rs:key_of_glyph]` (preserving leading wildcards from host edits) and discards unrecognized characters.
- [scheme.rs:StrokeScheme::build_request_into] sets `scheme = SchemeType::Stroke`, copies `self.input` to `raw_input`, `raw_input_with_cases`, `normalized_input`, `raw_segmentation`, and `segmentation`, writes glyphs into `normalized_segmentation`, and sets `valid = !self.input.is_empty()`.
- [scheme.rs:StrokeQueryBuffer::query] switches on `input.contains(char::from(WILDCARD))`: wildcard queries call `LanguageDictionary::lookup_pattern_into` (`false` then `true` for exact/prefix) with `[scheme.rs:EXACT_LIMIT]`/`[scheme.rs:COMPLETION_LIMIT]`, while non-wildcard queries call `lookup_into` and `lookup_completions_into`.
- [scheme.rs:StrokeScheme::candidates] and `[scheme.rs:StrokeScheme::candidates_into]` return empty when `input.is_empty()`, deduplicate by `text` keeping the first hit (exact before completion), and stably partition positive weights (`weight > 0`) before non-positive weights (`weight <= 0`).
- [scheme.rs:StrokeScheme::candidates_into] sizes the fixed deduplication buffer to `EXACT_LIMIT + COMPLETION_LIMIT` (`debug_assert!(row_count <= unique.len())`) and clears `candidates` on empty input or query `Err` to avoid exposing stale results.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
