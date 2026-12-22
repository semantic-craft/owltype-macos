# touch

## Overview
The `touch` module implements normalized touchscreen keyboard geometry registration, per-key touch offset quantization, physical adjacency checks, and anisotropic distance-based typo penalty scoring for shuangpin correction. Host coordinates are normalized against the median width and height of the 26 letter keys so scoring and caching remain independent of device pixel density and key spacing.

## Interface
- [mod.rs:TOUCH_STEPS_PER_KEY] Public f32 constant (20.0) defining touch offset quantization steps per key width/height.
- [mod.rs:TOUCH_OFFSET_LIMIT] Public i8 constant (30) defining the clamped ±1.5-key offset bound in quantized steps.
- [mod.rs:KeyRect] Public type alias `[f32; 4]` representing a host-coordinate key rectangle `[cx, cy, w, h]`.
- [mod.rs:KeyTouch] Public Copy/Eq/Hash struct `{ pub dx: i8, pub dy: i8, pub copy: u8 }` encoding a quantized touch offset and key instance index.
- [mod.rs:KeyGeometryError] Public error enum `{ ZeroId, InvalidRect, InvalidDuplicate }` implementing `Display` and `std::error::Error`.
- [mod.rs:KeyGeometry] Public struct holding normalized key geometry (`id`, `unit`, `keys`, `fingerprint`) with methods `new`, `from_json`, `id`, `fingerprint`, `has_semicolon`, `touch`, `penalty`, and `adjacent`.
- [mod.rs:TouchTuning] Public Copy/PartialEq struct with `Default` exposing log-score parameters `base`, `scale`, `sigma_x`, `sigma_y`, `bias_y`, `min_penalty`, `max_penalty`, `cut`, `show_margin`, `show_penalty`, `lead_margin`, and `lead_penalty`.

## Invariants
- [mod.rs:KeyGeometry::new] Rejects `id == 0` (`ZeroId`), non-finite `[cx, cy, w, h]` values or non-positive `w`/`h` (`InvalidRect`; zero or negative finite `cx`/`cy` centers are permitted), and non-ASCII-lowercase duplicate key bytes (`InvalidDuplicate`).
- [mod.rs:KeyGeometry::new] Normalizes centers by median `(w, h)` of the 26 `a..=z` keys, stores keys in `a..=z`, optional `;`, then `duplicates` order, and rejects any normalized coordinate exceeding `COORDINATE_LIMIT` (10,000.0) or `NaN` via `within_limit`.
- [mod.rs:KeyGeometry::from_json] Deserializes host JSON with `#[serde(deny_unknown_fields)]`, treats empty input or `id == 0` as `Ok(None)`, requires 26 `keys` entries and single-byte `duplicates` key strings, and delegates validation to `KeyGeometry::new`.
- [mod.rs:KeyGeometry::touch] Normalizes `(x, y)` by `self.unit`, returns `None` if outside `within_limit`, lowercases `key`, picks the nearest copy, quantizes offsets by `TOUCH_STEPS_PER_KEY` clamped to `±TOUCH_OFFSET_LIMIT`, and bounds `copy` via `u8::try_from`.
- [mod.rs:KeyGeometry::penalty] Restores the quantized touch point from `(pressed, touch.copy)`, selects the nearest `candidate` copy, computes anisotropic squared spread (`sigma_x`, `sigma_y`, `bias_y`), and clamps the result to `[tuning.min_penalty, tuning.max_penalty]`.
- [mod.rs:KeyGeometry::adjacent] Checks whether the nearest copy of `candidate` lies within `FLAT_NEIGHBOR_REACH` (3.0 normalized keys) of the pressed instance center.
- [mod.rs:content_fingerprint] Canonicalizes `-0.0` via `(value + 0.0).to_bits()` before hashing `unit` and `keys` with `DefaultHasher` so equal `KeyGeometry` values yield identical fingerprints.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
