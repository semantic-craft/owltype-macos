# multilingual

## Overview
`DictionaryComposer` adapts existing single-language engine providers (`QuanpinEngine`, `EnglishDictionary`, and `JapaneseProvider`) into a stateful mixed-language span querier feeding `super::decode`. It caches previous input, lexemes, and conversion results to incrementally query only newly added byte suffixes on keystrokes, and reranks decoded Chinese segments using `convert_pinned`.

## Interface
- [dictionaries.rs:DictionaryComposer] Public struct composing Chinese (`QuanpinEngine`), English (`EnglishDictionary`), and Japanese (`JapaneseProvider`) dictionary providers with incremental query state.
- [dictionaries.rs:DictionaryComposer::new] Public constructor initializing selected language providers using default `assets::JAPANESE_MODEL` under `RuntimePaths`.
- [dictionaries.rs:DictionaryComposer::with_japanese_model] Public constructor accepting an explicit Japanese model `Path` while resolving Chinese/English dictionaries from `RuntimePaths`.
- [dictionaries.rs:DictionaryComposer::warm_up_in_background] Public method triggering `JapaneseProvider::warm_up_in_background` when Japanese is enabled without blocking.
- [dictionaries.rs:DictionaryComposer::convert] Public `&mut self` method returning `Option<Conversion>` for full-string mixed-language lattice paths over ASCII-lowercase input.
- [dictionaries.rs:DictionaryComposer::clear] Public method clearing cached input/lexeme/answer state and resetting Chinese and Japanese provider caches.

## Invariants
- [dictionaries.rs:DictionaryComposer::with_japanese_model] Filters `languages` against `[Language::Chinese, Language::English, Language::Japanese]` in fixed canonical order and only opens providers when `languages.len() >= 2`.
- [dictionaries.rs:DictionaryComposer::convert] Rejects and clears cached state (`forget_input`) if `< 2` languages are active, `input` is empty, `input.len() > MAX_INPUT_BYTES`, or any byte is not ASCII lowercase.
- [dictionaries.rs:DictionaryComposer::convert] Invalidates cached input/lexemes whenever `JapaneseProvider::prepare_if_cached` flips `japanese_ready`; otherwise retains `lexemes` with `input.end <= common` across common byte prefixes.
- [dictionaries.rs:MAX_SPAN_QUERIES] Caps span queries per `convert` call at `4096` and total retained lexemes at `MAX_LEXEMES`; exceeding either calls `forget_input` and returns `None`.
- [dictionaries.rs:DictionaryComposer::push] Rejects surfaces exceeding `MAX_SURFACE_BYTES` (`256`), skips empty surfaces, and emits only rank-`0` `Lexeme` entries.
- [dictionaries.rs:DictionaryComposer::query_span] Constrains Chinese spans to `1..=MAX_CHINESE_SYLLABLES` (`7`) syllables, English spans to `query_exact`, and Japanese spans to `japanese_ready` with `lemma.exact && lemma.morae >= 3` and `path.unknown_kana == 0`.
- [dictionaries.rs:DictionaryComposer::rerank_chinese] Replaces a `Language::Chinese` segment's text from `convert_pinned` only when returned spans cover `0..syllables.len()` contiguously (`pair[0].end == pair[1].start`).

## Side Effects
- [dictionaries.rs:DictionaryComposer::with_japanese_model] Instantiates `QuanpinEngine::new`, opens `EnglishDictionary` from `paths.dictionary(assets::ENGLISH_DICTIONARY)`, and creates `JapaneseProvider::new(model)` when at least two supported languages are selected.
- [dictionaries.rs:DictionaryComposer::warm_up_in_background] Calls `JapaneseProvider::warm_up_in_background` to initiate non-blocking background model preparation if Japanese is enabled.
- [dictionaries.rs:DictionaryComposer::convert] Polls `JapaneseProvider::prepare_if_cached` and mutates internal cached state (`input`, `lexemes`, `answer`, `japanese_ready`, `japanese_scheme`, `japanese_request`) as well as mutable provider query caches.
- [dictionaries.rs:DictionaryComposer::clear] Invokes `QuanpinEngine::reset_cache` and `JapaneseProvider::reset_cache` after clearing composer input state.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-engine`
