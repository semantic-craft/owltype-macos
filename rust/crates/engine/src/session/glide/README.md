# glide

## Overview
These three modules implement multi-stroke bilingual glide composition, English contraction matching, and candidate combination/ranking for `InputSession`. `composition.rs` extends an unconfirmed glide composition across strokes without committing at language boundaries and restricts pending-glide key edits to raw spelling replacement. `contractions.rs` augments glide matching with apostrophe-elided English contractions backed by discounted base-word weights, while `ranking.rs` handles spacing-aware candidate joining, diagonal rank-sum pairing, and interleaving capped at 24 candidates.

## Interface
- [composition.rs:InputSession::continue_bilingual_glide] pub(super) fn continue_bilingual_glide(&mut self, spelling: &str, next: &[WordItem]) -> KeyResult
- [composition.rs:InputSession::edit_pending_glide] pub(in crate::session) fn edit_pending_glide(&mut self, value: u8) -> Option<KeyResult>
- [contractions.rs:append] pub(super) fn append(matcher: &GlideMatcher, base_weight: impl FnMut(&str) -> Option<i64>, rows: &mut Vec<(String, WordItem, f32)>)
- [ranking.rs:CANDIDATE_LIMIT] pub(super) const CANDIDATE_LIMIT: usize = 24
- [ranking.rs:english_ending] pub(super) fn english_ending(word: &str) -> Option<bool>
- [ranking.rs:contains_english] pub(super) fn contains_english(word: &str) -> bool
- [ranking.rs:combinations] pub(super) fn combinations(previous: &[WordItem], next: &[WordItem], raw: &str) -> Vec<WordItem>
- [ranking.rs:interleave] pub(super) fn interleave(full: Vec<WordItem>, combinations: Vec<WordItem>) -> Vec<WordItem>

## Invariants
- [composition.rs:InputSession::continue_bilingual_glide] When self.glide_candidates is None, previous candidates are filtered to rows whose pinyin byte length excluding b'\'' equals the raw_with_cases() byte length excluding b'\'', capped at ranking::CANDIDATE_LIMIT (24).
- [composition.rs:InputSession::continue_bilingual_glide] Full-span engine candidates from query_raw_candidates(&combined, &combined) are filtered by complete_chinese_glide_candidate, capped at ranking::CANDIDATE_LIMIT (24), and cleared if either previous.first() or next.first() satisfies ranking::contains_english.
- [composition.rs:InputSession::continue_bilingual_glide] All returned interleaved candidates have source set to CandidateSource::Generated and corrected_from set to the combined raw_with_cases() string.
- [composition.rs:InputSession::edit_pending_glide] Returns None unless both self.glide_selection_pending and self.has_composition() are true; when active, any byte that is neither ASCII alphabetic nor b'\'' is swallowed via Some(KeyResult::handled()) without mutating composition.
- [contractions.rs:append] Emits a contraction entry from FORMS only when both matcher.score(letters) and base_weight(base) return Some; assigns frequency weight.max(16) / 16 (>= 1) and CandidateSource::Generated.
- [ranking.rs:joined] Inserts a single ASCII space between before.word and after.word iff before.word ends with an ASCII alphabetic byte or after.word starts with an ASCII alphabetic byte, and sets both pinyin and canonical_pinyin to raw.
- [ranking.rs:combinations] Deduplicates by exact WordItem::word equality via push_unique, seeds up to the first 5 entries of next paired with previous.first(), then traverses pairs in increasing rank-sum order (before_rank + after_rank) until CANDIDATE_LIMIT (24) items are collected.
- [ranking.rs:interleave] Alternates one item from full and one from combinations, deduplicating by exact WordItem::word equality and stopping at CANDIDATE_LIMIT (24) or when both iterators exhaust.
- [ranking.rs:english_ending] Scans word.chars().rev() for the first alphabetic character (char::is_alphabetic) and returns Some(letter.is_ascii()), or None if no alphabetic character is present.

## Side Effects
- [composition.rs:InputSession::continue_bilingual_glide] Mutates InputSession composition and glide state via self.insert_glide_letters(spelling), queries self.engine.query_raw_candidates(&combined, &combined), updates self.glide_candidates (to Some((combined, rows)) or None), and sets self.glide_selection_pending = true.
- [composition.rs:InputSession::edit_pending_glide] Mutates InputSession editing text and caret position via self.replace_editing_text(&text, caret + 1).
- [contractions.rs:append] Invokes the caller-supplied base_weight closure and pushes matched (String, WordItem, f32) tuples into the caller-supplied rows buffer; performs no I/O, locking, or global state mutation.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
