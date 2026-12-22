# nine_key

## Overview
This directory chunk implements five specialized extensions to the nine-key/grid input session: exact-letter swipe constraints for 14/18-key quanpin grids, two-slot grid helpcode filtering and disambiguation, DP-based lenient reading fallback when strict syllable segmentation fails, longest complete-prefix candidate fallback on typos, and precise-mode reading alignment and candidate ordering for 9-key quanpin. All logic operates purely in memory over KeyGrid, SpellingTable, and NineKeySession state without I/O or external side effects.

## Interface
- pub enum GridHelpcodeOp { Begin, Group(u8), Exact(u8), Clear } [grid_helpcode.rs:GridHelpcodeOp]
- NineKeySession helpcode session API: pub(crate) fn grid_helpcode_ready, grid_helpcode_blocks, begin_grid_helpcode, append_grid_helpcode, clear_grid_helpcode [grid_helpcode.rs:NineKeySession]
- NineKeySession internal helpcode helpers: pub(super) fn grid_helpcode_constrains, choose_grid_helpcode, drop_grid_helpcode, grid_helpcode_command, settle_grid_helpcode, grid_helpcode_display, grid_helpcode_choices [grid_helpcode.rs:NineKeySession]
- pub(super) struct GridHelpcode with pub(super) fn constrains [grid_helpcode.rs:GridHelpcode]
- KeyGrid exact-swipe helpers: pub(super) fn exact_letter, group_codes, locked_code; module-internal pub(super) fn fits, marks_agree [grid_exact.rs:KeyGrid]
- SpellingTable lenient & prefix helpers: pub(super) fn lenient_split, fallback_letter [lenient_reading.rs:SpellingTable]; pub(super) fn complete_prefix_len [typo_prefix.rs:SpellingTable]
- pub(super) fn append_prefix_paths [typo_prefix.rs:append_prefix_paths]
- NineKeySession reading & lenient tail: pub(super) fn write_reading, write_lenient_tail [lenient_reading.rs:NineKeySession]
- Precise nine-key alignment & ranking: pub(super) struct Alignment { pub(super) covered: usize, .. }, pub(super) fn align, append_long_tail_completions [precise.rs:align]
- NineKeySession precise-mode methods: pub(super) fn precise, precise_completion, order_precise_candidates, restore_precise_groups, write_precise_reading [precise.rs:NineKeySession]

## Invariants
- Exact uppercase letter codes apply only on KeyGrid::FourteenKey and KeyGrid::EighteenKey; other grids return None from exact_letter/group_codes and leave locked_code unchanged [grid_exact.rs:KeyGrid::quanpin_exact]
- group_codes returns None when typed has no ASCII uppercase bytes, borrows a stack [u8; DIGIT_LIMIT] buffer when typed.len() <= DIGIT_LIMIT, and allocates Cow::Owned only above DIGIT_LIMIT [grid_exact.rs:KeyGrid::group_codes]
- fits requires letter.is_ascii_lowercase() and matches uppercase code strictly against code.to_ascii_lowercase(); marks_agree verifies all uppercase positions in typed match piece up to the shorter slice [grid_exact.rs:fits]
- GridHelpcode supports at most SLOTS = 2 slots; append_grid_helpcode rejects non-lowercase ASCII bytes or missing separator, and push_helpcode_slot stops accepting once 2 slots are filled [grid_helpcode.rs:NineKeySession::append_grid_helpcode]
- grid_helpcode_ready allows grid helpcode only when session is active, !english_only, caret.is_none(), and grid is 14-key or 18-key (quanpin or shuangpin), rejecting 9-key grids [grid_helpcode.rs:NineKeySession::grid_helpcode_ready]
- begin_grid_helpcode clears self.strokes and self.stroke_texts and refreshes when strokes were non-empty, while keeping single-character filtering; choose_grid_helpcode locks exact across slots only if combination(index) exists (first.len() * inner > 1) [grid_helpcode.rs:NineKeySession::begin_grid_helpcode]
- GridHelpcode::grade requires ends.pair for 2-slot queries, filters out (false, false) on 1-slot queries only when strict is true, and keep_matches orders matches by (Reverse(item.pinyin.len()), grade) [grid_helpcode.rs:GridHelpcode::grade]
- grid_helpcode_command pops one slot and resets remaining slots' exact back to typed on Backspace, drops helpcode before MoveLeft/MoveRight/MoveHome/MoveEnd/DeleteForward, swallows CommitCandidate and turns CommitRaw into Command::Cancel when grid_helpcode_blocks() is true [grid_helpcode.rs:NineKeySession::grid_helpcode_command]
- lenient_split only runs on non-empty ASCII strings <= DIGIT_LIMIT with grid.keypad().is_some(), never crosses splits, requires complete syllables everywhere except the final segment when not at a split, enforces marks_agree and offset-0 initial, and minimizes (strays, pieces, !complete, -score, lexical) [lenient_reading.rs:SpellingTable::lenient_split]
- write_reading runs lenient/English fallback only when write_front_reading leaves reading empty and self.grid == KeyGrid::NineKey, !self.english_only, and self.pinyin [lenient_reading.rs:NineKeySession::write_reading]
- align enforces locked spelling equality (or starts_with when is_single_initial(spelling)), forbids incomplete non-final syllables and intact short-word prefixes (index < 3 && is_intact(typed)), checks NineKey prefix code match, and rejects splits inside a syllable or at a completion boundary [precise.rs:align]
- append_long_tail_completions runs dictionary.grid_tail_completions only when key has at least 4 syllables (>= 3 apostrophes) and rows already has a dictionary row with canonical_pinyin == key [precise.rs:append_long_tail_completions]
- complete_prefix_len requires non-empty ASCII input <= DIGIT_LIMIT (including 14-key/18-key letter group codes and uppercase exact-swipe marks) and grid.keypad().is_some(), advancing only over complete syllables satisfying marks_agree and not crossing splits; append_prefix_paths caps output via QUERY_PATH_LIMIT [typo_prefix.rs:SpellingTable::complete_prefix_len]

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
