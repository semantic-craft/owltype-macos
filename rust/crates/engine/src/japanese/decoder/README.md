# decoder

## Overview
Both files provide crate-internal (`pub(super)`) Japanese dictionary lemma-ranking implementations used as comparison baselines rather than the active primary decoder path: `ranking_heap_sort.rs` implements a single-key `BinaryHeap<(i32, u32)>` variant that outputs `into_sorted_vec()` directly, whereas `ranking_reference.rs` preserves a frozen reference implementation using `BinaryHeap<((i32, u32), u32)>` followed by `sort_unstable_by_key`. Each module exposes `best_ids_from_iter` plus continuing-prefix, exact-reading, and prefix-lemma lookup methods on `JapaneseDictionary` ordered by `(cost, token_id)`.

## Interface
- [ranking_heap_sort.rs:best_ids_from_iter] pub(super) fn best_ids_from_iter<I>(ids: I, limit: usize, cost: impl Fn(u32) -> i32) -> Vec<u32> where I: IntoIterator<Item = u32>
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_prefix_lemmas_continuing_with] pub(super) fn ranked_heap_sort_prefix_lemmas_continuing_with<T>(&self, prefix: &str, next_kana: &[&str], limit: usize, build: impl FnMut(u32) -> T) -> Vec<T>
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_exact_lemmas_with] pub(super) fn ranked_heap_sort_exact_lemmas_with<T>(&self, reading: &str, limit: usize, build: impl FnMut(u32) -> T) -> Vec<T>
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_prefix_lemmas_with] pub(super) fn ranked_heap_sort_prefix_lemmas_with<T>(&self, prefix: &str, limit: usize, mut build: impl FnMut(u32) -> T) -> Vec<T>
- [ranking_reference.rs:best_ids_from_iter] pub(super) fn best_ids_from_iter<I>(ids: I, limit: usize, cost: impl Fn(u32) -> i32) -> Vec<u32> where I: IntoIterator<Item = u32>
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_continuing_with] pub(super) fn ranked_reference_continuing_with<T>(&self, prefix: &str, next_kana: &[&str], limit: usize, build: impl FnMut(u32) -> T) -> Vec<T>
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_exact_lemmas_with] pub(super) fn ranked_reference_exact_lemmas_with<T>(&self, reading: &str, limit: usize, build: impl FnMut(u32) -> T) -> Vec<T>
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_prefix_lemmas_with] pub(super) fn ranked_reference_prefix_lemmas_with<T>(&self, prefix: &str, limit: usize, mut build: impl FnMut(u32) -> T) -> Vec<T>

## Invariants
- [ranking_heap_sort.rs:best_ids_from_iter] Returns empty Vec when limit == 0 or ids yields no elements; bounds max-heap size to limit keyed by (cost(id), id) and sorts via BinaryHeap::into_sorted_vec without re-invoking cost after insertion.
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_prefix_lemmas_continuing_with] Returns empty Vec when prefix.is_empty(), next_kana.is_empty(), or limit == 0; reserves heap capacity lazily on first push and query buffer once on first non-empty suffix.
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_prefix_lemmas_continuing_with] For empty kana entry, requires non-empty reading.strip_prefix(prefix); stops each contiguous token range at the first non-matching reading based on lower_bound ordering and retains duplicate IDs across overlapping next_kana suffixes.
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_exact_lemmas_with] Returns empty Vec when reading.is_empty() or limit == 0; relies on tokens being sorted by reading starting at self.lower_bound(reading).
- [ranking_heap_sort.rs:JapaneseDictionary::ranked_heap_sort_prefix_lemmas_with] Returns empty Vec when prefix.is_empty() or limit == 0; serves cached IDs directly from self.short_prefix_index when limit <= SHORT_PREFIX_CANDIDATE_COUNT.
- [ranking_reference.rs:best_ids_from_iter] Returns empty Vec when limit == 0 or ids is empty; maintains bounded BinaryHeap<((i32, u32), u32)> of size at most limit, then drains and calls sort_unstable_by_key(|id| (cost(*id), *id)), re-evaluating cost during final sort.
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_continuing_with] Returns empty Vec when prefix.is_empty(), next_kana.is_empty(), or limit == 0; scans empty kana for non-empty prefix remainders and non-empty kana via reused query buffer, sorting drained IDs with sort_unstable_by_key(|id| (self.cost_of(*id), *id)).
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_exact_lemmas_with] Returns empty Vec when reading.is_empty() or limit == 0; relies on contiguous reading order from self.lower_bound(reading) and delegates top-k selection to best_ids_from_iter.
- [ranking_reference.rs:JapaneseDictionary::ranked_reference_prefix_lemmas_with] Returns empty Vec when prefix.is_empty() or limit == 0; short-circuits via self.short_prefix_index when limit <= SHORT_PREFIX_CANDIDATE_COUNT, otherwise scans starts_with(prefix) from lower_bound(prefix).

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
