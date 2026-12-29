# zhuyin

## Overview
The `zhuyin` module groups `ZhuyinScheme`, `PendingSyllable`, keyboard/keypad mappings (`layout`, `nine_key`), and Viterbi conversion (`conversion`) to support Dachen bopomofo and nine-key numeric input over a shared `LanguageDictionary` without user learning. `PendingSyllable` normalizes untoned three-slot keystrokes (`initial`, `medial`, `rime`) into canonical order and formats toned lookup strings for `msime-zhuyin.db`, while `layout` and `nine_key` map the 37 Bopomofo symbols, tone keys, punctuation, and digit-indexed syllable prefixes. Using those primitives, `ZhuyinScheme` manages pending keystrokes, `MAX_SYLLABLES` overflow shifting, candidate listing and pinning, nine-key disambiguation, and reading locks, delegating full-sentence decoding to a Viterbi pass that prioritizes squared span lengths, preserves pinned spans, and exposes preedit and `QueryRequest` state to the session layer.

## Interface
- [mod.rs:zhuyin] Exports public submodules `conversion`, `layout`, `nine_key`, `scheme`, and `syllable` (plus `#[cfg(test)] mod shipped_dictionary_tests`).
- [conversion.rs:MAX_SYLLABLES] Public constant `usize = 20` bounding standard composition length.
- [conversion.rs:Span] Public struct with fields `start`, `end`, `key`, `text` and methods `len`, `is_empty`, `overlaps`.
- [conversion.rs:convert] Public function converting `count` syllables with `pins: &[Span]`, `best: FnMut(usize, usize) -> Result<Option<(String, LanguageEntry)>>`, and `fallback: FnMut(usize) -> String` into `Result<Vec<Span>>`.
- [conversion.rs:Lookup] Crate-visible enum (`Missing`, `Rejected`, `Found(String, LanguageEntry)`) and crate-visible function [conversion.rs:convert_filtered] supporting borrowed weight pruning via `can_improve`.
- [layout.rs:Kind] Public enum (`Initial`, `Medial`, `Rime`) classifying Bopomofo syllable slots.
- [layout.rs:DACHEN] Public constant `[(u8, char, Kind); 37]` alongside `DACHEN_SYMBOLS`, `TONE_KEYS` (`*b" 6347"`), `TONE_MARKS` (`["", "ˊ", "ˇ", "ˋ", "˙"]`), `IDLE_SYMBOLS`, and `SHIFT_PUNCTUATION` (`[(u8, char); 8]`).
- [layout.rs:symbol] Public function mapping an ASCII key byte to `Option<(char, Kind)>`; [layout.rs:tone_mark] maps tone keys to `Option<&'static str>`.
- [nine_key.rs:KEYPAD] Public constant `[(u8, &str); 10]` alongside `TONE_KEYS` (`*b"zxcvb"`), `MAX_DIGITS` (`3`), `IDLE_SYMBOLS`, `SYMBOLS`, and `LIST_OPEN_SYMBOLS`.
- [nine_key.rs:digit] Public function finding the keypad digit byte for a Bopomofo `char`; [nine_key.rs:tone_mark] maps `b' '` and `TONE_KEYS` to `Option<&'static str>`.
- [nine_key.rs:NineKeyIndex] Public struct with `new(Vec<String>) -> Self`, `readings(&self, digits: &[u8], mark: &str) -> Option<Arc<[String]>>`, and `accepts(&self, digits: &[u8]) -> bool`.
- [scheme.rs:LIST_OPEN_SYMBOLS] pub const LIST_OPEN_SYMBOLS: &str = "0,./;-" — non-letter phonetic keys claimed by the Dachen editor while the candidate list is open.
- [scheme.rs:ZhuyinKey] pub enum ZhuyinKey { Char(u8), OpenList, Enter, Escape, Backspace } — key events consumed by ZhuyinScheme::handle_key.
- [scheme.rs:ListCandidate] pub struct ListCandidate { pub text: String, pub start: usize, pub key: String } — candidate list row representing a suffix span starting at syllable index `start`.
- [scheme.rs:ZhuyinScheme] pub struct ZhuyinScheme — stateful Zhuyin editor supporting Dachen and nine-key modes, candidate pinning, spelling disambiguation, and query-request construction.
- [scheme.rs:ZhuyinScheme::new] pub fn new(dictionary: LanguageDictionary) -> Self; [scheme.rs:ZhuyinScheme::into_dictionary] pub fn into_dictionary(self) -> LanguageDictionary — lifecycle and ownership transfer of the underlying dictionary.
- [scheme.rs:ZhuyinScheme::set_nine_key] pub fn set_nine_key(&mut self, enabled: bool); [scheme.rs:ZhuyinScheme::nine_key] pub fn nine_key(&self) -> bool; [scheme.rs:ZhuyinScheme::reset] pub fn reset(&mut self); [scheme.rs:ZhuyinScheme::is_composing] pub fn is_composing(&self) -> bool — mode switching and composition state control.
- [scheme.rs:ZhuyinScheme::handle_key] pub fn handle_key(&mut self, key: ZhuyinKey) -> Result<bool>; [scheme.rs:ZhuyinScheme::select] pub fn select(&mut self, index: usize) -> Result<bool>; [scheme.rs:ZhuyinScheme::choose_spelling] pub fn choose_spelling(&mut self, index: usize) -> Result<bool> — key processing, candidate span pinning, and nine-key reading pinning.
- [scheme.rs:ZhuyinScheme::take_text] pub fn take_text(&mut self) -> String; [scheme.rs:ZhuyinScheme::take_committed] pub fn take_committed(&mut self) -> String; [scheme.rs:ZhuyinScheme::converted_text] pub fn converted_text(&self) -> String — committed and converted text extraction.
- [scheme.rs:ZhuyinScheme::editing_text] pub fn editing_text(&self) -> String; [scheme.rs:ZhuyinScheme::reading] pub fn reading(&self) -> String; [scheme.rs:ZhuyinScheme::preedit] pub fn preedit(&self) -> String; [scheme.rs:ZhuyinScheme::build_request] pub fn build_request(&self) -> QueryRequest; [scheme.rs:ZhuyinScheme::build_request_into] pub fn build_request_into(&self, request: &mut QueryRequest) — composition display strings and QueryRequest population.
- [scheme.rs:ZhuyinScheme::list_open] pub fn list_open(&self) -> bool; [scheme.rs:ZhuyinScheme::candidates] pub fn candidates(&self) -> &[ListCandidate]; [scheme.rs:ZhuyinScheme::spellings] pub fn spellings(&self) -> &[String]; [scheme.rs:ZhuyinScheme::spelling_symbols] pub fn spelling_symbols(&self) -> &'static str — candidate list, nine-key spelling choices, and active symbol set queries.
- [syllable.rs:PendingSyllable] Public `Copy` struct with public fields `initial: Option<char>`, `medial: Option<char>`, `rime: Option<char>` representing an untoned bopomofo syllable.
- [syllable.rs:PendingSyllable::is_empty] Returns `true` when all three slots (`initial`, `medial`, `rime`) are `None`.
- [syllable.rs:PendingSyllable::insert] Places `symbol: char` into the slot selected by `kind: layout::Kind`, overwriting any prior symbol in that slot.
- [syllable.rs:PendingSyllable::pop] Removes the last filled slot in reverse syllable order (`Rime`, `Medial`, `Initial`) and returns whether a symbol was removed.
- [syllable.rs:PendingSyllable::clear] Resets `self` to `PendingSyllable::default()` (all slots `None`).
- [syllable.rs:PendingSyllable::bopomofo] Returns a `String` of filled symbols concatenated in `[initial, medial, rime]` order.
- [syllable.rs:PendingSyllable::keys] Returns a `String` of Dachen ASCII keys corresponding to filled slots in syllable order.
- [syllable.rs:PendingSyllable::append_keys] Crate-module (`pub(super)`) helper appending Dachen keys in syllable order to a caller-provided `&mut String`.
- [syllable.rs:PendingSyllable::toned] Returns `Option<String>` appending `mark: &str` after filled symbols, or `None` if `is_empty()`.

## Invariants
- [conversion.rs:Score::add] Path scoring orders `length` (sum of `span_len * span_len`) ahead of saturating summed `weight`, and [conversion.rs:consider_span] uses strict `>` so equal-score paths retain the earlier arrival.
- [conversion.rs:convert_filtered] Pinned spans in `pins` are applied verbatim at `pin.start`, `pin.overlaps(start, end)` prevents dictionary spans from crossing pins, and backtracking expects every position up to `count` to be reachable.
- [conversion.rs:Lookup] `Lookup::Rejected` entries suppress single-syllable `fallback` generation, whereas `Lookup::Missing` at `end == start + 1` falls back to `fallback(start)`.
- [conversion.rs:convert_filtered] Path storage stays stack-allocated (`[const { None }; MAX_SYLLABLES + 1]`) when `count <= MAX_SYLLABLES` and uses a heap `Vec` only above `MAX_SYLLABLES`.
- [layout.rs:TONE_KEYS] Index positions in `TONE_KEYS` (`*b" 6347"`) and [nine_key.rs:TONE_KEYS] (`*b"zxcvb"`) align index-for-index with [layout.rs:TONE_MARKS] (`["", "ˊ", "ˇ", "ˋ", "˙"]`), with [nine_key.rs:tone_mark] also mapping `b' '` to `TONE_MARKS[0]`.
- [nine_key.rs:NineKeyIndex::new] Ignores syllables containing characters not mapped by `digit`, empty digit sequences, or sequences exceeding `MAX_DIGITS` (3), and sorts/deduplicates each group's readings.
- [nine_key.rs:NineKeyIndex::readings] Rejects non-UTF-8 `digits` or concatenated `digits` + `mark` keys exceeding stack buffer capacity `MAX_DIGITS + char::MAX.len_utf8()` by returning `None`.
- [scheme.rs:ZhuyinScheme::handle_char] Dachen syllable completion only accepts toned syllables present in LanguageDictionary::has_syllable; invalid syllables remain pending, and Shift punctuation commits converted text plus the mark.
- [scheme.rs:ZhuyinScheme::handle_nine_key_char] Nine-key mode caps pending digits at nine_key::MAX_DIGITS, appends a digit only if NineKeyIndex::accepts returns true, and completes a syllable only when a tone mark yields readings from NineKeyIndex::readings.
- [scheme.rs:ZhuyinScheme::shift_leftmost_word] Both Dachen and nine-key syllable insertion enforce MAX_SYLLABLES by committing the first converted span into `committed`, draining its syllables, clearing `best` cache, and rebasing remaining `pins`.
- [scheme.rs:ZhuyinScheme::select] Candidate `pins` remain non-overlapping and sorted by `start`; selecting row `index` removes overlapping pins, inserts a pin over `[candidate.start, syllables.len())`, closes the list, and triggers reconversion without committing text.
- [scheme.rs:ZhuyinScheme::open_list] Open-list rows are ordered by suffix start `0..count` (longest span first), deduplicated per span by `entry.text` keeping the heaviest entry via `deduplicate_reading_entries`, and `list_open` stays false if empty.
- [scheme.rs:clears_ambiguous_word_floor] Multi-syllable conversion entries spanning any originally ambiguous position (`readings.len() > 1` prior to `locked` pins) are filtered out unless `entry.weight * AMBIGUOUS_WORD_FLOOR >= weakest` single-character weight (`AMBIGUOUS_WORD_FLOOR = 1000`); single syllables and Dachen spans are unfiltered.
- [scheme.rs:ZhuyinScheme::refresh_spelling_choices] Nine-key `spelling_target` is the first unlocked, non-pinned syllable with `readings.len() > 1`; `spellings()` is empty in Dachen mode or while `list_open` is true, and ranks the active conversion reading first followed by descending single-character weight then lexicographical order.
- [scheme.rs:ZhuyinScheme::set_nine_key] Toggling nine-key mode clears the active composition without altering `committed`, whereas `reset` clears both composition and `committed` without changing `nine_key`.
- [scheme.rs:ZhuyinScheme::build_request_into] Populated QueryRequest always sets `scheme = SchemeType::Zhuyin`, `korean_hanja = false`, empty `segmentation`, `raw_input` from `editing_text_into`, `normalized_segmentation` from `reading_into`, and `valid = is_composing()`.
- [syllable.rs:PendingSyllable::insert] Slot uniqueness invariant: each `layout::Kind` (`Initial`, `Medial`, `Rime`) maps to a single `Option<char>` field via `slot`, so inserting a symbol of an occupied kind replaces the previous symbol.
- [syllable.rs:PendingSyllable::symbols] Canonical ordering invariant: `bopomofo`, `keys`, `append_keys`, and `toned` emit symbols/keys in fixed `[initial, medial, rime]` order regardless of insertion order.
- [syllable.rs:PendingSyllable::pop] Reverse-deletion ordering invariant: `pop` clears at most one filled slot per call in `[Kind::Rime, Kind::Medial, Kind::Initial]` order.
- [syllable.rs:PendingSyllable::toned] Non-empty syllable invariant: `toned` returns `None` when `is_empty()` is true, preventing standalone tone marks from forming a syllable, and preallocates exact UTF-8 byte capacity (`symbols` byte sum + `mark.len()`).
- [syllable.rs:PendingSyllable::append_keys] Key lookup behavior: symbols are reverse-looked up in `layout::DACHEN`; any symbol absent from `layout::DACHEN` is skipped.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
