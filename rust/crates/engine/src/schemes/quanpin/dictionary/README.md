# dictionary

## Overview
These two helper modules support the quanpin dictionary cache in `msime-engine` by reducing memory footprint and allocation churn for cached candidate pages. `path_page.rs` provides `PathPage`, which compresses homogeneous `Quanpin` database candidate slices into `CompactPage` (`Vec<DictRow>` plus an optional shared reading) while falling back to `Full(Vec<WordItem>)` when metadata diverges. `page_copy.rs` provides `clone_rows_reusing`, which clones `WordItem` slices into evicted page buffers only where buffer capacities match exactly to avoid retaining oversized allocations.

## Interface
- [page_copy.rs:clone_rows_reusing] pub(super) fn clone_rows_reusing(rows: &[WordItem], previous: Vec<WordItem>) -> Vec<WordItem> — clones candidate rows while selectively reusing capacities from an evicted buffer.
- [path_page.rs:PathPage] pub(super) enum PathPage { Empty, Full(Vec<WordItem>), Compact(Box<CompactPage>) } — cache page representation for dictionary query results, implementing From<Vec<WordItem>> and Clone/Debug/PartialEq.
- [path_page.rs:CompactPage] pub(super) struct CompactPage — boxed compact page storing optional shared pinyin and Vec<DictRow> entries.
- [path_page.rs:PathPage::from_dictionary] pub(super) fn from_dictionary(cache_key: &str, rows: &[WordItem]) -> Self — constructs Empty, Compact, or Full page from dictionary lookup rows.
- [path_page.rs:PathPage::len] pub(super) fn len(&self) -> usize — returns the number of candidate rows in the page.
- [path_page.rs:PathPage::copy_rows] pub(super) fn copy_rows(&self, cache_key: &str) -> Vec<WordItem> — materializes owned WordItem rows using cache_key when CompactPage omits pinyin.
- [path_page.rs:PathPage::append_to] pub(super) fn append_to(&self, cache_key: &str, result: &mut Vec<WordItem>) — reserves space and appends cloned/expanded WordItem rows into an existing Vec.
- [path_page.rs:PathPage::cloned_rows] pub(super) fn cloned_rows<'a>(&'a self, cache_key: &'a str) -> ClonedRows<'a> — returns a lazy iterator yielding owned WordItem values.
- [path_page.rs:ClonedRows] pub(super) enum ClonedRows<'a> — iterator over Full or Compact pages implementing Iterator<Item = WordItem> and ExactSizeIterator.

## Invariants
- [page_copy.rs:clone_vec_reusing] Only reuses the previous Vec allocation in-place when previous.capacity() == source.len(); otherwise allocates Vec::with_capacity(source.len()) so oversized capacities from evicted pages are not retained in new cache slots.
- [page_copy.rs:clone_string_reusing] Only reuses a previous String buffer in-place when previous.capacity() == source.len(); otherwise allocates via source.to_owned().
- [page_copy.rs:clone_row_reusing] Exhaustively destructures WordItem so adding new fields to WordItem triggers a compile error instead of silently dropping fields during reuse-cloning.
- [path_page.rs:PathPage::from_dictionary] Produces PathPage::Compact only when rows is non-empty, !first.pinyin.is_empty(), rows.len() > 1 + usize::from(first.pinyin != cache_key), and all rows pass ordinary_row(row, &first.pinyin); otherwise preserves full WordItem rows in PathPage::Full (or Empty if empty).
- [path_page.rs:ordinary_row] Exhaustively destructures WordItem and requires pinyin == reading, source == CandidateSource::Database, scheme == SchemeType::Quanpin, fixed_position == 0, !fuzzy, corrected_from.is_empty(), !sentence_association, sentence_words.is_empty(), !touch_supported, and !confident_correction for compact storage.
- [path_page.rs:PathPage::copy_rows] When CompactPage::pinyin is None (meaning first.pinyin == cache_key at construction), copy_rows, append_to, and cloned_rows reconstruct WordItem.pinyin from the caller-supplied cache_key and restore CandidateSource::Database via copy_row.
- [path_page.rs:ClonedRows] size_hint returns exact remaining length (len, Some(len)) matching ExactSizeIterator.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
