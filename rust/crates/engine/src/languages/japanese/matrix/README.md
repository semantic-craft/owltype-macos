# matrix

## Overview
This directory holds historical reference implementations and a rejected fixed-array experiment for Japanese romaji-to-kanji lattice search (`search_converted`) used for behavioral and memory/allocation comparisons. Each variant builds a mora-indexed DP lattice over `RomajiConversion` with `MAX_LEMMA_MORA` max lemma span, `UNKNOWN_KANA_COST` single-mora fallbacks, `MAX_NODES_PER_ROW` beam pruning, and pending-kana continuation/prefix fallbacks, differing in row storage (`Vec<Node>` vs `[Node; MAX_NODES_PER_ROW]`), predecessor row lifetime (linear vs rolling ring buffer), and streaming vs `Vec`-returning dictionary lookups.

## Interface
- [vector_row_reference.rs:Row] `pub(super) struct Row` (`#[derive(Default)]`) holding `pub(super) nodes: Vec<Node>` and `pub(super) ranked: bool`.
- [vector_row_reference.rs:Row::new] `pub(super) fn new() -> Self` preallocating `Vec::with_capacity(MAX_NODES_PER_ROW)`.
- [vector_row_reference.rs:Row::extend] `pub(super) fn extend(&mut self, prefix: &str, suffix: &str, cost: i64, right_id: u16)` maintaining up to `MAX_NODES_PER_ROW` best nodes per lattice row.
- [inline_row_experiment.rs:Row] `pub(super) struct Row` (`impl Default`) storing a fixed-size `[Node; MAX_NODES_PER_ROW]` array, `pub(super) used: usize`, and `ranked: bool` (marked as a rejected experiment for comparison only).
- [inline_row_experiment.rs:Row::new] `pub(super) fn new() -> Self` initializing fixed node slots via `std::array::from_fn`.
- [inline_row_experiment.rs:Row::nodes] `pub(super) fn nodes(&self) -> &[Node]` returning `&self.nodes[..self.used]`.
- [inline_row_experiment.rs:Row::extend] `pub(super) fn extend(&mut self, prefix: &str, suffix: &str, cost: i64, right_id: u16)` inserting into fixed slots using `rotate_right(1)`.
- [inline_row_experiment.rs:search_converted] `pub(super) fn search_converted(dictionary: &JapaneseDictionary, conversion: &RomajiConversion, limit: usize) -> Vec<JapaneseConversion>` using fixed-slot `Row`s and `Vec`-returning dictionary queries (`prefix_lemma_views`, `exact_lemma_views`, `continuing_lemma_views`).
- [continuing_reference.rs:search_converted] `pub(super) fn search_converted(dictionary: &JapaneseDictionary, conversion: &RomajiConversion, limit: usize) -> Vec<JapaneseConversion>` using `vector_row_reference::Row`, restoring `rows[start]`, streaming exact lemmas (`for_each_exact_lemma_view`), and `Vec`-returning `prefix_lemma_views` / `continuing_lemma_views`.
- [linear_row_reference.rs:search_converted] `pub(super) fn search_converted(dictionary: &JapaneseDictionary, conversion: &RomajiConversion, limit: usize) -> Vec<JapaneseConversion>` using `vector_row_reference::Row`, dropping `previous_row` after expansion, and streaming all dictionary queries (`for_each_prefix_lemma_view`, `for_each_exact_lemma_view`, `for_each_continuing_lemma_view`).
- [full_boundary_reference.rs:search_converted] `pub(super) fn search_converted(dictionary: &JapaneseDictionary, conversion: &RomajiConversion, limit: usize) -> Vec<JapaneseConversion>` using `vector_row_reference::Row` in a `(MAX_LEMMA_MORA + 1)`-slot rolling ring buffer and streaming all dictionary queries.

## Invariants
- [vector_row_reference.rs:Row::extend] Preserves insertion order while `nodes.len() < MAX_NODES_PER_ROW` (`ranked == false`); on first overflow stably sorts `nodes` by `cost` (`ranked = true`), rejects candidates with `cost >= last.cost`, and inserts accepted candidates at `partition_point(|n| n.cost <= cost)` so equal-cost newer nodes rank after earlier ones.
- [vector_row_reference.rs:Row::extend] Relies on `self.nodes` being non-empty once `self.nodes.len() >= MAX_NODES_PER_ROW` (`self.nodes.last().expect("full row")`).
- [inline_row_experiment.rs:Row::extend] Mirrors the `MAX_NODES_PER_ROW` ordering/tie-breaking rule over `&mut self.nodes[..self.used]`, shifting `[index..]` right by one via `rotate_right(1)` instead of heap allocation.
- [inline_row_experiment.rs:search_converted] Setting `rows[0].used = 1` relies on `Row::new()` pre-populating slot `0` with empty text, `cost = 0`, and `right_id = 0`; `rows.split_at_mut(start + 1)` requires all transitions from `start` to target indices `>= start + 1`.
- [full_boundary_reference.rs:search_converted] Ring-buffer indexing `pos % (MAX_LEMMA_MORA + 1)` requires transition spans `end - start <= MAX_LEMMA_MORA` (bounded by `mora_count.min(start + MAX_LEMMA_MORA)`) so `rows[slot]` never aliases a target row; slots are cleared (`ranked = false`) and reused only when `mora_count - start > MAX_LEMMA_MORA`, otherwise dropped.
- [continuing_reference.rs:search_converted] Returns early with an empty `Vec` when `limit == 0`; when `reading.is_empty()`, queries only `pending_kana` prefixes up to `output.full()` (same guard in `[full_boundary_reference.rs:search_converted]`, `[inline_row_experiment.rs:search_converted]`, `[linear_row_reference.rs:search_converted]`).
- [continuing_reference.rs:search_converted] `boundaries` terminates with `reading.len()`, ensuring `mora_count = boundaries.len() - 1` covers every UTF-8 char boundary in `reading` (same construction in `[full_boundary_reference.rs:search_converted]`, `[inline_row_experiment.rs:search_converted]`, `[linear_row_reference.rs:search_converted]`).
- [continuing_reference.rs:search_converted] Pending-kana exact lookup preallocates `String::with_capacity(reading.len() + suffix_capacity)` and calls `key.truncate(reading.len())` per candidate to avoid reallocations (same in `[full_boundary_reference.rs:search_converted]`, `[inline_row_experiment.rs:search_converted]`, `[linear_row_reference.rs:search_converted]`).
- [continuing_reference.rs:search_converted] Terminal lattice nodes add `dictionary.connection_cost(node.right_id, 0)` before sorting by `cost`, emitting the single best lattice path before pending-kana continuations, remaining lattice paths, and reverse-length exact prefix fallbacks (same ordering in `[full_boundary_reference.rs:search_converted]`, `[inline_row_experiment.rs:search_converted]`, `[linear_row_reference.rs:search_converted]`).

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
