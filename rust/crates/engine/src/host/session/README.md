# session

## Overview
`preedit_caret.rs` computes `EngineSnapshot::preedit_caret` by translating a byte-offset caret in raw `editing_text` into a Unicode scalar offset in the display `preedit`. It returns an exact prefix scalar count when `editing == preedit`, maps letter counts across separators for segmented quanpin, maps whole `segment_raw_boundaries` units to display pieces for expanded shuangpin, and falls back to the end of `preedit` whenever the two strings do not correspond cleanly.

## Interface
- `pub(super) fn preedit_caret(editing: &str, preedit: &str, caret: usize, boundaries: &[usize]) -> usize`: maps a byte-offset caret in `editing` to a Unicode scalar offset in `preedit` using `boundaries` [preedit_caret.rs:preedit_caret]
- Module-private helpers: `separator`, `scalar_count`, `letters`, `through_separators`, `through_units` [preedit_caret.rs:separator] [preedit_caret.rs:scalar_count] [preedit_caret.rs:letters] [preedit_caret.rs:through_separators] [preedit_caret.rs:through_units]

## Invariants
- Separators are strictly `b'\''` and `b' '` [preedit_caret.rs:separator]
- If `caret >= editing.len()` or `!editing.is_char_boundary(caret)`, `preedit_caret` returns `scalar_count(preedit)` (`preedit.chars().count()`); if `editing == preedit`, it returns `scalar_count(&editing[..caret])` [preedit_caret.rs:preedit_caret] [preedit_caret.rs:scalar_count]
- `through_separators` only matches when `letters(editing)` and `letters(preedit)` are both `Some`, non-empty (ASCII alphabetic only after stripping separators), and equal [preedit_caret.rs:letters] [preedit_caret.rs:through_separators]
- `through_units` requires `preedit.is_ascii()` and `boundaries.len() >= 2`, filters `boundaries.windows(2)` to units containing at least one non-separator byte within `editing`, splits `preedit` into contiguous non-separator byte spans (`pieces`), and returns `None` if `pieces.len() != units` [preedit_caret.rs:through_units]
- When `caret > 0` and `editing.as_bytes()[caret - 1]` is a separator, both `through_separators` and `through_units` advance `position` past any separators at the mapped point in `preedit`; otherwise a boundary caret stops before inserted separators, and a mid-unit caret in `through_units` maps to the end of the preceding completed unit [preedit_caret.rs:through_separators] [preedit_caret.rs:through_units]
- Any `None` from `through_separators` and `through_units` falls back to `scalar_count(preedit)` rather than guessing a mid-string position [preedit_caret.rs:preedit_caret]

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
