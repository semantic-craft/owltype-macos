# learning_sync

## Overview
The `learning_sync` module implements convergent, order-independent synchronization of learned user-dictionary state—specifically weight adjustments, deletions, pinned candidates, and fixed candidate positions—between local SQLite journals and a deterministic NDJSON wire stream. It defines conflict-resolution rules and lossless state representation in `records.rs`, bounded streaming serialization/parsing in `stream.rs`, SQLite journal export/merge in `database.rs`, and local cross-generation state migration in `carry.rs`.

## Interface
- [records.rs:MAX_LEARNING_SYNC_TIMESTAMP] pub const MAX_LEARNING_SYNC_TIMESTAMP: u64 = 1 << 40; [records.rs:MAX_LEARNING_SYNC_WEIGHT] pub const MAX_LEARNING_SYNC_WEIGHT: u64 = i64::MAX as u64.
- [records.rs:LearningSyncRecord] pub enum LearningSyncRecord (serde tag="type", snake_case) with variants Weight, Delete, Pin, Position, and pub fn updated_at(&self) -> u64.
- [records.rs:LearningSyncState] pub struct LearningSyncState with methods insert, combine, records, observed_max, after_reset_floor, and position_projection.
- [stream.rs:MAX_LEARNING_SYNC_RECORDS] pub const MAX_LEARNING_SYNC_RECORDS: usize = 500_000.
- [stream.rs:LearningSyncReadError] pub enum LearningSyncReadError { Invalid, UnsupportedVersion, TooLarge, Io }.
- [stream.rs:LearningSyncRead] pub struct LearningSyncRead { content_id, state, skipped, observed_max }.
- [stream.rs:read_learning_sync] pub fn read_learning_sync(reader: impl BufRead) -> Result<LearningSyncRead, LearningSyncReadError>.
- [stream.rs:write_learning_sync] pub fn write_learning_sync(state: &LearningSyncState, content_id: &str, writer: impl Write) -> Result<(), LearningSyncReadError>.
- [stream.rs:write_selected_learning_sync] pub fn write_selected_learning_sync(state: &LearningSyncState, content_id: &str, retain: impl FnMut(&LearningSyncRecord) -> bool, writer: impl Write) -> Result<(), LearningSyncReadError>.
- [database.rs:LearningSyncExport] pub struct LearningSyncExport { records, skipped, observed_max }.
- [database.rs:LearningSyncMerge] pub struct LearningSyncMerge { operations, pins, positions, kept, filtered, skipped }.
- [database.rs:stream_learning_sync_state] pub fn stream_learning_sync_state(paths: &RuntimePaths, emit: &mut dyn FnMut(&LearningSyncRecord) -> bool) -> Result<LearningSyncExport>.
- [database.rs:merge_learning_sync_state] pub fn merge_learning_sync_state(paths: &RuntimePaths, main_dictionary: bool, remote: &LearningSyncState, reset_floor: u64) -> Result<LearningSyncMerge>.
- [carry.rs:carry_learning_sync_state] pub fn carry_learning_sync_state(active: &RuntimePaths, staged: &RuntimePaths, main_dictionary: bool) -> Result<usize>.
- Parent module `learning_sync.rs` also re-exports `advance_learning_sync_clock` and `carry_learning_sync_clock` from `super::learning_floor` (documented in [`../README.md`](../README.md)).

## Invariants
- [records.rs:LearningSyncRecord::valid] Requires updated_at in 1..=MAX_LEARNING_SYNC_TIMESTAMP, no '\\0' in strings, non-empty bounds (dictionary<=512, key<=512, value<=4096, context<=1024), display<=4096 (empty allowed), Weight::weight<=MAX_LEARNING_SYNC_WEIGHT, and Position::position in 1..=5.
- [records.rs:LearningSyncRecord::supported] Restricts Weight and Delete records to "pinyin", "wubi", "wubi98", "quick", or "english"; Pin and Position are always supported.
- [records.rs:LearningSyncRecord::priority] Orders same-identity records by updated_at, breaking ties via Delete > Weight, higher (weight, display), greater Pin::value, and smaller Position::position.
- [records.rs:LearningSyncState] Identity BTreeMap orders Operation < Pin < Position; insert rejects invalid/unsupported records without mutation, and insert/combine overwrite only when record.priority(local).is_gt(), preserving slot losers.
- [records.rs:LearningSyncState::after_reset_floor] Retains only records with updated_at() > reset_floor; [records.rs:LearningSyncState::position_projection] selects per-(context, position) slot winner by max (updated_at, Reverse((key, value))).
- [stream.rs:read_learning_sync] Caps input at MAX_PLAINTEXT_BYTES (128 MiB) and non-footer records at MAX_LEARNING_SYNC_RECORDS (500,000), requires header (format="msime-learning-sync", version==1, non-empty content_id<=512 without '\\0') and matching trailing footer with no extra data; unknown types or unsupported dictionaries increment skipped while still updating observed_max for valid records.
- [stream.rs:write_selected_learning_sync] Validates content_id (1..=512 bytes, no '\\0'), rejects > MAX_LEARNING_SYNC_RECORDS or > MAX_PLAINTEXT_BYTES before calling write_all, and invokes retain once per record.
- [database.rs:stream_learning_sync_state] Validates paths, opens USER_JOURNAL strictly read-only with PRAGMA query_only=ON in a Deferred transaction, validates row text/timestamps/slots/weights, skips unsupported dictionaries and zero-weight "pinyin" records, aborts on false from emit, and collapses errors to EngineError::failed("Invalid learning sync state").
- [database.rs:merge_learning_sync_state] Validates paths and reset_floor <= MAX_LEARNING_SYNC_TIMESTAMP, short-circuits when all remote records have updated_at() <= reset_floor, and [database.rs:merge] executes in an Immediate transaction protecting user_inserted != 0 rows and local records where !incoming.priority(&local).is_gt().
- [database.rs:merge] Skips non-English records when !main_dictionary and zero-weight Pinyin upserts, treats missing target tables from state::apply_entry as skipped rather than fatal, and re-projects position_state and pin_state before committing.
- [carry.rs:carry_learning_sync_state] Validates active and staged RuntimePaths and completes all source reads from active before opening any write transaction on staged; uses INSERT OR IGNORE so existing staged position/pin state records win.

## Side Effects
- [stream.rs:read_learning_sync] Reads NDJSON bytes from the provided BufRead stream; [stream.rs:write_selected_learning_sync] and [stream.rs:write_learning_sync] write the buffered NDJSON stream via writer.write_all.
- [database.rs:stream_learning_sync_state] Opens paths.user(assets::USER_JOURNAL) read-only via journal::open_database and runs SQLite SELECT queries across user_dictionary_operations, pinned_candidates/pinned_candidate_state, and fixed_candidate_positions/fixed_candidate_position_state.
- [database.rs:merge] Flushes n-gram journal state (ngram_store::flush_journal), opens a writable SQLite connection via personal::open_edit_connection, mutates personal dictionary tables (state::apply_entry), personal_journal.{user_dictionary_operations, pinned_candidate_state, fixed_candidate_position_state, pinned_candidates}, personal n-gram tables (ngram_store::delete_personal_ngram_word), and projected display tables (position_state, pin_state), commits the transaction, and calls ngram_store::forget_journal_rows on disk.
- [carry.rs:carry_learning_sync_state] Reads active.user(assets::USER_JOURNAL) (learning_floor::read_path and stream_learning_sync_state), copies filtered dictionary rows to staged (state::carry_dictionary_rows_filtered), opens a writable SQLite connection on staged (personal::open_edit_connection), advances learning_floor, seeds display tables, inserts into personal_journal.{fixed_candidate_position_state, pinned_candidate_state}, updates projected pin/position display tables, and commits the transaction.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
