# english

## Overview
This directory implements mobile English whole-word typo correction / unspaced word segmentation and nine-key priority-slot gating for English dictionary candidates. `correction.rs` provides a bounded, read-only SQLite/prefix-backed DP spell-corrector and candidate-bar merger over `EnglishDictionary`, while `priority_slot.rs` filters out rare, uncounted, or offensive English entries from occupying top mixed-mode candidate positions unless matched in the user dictionary journal.

## Interface
- [correction.rs:CorrectionCache] pub(super) struct caching prefix pages (`pages`, FIFO `order`), exact dictionary `words`, and hashed `misses` with `RandomState`.
- [correction.rs:EnglishDictionary::correct_mobile_english] pub(crate) fn returning `Option<String>` with a single different correction or space-separated segmentation for mobile ASCII English input.
- [correction.rs:EnglishDictionary::mobile_english_display] pub(crate) fn returning `(Vec<String>, bool)` merging `raw` with either one correction (`true`) or prefix completions (`false`) up to `limit`.
- [correction.rs:EnglishDictionary::mobile_english_is_word] private helper checking if `raw` is a protected abbreviation, exact canonical form, or exact dictionary word.
- [correction.rs:EnglishDictionary::exact_correction_word] private helper querying `english_words` for exact `word` matches with bounded `words`/`misses` caching.
- [correction.rs:EnglishDictionary::correction_page] private helper fetching up to `PREFIX_ROWS` prefix entries via `query_prefix` with bounded FIFO page caching.
- [correction.rs:EnglishDictionary::correction_matches] private helper matching filtered `correction_page` entries against `remaining` using `edit_matches`.
- [correction.rs:Path] private DP state (`text`, `edits`, `words`, `cost`) with deterministic comparator [correction.rs:Path::better_than].
- [correction.rs:Choice] & [correction.rs:Lexeme] private structs representing DP step candidates and cached dictionary lexemes.
- [correction.rs:edit_matches] private bounded Levenshtein/Damerau DP matcher supporting QWERTY neighbor substitutions, length-gated vowel swaps, transpositions, insertions, and deletions.
- [correction.rs:standard_prefixes] & [correction.rs:alternate_prefixes] private prefix-page generators for first-two-key errors (transpositions, omissions, neighbor substitutions, extra key).
- [correction.rs:canonical], [correction.rs:protected], [correction.rs:valid_display], [correction.rs:correction_target], [correction.rs:split_piece], [correction.rs:neighbors], [correction.rs:vowel] private rule tables and predicates governing contractions, chat slang preservation, target filtering, and QWERTY adjacency.
- [priority_slot.rs:COMMON_ENGLISH_MIN_WEIGHT] pub(crate) const `i64 = 1_602_219` representing the rank-20,000 word count threshold from `google-word-counts.txt`.
- [priority_slot.rs:takes_priority_slot] pub(crate) fn returning `true` when `item.weight >= COMMON_ENGLISH_MIN_WEIGHT` and `!is_offensive_english(&item.word)`.
- [priority_slot.rs:takes_priority_slot_or_own] pub(crate) fn returning `true` when `!is_offensive_english(&item.word)` and either `item.weight >= COMMON_ENGLISH_MIN_WEIGHT` or `own(item)` holds.
- [priority_slot.rs:seat_nine_key_english] pub(crate) fn merging sorted `english` items into nine-key pinyin `candidates`, placing qualifying items in slot 2 and remaining first-page slots, or demoting offensive items off the first page when `candidates` is empty.

## Invariants
- [correction.rs:EnglishDictionary::correct_mobile_english] rejects empty strings, inputs exceeding `MAX_INPUT` (32), inputs with non-ASCII-alphabetic/apostrophe bytes, inputs with uppercase bytes after index 0, `protected` abbreviations, and apostrophe inputs not matching `canonical` case-insensitively.
- [correction.rs:EnglishDictionary::correct_mobile_english] requires `self.ready()` before DB/DP lookup, preserves an uppercase initial byte from `raw`, and returns `None` when the resulting string equals `raw`.
- [correction.rs:EnglishDictionary::correct_mobile_english] bounds DP search to `MAX_WORDS` (6) words and `MAX_EDITS` (2) total edits, invoking `alternate_prefixes` only if `standard_prefixes` yields zero eligible matches.
- [correction.rs:edit_matches] caps per-word edits at 1 (or 2 when `word.len() >= TWO_EDIT_MIN_LENGTH` (7)), enables vowel swaps only when `word.len() >= VOWEL_SWAP_MIN_LENGTH` (5), searches only diagonal band `i ± limit`, and emits only prefixes of `>= 3` bytes with `edits > 0`.
- [correction.rs:correction_target] excludes targets shorter than 3 bytes, requires `weight >= SHORT_TARGET_MIN_WEIGHT` (100_000_000) and all-lowercase `display` for 3-byte targets, enforces `valid_display`, and rejects uppercase bytes after index 0.
- [correction.rs:split_piece] allows `canonical` pieces unconditionally; other multi-word pieces must be lowercase (or `len >= 4` with at most index 0 uppercase) with `weight >= SHORT_SPLIT_MIN_WEIGHT` (25_000_000) for `len <= 3` or `SPLIT_MIN_WEIGHT` (10_000_000) otherwise (single-word whole-input corrections bypass `split_piece`).
- [correction.rs:Path::better_than] breaks ties deterministically by lowest `cost`, then `(edits, words)`, then lexicographically smallest `text`.
- [correction.rs:EnglishDictionary::exact_correction_word] skips words shorter than 2 bytes, stores misses only as `u64` hashes (never raw input text), and clears both `words` and `misses` when `words.len() + misses.len() >= CACHE_WORDS` (4096).
- [correction.rs:EnglishDictionary::correction_page] bounds `pages` and FIFO `order` to `CACHE_PAGES` (128) entries, each capped at `PREFIX_ROWS` (128) rows.
- [correction.rs:EnglishDictionary::mobile_english_display] always places `raw` at index 0, returns immediately if `limit <= 1` or `correct_mobile_english`/`mobile_english_is_word` matches, enforces exact apostrophe prefix matching when `raw.contains('\'')`, and deduplicates completions case-insensitively up to `limit`.
- [priority_slot.rs:takes_priority_slot] & [priority_slot.rs:takes_priority_slot_or_own] never admit `is_offensive_english` words regardless of weight or `own(item)`, and `takes_priority_slot_or_own` evaluates `own(item)` lazily only when non-offensive and below `COMMON_ENGLISH_MIN_WEIGHT`.
- [priority_slot.rs:seat_nine_key_english] invokes `has_english_upsert` only when `candidates` is non-empty and `word.pinyin.len() == typed`; inserts at `slot = candidates.len().min(1)` plus at most `first_page_count.saturating_sub(1).min(first_page_rows.saturating_sub(slot + 1)).min(seated - 1)` extra qualifying items, and appends all remaining English items to the tail.
- [priority_slot.rs:seat_nine_key_english] when `candidates` is empty, calls `keep_off_first_page` with `grid_demotion` using a default `OffensiveWords` (English-only offensive demotion) before placing all English items.

## Side Effects
- [correction.rs:EnglishDictionary::exact_correction_word] executes read-only SQLite `prepare_cached`/`query_row` against `self.connection` (`english_words` table) and mutates `self.correction_cache` via `RefCell::borrow_mut`.
- [correction.rs:EnglishDictionary::correction_page] invokes `self.query_prefix` (read-only dictionary lookup) and mutates `self.correction_cache` via `RefCell::borrow_mut`.
- [correction.rs:EnglishDictionary::mobile_english_display] invokes `self.query_prefix` and delegates to `correct_mobile_english` / `mobile_english_is_word`.
- [priority_slot.rs:seat_nine_key_english] mutates `candidates: &mut Vec<WordItem>` in place and performs read-only user-journal checks via `has_english_upsert(journal, &word.pinyin)` when `candidates` is non-empty and `word.pinyin.len() == typed`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
