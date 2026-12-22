# src

## Overview
`msime-client-core` defines shared, stateless client-side types, validation predicates, punctuation state-machine helpers, and OpenCC-compatible Chinese conversion routines for native Owltype clients and `msime-input-runtime`. Except for lazy `OnceLock` initialization of compile-time embedded OpenCC dictionaries in `chinese_conversion`, all top-level modules perform pure in-memory transformations over caller-supplied state without performing disk, network, or UI I/O.

## Interface
- [lib.rs:cloud] Public submodule exposing cloud candidate protocol, URL/response helpers, request state, and translation cache primitives (child module).
- [lib.rs:text] Public module re-exported at crate root via `pub use text::*;` along with public submodules `endpoint`, `preferences`, `punctuation`, `translation`, and `chinese_conversion`.
- [chinese_conversion.rs:TraditionalVariant] Serde-enabled enum (`Standard`="s2t", `Taiwan`="s2tw", `TaiwanPhrases`="s2twp") with `TraditionalVariant::from_code(u32) -> Option<Self>` mapping codes `0..=2`.
- [chinese_conversion.rs:simplified_to_traditional] Public conversion functions `simplified_to_traditional`, `convert_to_traditional`, `traditional_to_simplified`, `cantonese_to_simplified`, and `traditional_to_simplified_characters`.
- [endpoint.rs:valid_endpoint_shape] Public validator `valid_endpoint_shape(&str, &url::Url, &str) -> bool` checking scheme, explicit non-slash authority/host, and absence of credentials or fragment.
- [preferences.rs:MAX_CANDIDATE_PAGE_SIZE] Public `u8` constant (`10`) plus serde enums `TouchKeyboardLayout`, `BracketStyle`, `SecondThirdCandidateKeys`, and `PunctuationLock`.
- [preferences.rs:SecondThirdCandidatePreferences] Public struct (`enabled`, `keys`) with `slot(&self, u8) -> Option<usize>` mapping `;` to `1` and `'` to `2`.
- [preferences.rs:WubiCandidateSelectionPreferences] Public struct (`enabled`, `second_key`, `third_key`) with `Default`, `validate(&self) -> bool`, and `slot(&self, u8) -> Option<usize>`.
- [punctuation.rs:PreservedEnglish] Bitmask struct wrapping `u32` (with `NONE`, `from_keys`, `contains`, `is_empty`, `keys`, and sequence `Serialize` impl) over 21-char `PRESERVABLE_ENGLISH_PUNCTUATION` and `QuoteMarks` enum (`Curly`, `Corner`).
- [punctuation.rs:PunctuationMarks] Serde-serializable struct (`quotes`, `brackets`, `enumeration_comma_backslash`, `enumeration_comma_slash`, `preserve_english_punctuation`) with `Default`.
- [punctuation.rs:route] Public host-context router taking `PunctuationContext` and returning `PunctuationRoute` (`Engine` | `Ascii`).
- [punctuation.rs:arm_repeat] Public repeat-correction functions `arm_repeat`, `should_replace_repeat` (using `REPEAT_WINDOW_MS = 2000`, `RepeatSnapshot`, `RepeatContext`), `enumeration_comma_ascii`, and `ascii_for_chinese_mark`.
- [punctuation.rs:arm_space_convert] Public space-correction functions `arm_space_convert` and `decide_space_convert` operating on `SpaceConvertSnapshot`.
- [text.rs:trim_ui_whitespace] Public input validation and trimming functions: `trim_ui_whitespace`, `has_disallowed_control*` (4 variants), `is_bounded_text*` (3 variants), `is_bounded_utf16`, `is_bounded_chars*` (3 variants), `is_ascii_uri_unreserved`, and `safe_id`.
- [text.rs:is_ascii_hex] Public ASCII format predicates: `is_ascii_hex`, `is_hex_color`, `is_ascii_digits`, `is_ascii_alphabetic`, `is_ascii_graphic`, `is_ascii_lowercase`, `is_ascii_alphanumeric_dash`, `is_ascii_identifier`, `is_bounded_ascii_identifier`, `is_ascii_identifier_with_dots`, `is_ascii_lowercase_identifier_with_dots`, and `is_lower_hex`.
- [translation.rs:TranslationRun] Serde-serializable span struct (`start`, `length`, `role: TranslationRunRole` with `Pos` | `Separator`) produced by `translation_runs(&str) -> Vec<TranslationRun>`, plus `source_gets_no_gloss(u8) -> bool`.
- `cloud/`: [`./cloud/README.md`](./cloud/README.md) - Provides shared cloud candidate protocol constants, Google Input Tools URL/response helpers, request generation state, and an in-memory translation cache without performing network I/O.

## Invariants
- [chinese_conversion.rs:Table::parse] Inserts only the first whitespace-delimited value per key across ordered dictionary sources (`entries.entry(key).or_insert(value)`), and `Table::longest_prefix` filters by an initial-byte 256-bit mask before checking longest-to-shortest UTF-8 prefixes.
- [chinese_conversion.rs:consume_ideographic_description_sequence] Bounds Ideographic Description Sequence (`U+2FF0..=U+2FFF`) parsing to `MAX_IDS_DEPTH = 16` and `MAX_IDS_CODE_POINTS = 64`; complete sequences pass through unconverted as single unmatched units.
- [chinese_conversion.rs:convert_to_traditional] For `Taiwan` and `TaiwanPhrases`, normalizes compatibility ideographs first, segments on `STPhrases` / `STPhrases_GeneratedFromRegionalPhrases` via `for_each_segment`, and restricts regional second-pass conversion strictly within each segment boundary.
- [chinese_conversion.rs:introduces_extension_ideograph] `cantonese_to_simplified` suppresses `TSPhrases`/`TSCharacters` entries that introduce CJK Extension A (`0x3400..=0x4DBF`) or Extension B+ (`0x20000..`) scalars not present in the matched source slice; `traditional_to_simplified_characters` skips self-mappings (`value != simplified`) in its inverse map.
- [endpoint.rs:valid_endpoint_shape] Requires `url.scheme() == expected_scheme`, an authority byte immediately after `"://"` not equal to `'/'`, a non-empty `host_str`, an empty `username`, and `None` for both `password` and `fragment`.
- [preferences.rs:WubiCandidateSelectionPreferences::validate] Requires both `second_key` and `third_key` to be 1-byte ASCII punctuation and distinct; `slot` returns `None` unless `enabled && validate()`.
- [punctuation.rs:route] Returns `Engine` when `has_composition` or `!host_context_available`; evaluates `PunctuationLock` (`Chinese` => `Engine`, `English` => `Ascii`) before `caps_lock_ascii`, and only routes `,`, `.`, `:` to `Ascii` when `chinese_punctuation && smart_punctuation` and `preceding` satisfies `direct_digit` or `direct_letter`.
- [punctuation.rs:should_replace_repeat] `arm_repeat` only arms for `,`, `.`, `:` whose trailing scalar equals the ASCII key or its full-width twin; `should_replace_repeat` requires `smart_punctuation && repeat_enabled && !has_composition && candidate_count == 0`, matching `ascii`, `editor_generation`, `preceding == Some(snapshot.committed)`, and `timestamp_ms.checked_sub(snapshot.timestamp_ms) <= REPEAT_WINDOW_MS`.
- [punctuation.rs:decide_space_convert] `arm_space_convert` rejects `!smart_punctuation || !space_convert || auto_closed_pair` and non-single-scalar commits; `decide_space_convert` returns `Some(snapshot.ascii)` only when `character == b' '`, `!has_composition`, `editor_generation` matches, and `preceding == Some(snapshot.chinese)`.
- [punctuation.rs:enumeration_comma_ascii] Resolves `'、'` back to `source` if that key's enumeration-comma flag is enabled in `PunctuationMarks`, otherwise falls back in priority order `\` then `/` then `\`.
- [text.rs:trim_ui_whitespace] Strips JS-compatible whitespace including U+FEFF while excluding U+0085; `safe_id` requires `1..=64` bytes starting with ASCII alphanumeric followed by lowercase ASCII alphanumeric, `.`, `-`, or `_`.
- [translation.rs:translation_runs] Splits on `';'`/`'；'`, matches the 13 POS prefixes only when `trimmed.len() > label.len()` (omitting the trailing space in `Pos.length`), coalesces adjacent runs of the same `TranslationRunRole`, and `source_gets_no_gloss` suppresses glosses for source IDs `6 | 7 | 13 | 14 | 15 | 16 | 18`.

## Side Effects
- [chinese_conversion.rs:tables] Lazily initializes process-global `OnceLock` lookup tables (`TABLES`, `INVERSE`) on first call from compile-time `include_str!` data loaded via `env!("MSIME_OPENCC_DIR")` (`CJK_Compatibility_Ideographs.txt`, `STPhrases.txt`, `STPhrases_GeneratedFromRegionalPhrases.txt`, `STCharacters.txt`, `TWPhrases.txt`, `TWVariantsPhrases.txt`, `TWVariants.txt`, `TSPhrases.txt`, `TSCharacters.txt`).

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-client-core`
