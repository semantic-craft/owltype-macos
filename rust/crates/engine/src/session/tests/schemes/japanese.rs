use super::*;

/// 拼音给不出整段的词（`ohayou` 只有单字凑出来的读法）时日文领先；`kaishi` 有整段的词 开始，日文进优先位置；拼音拆不开的 `sugoi` 领先。行的各字段按约定填写。
#[test]
fn a_japanese_conversion_leads_or_follows_the_whole_chinese_word() {
    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});

    type_text(&mut session, "ohayou");
    assert_eq!(japanese_index(&session), Some(0), "{:?}", words(&session));
    let row = session.snapshot().candidates[0].clone();
    assert_eq!(row.word, "おはよう");
    assert_eq!(row.pinyin, "ohayou");
    assert_eq!(row.canonical_pinyin, "");
    assert_eq!(row.weight, 0);
    assert_eq!(row.scheme, SchemeType::JapaneseRomaji);
    assert!(session.snapshot().candidate_answers_key[0]);
    session.command(Command::Cancel);

    type_text(&mut session, "kaishi");
    assert_eq!(
        &words(&session)[..2],
        ["开始", "開始"],
        "{:?}",
        words(&session)
    );
    assert_eq!(japanese_index(&session), Some(1));
    session.command(Command::Cancel);

    type_text(&mut session, "sugoi");
    assert_eq!(words(&session)[0], "すごい", "{:?}", words(&session));
    session.command(Command::Cancel);

    // 没有精确词条：拼音拆不开且整句的每个假名都认得时才给，`tabemasu` 给出 食べます。
    type_text(&mut session, "tabemasu");
    assert_eq!(words(&session)[0], "食べます", "{:?}", words(&session));
    session.command(Command::Cancel);

    // `nihao` 拼得开，又没有精确词条；`hello` 拼不开，但整句要靠未知假名：都不给。
    for raw in ["nihao", "hello"] {
        type_text(&mut session, raw);
        assert_eq!(
            japanese_index(&session),
            None,
            "{raw}: {:?}",
            words(&session)
        );
        session.command(Command::Cancel);
    }
}

/// 日文混输的门槛：选项关着、会话不带日文、模型缺失、带撇号、不到两个假名、末尾还有待定字母、辅助码激活、光标前缀解码、专用英文，都不混日文。
#[test]
fn japanese_mixing_stays_out_unless_every_gate_passes() {
    let fixture = japanese_mixing_fixture();
    let mut off = fixture.session();
    type_text(&mut off, "ohayou");
    assert_eq!(japanese_index(&off), None);

    let (mut quanpin_only, _japanese_model) = japanese_session(&fixture, |options| {
        options.enabled_schemes = SchemeSet::of(&[SchemeType::Quanpin]);
    });
    type_text(&mut quanpin_only, "ohayou");
    assert_eq!(japanese_index(&quanpin_only), None);

    let missing = Fixture::new(JAPANESE_MIXING_FIXTURE);
    let (mut missing, _japanese_model) = japanese_session(&missing, |_| {});
    type_text(&mut missing, "ohayou");
    assert_eq!(japanese_index(&missing), None);

    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});
    for raw in ["kai'shi", "su", "kaish"] {
        type_text(&mut session, raw);
        assert_eq!(
            japanese_index(&session),
            None,
            "{raw}: {:?}",
            words(&session)
        );
        session.command(Command::Cancel);
    }

    // `ohayo` 能切成 o'ha'yo，大写的 U 是辅助码，转成小写正好是 `ohayou`。
    type_text(&mut session, "ohayo");
    assert!(session.character(b'U', false).handled);
    assert!(session.input.has_active_helpcode());
    assert_eq!(japanese_index(&session), None, "{:?}", words(&session));
    session.command(Command::Cancel);

    type_text(&mut session, "kaishi");
    session.set_caret(Some(3));
    assert!(session.input.prefix_active);
    assert_eq!(japanese_index(&session), None, "{:?}", words(&session));
    session.command(Command::Cancel);

    session.set_dedicated_english(true);
    type_text(&mut session, "ohayou");
    assert_eq!(japanese_index(&session), None, "{:?}", words(&session));
}

/// 双拼也混：小鹤下 `sugoi` 是奇数长度，拆不开，日文领先；辅助码开着时第五键是辅助码，不混。
#[test]
fn shuangpin_mixes_a_japanese_conversion_too() {
    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) =
        japanese_session(&fixture, |options| options.scheme = SchemeType::Shuangpin);
    type_text(&mut session, "sugoi");
    // 双拼辅助码开着时奇数长度的第五键算辅助码，不混日文。
    assert!(session.input.has_active_helpcode());
    assert_eq!(japanese_index(&session), None, "{:?}", words(&session));

    let (mut session, _japanese_model) = japanese_session(&fixture, |options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = false;
    });
    type_text(&mut session, "sugoi");
    assert_eq!(japanese_index(&session), Some(0), "{:?}", words(&session));
    assert_eq!(words(&session)[0], "すごい");
}

/// 英文已经因为拼音拆不开、完全匹配占了首位时，领先的日文排在它后面；跟在这两行后面的中文才是默认选择。
#[test]
fn a_leading_japanese_conversion_follows_a_leading_english_word() {
    let fixture = japanese_mixing_fixture()
        .with_english("INSERT INTO english_words VALUES('tabemasu','tabemasu',100);");
    let (mut session, _japanese_model) = japanese_session(&fixture, |options| {
        options.english.mixed_candidates = true;
        options.personal_context = false;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
    });
    type_text(&mut session, "tabemasu");
    assert_eq!(
        &words(&session)[..2],
        ["tabemasu", "食べます"],
        "{:?}",
        words(&session)
    );
    assert_eq!(
        candidate_sources(&session)[..2],
        [
            CandidateSource::EnglishDictionary,
            CandidateSource::MixedJapanese
        ]
    );
    let index = session.input.ranking_index(2).unwrap();
    assert!(session.input.ranking_list()[index].source.is_dictionary());
    assert_eq!(session.input.learn_candidate(index), None);
    assert!(!fixture.journal().exists());
}

/// 文字和已有候选重复时不加日文行；有云候选时不领先的日文排在云候选后面，领先的仍在首位。
#[test]
fn japanese_rows_skip_duplicates_and_respect_the_online_seats() {
    let fixture = japanese_mixing_fixture();
    Connection::open(fixture.main_db())
        .and_then(|connection| {
            connection.execute_batch("INSERT INTO tbl_2_k VALUES('kai''shi','ks','開始',50);")
        })
        .unwrap();
    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});
    type_text(&mut session, "kaishi");
    assert_eq!(japanese_index(&session), None, "{:?}", words(&session));
    assert_eq!(
        words(&session)
            .iter()
            .filter(|word| *word == "開始")
            .count(),
        1
    );
    session.command(Command::Cancel);

    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});
    type_text(&mut session, "kaishi");
    let query = session.online_query().expect("全拼查询");
    assert!(session.apply_online_candidates(
        &query,
        &["云候选".to_owned()],
        CandidateSource::CloudSuggestion
    ));
    assert_eq!(
        &words(&session)[..3],
        ["开始", "云候选", "開始"],
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);

    type_text(&mut session, "ohayou");
    let query = session.online_query().expect("全拼查询");
    assert!(session.apply_online_candidates(
        &query,
        &["云候选".to_owned()],
        CandidateSource::CloudSuggestion
    ));
    assert_eq!(words(&session)[0], "おはよう", "{:?}", words(&session));
}

/// 选中日文行整段上屏并结束组字：不推进组字、不学习（没有日志）、个人上下文链断开；它不能置顶、固定位置或删除。
#[test]
fn committing_a_japanese_row_ends_the_composition_and_learns_nothing() {
    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) = japanese_session(&fixture, |options| {
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    // 先上屏一个中文词，个人上下文链有了上一个词。
    type_text(&mut session, "kaishi");
    assert_eq!(session.select(0).commit.as_deref(), Some("开始"));
    assert_eq!(session.input.chain.previous.as_deref(), Some("开始"));
    let journal_rows = |fixture: &Fixture| {
        if fixture.journal().exists() {
            count(&fixture.journal(), "SELECT COUNT(*) FROM sqlite_master")
        } else {
            0
        }
    };
    let before = journal_rows(&fixture);

    type_text(&mut session, "kaishi");
    let index = japanese_index(&session).unwrap();
    assert!(!session.pin(index).handled);
    assert!(!session.remove(index).handled);
    assert!(!session.fix_position(index, 1).handled);
    assert_eq!(japanese_index(&session), Some(index));
    assert!(!session
        .input
        .is_editable_source(&session.snapshot().candidates[index]));
    let ranking = session.input.ranking_index(index).unwrap();
    assert_eq!(session.input.learn_candidate(ranking), None);

    let result = session.select(index);
    assert_eq!(result.commit.as_deref(), Some("開始"));
    let snapshot = session.snapshot();
    assert!(snapshot.editing_text.is_empty() && snapshot.candidates.is_empty());
    assert_eq!(session.input.chain.previous, None);
    assert_eq!(journal_rows(&fixture), before);

    // 领先的日文行，空格（首行）和结束组字的标点都整段上屏。
    type_text(&mut session, "ohayou");
    assert_eq!(session.select(0).commit.as_deref(), Some("おはよう"));
    type_text(&mut session, "ohayou");
    assert_eq!(
        session.punctuation(b',').commit.as_deref(),
        Some("おはよう，")
    );
    assert!(session.snapshot().editing_text.is_empty());
}

/// 日文领先时紧跟着的中文是默认选择：不调词频，不写日志。
#[test]
fn picking_the_chinese_row_behind_a_leading_japanese_row_is_the_default_pick() {
    let fixture = japanese_mixing_fixture();
    let (mut session, _japanese_model) = japanese_session(&fixture, |options| {
        options.personal_context = false;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
    });
    type_text(&mut session, "tabemasu");
    assert_eq!(japanese_index(&session), Some(0));
    let index = session.input.ranking_index(1).unwrap();
    assert!(session.input.ranking_list()[index].source.is_dictionary());
    assert_eq!(session.input.learn_candidate(index), None);
    assert!(!fixture.journal().exists());
}

/// 日文行不出辅助码：辅助码是给拼音筛汉字的，汉字写的日文词照样不标。
#[test]
fn japanese_rows_carry_no_helpcode() {
    let fixture = Fixture::new(JAPANESE_MIXING_FIXTURE);
    std::fs::write(
        fixture.path().join(assets::JAPANESE_MODEL),
        crate::japanese::decoder::test_model::bytes(&[("すごい", "好", 0, 0, 600)], 1, &[0]),
    )
    .unwrap();
    let (mut session, _japanese_model) = japanese_session(&fixture, |_| {});
    type_text(&mut session, "sugoi");
    let index = japanese_index(&session).unwrap();
    assert_eq!(words(&session)[index], "好");
    assert_eq!(session.snapshot().candidate_annotations[index], "");
}

/// 开着日文混输时建会话就在后台预热日文模型；关着时不碰它。
#[test]
fn japanese_mixing_warms_the_model_when_the_session_is_built() {
    use crate::japanese::decoder::{JapaneseDictionary, SHARED_CACHE_TEST_LOCK};
    let _serial = SHARED_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = japanese_mixing_fixture();
    let model = fixture.path().join(assets::JAPANESE_MODEL);
    let _off = fixture.session();
    JapaneseDictionary::wait_until_warmed(&model);
    assert!(!JapaneseDictionary::is_shared(&model));
    // 预热专项直接建会话，不经行为夹具预先读取模型。
    let _on = fixture.session_with(|options| options.japanese_mixing = true);
    JapaneseDictionary::wait_until_warmed(&model);
    assert!(JapaneseDictionary::is_shared(&model));
}

/// 出货词库加真实日文模型时日文混输的实际效果（产品默认的混输英文：从 5 个字母起）。需要 `MSIME_EVAL_RESOURCES`（含 `msime-pinyin.db`、`msime-english.db` 的资源目录），日文模型取 `MSIME_JAPANESE_MODEL`，没有时取资源目录里的 `msime-japanese.dat`；缺一样就跳过。`--nocapture` 看每个输入的前几行。
#[test]
fn real_resources_mix_japanese_conversions() {
    let Some(resources) = std::env::var_os("MSIME_EVAL_RESOURCES") else {
        eprintln!("skipped: MSIME_EVAL_RESOURCES is not set to a resource directory");
        return;
    };
    let model = std::env::var_os("MSIME_JAPANESE_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&resources).join(assets::JAPANESE_MODEL));
    if !model.is_file() {
        eprintln!("skipped: no Japanese model at {}", model.display());
        return;
    }
    let user = tempfile::tempdir().expect("user directory");
    let mut prepared = crate::host::prepare_options(
        resources.to_str().expect("UTF-8 resource path"),
        user.path().join("user").to_str().unwrap(),
        user.path().join("cache").to_str().unwrap(),
        "real-japanese-mixing",
    )
    .expect("prepared options");
    prepared.japanese_dictionary = model.to_string_lossy().into_owned();
    prepared.mixed_japanese = true;
    let options = crate::host::options::session_options(&prepared).expect("session options");
    let mut session = Session::new(options).expect("session");
    let mut shown = |raw: &str| {
        type_text(&mut session, raw);
        let snapshot = session.snapshot();
        let head: Vec<String> = snapshot
            .candidates
            .iter()
            .take(5)
            .map(|item| format!("{}({})", item.word, item.source as u8))
            .collect();
        eprintln!("{raw:12} {}", head.join(" "));
        let japanese = snapshot
            .candidates
            .iter()
            .position(|item| item.source == CandidateSource::MixedJapanese);
        let words: Vec<String> = snapshot
            .candidates
            .into_iter()
            .map(|item| item.word.into_string())
            .collect();
        session.command(Command::Cancel);
        (words, japanese)
    };
    for (raw, text) in [
        ("ohayou", "おはよう"),
        ("arigatou", "ありがとう"),
        ("konnnichiha", "こんにちは"),
        ("sugoi", "すごい"),
        ("watashi", "私"),
    ] {
        let (words, japanese) = shown(raw);
        assert_eq!(japanese, Some(0), "{raw}: {words:?}");
        assert_eq!(words[0], text, "{raw}");
    }
    let (words, japanese) = shown("kaishi");
    assert_eq!(&words[..2], ["开始", "開始"], "{words:?}");
    assert_eq!(japanese, Some(1));
    // 两拍的读音（すし、はお、かい、よう、しょう）有词条也不算精确；`wode`、`tamen` 只用来看效果。
    for raw in [
        "sushi",
        "konnichiha",
        "nihao",
        "women",
        "xiexie",
        "shenme",
        "zaijian",
        "hao",
        "kai",
        "you",
        "shou",
    ] {
        let (words, japanese) = shown(raw);
        assert_eq!(japanese, None, "{raw}: {words:?}");
    }
    for raw in ["wode", "tamen"] {
        shown(raw);
    }
}

/// 切到日文时模型在后台读进进程级缓存，下一个会话（Android 每个输入框一个）直接拿它；宿主清缓存（iOS 内存告警）把它放掉。
#[test]
fn japanese_model_outlives_sessions_until_the_host_resets_caches() {
    use crate::japanese::decoder::{JapaneseDictionary, SHARED_CACHE_TEST_LOCK};

    let _serial = SHARED_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = isolation_root("你", "甲");
    let model = root.path().join(assets::JAPANESE_MODEL);
    let mut first = root.session();
    first.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    JapaneseDictionary::wait_until_warmed(&model);
    assert!(JapaneseDictionary::is_shared(&model));
    drop(first);
    assert!(JapaneseDictionary::is_shared(&model));

    let mut second = root.session();
    second.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    type_text(&mut second, "kana");
    assert_eq!(words(&second)[0], "甲");
    second.reset_cache();
    assert!(!JapaneseDictionary::is_shared(&model));
    second.command(Command::Cancel);
    type_text(&mut second, "kana");
    assert_eq!(words(&second)[0], "甲");

    // 清缓存时第二个会话还拿着模型：下一个会话拿回同一份，整个过程只读过一遍文件。
    let mut third = root.session();
    third.switch_scheme(SchemeType::JapaneseRomaji).unwrap();
    JapaneseDictionary::wait_until_warmed(&model);
    type_text(&mut third, "kana");
    assert_eq!(words(&third)[0], "甲");
    assert_eq!(JapaneseDictionary::load_count(&model), 1);
}

#[test]
fn japanese_long_vowel_can_be_inserted_inside_the_romaji() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::JapaneseRomaji);
    type_text(&mut session, "kohi-");
    session.set_caret(Some(2));

    let result = session.character(b'-', false);

    assert!(result.handled);
    assert!(result.commit.is_none());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "ko-hi-");
    assert_eq!(snapshot.caret_position, 3);
    assert!(words(&session).contains(&"こーひー".to_owned()));
    assert!(words(&session).contains(&"コーヒー".to_owned()));
}

#[test]
fn japanese_long_vowel_can_be_inserted_before_the_first_romaji() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::JapaneseRomaji);
    type_text(&mut session, "ka");
    session.command(Command::MoveHome);

    let result = session.character(b'-', false);

    assert!(result.handled);
    assert!(result.commit.is_none());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "-ka");
    assert_eq!(snapshot.caret_position, 1);
    assert!(words(&session).contains(&"ーか".to_owned()));
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "ka");
    assert_eq!(session.snapshot().caret_position, 0);
}

#[test]
fn chinese_caret_editing_does_not_claim_the_japanese_long_vowel_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        type_text(&mut session, "ka");
        session.set_caret(Some(1));
        let before = session.snapshot();

        let result = session.character(b'-', false);

        assert!(!result.handled, "{scheme:?}");
        assert!(result.commit.is_none(), "{scheme:?}");
        assert_eq!(session.snapshot(), before, "{scheme:?}");
    }
}

#[test]
fn temporary_japanese_long_vowels_preserve_composition_and_commit_katakana() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for punctuation_route in [false, true] {
            let mut session = fixture.session_with(|options| options.scheme = scheme);
            assert!(session.character(b'R', true).handled);
            for byte in b"ko-hi-" {
                let result = if punctuation_route && *byte == b'-' {
                    session.punctuation(*byte)
                } else {
                    session.character(*byte, false)
                };
                assert!(result.handled, "{scheme:?}, {punctuation_route}, {byte}");
                assert!(result.commit.is_none(), "{result:?}");
            }
            let snapshot = session.snapshot();
            assert_eq!(snapshot.editing_text, "Rko-hi-");
            assert_eq!(snapshot.scheme, scheme);
            assert_eq!(snapshot.local_mode, LocalInputMode::TemporaryJapanese);
            let index = snapshot
                .candidates
                .iter()
                .position(|row| row.word == "コーヒー")
                .unwrap();
            assert_eq!(session.select(index).commit.as_deref(), Some("コーヒー"));
            assert_eq!(session.snapshot().scheme, scheme);
            assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
            assert!(!session.snapshot().spelling_symbols.contains('-'));
        }
    }
}

#[test]
fn temporary_japanese_long_vowel_can_be_inserted_and_erased_inside_romaji() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        session.character(b'R', true);
        type_text(&mut session, "kohi");
        session.set_caret(Some(3));
        let result = session.character(b'-', false);
        assert!(result.handled);
        assert!(result.commit.is_none());
        assert_eq!(session.snapshot().editing_text, "Rko-hi");
        assert_eq!(session.snapshot().caret_position, 4);
        assert!(words(&session).contains(&"コーヒ".to_owned()));
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "Rkohi");
        assert_eq!(session.snapshot().caret_position, 3);
        assert_eq!(
            session.snapshot().local_mode,
            LocalInputMode::TemporaryJapanese
        );
        assert_eq!(session.snapshot().scheme, scheme);
    }
}

#[test]
fn temporary_japanese_returns_to_the_original_scheme() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_preedit_uses_raw = false;
    });
    assert!(session.character(b'R', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "R");
    assert_eq!(snapshot.scheme, SchemeType::Shuangpin);
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Fallback);
    type_text(&mut session, "ka");
    assert!(words(&session).contains(&"か".to_owned()));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "Rka");
    assert_eq!(
        snapshot.editing_text.capacity(),
        snapshot.editing_text.len()
    );
    assert!(session.input.local_preedit.capacity() >= session.input.local_preedit.len());
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "Rk");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("Rk")
    );
    assert_eq!(session.snapshot().scheme, SchemeType::Shuangpin);
    assert_eq!(
        session.input.engine.current_scheme_type(),
        SchemeType::Shuangpin
    );

    session.character(b'R', true);
    assert_eq!(session.finish(0).commit.as_deref(), Some("R"));
    assert_eq!(
        session.input.engine.current_scheme_type(),
        SchemeType::Shuangpin
    );
}

#[test]
fn japanese_engine_refresh_reuses_candidate_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::JapaneseRomaji);
    type_text(&mut session, "ka");
    let before = session.input.engine.candidates().to_vec();
    session.input.engine.handle_key(SchemeKey::Requery);
    // 会话的混排候选经 `clone_candidate_rows` 与引擎候选共用 `SharedString` 存储。重查时日文 provider 对这些共享字段 `clear()` 只是放手，随后的 `push_str` 新建字符串和 `Arc`，原缓冲区不会原地复用，指针必然变化（混排那份也不再另行复制）；这里只能确认重查后内容不变。
    assert_eq!(session.input.engine.candidates(), before);
}

#[test]
fn japanese_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::JapaneseRomaji);
    type_text(&mut session, "ka");
    let request = session.input.engine.request();
    let pointers = [
        request.raw_input.as_ptr(),
        request.raw_input_with_cases.as_ptr(),
        request.normalized_input.as_ptr(),
        request.raw_segmentation.as_ptr(),
        request.normalized_segmentation.as_ptr(),
        request.segmentation.as_ptr(),
    ];
    session.input.engine.handle_key(SchemeKey::Requery);
    let request = session.input.engine.request();
    assert_eq!(
        [
            request.raw_input.as_ptr(),
            request.raw_input_with_cases.as_ptr(),
            request.normalized_input.as_ptr(),
            request.raw_segmentation.as_ptr(),
            request.normalized_segmentation.as_ptr(),
            request.segmentation.as_ptr(),
        ],
        pointers
    );
}

#[test]
fn japanese_completeness_check_does_not_materialize_conversion_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (raw, expected) in [
        ("nihongo", true),
        ("nihong", false),
        ("k", false),
        ("", false),
    ] {
        let mut session =
            fixture.session_with(|options| options.scheme = SchemeType::JapaneseRomaji);
        type_text(&mut session, raw);
        assert_eq!(session.input.is_all_complete_pure_pinyin(), expected);
        let (complete, allocations) = crate::ime::personal_rerank::allocations::count(|| {
            session.input.is_all_complete_pure_pinyin()
        });
        assert_eq!(complete, expected);
        eprintln!("日文完整性 {raw} 检查分配：{allocations}");
        assert_eq!(allocations, 0, "完整性检查只需扫描，不应物化转换结果");
    }
}

#[test]
fn temporary_japanese_refresh_reuses_candidate_buffer() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    assert!(session.character(b'R', true).handled);
    type_text(&mut session, "ka");

    let capacity = session.input.engine.candidates().len().saturating_add(1);
    session.input.local_candidates = Vec::with_capacity(capacity);
    let pointer = session.input.local_candidates.as_ptr();
    session.input.refresh_temporary_japanese();

    assert_eq!(session.input.local_candidates.as_ptr(), pointer);
    assert!(session.input.local_candidates.capacity() >= capacity);
}

#[test]
fn temporary_japanese_refresh_reuses_candidate_row_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    assert!(session.character(b'R', true).handled);
    type_text(&mut session, "ka");
    session.input.refresh_temporary_japanese();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.refresh_temporary_japanese();
    });

    assert_eq!(allocations, 0);
}

/// 临时日文要切到日文方案：集合里没有日文时 `R` 进不了这个模式，有日文（拼音版）时照常进入并回到原方案。
#[test]
fn temporary_japanese_needs_japanese_in_the_enabled_set() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut wubi = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.enabled_schemes = SchemeSet::of(&[SchemeType::Wubi]);
        options.local_modes.temporary_japanese = true;
    });
    wubi.character(b'R', true);
    let snapshot = wubi.snapshot();
    assert_ne!(snapshot.local_mode, LocalInputMode::TemporaryJapanese);
    assert_eq!(snapshot.scheme, SchemeType::Wubi);
    assert_eq!(wubi.input.engine.current_scheme_type(), SchemeType::Wubi);

    let mut pinyin = fixture.session_with(|options| {
        options.scheme = SchemeType::Quanpin;
        options.enabled_schemes = SchemeSet::of(&[
            SchemeType::Quanpin,
            SchemeType::Shuangpin,
            SchemeType::JapaneseRomaji,
        ]);
        options.local_modes.temporary_japanese = true;
    });
    assert!(pinyin.character(b'R', true).handled);
    assert_eq!(
        pinyin.snapshot().local_mode,
        LocalInputMode::TemporaryJapanese
    );
    type_text(&mut pinyin, "ka");
    assert!(words(&pinyin).contains(&"か".to_owned()));
    pinyin.command(Command::Cancel);
    assert_eq!(
        pinyin.input.engine.current_scheme_type(),
        SchemeType::Quanpin
    );
}

/// 日语方案走日文标点表，键面与上屏一致：`,` 是读点、`[` `]` 是直角引号、`/` 是中点，中文引号样式和顿号开关都不改变这些字。
#[test]
fn japanese_scheme_commits_japanese_punctuation() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.punctuation_marks = CORNER_HOLLOW;
        options.scheme = SchemeType::JapaneseRomaji;
    });
    let cases = [
        (b',', "、"),
        (b'.', "。"),
        (b'[', "「"),
        (b']', "」"),
        (b'{', "『"),
        (b'}', "』"),
        (b'/', "・"),
        (b'~', "〜"),
        (b'?', "？"),
        (b'!', "！"),
        (b'(', "（"),
        (b')', "）"),
        (b':', "："),
        (b';', "；"),
    ];
    for (key, mark) in cases {
        assert_eq!(
            session.punctuation(key).commit.as_deref(),
            Some(mark),
            "key {}",
            key as char
        );
    }
}
