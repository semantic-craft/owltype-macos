# tibetan

## Overview
The `tibetan` module implements dictionary-free, candidate-free Tibetan input using Extended Wylie Transliteration System (EWTS) keystrokes backed by the `ewts` crate. `TibetanScheme` buffers case-sensitive EWTS ASCII keystrokes, exposes valid spelling symbols for host routing, supports a two-stage Esc raw-Latin lock mode, and formats `QueryRequest` snapshots for session integration alongside `TSHEG` and `SHAD` delimiter constants.

## Interface
- [mod.rs:scheme] Public submodule exporting Tibetan input scheme implementation and re-exporting [mod.rs:TibetanScheme].
- [mod.rs:TSHEG] Public `char` constant `'\u{0F0B}'` (Tibetan tsheg syllable separator).
- [mod.rs:SHAD] Public `char` constant `'\u{0F0D}'` (Tibetan shad punctuation mark).
- [scheme.rs:TibetanScheme] Public struct (`Debug`, `Clone`, `Default`) maintaining case-sensitive EWTS raw input and raw-display lock state.
- [scheme.rs:TibetanScheme::new] Constructs a default empty `TibetanScheme`.
- [scheme.rs:TibetanScheme::reset] Clears the buffered raw EWTS string and resets `raw_locked` to `false`.
- [scheme.rs:TibetanScheme::is_composing] Returns `true` when the raw input buffer is non-empty.
- [scheme.rs:TibetanScheme::raw_locked] Returns whether Esc raw-text display mode is currently locked.
- [scheme.rs:TibetanScheme::handle_key] Processes `SchemeKey` (`Letter`, `Symbol`, `Backspace`), appending claimed EWTS characters or popping one byte, and returning `bool` indicating whether state changed.
- [scheme.rs:TibetanScheme::restore_raw] Locks display to raw ASCII on first Esc while composing (`true`), or returns `false` if idle or already locked.
- [scheme.rs:TibetanScheme::spelling_symbols] Returns `'static str` of symbol keys the host should route to the session (`"'/"` when idle, `"'+-./"` while composing).
- [scheme.rs:TibetanScheme::preedit] / [scheme.rs:TibetanScheme::preedit_into] Converts buffered EWTS input to Unicode Tibetan (or emits `raw` verbatim when locked or when conversion is empty).
- [scheme.rs:TibetanScheme::build_request] / [scheme.rs:TibetanScheme::build_request_into] Populates `QueryRequest` with `SchemeType::Tibetan`, lowercased input fields, case-preserved raw fields, preedit segmentation, and `valid = is_composing()`.
- [scheme.rs:TibetanScheme::set_raw_input] Rebuilds state from `raw_with_cases` (or `raw` if empty), resetting `raw_locked` and filtering to claimed keys.
- [scheme.rs:TibetanScheme::claims_letter] Returns whether an ASCII byte is accepted as a spelling letter under current `raw_locked` state.

## Invariants
- [scheme.rs:TibetanScheme::claims_letter] When `raw_locked` is `false`, only ASCII lowercase letters excluding `q`/`x` and uppercase letters in [scheme.rs:EWTS_UPPERCASE] (`ADHIMNRSTUWXY`) are accepted via [scheme.rs:ewts_letter]; when `raw_locked` is `true`, any `is_ascii_alphabetic()` byte is accepted.
- [scheme.rs:TibetanScheme::claims_symbol] Only `'` is accepted while idle, `+`, `.`, and `-` are additionally accepted while `is_composing()` is `true`, and `/` is never appended to `raw` (even though [scheme.rs:TibetanScheme::spelling_symbols] exposes `/` in both [scheme.rs:SPELLING_SYMBOLS_IDLE] and [scheme.rs:SPELLING_SYMBOLS_COMPOSING] for session-level shad handling).
- [scheme.rs:TibetanScheme::handle_key] `SchemeKey::Backspace` pops one byte from `raw` and clears `raw_locked` if `raw` becomes empty; `Apostrophe`, `Semicolon`, `Minus`, `Requery`, and unclaimed `Letter`/`Symbol` variants are ignored and return `false`.
- [scheme.rs:TibetanScheme::restore_raw] Transitions `raw_locked` from `false` to `true` only when `raw` is non-empty; subsequent calls return `false` so the session can cancel composition.
- [scheme.rs:TibetanScheme::set_raw_input] Prefers `raw_with_cases` over `raw` when non-empty, always calls `reset()` (dropping any existing `raw_locked`), and filters bytes through `claims_letter` / `claims_symbol`.
- [scheme.rs:TibetanScheme::preedit_into] Clears `display` before writing; substitutes `"kSh"` with `"k+Sh"` only in a temporary string passed to `EwtsConverter::ewts_to_unicode` without mutating `raw`, and falls back to `raw` if `ewts_to_unicode` returns an empty string.
- [scheme.rs:TibetanScheme::build_request_into] Sets `scheme = SchemeType::Tibetan`, lowercases `raw` into `raw_input` and `normalized_input`, preserves original casing in `raw_input_with_cases` and `raw_segmentation`, writes `preedit_into` output into both `normalized_segmentation` and `segmentation`, and sets `valid = self.is_composing()`.

## Side Effects
- [scheme.rs:converter] Lazily initializes a process-wide static `OnceLock<EwtsConverter>` via `EwtsConverter::create` on first Tibetan conversion.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
