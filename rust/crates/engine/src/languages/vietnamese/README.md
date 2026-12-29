# vietnamese

## Overview
The `vietnamese` module implements single-word Vietnamese composition over Telex and VNI keystrokes without candidate lookup or learning. `VietnameseScheme` retains raw cased keystrokes so `Backspace` strips individual input keys, supports an Esc-triggered raw-lock mode for unmangled non-Vietnamese words, and delegates diacritic/tone rendering to the `vi` crate while fixing uppercase tone placement and exporting `QueryRequest` state to the session layer.

## Interface
- [mod.rs:scheme] Public submodule and re-export [mod.rs:VietnameseScheme] exposing the Vietnamese input scheme.
- [mod.rs:InputMethod] `#[repr(u8)]` enum (`Telex = 0` default, `Vni = 1`) with [mod.rs:InputMethod::from_u8] converting ABI `u8` ordinals to `Option<InputMethod>`.
- [mod.rs:ToneStyle] `#[repr(u8)]` enum (`Modern = 0` default, `Classic = 1`) with [mod.rs:ToneStyle::from_u8] converting ABI `u8` ordinals to `Option<ToneStyle>`.
- [scheme.rs:VietnameseScheme] Public struct holding `InputMethod`, `ToneStyle`, raw keystroke buffer, and raw-lock state; constructed via [scheme.rs:VietnameseScheme::new] and `Default`.
- [scheme.rs:VietnameseScheme::handle_key] Consumes ASCII alphabetic keys, composing-state VNI digits, and `Backspace` (returning `bool`), ignoring other `SchemeKey` variants.
- [scheme.rs:VietnameseScheme::restore_raw] Locks display to verbatim raw keystrokes on first Esc when composing (`true`) and returns `false` when idle or already locked.
- [scheme.rs:VietnameseScheme::reset] Clears the raw keystroke buffer and unlocks raw mode; [scheme.rs:VietnameseScheme::set_raw_input] resets and repopulates raw keys from `raw_with_cases` (or `raw` if empty).
- [scheme.rs:VietnameseScheme::is_composing], [scheme.rs:VietnameseScheme::raw], [scheme.rs:VietnameseScheme::raw_locked], and [scheme.rs:VietnameseScheme::spelling_symbols] Expose composing status, cased raw keystrokes, raw-lock flag, and claimed VNI digit set (`"0123456789"` while composing in VNI, `""` otherwise).
- [scheme.rs:VietnameseScheme::preedit] and [scheme.rs:VietnameseScheme::preedit_into] Produce the displayed/committed Vietnamese text via `vi::transform_buffer_with_style` (or verbatim `raw` when `raw_locked`).
- [scheme.rs:VietnameseScheme::build_request] and [scheme.rs:VietnameseScheme::build_request_into] Populate a `QueryRequest` with `SchemeType::Vietnamese`, lowercased/cased raw inputs, and transformed segmentation.

## Invariants
- [mod.rs:InputMethod::from_u8] and [mod.rs:ToneStyle::from_u8] enforce 1-to-1 `#[repr(u8)]` ABI ordinal validation (`0` or `1`), returning `None` for any other `u8`.
- [scheme.rs:VietnameseScheme::handle_key] and [scheme.rs:VietnameseScheme::claims_digit] accept ASCII digits only when `method == InputMethod::Vni` and `is_composing()` is true (`!raw.is_empty()`), matching [scheme.rs:VietnameseScheme::spelling_symbols] so idle digits are not claimed as mark keys.
- [scheme.rs:VietnameseScheme::handle_key] pops one raw keystroke per `Backspace` (never a composed grapheme) and clears `raw_locked` automatically once `raw` becomes empty.
- [scheme.rs:VietnameseScheme::restore_raw] transitions `raw_locked` from `false` to `true` only while composing, causing subsequent keys in [scheme.rs:VietnameseScheme::preedit_into] to render verbatim until cleared by [scheme.rs:VietnameseScheme::reset], empty `Backspace`, or [scheme.rs:VietnameseScheme::set_raw_input].
- [scheme.rs:VietnameseScheme::preedit_into] uses lowercase transformation plus per-character case mapping from the cased transform when `raw` contains ASCII uppercase (working around `vi` 0.8.0 uppercase tone placement), falling back to the cased transform if character counts differ.
- [scheme.rs:VietnameseScheme::set_raw_input] prefers non-empty `raw_with_cases` over `raw`, resets `raw_locked`, and filters input bytes with the same alphabetic and `claims_digit` rules as `handle_key`.
- [scheme.rs:VietnameseScheme::build_request_into] sets `scheme = SchemeType::Vietnamese`, `raw_input`/`normalized_input` to ASCII-lowercased `raw`, `raw_input_with_cases`/`raw_segmentation` to cased `raw`, `normalized_segmentation`/`segmentation` to `preedit_into`, and `valid = is_composing()`.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
