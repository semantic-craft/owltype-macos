# wubi

## Overview
This module provides the Wubi input layer in `msime-engine`, combining keystroke composition, read-only SQLite candidate retrieval, and coding utilities across Wubi 86, 98, and New-Century (`wubixsj`) tables. `scheme.rs` (`WubiScheme`) normalizes ASCII input and enforces length and mode rules across 26-key Wubi, mixed-pinyin fallback, `z`-prefix pinyin lookup, `z`-wildcard queries, and 14-key grid input to construct `QueryRequest` values. `provider.rs` executes read-only SQLite candidate queries—supporting prefix scans, `z`-wildcard GLOB matching, 14-key grid expansion ranked by pinyin dictionary frequency, and bounded LRU-cached reverse code lookups. Supporting utilities handle module exports, multi-character Wubi phrase code construction for user-phrase learning and supplementary tables, 14-key touch layout matching, pinyin-corpus word frequency scoring, and settings-page reverse code inspection.

## Interface
- [mod.rs:code], [mod.rs:frequency], [mod.rs:grid], [mod.rs:lookup], [mod.rs:provider], [mod.rs:scheme]: Public submodules exported by the wubi module root.
- [code.rs:phrase_code]: `pub fn phrase_code(word: &str, prefix: impl FnMut(char, usize) -> Option<String>) -> Option<Result<String, char>>` computes 4-letter Wubi phrase codes from per-character longest-code prefixes.
- [frequency.rs:WubiFrequency]: `pub struct WubiFrequency` with `WubiFrequency::new(&Path) -> Self`, `WubiFrequency::reset_cache(&mut self)`, and `WubiFrequency::weight(&mut self, &str) -> i64` for cross-code word frequency lookup against a pinyin SQLite DB.
- [grid.rs:representative], [grid.rs:representative_of], [grid.rs:letters], [grid.rs:code_matches], [grid.rs:expand_into]: 14-key Wubi grid mapping, prefix matching, and Cartesian-product code expansion functions built over `crate::nine_key::KeyGrid::FourteenKey`.
- [lookup.rs:MAX_LOOKUP_CHARACTERS], [lookup.rs:MAX_LOOKUP_PHRASE_CHARACTERS]: Constants capping distinct Han character lookup (64) and whole-phrase lookup (16).
- [lookup.rs:WubiTextCodes], [lookup.rs:WubiCodeLookup]: Result structs holding `wubi86`, `wubi98`, and `wubixsj` code lists for a phrase and deduplicated characters plus truncation status.
- [lookup.rs:lookup_codes]: `pub fn lookup_codes(database: &Path, text: &str) -> WubiCodeLookup` queries `wubi86`, `wubi98`, and `wubixsj` tables in a Wubi SQLite database.
- [provider.rs:WubiProvider] Candidate query and reverse-lookup provider with `with_pinyin_dictionary(&Path, &Path)`, `set_profile(WubiProfileKind)`, `query(&QueryRequest) -> Vec<WordItem>`, `reset_cache()`, and `reverse_code_into(&str, &mut String) -> bool`.
- [provider.rs:needs_reverse_indexes] `pub(crate) fn needs_reverse_indexes(&Connection) -> rusqlite::Result<bool>` checking `sqlite_master` for missing `idx_wubi*_value` indexes.
- [provider.rs:ensure_reverse_indexes] `pub(crate) fn ensure_reverse_indexes(&Connection) -> rusqlite::Result<()>` creating missing value indexes on present `wubi86`/`wubi98`/`wubixsj` tables.
- [provider.rs:open_read_only] `pub(crate) fn open_read_only(&Path) -> Option<Connection>` opening a SQLite database read-only without following symlinks and applying `BUSY_TIMEOUT`.
- [scheme.rs:MAX_CODE_LENGTH] `pub const MAX_CODE_LENGTH: usize = 4` (standard Wubi code cap).
- [scheme.rs:MAX_MIXED_CODE_LENGTH] `pub const MAX_MIXED_CODE_LENGTH: usize = 32` (extended mixed-pinyin / `z`-lookup cap).
- [scheme.rs:PINYIN_LOOKUP_PREFIX] `pub const PINYIN_LOOKUP_PREFIX: u8 = b'z'` (leading key enabling temporary pinyin lookup).
- [scheme.rs:WubiScheme] Input composition state machine with `new()`, `reset()`, `handle_key(SchemeKey) -> bool`, `handle_grid_key(u8) -> bool`, `grid_composing() -> bool`, `set_raw_input(&str)`, `preedit() -> String`, `build_request() -> QueryRequest`, and `build_request_into(&mut QueryRequest)`.
- [scheme.rs:WubiScheme] Mode flags and predicates: `has_complete_code()`, `set_mixed_pinyin_allowed(bool)`, `set_z_wildcard(bool)`, `set_pinyin_lookup_allowed(bool)`, `in_pinyin_lookup()`, `wildcard_query()`, `set_extended_length_allowed(bool)`, and `extended_length_allowed()`.

## Invariants
- [code.rs:phrase_code]: Returns `None` for 0- or 1-char inputs; slices 2-char words as (2,2), 3-char words as (1,1,2), and >=4-char words as (1,1,1,last:1), returning `Some(Err(ch))` if `prefix` returns `None`, wrong byte length, or non-ASCII-lowercase bytes.
- [frequency.rs:open]: Rejects empty paths, resolves via `crate::paths::sqlite_read_only_path_no_follow`, and opens SQLite with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_NO_MUTEX` and `crate::dictionary::pinyin::BUSY_TIMEOUT`.
- [frequency.rs:WubiFrequency::load_characters], [frequency.rs:character_table]: Recovers poisoned `CHARACTER_TABLES` mutexes via `PoisonError::into_inner` and only caches the scanned `CharacterTable` in the 4-entry LRU if no `DatabaseBusy` or `DatabaseLocked` SQLite error occurred across `tbl_1_a`..`tbl_1_z`.
- [frequency.rs:WubiFrequency::weight], [frequency.rs:WubiFrequency::phrase_weight]: Returns `0` for empty strings, unknown characters, missing DB/tables, or phrases > `MAX_PHRASE_CHARACTERS` (7); caps multi-pronunciation jianpin combinations per phrase at `MAX_INITIAL_COMBINATIONS` (16).
- [grid.rs:representative], [grid.rs:representative_of], [grid.rs:letters]: Maps 14-key group `b'z'` (ZX) to representative `b'x'` (`"x"` only) and returns `None` for `b'z'` in `representative_of` and non-group-representative or uppercase bytes in `representative`.
- [grid.rs:code_matches], [grid.rs:expand_into]: `code_matches` requires `code.len() >= representatives.len()`; `expand_into` clears `expansions` before writing, empties and returns early on any invalid group byte, and sorts expansions with `sort_unstable()`.
- [lookup.rs:lookup_codes], [lookup.rs:distinct_han_characters], [lookup.rs:table_codes]: Deduplicates at most `MAX_LOOKUP_CHARACTERS` (64) `is_han` chars using a fixed stack buffer, emits `phrase` only when trimmed input has `2..=16` all-Han chars and >=1 non-empty table result, and caps SQL results at `MAX_CODES_PER_TABLE` (8) ordered by `length("key") ASC, max("weight") DESC, "key" ASC`.
- [provider.rs:WubiProvider::query] Returns empty `Vec` immediately unless `request.valid && request.scheme == SchemeType::Wubi && !request.normalized_input.is_empty()`, and resets `self.connection` to `None` on any SQLite error so the next query retries.
- [provider.rs:collect_rows] Skips rows whose `key` or `value` column is not `ValueRef::Text`, defaults non-integer/non-real weights to `0`, tags items with `CandidateSource::Database` and `SchemeType::Wubi`, and keeps results capped at `QUERY_LIMIT` (`50`) without word deduplication.
- [provider.rs:query_rows] Bounds prefix range scans via `prefix_upper_bound_into` (incrementing the final `char`) and orders exact code matches (`key = ?1`) ahead of longer prefix matches, then `weight DESC, key ASC, rowid ASC`.
- [provider.rs:wildcard_pattern_into] Translates `'z'` to `'?'`, escapes GLOB metacharacters (`*`, `?`, `[`, `]`) as bracket literals, and appends `'*'` so host-edited characters are matched literally.
- [provider.rs:query_grid_rows] Places exact expanded-code matches ahead of longer completions, propagating each code's suffix-maximum `WubiFrequency::weight` backward so cross-code ranking uses word frequency while preserving in-code table order.
- [provider.rs:open_read_only] Rejects empty `Path` values (preventing SQLite temporary DB creation) and requires `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_NO_MUTEX`.
- [scheme.rs:WubiScheme::handle_grid_key] Rejects 14-key group input if the representative is invalid in `grid::letters`, if non-grid composition is active (`!raw.is_empty() && !grid`), or if `raw.len() >= MAX_CODE_LENGTH`; `handle_key` rejects `SchemeKey::Letter` while `grid_composing()` is true and clears `grid` when backspace empties `raw` or `set_raw_input` is called.
- [scheme.rs:WubiScheme::handle_key] Lowercases ASCII letters, accepts `'z'` only via leading `pinyin_lookup_allowed`, `mixed_pinyin_allowed`, or `z_wildcard`, rejects all non-letter keys except `Backspace`, and enforces `MAX_CODE_LENGTH` (4) or `MAX_MIXED_CODE_LENGTH` (32) when `extended_length_allowed` or `in_pinyin_lookup()` holds.
- [scheme.rs:WubiScheme::has_complete_code] Evaluates to `true` only when `raw.len() == MAX_CODE_LENGTH` and `!in_pinyin_lookup()`.

## Side Effects
- [frequency.rs:CHARACTER_TABLES], [frequency.rs:WubiFrequency::load_characters]: Initializes and locks a process-global `OnceLock<Mutex<LruCache<PathBuf, Arc<CharacterTable>>>>` (capacity 4) to read and insert cached character tables keyed by database path.
- [frequency.rs:open], [frequency.rs:character_table], [frequency.rs:WubiFrequency::phrase_weight]: Performs read-only SQLite file I/O and `SELECT` queries against `tbl_1_a`..`tbl_1_z` and `tbl_<len>_<initial>` on `pinyin_db`, and mutates `WubiFrequency` instance caches (`connection`, `characters`, `phrases` LRU capacity 4096, `jianpin`, `sql`).
- [lookup.rs:lookup_codes], [lookup.rs:table_codes]: Opens `database` read-only via `super::provider::open_read_only` and executes read-only `SELECT` queries against `wubi86`, `wubi98`, and `wubixsj` tables.
- [provider.rs:open_read_only] Resolves `main_db` via `crate::paths::sqlite_read_only_path_no_follow`, opens a read-only SQLite connection (`SQLITE_OPEN_NOFOLLOW`), and sets `BUSY_TIMEOUT`.
- [provider.rs:WubiProvider::query] Lazily opens and caches `self.connection`, drops `self.connection` on query error, reads `wubi86`/`wubi98`/`wubixsj` tables, and queries `WubiFrequency` (reading `pinyin_db`) during grid lookups.
- [provider.rs:WubiProvider::reverse_code_ref] Lazily opens `self.connection`, executes reverse SQL queries against `main_db`, and inserts results into the bounded `reverse_cache` (`LruCache`, capacity 1024).
- [provider.rs:WubiProvider::reset_cache] Drops the cached SQLite connection, clears `reverse_cache`, and calls `WubiFrequency::reset_cache()`.
- [provider.rs:WubiProvider::set_profile] Clears `reverse_cache` when switching `WubiProfileKind`.
- [provider.rs:ensure_reverse_indexes] Mutates the SQLite schema on `connection` via `execute_batch("CREATE INDEX IF NOT EXISTS ...")` for any existing `wubi86`/`wubi98`/`wubixsj` table missing its `value` index (`scheme.rs` has no disk, DB, network, or global side effects).

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
