use super::*;

#[test]
fn quanpin_host_preedit_uses_segmentation_without_changing_editing_or_commit() {
    for (raw, display) in [
        (b"nihao".as_slice(), "ni'hao"),
        (b"ni'hao".as_slice(), "ni'hao"),
        (b"nihao'".as_slice(), "ni'hao'"),
        (b"sahnghao".as_slice(), "sahng'hao"),
        (b"sahnghao'".as_slice(), "sahng'hao'"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut options = helpcode_fixture(root.path(), "", "");
        options.helpcode = false;
        let mut session = Session::new(&options).unwrap();
        type_text(&mut session, raw);
        let view = session.snapshot().unwrap();
        assert_eq!(view.preedit, display);
        assert_eq!(view.editing_text.as_bytes(), raw);
        assert_eq!(view.caret_position, raw.len());
        session.set_caret(Some(2));
        let moved = session.snapshot().unwrap();
        assert_eq!(moved.preedit, display);
        assert_eq!(moved.editing_text, view.editing_text);
        assert_eq!(moved.caret_position, 2);
        session.command(Command::MoveEnd).unwrap();
        assert_eq!(
            session
                .command(Command::CommitRaw)
                .unwrap()
                .commit
                .as_bytes(),
            raw
        );
    }
}

#[test]
fn quanpin_host_preedit_keeps_literal_and_local_modes_unsegmented() {
    let root = tempfile::tempdir().unwrap();
    let options = options(root.path());
    let mut session = Session::new(&options).unwrap();
    session.set_dedicated_english(true).unwrap();
    type_text(&mut session, b"nihao");
    assert_eq!(session.snapshot().unwrap().preedit, "nihao");
    session.command(Command::Cancel).unwrap();
    session.set_dedicated_english(false).unwrap();
    for raw in [b"Ynihao".as_slice(), b"https://example.test".as_slice()] {
        for byte in raw {
            assert!(
                session
                    .character(*byte, byte.is_ascii_uppercase())
                    .unwrap()
                    .handled
            );
        }
        let view = session.snapshot().unwrap();
        assert_eq!(view.preedit.as_bytes(), raw);
        session.command(Command::Cancel).unwrap();
    }
}

#[test]
fn offline_target_glosses_answer_chinese_candidates_only() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("zh-fr.db");
    offline_gloss_database(&path, "fr", 1);
    let path = path.to_str().unwrap();
    let candidates = vec![
        ("猫".into(), 0),
        ("天".into(), 0),
        ("狗".into(), 0),
        ("cat".into(), 4),
        ("猫".into(), 6),
    ];
    // A third sense is cut by the same display rule as the English glosses; Latin candidates and emoji sources get nothing.
    assert_eq!(
        candidate_target_glosses(path, "fr", &candidates).unwrap(),
        vec!["chat, chatte; félin", "jour; ciel", "", "", ""]
    );
}

#[test]
fn offline_target_glosses_refuse_a_file_for_another_language_or_version() {
    let directory = tempfile::tempdir().unwrap();
    let candidates = vec![("猫".into(), 0)];
    let message = |path: &Path, language| {
        candidate_target_glosses(path.to_str().unwrap(), language, &candidates)
            .unwrap_err()
            .to_string()
    };
    let renamed = directory.path().join("zh-ja.db");
    offline_gloss_database(&renamed, "fr", 1);
    assert_eq!(
        message(&renamed, "ja"),
        "Offline gloss dictionary language mismatch"
    );
    let future = directory.path().join("zh-de.db");
    offline_gloss_database(&future, "de", 2);
    assert_eq!(
        message(&future, "de"),
        "Offline gloss dictionary version unsupported"
    );
    let missing = directory.path().join("zh-ko.db");
    assert_eq!(
        message(&missing, "ko"),
        "Offline gloss dictionary unavailable"
    );
    assert!(
        !missing.exists(),
        "a read-only open must not create the file"
    );
    let damaged = directory.path().join("zh-es.db");
    std::fs::write(&damaged, "synthetic damaged database").unwrap();
    assert!(candidate_target_glosses(damaged.to_str().unwrap(), "es", &candidates).is_err());
}

#[test]
fn cloud_query_preserves_manual_quanpin_segmentation() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    for character in b"qi'e'huan" {
        assert!(session.character(*character, false).unwrap().handled);
    }
    let query = session.online_query().unwrap();
    assert!(query.available);
    assert_eq!(query.query_text, "qi'e'huan");
    // A source other than cloud or AI, an unavailable query, and a scheme no session issues are refused before the engine sees them.
    assert!(!session.apply_online_candidate(&query, "企鹅换", 2).unwrap());
    let unavailable = OnlineQuerySnapshot {
        available: false,
        ..query.clone()
    };
    assert!(!session
        .apply_online_candidate(&unavailable, "企鹅换", 0)
        .unwrap());
    let foreign = OnlineQuerySnapshot {
        scheme: 200,
        ..query.clone()
    };
    assert!(!session
        .apply_online_candidates(&foreign, &["企鹅换".to_owned()], 1)
        .unwrap());
    session.command(Command::Cancel).unwrap();
    assert_eq!(
        session.online_query().unwrap(),
        OnlineQuerySnapshot::default()
    );
}

/// 网址模式下 Esc 丢弃网址，不上屏，回到没有本地模式的状态。
#[test]
fn url_escape_discards_without_commit() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"www");
    assert!(session.punctuation(b'.').unwrap().handled);
    type_text(&mut session, b"a");
    assert_eq!(session.snapshot().unwrap().local_mode, "url");
    let result = session.command(Command::Cancel).unwrap();
    assert!(result.handled);
    assert!(!result.has_commit, "{:?}", result.commit);
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.local_mode, "none");
    assert!(snapshot.preedit.is_empty());
}

#[test]
fn session_options_map_every_host_field() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.scheme = 1;
    value.shuangpin_profile = 2;
    value.shuangpin_preedit_uses_raw = false;
    value.single_character_only = true;
    value.learning = true;
    value.autocorrect_transposition = false;
    value.autocorrect_neighbor = true;
    value.fuzzy_pinyin_rules = u32::MAX;
    value.wubi_mixed_pinyin = true;
    value.helpcode = true;
    value.strict_quanpin_helpcode = true;
    value.helpcode_schema = "xiaohe".into();
    value.chinese_punctuation = false;
    value.paired_punctuation = false;
    value.punctuation_lock = 2;
    value.frequency_mode = "linear".into();
    value.frequency_trigger_count = 3;
    value.frequency_linear_step = 4;
    value.mixed_english = false;
    value.english_minimum_prefix = 7;
    value.mixed_emoji = true;
    value.mixed_kaomoji = true;
    value.mixed_symbols = true;
    value.mixed_japanese = true;
    value.local_date_time = false;
    value.local_temporary_japanese = false;
    value.sentence_association.neural_keyboard = true;
    value.rescoring_context = "上文".into();
    value.sentence_alternatives = false;
    value.vietnamese_input_method = 1;
    value.vietnamese_tone_style = 1;
    let mapped = super::super::options::session_options(&value).unwrap();
    assert_eq!(mapped.paths.dictionaries, Path::new(&value.dictionaries));
    assert_eq!(
        mapped.vietnamese_input_method,
        crate::vietnamese::InputMethod::Vni
    );
    assert_eq!(
        mapped.vietnamese_tone_style,
        crate::vietnamese::ToneStyle::Classic
    );
    assert_eq!(mapped.scheme, crate::SchemeType::Shuangpin);
    assert_eq!(
        mapped.shuangpin_profile,
        crate::ShuangpinProfileKind::Shoudao
    );
    assert!(!mapped.shuangpin_preedit_uses_raw);
    assert!(mapped.single_character_only);
    assert!(mapped.learning);
    assert_eq!(mapped.autocorrect_types, crate::autocorrect_type::NEIGHBOR);
    assert_eq!(mapped.fuzzy_pinyin.rules, crate::fuzzy_rule::ALL);
    assert!(mapped.wubi.mixed_pinyin);
    assert!(mapped.helpcode);
    assert!(mapped.strict_quanpin_helpcode);
    assert_eq!(mapped.helpcode_schema, "xiaohe");
    assert!(!mapped.chinese_punctuation);
    assert!(!mapped.paired_punctuation);
    assert_eq!(mapped.punctuation_lock, 2);
    assert_eq!(
        mapped.frequency.mode,
        crate::FrequencyAdjustmentMode::Linear
    );
    assert_eq!(mapped.frequency.trigger_count, 3);
    assert_eq!(mapped.frequency.linear_step, 4);
    assert!(!mapped.english.mixed_candidates);
    assert_eq!(mapped.english.minimum_prefix, 7);
    assert!(mapped.expressive.emoji_candidates && mapped.expressive.kaomoji_candidates);
    assert!(mapped.expressive.symbol_candidates);
    assert!(mapped.japanese_mixing);
    assert!(!mapped.local_modes.date_time && !mapped.local_modes.temporary_japanese);
    assert!(mapped.local_modes.unicode && mapped.local_modes.temporary_english);
    assert!(mapped.sentence_association.neural_keyboard);
    assert_eq!(mapped.rescoring_context, "上文");
    assert!(!mapped.sentence_alternatives);
    assert!(mapped.personal_context);
    assert_eq!(mapped.enabled_schemes, crate::SchemeSet::ALL);
}

/// 引擎库只有一套默认值（`SessionOptions::new`：辅助码关、表名 `wubi86`、学习开），门面不从它继承：宿主给的辅助码、学习开关原样交给会话，个人上下文按产品一直的取值打开。
#[test]
fn session_options_do_not_inherit_the_library_defaults() {
    let library = crate::SessionOptions::new(crate::RuntimePaths::default());
    assert!(!library.helpcode);
    assert_eq!(library.helpcode_schema, "wubi86");
    assert!(library.learning && library.personal_context);

    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.helpcode = true;
    value.helpcode_schema = "ziranma".into();
    value.learning = false;
    let mapped = super::super::options::session_options(&value).unwrap();
    assert!(mapped.helpcode);
    assert_eq!(mapped.helpcode_schema, "ziranma");
    assert!(!mapped.learning);
    assert!(mapped.personal_context);
}

#[test]
fn gloss_keys_follow_the_bridge_rules() {
    assert_eq!(
        candidate_gloss_key("Don't Stop-Me", 4),
        Some(("don't stop-me".to_owned(), false))
    );
    assert_eq!(
        candidate_gloss_key("天气", 0),
        Some(("天气".to_owned(), true))
    );
    // Mixed text with a Han character is looked up verbatim as Chinese.
    assert_eq!(
        candidate_gloss_key("A股", 0),
        Some(("A股".to_owned(), true))
    );
    assert_eq!(candidate_gloss_key("天气", 6), None);
    assert_eq!(candidate_gloss_key("天气", 7), None);
    // 日文混输行的汉字是日文，不当中文查释义。
    assert_eq!(candidate_gloss_key("私", 13), None);
    // 脚本插件的行不交给任何释义来源，汉字和英文都一样。
    assert_eq!(candidate_gloss_key("天气", 14), None);
    assert_eq!(candidate_gloss_key("hello", 14), None);
    assert_eq!(candidate_gloss_key("- '", 4), None);
    assert_eq!(candidate_gloss_key("123", 0), None);
    assert_eq!(candidate_gloss_key("〇", 0), None);
}

#[test]
fn gloss_display_keeps_two_senses_and_withholds_control_characters() {
    assert_eq!(candidate_gloss_display("a; b; c"), "a; b");
    let joined = candidate_gloss_display("alpha;beta");
    assert_eq!(joined, "alpha; beta");
    assert_eq!(joined.capacity(), joined.len());
    assert_eq!(candidate_gloss_display("甲；乙;丙"), "甲; 乙");
    assert_eq!(
        candidate_gloss_display(";; first ;  ; second"),
        "first; second"
    );
    assert_eq!(
        candidate_gloss_display("  spaced \t out\r\nwords  "),
        "spaced out words"
    );
    assert_eq!(candidate_gloss_display("only"), "only");
    assert_eq!(candidate_gloss_display(""), "");
    assert_eq!(candidate_gloss_display("bad\u{7}bell"), "");
    assert_eq!(candidate_gloss_display("bad\u{85}next"), "");
    // A control character in the third sense is cut before the check sees it.
    assert_eq!(candidate_gloss_display("a; b; \u{1}"), "a; b");
}

#[test]
fn snapshot_vectors_stay_parallel_to_the_candidates() {
    let root = tempfile::tempdir().unwrap();
    let options = helpcode_fixture(root.path(), "", "你=ab\n好=cd\n拟=ef\n");
    let mut session = Session::new(&options).unwrap();
    type_text(&mut session, b"nihao");
    let view = session.snapshot().unwrap();
    let count = view.candidates.len();
    assert!(count > 0);
    for length in [
        view.candidate_codes.len(),
        view.candidate_annotations.len(),
        view.candidate_sources.len(),
        view.candidate_positions.len(),
        view.candidate_corrected.len(),
        view.candidate_answers_key.len(),
    ] {
        assert_eq!(length, count);
    }
    assert_eq!(view.local_mode, "none");
    assert_eq!(view.scheme, 0);
    assert_eq!(view.reading, "");
    assert_eq!(view.shuangpin_profile, "xiaohe");
    assert!(!view.microsoft_shuangpin);
}

/// Hosts keep their sessions in a thread-local map, so a session can be dropped while its thread exits, after that thread's cached journal is already destroyed. Its drop still flushes and releases without touching the destroyed cache; it used to abort the process (`cannot access a Thread Local Storage value during or after destruction`).
#[test]
fn a_session_dropped_while_its_thread_exits_does_not_abort() {
    use crate::user_dictionary::journal::{cache_generation, thread_holds_journal};
    thread_local! {
        static HELD: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) };
    }
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    value.learning = true;
    for directory in [&value.resources, &value.dictionaries] {
        Connection::open(Path::new(directory).join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                 INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',200),('ni''hao','nh','拟好',100);",
            )
            .unwrap();
    }
    let journal = Path::new(&value.user_data).join("msime_user.db");
    std::thread::spawn(move || {
        let generation = cache_generation();
        // The map is registered before the journal cache, so thread exit destroys the cache first.
        HELD.with(|held| {
            *held.borrow_mut() = Some(Session::new(&value).unwrap());
            let mut held = held.borrow_mut();
            let session = held.as_mut().unwrap();
            type_text(session, b"nihao");
            let index = session
                .snapshot()
                .unwrap()
                .candidates
                .iter()
                .position(|word| word == "拟好")
                .unwrap();
            session.select(index).unwrap();
        });
        // Another test closing every journal meanwhile takes the parked connection away.
        assert!(thread_holds_journal() || cache_generation() != generation);
    })
    .join()
    .unwrap();
    // The drop during thread exit wrote the queued pick, not merely survived.
    let written: i64 = Connection::open(&journal)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM personal_bigram WHERE previous=char(1) AND word='拟好'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(written, 1);
}

#[test]
fn chaizi_options_map_into_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    let off = super::super::options::session_options(&value).unwrap();
    assert!(!off.local_modes.chaizi && !off.chaizi_traditional_output);
    value.local_chaizi = true;
    value.chaizi_traditional_output = true;
    let on = super::super::options::session_options(&value).unwrap();
    assert!(on.local_modes.chaizi && on.chaizi_traditional_output);
}

#[test]
fn host_multilingual_snapshot_keeps_the_raw_identity_and_language_ranges() {
    use crate::multilingual::Language;
    let root = tempfile::tempdir().unwrap();
    let value = multilingual_fixture(root.path());
    let mut session = Session::new(&value).unwrap();
    type_text(&mut session, b"hellonihaoohayou");
    let snapshot = session.snapshot().unwrap();
    let index = snapshot
        .candidate_sources
        .iter()
        .position(|source| *source == CandidateSource::Multilingual as u8)
        .expect("宿主应保留连续混合行");
    assert_eq!(snapshot.candidates[index], "hello你好おはよう");
    let metadata = snapshot
        .multilingual_conversion
        .expect("宿主快照应保留语言边界");
    assert_eq!(metadata.raw_input, "hellonihaoohayou");
    assert_eq!(metadata.raw_input, snapshot.editing_text);
    assert_eq!(
        metadata
            .conversion
            .segments
            .iter()
            .map(|segment| (
                segment.language,
                segment.input.clone(),
                segment.text.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (Language::English, 0..5, "hello"),
            (Language::Chinese, 5..10, "你好"),
            (Language::Japanese, 10..16, "おはよう"),
        ]
    );
    assert_eq!(session.select(index).unwrap().commit, "hello你好おはよう");
    assert!(session
        .snapshot()
        .unwrap()
        .multilingual_conversion
        .is_none());
    type_text(&mut session, b"nihao");
    assert!(session
        .snapshot()
        .unwrap()
        .multilingual_conversion
        .is_none());
    session.command(Command::Cancel).unwrap();
    assert!(session
        .snapshot()
        .unwrap()
        .multilingual_conversion
        .is_none());
}
