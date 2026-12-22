# pinyin

## Overview
These two modules implement specialized read-only query methods on PinyinDatabase for nine-key tail completions and shuangpin lattice span matching. query_grid_tail_completions retrieves weight-ordered prefix-bounded extensions for long complete-pinyin inputs (>= 4 segments), while query_lattice_span_with_mixed_initials resolves mixed full-syllable and single-initial spans using jianpin pre-filtering and exact per-syllable validation.

## Interface
- [nine_key_completions.rs:PinyinDatabase::query_grid_tail_completions] pub(crate) fn query_grid_tail_completions(&self, segments: &[String], key: &str) -> Vec<DictRow>
- [shuangpin_lattice.rs:PinyinDatabase::query_lattice_span_with_mixed_initials] pub(crate) fn query_lattice_span_with_mixed_initials(&self, span: &[String], limit: usize) -> Vec<DictRow>

## Invariants
- [nine_key_completions.rs:GRID_TAIL_COMPLETION_LIMIT] Tail completion query limit constant is fixed at 12 and applied to both SQL LIMIT (via sql_limit) and vector capacity (via query_capacity).
- [nine_key_completions.rs:PinyinDatabase::query_grid_tail_completions] Returns an empty Vec unless segments.len() >= 4, has_only_complete_pinyin_segments(segments) holds, and build_table_name(segments) returns Some(table).
- [nine_key_completions.rs:PinyinDatabase::query_grid_tail_completions] Queries keys strictly within the range key < "key" < key_prefix_upper_bound(key), ordered by "weight" DESC.
- [shuangpin_lattice.rs:PinyinDatabase::query_lattice_span_with_mixed_initials] Delegates to self.query_lattice_span_with_trailing_initial(span, limit) when all parts in span are intact or all leading parts before the last element are intact.
- [shuangpin_lattice.rs:PinyinDatabase::query_lattice_span_with_mixed_initials] Returns an empty Vec when self.connection.is_none(), span.is_empty(), limit == 0, build_table_name(span) is None, or any element in span fails (is_intact(part) || (is_prefix(part) && extract_initial_token(part) == part)).
- [shuangpin_lattice.rs:PinyinDatabase::query_lattice_span_with_mixed_initials] Filters jianpin_sql rows so row.key split by '\'' has the exact syllable count of span, every actual syllable satisfies is_intact, intact span items match canonical_lattice_syllable(expected), initial-prefix span items match extract_initial_token(syllable) == expected, and scanning stops once result.len() >= limit.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
