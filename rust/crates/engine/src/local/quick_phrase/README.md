# quick_phrase

## Overview
This module provides template expansion for quick-phrase strings in the `local::quick_phrase` subsystem of `msime-engine`. It extracts the first unescaped `${cursor}` placeholder into a UTF-8 byte offset (`cursor_byte`) and unescapes `$${cursor}` sequences into literal `${cursor}` text while avoiding allocation when no marker substring is present.

## Interface
- [expansion.rs:QuickPhraseExpansion] Public struct deriving Debug, PartialEq, Eq with fields `pub text: Cow<'a, str>` and `pub cursor_byte: Option<usize>` holding expanded text and optional UTF-8 byte offset for cursor placement.
- [expansion.rs:expand_quick_phrase] Public function `pub fn expand_quick_phrase(input: &str) -> QuickPhraseExpansion<'_>` that expands the first unescaped `${cursor}` marker and unescapes `$${cursor}` literals.

## Invariants
- [expansion.rs:expand_quick_phrase] Only the first unescaped `${cursor}` is expanded and recorded in `cursor_byte` (guarded by `cursor_byte.is_none()`); `$${cursor}` is matched prior to `${cursor}` and unescaped to literal `${cursor}`, while any subsequent `${cursor}` or other `$`-prefixed tokens remain literal.
- [expansion.rs:QuickPhraseExpansion] `cursor_byte` is always a valid UTF-8 byte boundary in `text` (taken from `text.len()` between valid `&str` slice pushes), or `None` to defer to the host's default cursor position.
- [expansion.rs:expand_quick_phrase] When `!input.contains("${cursor}")`, no heap allocation occurs and `text` is returned as `Cow::Borrowed(input)` with `cursor_byte: None`; callers must invoke this only on quick-phrase templates rather than regular candidates or literal commits.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
