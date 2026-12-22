# glide

## Overview
`lexicon.rs` implements `GlideMatcher`, a crate-internal wrapper around the pinyin glide `Decoder` used to geometrically match English words during mixed Chinese-English glide typing. It normalizes and resamples input touch points against keyboard dimensions, identifies candidate starting letters near the trajectory origin, and scores lowercase ASCII words via dynamic programming while collapsing consecutive duplicate letters.

## Interface
- [lexicon.rs:GlideMatcher] pub(crate) tuple struct wrapping `Decoder` for English-word glide trajectory matching
- [lexicon.rs:GlideMatcher::new] pub(crate) fn new(keyboard: &GlideKeyboard, points: &[GlidePoint]) -> Option<Self>
- [lexicon.rs:GlideMatcher::starting_letters] pub(crate) fn starting_letters(&self) -> Vec<u8>
- [lexicon.rs:GlideMatcher::score] pub(crate) fn score(&self, word: &str) -> Option<f32>

## Invariants
- [lexicon.rs:GlideMatcher::new] Requires `keyboard.is_valid()`, `points.len() >= 2`, finite `x`/`y` on every `GlidePoint`, and at least 2 resampled points (`samples.len() >= 2`) before constructing `Decoder`
- [lexicon.rs:GlideMatcher::starting_letters] Filters `0..26` to indices where `self.0.reach[letter].first() == Some(&0)` and maps them to ASCII lowercase bytes (`b'a' + letter as u8`)
- [lexicon.rs:GlideMatcher::score] Validates `(2..=MAX_GLIDE_LETTERS).contains(&word.len())` and all bytes satisfy `is_ascii_lowercase()` before scoring
- [lexicon.rs:GlideMatcher::score] Collapses consecutive duplicate letters via `letters.dedup()`, enforces start reachability at index `0` (`self.0.reach[first].first() == Some(&0)`) and end reachability at `count - 1` (`self.0.reach[last].last() == Some(&(count - 1))`), and uses stack arrays of length `MAX_SAMPLES`
- [lexicon.rs:GlideMatcher::score] Assumes `self.0.reach[to]` is sorted for `binary_search(&at)` during DP transitions and returns `Some(score)` only when `costs[count - 1].is_finite()`

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
