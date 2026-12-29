use super::{CandidateSource, SchemeSet, SchemeType, WordItem};

/// 线上的来源编号按值往返；10 空着（原 `NeuralDesktop`，未发布就删了）。日文混输行（13）不属于任何谓词：上屏走整段结束组字的路，不学习，不坐在线座位。
#[test]
fn candidate_sources_round_trip_and_mixed_japanese_matches_no_predicate() {
    for value in 0..=u8::MAX {
        match CandidateSource::from_u8(value) {
            Some(source) => assert_eq!(source as u8, value),
            None => assert!(value == 10 || value > 14, "{value}"),
        }
    }
    let japanese = CandidateSource::MixedJapanese;
    assert_eq!(CandidateSource::from_u8(13), Some(japanese));
    assert!(!japanese.is_dictionary());
    assert!(!japanese.is_generated_or_fallback());
    assert!(!japanese.is_sentence_learning());
    assert!(!japanese.is_online());
    assert!(!japanese.takes_online_seat());
    assert!(!japanese.holds_ai_seat());
}

/// 插件指令行（14）同样不属于任何谓词：不学习、不坐在线座位。
#[test]
fn plugin_rows_match_no_predicate() {
    let plugin = CandidateSource::Plugin;
    assert_eq!(CandidateSource::from_u8(14), Some(plugin));
    assert_eq!(plugin as u8, 14);
    assert!(!plugin.is_dictionary());
    assert!(!plugin.is_generated_or_fallback());
    assert!(!plugin.is_sentence_learning());
    assert!(!plugin.is_online());
    assert!(!plugin.takes_online_seat());
    assert!(!plugin.holds_ai_seat());
}

type Row = (&'static str, fn(SchemeType) -> bool, [bool; 5]);
type Named = (&'static str, fn(SchemeType) -> bool);

const SCHEMES: [SchemeType; 5] = [
    SchemeType::Quanpin,
    SchemeType::Shuangpin,
    SchemeType::Wubi,
    SchemeType::JapaneseRomaji,
    SchemeType::Korean,
];

// Each row lists Quanpin, Shuangpin, Wubi, Japanese and Korean; the values are the behaviour these schemes had before the checks became predicates.
#[test]
fn predicates_keep_the_behaviour_of_the_existing_schemes() {
    let table: [Row; 26] = [
        (
            "is_chinese",
            SchemeType::is_chinese,
            [true, true, true, false, false],
        ),
        (
            "outputs_traditional_natively",
            SchemeType::outputs_traditional_natively,
            [false; 5],
        ),
        (
            "script_conversion_applies",
            SchemeType::script_conversion_applies,
            [true, true, true, false, false],
        ),
        (
            "uses_chinese_punctuation",
            SchemeType::uses_chinese_punctuation,
            [true, true, true, true, false],
        ),
        (
            "host_smart_punctuation",
            SchemeType::host_smart_punctuation,
            [true, true, true, false, false],
        ),
        (
            "widens_full_width",
            SchemeType::widens_full_width,
            [true, true, true, true, false],
        ),
        (
            "allows_english_emoji_mixing",
            SchemeType::allows_english_emoji_mixing,
            [true, true, false, false, false],
        ),
        (
            "opens_local_modes",
            SchemeType::opens_local_modes,
            [true, true, false, false, false],
        ),
        (
            "learns_into_main_dictionary",
            SchemeType::learns_into_main_dictionary,
            [true, true, true, false, false],
        ),
        (
            "learns_english_words",
            SchemeType::learns_english_words,
            [true, true, false, false, false],
        ),
        (
            "cloud_eligible",
            SchemeType::cloud_eligible,
            [true, true, false, true, false],
        ),
        (
            "shows_glosses",
            SchemeType::shows_glosses,
            [true, true, true, false, true],
        ),
        (
            "commits_on_blur",
            SchemeType::commits_on_blur,
            [false, false, false, false, true],
        ),
        (
            "holds_phrase_progress",
            SchemeType::holds_phrase_progress,
            [true, true, true, true, false],
        ),
        (
            "reranks_with_sentence_model",
            SchemeType::reranks_with_sentence_model,
            [true, true, false, false, false],
        ),
        (
            "draws_reading",
            SchemeType::draws_reading,
            [false, false, false, true, true],
        ),
        (
            "has_openable_candidate_list",
            SchemeType::has_openable_candidate_list,
            [false, false, false, false, true],
        ),
        (
            "cancel_keeps_composition",
            SchemeType::cancel_keeps_composition,
            [false, false, false, false, true],
        ),
        (
            "selection_completes",
            SchemeType::selection_completes,
            [false, false, false, true, true],
        ),
        (
            "follows_pinyin_candidates",
            SchemeType::follows_pinyin_candidates,
            [true, true, false, false, false],
        ),
        (
            "accepts_apostrophe",
            SchemeType::accepts_apostrophe,
            [true, true, false, true, false],
        ),
        (
            "locks_caret",
            SchemeType::locks_caret,
            [false, false, false, false, true],
        ),
        (
            "supports_fuzzy",
            SchemeType::supports_fuzzy,
            [true, true, false, false, false],
        ),
        (
            "supports_autocorrect",
            SchemeType::supports_autocorrect,
            [true, false, false, false, false],
        ),
        (
            "nine_key",
            SchemeType::nine_key,
            [true, false, false, false, false],
        ),
        (
            "helpcode",
            SchemeType::helpcode,
            [true, true, false, false, false],
        ),
    ];
    for (name, predicate, expected) in table {
        for (scheme, want) in SCHEMES.into_iter().zip(expected) {
            assert_eq!(predicate(scheme), want, "{name} for {scheme:?}");
        }
    }
}

#[test]
fn only_the_chinese_typing_schemes_detect_urls() {
    for code in 0..=9 {
        let scheme = SchemeType::from_u8(code).expect("scheme code");
        let expected = matches!(
            scheme,
            SchemeType::Quanpin | SchemeType::Shuangpin | SchemeType::Wubi
        );
        assert_eq!(scheme.detects_urls(), expected, "{scheme:?}");
    }
}

#[test]
fn local_input_mode_names_round_trip() {
    use super::LocalInputMode;
    // 穷举 match：新增变体时这里编译不过，提醒把它接进链条，`from_name` 的手写数组漏掉它时下面的断言就会失败。
    fn next(mode: LocalInputMode) -> Option<LocalInputMode> {
        Some(match mode {
            LocalInputMode::None => LocalInputMode::Unicode,
            LocalInputMode::Unicode => LocalInputMode::DateTime,
            LocalInputMode::DateTime => LocalInputMode::QuickPhrase,
            LocalInputMode::QuickPhrase => LocalInputMode::Emoji,
            LocalInputMode::Emoji => LocalInputMode::Kaomoji,
            LocalInputMode::Kaomoji => LocalInputMode::SuperJianpin,
            LocalInputMode::SuperJianpin => LocalInputMode::TemporaryEnglish,
            LocalInputMode::TemporaryEnglish => LocalInputMode::TemporaryJapanese,
            LocalInputMode::TemporaryJapanese => LocalInputMode::Expression,
            LocalInputMode::Expression => LocalInputMode::Command,
            LocalInputMode::Command => LocalInputMode::Mention,
            LocalInputMode::Mention => LocalInputMode::Url,
            LocalInputMode::Url => LocalInputMode::Chaizi,
            LocalInputMode::Chaizi => LocalInputMode::Symbol,
            LocalInputMode::Symbol => return None,
        })
    }
    let mut names = Vec::new();
    let mut mode = Some(LocalInputMode::None);
    while let Some(current) = mode {
        assert_eq!(
            LocalInputMode::from_name(current.name()),
            Some(current),
            "{current:?}"
        );
        names.push(current.name());
        mode = next(current);
    }
    assert_eq!(names.len(), 15);
    assert!(names.contains(&"url"));
    assert!(names.contains(&"chaizi"));
    assert!(names.contains(&"symbol"));
    assert_eq!(LocalInputMode::from_name("unknown"), None);
}

#[test]
fn existing_scheme_codes_are_unchanged() {
    for (code, scheme) in SCHEMES.into_iter().enumerate() {
        assert_eq!(scheme as u8, code as u8);
        assert_eq!(SchemeType::from_u8(code as u8), Some(scheme));
    }
}

#[test]
fn vietnamese_round_trips_through_code_seven() {
    assert_eq!(SchemeType::Vietnamese as u8, 7);
    assert_eq!(SchemeType::from_u8(7), Some(SchemeType::Vietnamese));
    assert_eq!(SchemeType::Vietnamese.name(), "vietnamese");
    assert!(!SchemeType::Vietnamese.is_pinyin());
}

#[test]
fn tibetan_round_trips_through_code_eight() {
    assert_eq!(SchemeType::Tibetan as u8, 8);
    assert_eq!(SchemeType::from_u8(8), Some(SchemeType::Tibetan));
    assert_eq!(SchemeType::Tibetan.name(), "tibetan");
    assert!(!SchemeType::Tibetan.is_pinyin());
}

#[test]
fn cantonese_round_trips_through_code_five() {
    assert_eq!(SchemeType::Cantonese as u8, 5);
    assert_eq!(SchemeType::from_u8(5), Some(SchemeType::Cantonese));
    assert_eq!(SchemeType::Cantonese.name(), "cantonese");
    assert!(!SchemeType::Cantonese.is_pinyin());
}

#[test]
fn zhuyin_round_trips_through_code_six() {
    assert_eq!(SchemeType::Zhuyin as u8, 6);
    assert_eq!(SchemeType::from_u8(6), Some(SchemeType::Zhuyin));
    assert_eq!(SchemeType::Zhuyin.name(), "zhuyin");
    assert!(!SchemeType::Zhuyin.is_pinyin());
}

#[test]
fn stroke_round_trips_through_code_nine() {
    assert_eq!(SchemeType::Stroke as u8, 9);
    assert_eq!(SchemeType::from_u8(9), Some(SchemeType::Stroke));
    assert_eq!(SchemeType::Stroke.name(), "stroke");
    assert!(!SchemeType::Stroke.is_pinyin());
    assert_eq!(SchemeType::from_u8(10), None);
}

// 笔画逐项照抄粤拼的取值，只有两处不同：笔画没有音节，所以不接受 `'` 分隔；预编辑画的是笔画字形，所以和注音一样由 `reading` 带给宿主。
#[test]
fn stroke_predicates() {
    let scheme = SchemeType::Stroke;
    let on: [Named; 6] = [
        ("is_chinese", SchemeType::is_chinese),
        (
            "outputs_traditional_natively",
            SchemeType::outputs_traditional_natively,
        ),
        (
            "uses_chinese_punctuation",
            SchemeType::uses_chinese_punctuation,
        ),
        ("host_smart_punctuation", SchemeType::host_smart_punctuation),
        ("widens_full_width", SchemeType::widens_full_width),
        ("draws_reading", SchemeType::draws_reading),
    ];
    let off: [Named; 20] = [
        (
            "cancel_keeps_composition",
            SchemeType::cancel_keeps_composition,
        ),
        (
            "script_conversion_applies",
            SchemeType::script_conversion_applies,
        ),
        (
            "allows_english_emoji_mixing",
            SchemeType::allows_english_emoji_mixing,
        ),
        ("opens_local_modes", SchemeType::opens_local_modes),
        (
            "learns_into_main_dictionary",
            SchemeType::learns_into_main_dictionary,
        ),
        ("learns_english_words", SchemeType::learns_english_words),
        ("cloud_eligible", SchemeType::cloud_eligible),
        ("shows_glosses", SchemeType::shows_glosses),
        ("commits_on_blur", SchemeType::commits_on_blur),
        ("holds_phrase_progress", SchemeType::holds_phrase_progress),
        (
            "reranks_with_sentence_model",
            SchemeType::reranks_with_sentence_model,
        ),
        (
            "has_openable_candidate_list",
            SchemeType::has_openable_candidate_list,
        ),
        ("selection_completes", SchemeType::selection_completes),
        (
            "follows_pinyin_candidates",
            SchemeType::follows_pinyin_candidates,
        ),
        ("accepts_apostrophe", SchemeType::accepts_apostrophe),
        ("locks_caret", SchemeType::locks_caret),
        ("supports_fuzzy", SchemeType::supports_fuzzy),
        ("supports_autocorrect", SchemeType::supports_autocorrect),
        ("nine_key", SchemeType::nine_key),
        ("helpcode", SchemeType::helpcode),
    ];
    for (name, predicate) in on {
        assert!(predicate(scheme), "{name}");
    }
    for (name, predicate) in off {
        assert!(!predicate(scheme), "{name}");
    }
    // 除上面两处外，每个谓词都与粤拼相同。
    for (name, predicate) in on.into_iter().chain(off) {
        if name == "accepts_apostrophe" || name == "draws_reading" {
            assert_ne!(
                predicate(scheme),
                predicate(SchemeType::Cantonese),
                "{name}"
            );
        } else {
            assert_eq!(
                predicate(scheme),
                predicate(SchemeType::Cantonese),
                "{name}"
            );
        }
    }
}

// Zhuyin is a Chinese scheme writing Traditional text, with only its Shift overlay as Chinese punctuation; its converted text is the reading the host draws, the caret stays at the end, candidates appear only in the list the user opens, the conversion commits on blur, and it learns nothing. 注音九键也拼它的音节，所以 `nine_key` 为真。
#[test]
fn zhuyin_predicates() {
    let scheme = SchemeType::Zhuyin;
    let on: [Named; 10] = [
        ("is_chinese", SchemeType::is_chinese),
        (
            "cancel_keeps_composition",
            SchemeType::cancel_keeps_composition,
        ),
        (
            "outputs_traditional_natively",
            SchemeType::outputs_traditional_natively,
        ),
        (
            "uses_chinese_punctuation",
            SchemeType::uses_chinese_punctuation,
        ),
        ("widens_full_width", SchemeType::widens_full_width),
        ("commits_on_blur", SchemeType::commits_on_blur),
        ("draws_reading", SchemeType::draws_reading),
        (
            "has_openable_candidate_list",
            SchemeType::has_openable_candidate_list,
        ),
        ("locks_caret", SchemeType::locks_caret),
        ("nine_key", SchemeType::nine_key),
    ];
    let off: [Named; 16] = [
        (
            "script_conversion_applies",
            SchemeType::script_conversion_applies,
        ),
        ("host_smart_punctuation", SchemeType::host_smart_punctuation),
        (
            "allows_english_emoji_mixing",
            SchemeType::allows_english_emoji_mixing,
        ),
        ("opens_local_modes", SchemeType::opens_local_modes),
        (
            "learns_into_main_dictionary",
            SchemeType::learns_into_main_dictionary,
        ),
        ("learns_english_words", SchemeType::learns_english_words),
        ("cloud_eligible", SchemeType::cloud_eligible),
        ("shows_glosses", SchemeType::shows_glosses),
        ("holds_phrase_progress", SchemeType::holds_phrase_progress),
        (
            "reranks_with_sentence_model",
            SchemeType::reranks_with_sentence_model,
        ),
        ("selection_completes", SchemeType::selection_completes),
        (
            "follows_pinyin_candidates",
            SchemeType::follows_pinyin_candidates,
        ),
        ("accepts_apostrophe", SchemeType::accepts_apostrophe),
        ("supports_fuzzy", SchemeType::supports_fuzzy),
        ("supports_autocorrect", SchemeType::supports_autocorrect),
        ("helpcode", SchemeType::helpcode),
    ];
    for (name, predicate) in on {
        assert!(predicate(scheme), "{name}");
    }
    for (name, predicate) in off {
        assert!(!predicate(scheme), "{name}");
    }
}

// Cantonese is a Chinese scheme writing Traditional text as stored, with Chinese punctuation and `'` boundaries; it learns only into the journal's Cantonese rows (not `learns_into_main_dictionary`), holds no phrase progress and has none of the pinyin machinery.
#[test]
fn cantonese_predicates() {
    let scheme = SchemeType::Cantonese;
    let on: [Named; 6] = [
        ("is_chinese", SchemeType::is_chinese),
        (
            "outputs_traditional_natively",
            SchemeType::outputs_traditional_natively,
        ),
        (
            "uses_chinese_punctuation",
            SchemeType::uses_chinese_punctuation,
        ),
        ("host_smart_punctuation", SchemeType::host_smart_punctuation),
        ("widens_full_width", SchemeType::widens_full_width),
        ("accepts_apostrophe", SchemeType::accepts_apostrophe),
    ];
    let off: [Named; 20] = [
        (
            "cancel_keeps_composition",
            SchemeType::cancel_keeps_composition,
        ),
        (
            "script_conversion_applies",
            SchemeType::script_conversion_applies,
        ),
        (
            "allows_english_emoji_mixing",
            SchemeType::allows_english_emoji_mixing,
        ),
        ("opens_local_modes", SchemeType::opens_local_modes),
        (
            "learns_into_main_dictionary",
            SchemeType::learns_into_main_dictionary,
        ),
        ("learns_english_words", SchemeType::learns_english_words),
        ("cloud_eligible", SchemeType::cloud_eligible),
        ("shows_glosses", SchemeType::shows_glosses),
        ("commits_on_blur", SchemeType::commits_on_blur),
        ("holds_phrase_progress", SchemeType::holds_phrase_progress),
        (
            "reranks_with_sentence_model",
            SchemeType::reranks_with_sentence_model,
        ),
        ("draws_reading", SchemeType::draws_reading),
        (
            "has_openable_candidate_list",
            SchemeType::has_openable_candidate_list,
        ),
        ("selection_completes", SchemeType::selection_completes),
        (
            "follows_pinyin_candidates",
            SchemeType::follows_pinyin_candidates,
        ),
        ("locks_caret", SchemeType::locks_caret),
        ("supports_fuzzy", SchemeType::supports_fuzzy),
        ("supports_autocorrect", SchemeType::supports_autocorrect),
        ("nine_key", SchemeType::nine_key),
        ("helpcode", SchemeType::helpcode),
    ];
    for (name, predicate) in on {
        assert!(predicate(scheme), "{name}");
    }
    for (name, predicate) in off {
        assert!(!predicate(scheme), "{name}");
    }
}

// 越南文和藏文都在组字里拼出一个词（音节串），没有候选也不学习：失焦时上屏，光标停在末尾，第一次 Esc 显示原文，中文相关的特性全部关闭。
#[test]
fn vietnamese_and_tibetan_predicates() {
    let on: [Named; 4] = [
        (
            "cancel_keeps_composition",
            SchemeType::cancel_keeps_composition,
        ),
        ("commits_on_blur", SchemeType::commits_on_blur),
        ("locks_caret", SchemeType::locks_caret),
        ("selection_completes", SchemeType::selection_completes),
    ];
    let off: [Named; 22] = [
        ("is_chinese", SchemeType::is_chinese),
        (
            "outputs_traditional_natively",
            SchemeType::outputs_traditional_natively,
        ),
        (
            "script_conversion_applies",
            SchemeType::script_conversion_applies,
        ),
        (
            "uses_chinese_punctuation",
            SchemeType::uses_chinese_punctuation,
        ),
        ("host_smart_punctuation", SchemeType::host_smart_punctuation),
        ("widens_full_width", SchemeType::widens_full_width),
        (
            "allows_english_emoji_mixing",
            SchemeType::allows_english_emoji_mixing,
        ),
        ("opens_local_modes", SchemeType::opens_local_modes),
        (
            "learns_into_main_dictionary",
            SchemeType::learns_into_main_dictionary,
        ),
        ("learns_english_words", SchemeType::learns_english_words),
        ("cloud_eligible", SchemeType::cloud_eligible),
        ("shows_glosses", SchemeType::shows_glosses),
        ("holds_phrase_progress", SchemeType::holds_phrase_progress),
        (
            "reranks_with_sentence_model",
            SchemeType::reranks_with_sentence_model,
        ),
        ("draws_reading", SchemeType::draws_reading),
        (
            "has_openable_candidate_list",
            SchemeType::has_openable_candidate_list,
        ),
        (
            "follows_pinyin_candidates",
            SchemeType::follows_pinyin_candidates,
        ),
        ("accepts_apostrophe", SchemeType::accepts_apostrophe),
        ("supports_fuzzy", SchemeType::supports_fuzzy),
        ("supports_autocorrect", SchemeType::supports_autocorrect),
        ("nine_key", SchemeType::nine_key),
        ("helpcode", SchemeType::helpcode),
    ];
    for scheme in [SchemeType::Vietnamese, SchemeType::Tibetan] {
        for (name, predicate) in on {
            assert!(predicate(scheme), "{name} for {scheme:?}");
        }
        for (name, predicate) in off {
            assert!(!predicate(scheme), "{name} for {scheme:?}");
        }
    }
}

/// `SchemeSet::ALL` 正好是 `from_u8` 认得的全部方案：加了方案却没改 `SchemeSet::LAST` 时，新方案会落在 `ALL` 之外，full 版的会话就切不到它。
#[test]
fn scheme_set_all_covers_every_scheme() {
    for value in 0..=u8::MAX {
        match SchemeType::from_u8(value) {
            Some(scheme) => assert!(
                SchemeSet::ALL.contains(scheme),
                "{scheme:?} is outside SchemeSet::ALL"
            ),
            None => assert!(
                u32::from(value) >= u16::BITS || SchemeSet::ALL.0 & (1 << value) == 0,
                "SchemeSet::ALL sets bit {value}, which names no scheme"
            ),
        }
    }
}

#[test]
fn only_pinyin_and_wubi_read_the_main_dictionary() {
    assert!(SchemeSet::ALL.reads_main_dictionary());
    assert!(!SchemeSet::EMPTY.reads_main_dictionary());
    for value in 0..=u8::MAX {
        let Some(scheme) = SchemeType::from_u8(value) else {
            continue;
        };
        let reads = matches!(
            scheme,
            SchemeType::Quanpin | SchemeType::Shuangpin | SchemeType::Wubi
        );
        assert_eq!(
            SchemeSet::of(&[scheme]).reads_main_dictionary(),
            reads,
            "{scheme:?}"
        );
    }
    assert!(!SchemeSet::of(&[
        SchemeType::JapaneseRomaji,
        SchemeType::Vietnamese,
        SchemeType::Tibetan,
    ])
    .reads_main_dictionary());
}

/// 只有全拼、双拼、五笔离不开 `msime-english.db`；读主库的集合一定也要求它，准备代次时据此先查英文库再查主库。
#[test]
fn only_pinyin_and_wubi_require_the_english_dictionary() {
    assert!(SchemeSet::ALL.requires_english_dictionary());
    assert!(!SchemeSet::EMPTY.requires_english_dictionary());
    for value in 0..=u8::MAX {
        let Some(scheme) = SchemeType::from_u8(value) else {
            continue;
        };
        let set = SchemeSet::of(&[scheme]);
        let requires = matches!(
            scheme,
            SchemeType::Quanpin | SchemeType::Shuangpin | SchemeType::Wubi
        );
        assert_eq!(set.requires_english_dictionary(), requires, "{scheme:?}");
        assert!(!set.reads_main_dictionary() || set.requires_english_dictionary());
    }
    assert!(!SchemeSet::of(&[
        SchemeType::JapaneseRomaji,
        SchemeType::Korean,
        SchemeType::Vietnamese,
        SchemeType::Tibetan,
        SchemeType::Cantonese,
        SchemeType::Zhuyin,
        SchemeType::Stroke,
    ])
    .requires_english_dictionary());
}

#[test]
fn lattice_static_evidence_removes_syllable_bonus_and_counts_unicode_characters() {
    let mut item = WordItem::new("xian", "西安", 36000, CandidateSource::Generated, "xi'an");
    assert_eq!(item.static_evidence(), None);
    item.sentence_association = true;
    let expected = Some(crate::ordering::StaticEvidence {
        log_prob_milli_nats: -4000,
        characters: 2,
    });
    assert_eq!(item.static_evidence(), expected);
    item.source = CandidateSource::NeuralKeyboard;
    assert_eq!(item.static_evidence(), expected);
    item.source = CandidateSource::Database;
    assert_eq!(item.static_evidence(), None);
    item.source = CandidateSource::Generated;
    item.canonical_pinyin.clear();
    assert_eq!(item.static_evidence(), None);
    item.canonical_pinyin = "xi'an".into();
    item.word.clear();
    assert_eq!(item.static_evidence(), None);
}
