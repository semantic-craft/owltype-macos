# dictionary

## Overview
These four helper modules implement specialized lookup, filtering, and ranking rules for `ShuangpinDictionary` in `msime-engine`. They handle fuzzy-pinyin lattice span expansion (`fuzzy_lattice.rs`), mixed intact/strict-initial sentence eligibility (`mixed_initials.rs`), 1–2 syllable touch-based short-word typo correction (`short_words.rs`), and mid-phrase syllable-helpcode filtering with top-candidate demotion (`syllable_helpcode_order.rs`).

## Interface
- [fuzzy_lattice.rs:has_whole_word] `pub(super) fn has_whole_word(database: &PinyinDatabase, segments: &[String], options: FuzzyPinyinOptions) -> bool`
- [fuzzy_lattice.rs:lookup] `pub(super) fn lookup(database: &PinyinDatabase, span: &[String], row_limit: usize, options: FuzzyPinyinOptions) -> Vec<DictRow>`
- [fuzzy_lattice.rs:follows_typed_reading] `pub(super) fn follows_typed_reading(key: &str, segments: &[String]) -> bool`
- [mixed_initials.rs:has_mixed_initials] `pub(super) fn has_mixed_initials(segments: &[String]) -> bool`
- [short_words.rs:ShuangpinDictionary::merge_short_touch_words] `pub(in crate::shuangpin) fn merge_short_touch_words(&mut self, candidates: &mut Vec<WordItem>, request: &QueryRequest)` on `ShuangpinDictionary`
- [syllable_helpcode_order.rs:filter_and_demote] `pub(super) fn filter_and_demote(candidates: &mut Vec<WordItem>, helpcodes: &[SyllableHelpcode], keymap: &HelpcodeKeymap)`

## Invariants
- [fuzzy_lattice.rs:has_whole_word] Checks up to `FUZZY_SEGMENTATION_LIMIT` fuzzy segmentations and returns true if any has at least 1 row in `PinyinDatabase::query_lattice_span`.
- [fuzzy_lattice.rs:lookup] Queries literal `span` first, generates up to `SPAN_READING_LIMIT` (8) fuzzy segmentations, skips variants with zero syllable changes under `canonical_lattice_syllable` comparison, deducts `weight / 10 + i64::from(weight % 10 != 0)` from `row.weight.max(0)` per changed syllable, sorts descending by `weight`, and truncates to `row_limit`.
- [fuzzy_lattice.rs:follows_typed_reading] Requires `key.split('\'')` and `segments` to match element-by-element after `canonical_lattice_syllable` normalization.
- [mixed_initials.rs:has_mixed_initials] Returns true only when `segments.len() >= 2`, at least one segment is not `is_intact`, and every segment is either `is_intact` or both `is_prefix` and equal to `extract_initial_token(part)`.
- [short_words.rs:ShuangpinDictionary::merge_short_touch_words] Aborts unless `request.valid`, `raw_input.len()` is 2 or 4 with all bytes ASCII lowercase or `';'`, `raw_input_with_cases == raw_input`, `end_helpcodes` and `syllable_helpcodes` are empty, `key_touches.len() == raw_input.len()` with no `None` values, `candidates` is non-empty, `key_geometry` is `Some`, and `self.autocorrect_types & SHUANGPIN_TYPO_TYPES != 0`.
- [short_words.rs:ShuangpinDictionary::merge_short_touch_words] Generates at most single-position syllable substitutions over 2-byte chunks where remaining literal syllables are non-empty, filters by `variant.penalty <= tuning.show_penalty`, deduplicates keys by minimum penalty, sorts ascending by `(penalty, key)`, and caps planned keys at `TYPO_KEY_BUDGET`.
- [short_words.rs:ShuangpinDictionary::merge_short_touch_words] Scores rows as `rank = (row.weight.max(1) as f64).ln() - penalty`, rejects candidates when `rank < literal_best - tuning.show_margin` (for dictionary literal hits without `corrected_from`) or when `candidates` already contains the word at index 0 or with `coverage >= raw.len()`, preserves index 0 during insertion, places corrected words ahead of shorter prefixes and lower-scored dictionary entries, and inserts at most `TYPO_ROWS_PER_KEY` rows.
- [syllable_helpcode_order.rs:filter_and_demote] Returns immediately if `helpcodes` is empty; retains non-pinyin items unconditionally and pinyin items matching `satisfies_syllable_helpcodes`.
- [syllable_helpcode_order.rs:filter_and_demote] Defines `constrained` as pinyin items with `code.syllable < item.word.chars().count()` for any helpcode; if original `candidates[0]` was constrained and satisfied helpcodes, rotates `candidates[..=last]` (up to the last remaining constrained item) left by 1 so the former top hit is demoted behind other constrained hits while unconstrained prefixes stay trailing.

## Side Effects
- [fuzzy_lattice.rs:has_whole_word] Issues read queries to `PinyinDatabase::query_lattice_span`.
- [fuzzy_lattice.rs:lookup] Issues read queries to `PinyinDatabase::query_lattice_span` for the literal span and changed fuzzy variants.
- [short_words.rs:ShuangpinDictionary::merge_short_touch_words] Queries `self.database.query_exact_keys_per_key` for uncached keys, populates `self.typo_span_cache` with fetched rows (including empty results), and mutates `candidates` in place with `WordItem` entries marked `corrected_from = raw` and `touch_supported = true`.
- [syllable_helpcode_order.rs:filter_and_demote] Mutates `candidates` in place via `retain` and slice `rotate_left(1)`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
