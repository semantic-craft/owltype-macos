# korean

## Overview
The `korean` module implements stateful Hangul input composition (`KoreanScheme`) over two selectable keyboard layouts (`KoreanLayout::Dubeolsik` and `KoreanLayout::Romaja`) backed by a shared jamo-to-syllable folding state machine in `dubeolsik::fold_jamos_with`. As ASCII keystrokes arrive, syllables no longer affected by subsequent keys are incrementally drained into a pending commit buffer while the open suffix remains editable via raw-key backspace. When explicitly toggled, `hanja` queries an embedded TSV table (`hanja.tsv`) indexed by Hangul syllable to emit non-learned `CandidateSource::Database` rows.

## Interface
- [mod.rs:dubeolsik], [mod.rs:hanja], [mod.rs:romaja], [mod.rs:scheme], [mod.rs:KoreanScheme]: Public submodules and re-export of `scheme::KoreanScheme`.
- [mod.rs:KoreanLayout], [mod.rs:KoreanLayout::from_u8]: Public `#[derive(Default)]` layout selector enum (`Dubeolsik` default, `Romaja`) with `u8` decoder (`0` -> `Dubeolsik`, `1` -> `Romaja`).
- [scheme.rs:KoreanScheme], [scheme.rs:KoreanScheme::new], [scheme.rs:KoreanScheme::with_layout], [scheme.rs:KoreanScheme::reset]: Stateful Korean input scheme struct, constructors, and full state reset.
- [scheme.rs:KoreanScheme::handle_key]: Processes `SchemeKey::Backspace` and ASCII alphabetic `SchemeKey::Letter`, draining finished syllables into `committed`; ignores all other `SchemeKey` variants and non-ASCII letters.
- [scheme.rs:KoreanScheme::build_request], [scheme.rs:KoreanScheme::build_request_into], [scheme.rs:KoreanScheme::preedit]: Populates `QueryRequest` (`SchemeType::Korean`) or builds the composed Hangul preedit string for the active layout.
- [scheme.rs:KoreanScheme::set_raw_input], [scheme.rs:KoreanScheme::take_committed]: Restores raw ASCII-letter state from host input and drains pending committed syllables via `std::mem::take`.
- [scheme.rs:KoreanScheme::open_hanja], [scheme.rs:KoreanScheme::close_hanja], [scheme.rs:KoreanScheme::hanja_open]: Controls and queries whether the single-syllable Hanja candidate list is open.
- [dubeolsik.rs:Jamo], [dubeolsik.rs:jamo_for_key]: Public `Jamo` enum (`Consonant(char)`, `Vowel(u8)`, `Literal(u8)`) and KS X 5002 key-to-jamo mapper.
- [dubeolsik.rs:compose], [dubeolsik.rs:compose_into], [dubeolsik.rs:split_finished_into]: Public/`pub(crate)` Dubeolsik composition and finished-syllable splitting into caller buffers.
- [dubeolsik.rs:Syllable], [dubeolsik.rs:Syllable::render], [dubeolsik.rs:fold_jamos_with]: `pub(super)` Hangul syllable accumulator and shared jamo-stream state machine used by both `dubeolsik` and `romaja`.
- [romaja.rs:compose_into], [romaja.rs:split_finished_into]: Public and `pub(super)` Mungyeong Romaja composition and stable-prefix splitting functions.
- [hanja.rs:browse]: `pub(crate)` paginated reader (`offset`, `limit`) over embedded `hanja.tsv` returning `Vec<crate::dictionary::DictRow>` with `weight: 0`.
- [hanja.rs:readings], [hanja.rs:gloss]: Public lookups yielding `(hanja, gloss)` pairs in table order or the `훈음` gloss for a `(syllable, hanja)` pair.
- [hanja.rs:candidates], [hanja.rs:query_into]: Public Hanja candidate builders producing `WordItem` rows (`CandidateSource::Database`, `SchemeType::Korean`, `weight: 0`) keyed by `request.raw_input_with_cases`.

## Invariants
- [mod.rs:KoreanLayout::from_u8]: Host layout encoding fixes `0` as `Dubeolsik` and `1` as `Romaja`; any other `u8` returns `None`.
- [dubeolsik.rs:Syllable::push_jung], [dubeolsik.rs:Syllable::push_jong]: Enforces capacity bounds via `assert!(self.jung_len < self.jung.len())` (max 2 vowels) and `assert!(self.jong_len < self.jong.len())` (max 2 final consonants).
- [dubeolsik.rs:Syllable::render], [dubeolsik.rs:JONGSEONG]: Expects every initial in `cho` to exist in `CHOSEONG` and output codepoints to lie in Hangul Syllables (`U+AC00..=U+D7A3`) or Compatibility Jamo (`U+314F..`); `ㄸ`, `ㅃ`, and `ㅉ` are omitted from `JONGSEONG` so they never close a syllable.
- [dubeolsik.rs:fold_jamos_with]: A `Jamo::Vowel` following a syllable with a final consonant pops the last final (`pop_jong`) to become the next syllable's initial at `moved_at`; a `Jamo::Literal` flushes any non-empty syllable and emits itself as finished.
- [dubeolsik.rs:compose_into], [dubeolsik.rs:split_finished_into]: Reserves `keys.len().saturating_mul(3)` UTF-8 bytes in `output`; `split_finished_into` appends onto existing `output` content rather than clearing it.
- [romaja.rs:normalized], [romaja.rs:CODES], [romaja.rs:Tokens::next]: Preserves uppercase only for `G`/`D`/`B`/`J`/`S` (tense consonants) while lowercasing all other keys; matches longest codes first except `"ng"` followed by a vowel-starting key (`a/e/i/o/u/w/y`), which splits as `'ㄴ'` + `'g'`.
- [romaja.rs:unstable_start], [romaja.rs:split_finished_into]: Holds back any syllable overlapping `unstable_start(keys)`, defined as the earliest token that is a strict prefix of a longer entry in `CODES` or a trailing 2-byte `"ng"`.
- [scheme.rs:KoreanScheme::handle_key], [scheme.rs:KoreanScheme::set_raw_input]: Editing (`handle_key` or `set_raw_input`) always clears `self.hanja`; `set_raw_input` prefers `raw_with_cases` when non-empty, retains only ASCII alphabetic characters, and clears `self.committed`.
- [scheme.rs:KoreanScheme::open_hanja], [scheme.rs:KoreanScheme::build_request_into]: `open_hanja` sets `hanja` true only when `!self.raw.is_empty()`; `build_request_into` sets `valid = !self.raw.is_empty()`, lowercases `raw_input`/`normalized_input`, and preserves raw casing in `raw_input_with_cases`/`raw_segmentation`.
- [hanja.rs:index], [hanja.rs:readings], [hanja.rs:query_into]: Assumes each syllable's rows in `hanja.tsv` are contiguous (updating `range.end` per line), yields no readings for lone jamo or multi-syllable strings, and resets all metadata fields (`touch_supported`, `confident_correction`, `corrected_from`, `sentence_words`, etc.) on reused `WordItem` entries before truncating `destination`.

## Side Effects
- [hanja.rs:TABLE]: Embeds `hanja.tsv` at compile time via `include_str!("hanja.tsv")` with no runtime filesystem reads.
- [hanja.rs:index]: Lazily initializes a process-global `OnceLock<HashMap<&'static str, (Range<usize>, usize)>>` (`INDEX`) on first lookup by scanning `TABLE`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
