# handwriting

## Overview
The `handwriting` module provides platform-wide candidate filtering and ordering alongside an offline single-character handwriting recognizer for non-Android targets. It ports zinnia's feature extraction (`features.rs`) and linear one-vs-all SVM binary model reader/scorer (`model.rs`), wrapped by a validating recognition entry point and bounded model cache (`recognizer.rs`) plus CJK-first candidate policy helpers (`mod.rs`).

## Interface
- [mod.rs:MAX_CANDIDATES] — `pub const MAX_CANDIDATES: usize = 12` capping retained handwriting candidates
- [mod.rs:MAX_CANDIDATE_BYTES] — `pub const MAX_CANDIDATE_BYTES: usize = 4_096` capping individual candidate byte length
- [mod.rs:contains_cjk] — `pub fn contains_cjk(text: &str) -> bool` matching U+3400..=U+4DBF, U+4E00..=U+9FFF, and U+F900..=U+FAFF
- [mod.rs:order_handwriting_candidates] — `pub fn order_handwriting_candidates(candidates: &[String]) -> Vec<String>` filtering, deduplicating, and prioritizing CJK candidates up to 12 entries
- [mod.rs:handwriting_recognize] — `#[cfg(not(target_os = "android"))] pub use recognizer::handwriting_recognize` re-exporting offline recognition entry point
- [recognizer.rs:handwriting_recognize] — `pub fn handwriting_recognize(model_path: &str, strokes: &[Vec<(f32, f32)>], width: f32, height: f32) -> Result<Vec<String>>` offline recognition API
- [features.rs:FeatureNode] — `pub(super) struct FeatureNode { pub index: i32, pub value: f32 }` sparse SVM feature/weight record
- [features.rs:InkStroke] — `pub(super) type InkStroke = Vec<(i32, i32)>` integer canvas stroke point list
- [features.rs:extract] — `pub(super) fn extract(strokes: &[InkStroke], size: u32) -> Option<Vec<FeatureNode>>` zinnia stroke feature extractor
- [model.rs:Model] — `pub(super) struct Model` holding memory-mapped zinnia model bytes and parsed class descriptors (`parse`, `is_empty`, `classify`)
- [model.rs:ModelError] — `pub(super) enum ModelError` (`Magic`, `Version(u32)`, `Truncated`, `TrailingBytes`, `Label`) binary model parse errors

## Invariants
- [mod.rs:order_handwriting_candidates] — Drops empty strings and candidates exceeding `MAX_CANDIDATE_BYTES` (4096), deduplicates up to `MAX_CANDIDATES` (12) per partition via `append_unique_limited`, emits CJK entries before non-CJK entries preserving relative order, and caps total output at `MAX_CANDIDATES`
- [recognizer.rs:handwriting_recognize] — Trims trailing empty strokes first and returns `Ok(Vec::new())` immediately if no non-empty strokes exist or `model_path` is empty, before opening the model or checking canvas bounds
- [recognizer.rs:handwriting_recognize] — Opens/parses the model via `load` before validating canvas or stroke geometry in `recognize`
- [recognizer.rs:ink] — Enforces finite `width`/`height` in `(0.0, 10_000.0]` and `strokes.len() <= 64` (`INVALID_CANVAS`), non-empty strokes with `<= 512` points (`INVALID_STROKE`, rejecting interior empty strokes), and finite points within `[0.0, width]` x `[0.0, height]` (`INVALID_POINT`) before normalizing into a centered `800 x 800` box on a `1000 x 1000` integer canvas
- [recognizer.rs:recognize] — Fails with `EngineError::failed("Handwriting recognition failed")` if `model.is_empty()` or `features::extract` returns `None`, scores top `NBEST` (12) classes, and orders labels with `order_handwriting_candidates`
- [features.rs:extract] — Returns `None` if `strokes` is empty or contains any empty stroke; stably sorts emitted `FeatureNode` entries by `index` so earlier nodes win on index collisions at vertex id `50` (`sid * 1000 + 1000`)
- [features.rs:vertices] — Bounds recursive chord splitting at `MAX_VERTEX_ID` (`50`) and splits only when `distance > SPLIT_ERROR` (`0.001`), preventing splits on `NaN` distance from coincident endpoints
- [features.rs:basic_features] — Preserves exact mixed `f64`/`f32` precision per expression (e.g., `0.5` centering and normalization in `f64` truncated to `f32`) to match zinnia training output
- [model.rs:Model::parse_classes] — Validates little-endian zinnia header (`magic ^ 0x0EF7_1821 == bytes.len()`, `version == 1`), pre-checks class `count <= bytes.len() / 28` before allocation, requires 16-byte NUL-terminated UTF-8 labels and `-1`-terminated 8-byte weight lists, and rejects trailing bytes
- [model.rs:Model::classify] — Performs sparse merge-join in `dot` assuming index-sorted weights and features, sums `f32` products in `f64`, and breaks equal-score ties in favor of higher class index (`right.0.cmp(&left.0)`)

## Side Effects
- [recognizer.rs:MODELS] — Maintains a process-global `LazyLock<Mutex<LruCache<PathBuf, Arc<Model>>>>` cache with capacity `MODEL_CACHE_CAPACITY` (8)
- [recognizer.rs:load] — Acquires `MODELS` mutex (recovering from poison), opens `path` on disk via `crate::paths::open_file_no_follow`, creates a read-only file-backed `memmap2::Mmap` mapping, and inserts successfully parsed `Arc<Model>` entries into `MODELS` (omitting failed loads)

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
