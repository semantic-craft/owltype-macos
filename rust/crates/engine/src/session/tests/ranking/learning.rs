use super::*;

#[test]
fn journal_path_lookup_reuses_the_session_path() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let session = fixture.session();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert_eq!(session.input.journal_path(), session.input.journal_path());
    });

    assert_eq!(
        allocations, 0,
        "journal path lookup allocated {allocations} buffers"
    );
}

#[test]
fn ordinary_candidate_positions_skip_missing_journal_work() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let mut candidates = session.input.engine.candidates().to_vec();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.apply_candidate_positions(&mut candidates);
    });

    assert_eq!(
        allocations, 0,
        "ordinary position refresh allocated {allocations} buffers"
    );
}

#[test]
fn personal_context_keeps_only_the_matching_learned_leader() {
    // 日志必须准确对应当前首选；其它读音、来源、权重或删除记录不能锁住它。
    for (dictionary, key, value, operation, weight, enabled, expected) in [
        ("pinyin", "ni", "甲", "upsert", 100, true, "甲"),
        ("pinyin", "ni", "甲", "upsert", 100, false, "丙"),
        ("pinyin", "li", "甲", "upsert", 100, true, "丙"),
        ("pinyin", "ni", "乙", "upsert", 100, true, "丙"),
        ("pinyin", "ni", "甲", "upsert", 99, true, "丙"),
        ("pinyin", "ni", "甲", "delete", 100, true, "丙"),
        ("english", "ni", "甲", "upsert", 100, true, "丙"),
    ] {
        let fixture = Fixture::new(CONTEXT_FIXTURE);
        let journal = crate::user_dictionary::journal::open_journal(&fixture.journal()).unwrap();
        journal
            .execute(
                "INSERT INTO personal_bigram(previous,word,count) VALUES('子','丙',32)",
                [],
            )
            .unwrap();
        journal.execute(
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight) VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![dictionary, key, value, operation, weight],
        ).unwrap();
        drop(journal);
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Quanpin;
            if enabled {
                options.frequency.mode = FrequencyAdjustmentMode::Promote;
            }
        });
        type_text(&mut session, "hao");
        select_word(&mut session, "子");
        type_text(&mut session, "ni");
        assert_eq!(
            words(&session)[0],
            expected,
            "{dictionary}/{key}/{value}/{operation}/{weight}, enabled={enabled}"
        );
        if !enabled {
            let result = session.pin(index_of(&session, "甲"));
            assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
            assert_eq!(words(&session)[0], "甲", "关闭调频仍须尊重手动置顶");
        }
        if expected == "甲" {
            assert_eq!(
                words(&session),
                ["甲", "丙", "乙"],
                "保留首选后其它候选仍按上下文排序"
            );
            // 前缀管线也走同一重排入口；只有拼音字典行可以复用拼音权重日志。
            type_text(&mut session, "hao");
            session.set_caret(Some(2));
            assert!(session.input.prefix_active);
            assert_eq!(session.input.prefix_query_input, "ni");
            let original = session.input.prefix_candidates.clone();
            for (source, scheme, leader) in [
                (CandidateSource::UserDatabase, SchemeType::Quanpin, "甲"),
                (CandidateSource::Database, SchemeType::Wubi, "丙"),
                (CandidateSource::Generated, SchemeType::Quanpin, "甲"),
            ] {
                session.input.prefix_active = true;
                session.input.prefix_candidates = original.clone();
                session.input.prefix_candidates[0].source = source;
                session.input.prefix_candidates[0].scheme = scheme;
                session.input.update_mixed_candidates();
                assert!(session.input.prefix_active);
                let injected = session
                    .input
                    .mixed_candidates
                    .iter()
                    .find(|row| row.word == "甲")
                    .unwrap();
                assert_eq!(injected.source, source);
                assert_eq!(injected.scheme, scheme);
                assert_eq!(
                    session.input.mixed_candidates[0].word, leader,
                    "{source:?}/{scheme:?}"
                );
            }
        }
    }
}

#[test]
fn personal_rerank_refresh_reuses_shown_rows_and_preserves_learning_order() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    let mut session = fixture.session();
    for _ in 0..4 {
        type_text(&mut session, "hao");
        select_word(&mut session, "子");
        type_text(&mut session, "ni");
        select_word(&mut session, "乙");
        session.punctuation(b',');
    }
    type_text(&mut session, "hao");
    select_word(&mut session, "子");
    type_text(&mut session, "ni");

    for prefix in [false, true] {
        if prefix {
            type_text(&mut session, "hao");
            session.set_caret(Some(2));
        }
        assert!(session.input.personal_reranked);
        assert_eq!(session.input.mixed_candidates[0].word, "乙");
        let before = session.snapshot();
        let ranking = session.input.ranking_list().to_vec();
        let mut string_pointers: Vec<_> = session
            .input
            .mixed_candidates
            .iter()
            .map(|row| row.word.as_ptr())
            .collect();
        string_pointers.sort_unstable();

        session.input.update_mixed_candidates();

        assert_eq!(session.snapshot(), before);
        assert_eq!(session.input.ranking_list(), ranking);
        let mut refreshed_pointers: Vec<_> = session
            .input
            .mixed_candidates
            .iter()
            .map(|row| row.word.as_ptr())
            .collect();
        refreshed_pointers.sort_unstable();
        assert_eq!(refreshed_pointers, string_pointers);
        let original_index = session.input.ranking_index(0).unwrap();
        assert_ne!(original_index, 0);
        assert_eq!(session.input.ranking_list()[original_index].word, "乙");
    }
}

#[test]
fn personal_context_keeps_an_exact_reading_ahead_of_a_shorter_reading() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_h VALUES('hao','h','子',100);
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_g VALUES('gei','g','甲',100);
INSERT INTO tbl_1_g VALUES('ge','g','乙',1000);",
    );
    let journal = crate::user_dictionary::journal::open_journal(&fixture.journal()).unwrap();
    journal
        .execute(
            "INSERT INTO personal_bigram(previous,word,count) VALUES('子','乙',32)",
            [],
        )
        .unwrap();
    drop(journal);
    let mut session = fixture.session_with(|options| {
        options.personal_context = true;
        options.helpcode = false;
    });
    type_text(&mut session, "gei");
    assert_eq!(words(&session)[0], "甲");
    assert!(words(&session).iter().any(|word| word == "乙"));
    session.command(Command::Cancel);
    type_text(&mut session, "hao");
    select_word(&mut session, "子");
    type_text(&mut session, "gei");
    assert_eq!(words(&session)[0], "甲");
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("甲")
    );
}

#[test]
fn personal_context_reranks_complete_alternative_segmentations_together() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_h VALUES('hen','h','很',100);
CREATE TABLE tbl_2_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_f VALUES('fang''an','fa','方案',1000);
INSERT INTO tbl_2_f VALUES('fan''gan','fg','反感',100);",
    );
    let journal = crate::user_dictionary::journal::open_journal(&fixture.journal()).unwrap();
    journal
        .execute(
            "INSERT INTO personal_bigram(previous,word,count) VALUES('很','反感',32)",
            [],
        )
        .unwrap();
    drop(journal);
    let mut session = fixture.session_with(|options| {
        options.personal_context = true;
        options.helpcode = false;
    });
    type_text(&mut session, "fangan");
    assert_eq!(words(&session)[0], "方案");
    assert!(words(&session).iter().any(|word| word == "反感"));
    session.command(Command::Cancel);
    type_text(&mut session, "hen");
    select_word(&mut session, "很");
    type_text(&mut session, "fangan");
    assert_eq!(words(&session)[0], "反感");
}

#[test]
fn next_word_prediction_is_opt_in_and_has_no_composing_text() {
    let fixture = prediction_fixture();
    let mut off = fixture.session_with(|options| options.learning = false);
    type_text(&mut off, "chi");
    assert_eq!(select_word(&mut off, "吃").commit.as_deref(), Some("吃"));
    assert!(off.snapshot().candidates.is_empty());
    let mut on = fixture.session_with(|options| {
        options.next_word_prediction = true;
        options.learning = false;
    });
    type_text(&mut on, "chi");
    assert_eq!(select_word(&mut on, "吃").commit.as_deref(), Some("吃"));
    let snapshot = on.snapshot();
    assert!(snapshot.prediction);
    assert!(snapshot.preedit.is_empty() && snapshot.editing_text.is_empty());
    assert!(snapshot.candidates.iter().any(|row| row.word == "饭"));
    assert!(snapshot.candidates.iter().any(|row| row.word == "东西"));
    assert!(snapshot.candidates.iter().all(|row| row.pinyin.is_empty()));
    assert_eq!(select_word(&mut on, "饭").commit.as_deref(), Some("饭"));
    assert!(on.snapshot().candidates.iter().any(|row| row.word == "菜"));
}

/// 联想按上屏的词查以它开头的长词，给的是后半截：上屏 巨 不联想出 巨乳 的 乳。
#[test]
fn next_word_prediction_skips_offensive_words() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_1_j VALUES('ju','j','巨',1000);
CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
INSERT INTO tbl_2_j VALUES('ju''ru','jr','巨乳',300);
INSERT INTO tbl_2_j VALUES('ju''ren','jr','巨人',100);",
    );
    let mut session = fixture.session_with(|options| {
        options.next_word_prediction = true;
        options.learning = false;
    });
    type_text(&mut session, "ju");
    assert_eq!(
        select_word(&mut session, "巨").commit.as_deref(),
        Some("巨")
    );
    let snapshot = session.snapshot();
    assert!(snapshot.prediction);
    assert!(snapshot.candidates.iter().any(|row| row.word == "人"));
    assert!(snapshot.candidates.iter().all(|row| row.word != "乳"));
}

#[test]
fn next_word_prediction_never_commits_on_space_return_delete_or_finish() {
    let fixture = prediction_fixture();
    for command in [
        Command::CommitCandidate,
        Command::CommitRaw,
        Command::Backspace,
        Command::DeleteForward,
    ] {
        let mut session = fixture.session_with(|options| options.next_word_prediction = true);
        type_text(&mut session, "chi");
        select_word(&mut session, "吃");
        let result = session.command(command);
        assert!(!result.handled && result.commit.is_none(), "{command:?}");
        assert!(!session.snapshot().prediction);
    }
    let mut session = fixture.session_with(|options| options.next_word_prediction = true);
    type_text(&mut session, "chi");
    select_word(&mut session, "吃");
    assert!(session.finish(0).commit.is_none());
    assert!(session.snapshot().candidates.is_empty());
}

#[test]
fn next_word_prediction_clears_on_direct_candidate_key_and_conversion_navigation() {
    let fixture = prediction_fixture();
    for conversion in [false, true] {
        let mut session = fixture.session_with(|options| options.next_word_prediction = true);
        type_text(&mut session, "chi");
        select_word(&mut session, "吃");
        let result = if conversion {
            session.conversion_left_from(0)
        } else {
            session.candidate_key(b'1')
        };
        assert!(!result.handled && result.commit.is_none());
        assert!(!session.snapshot().prediction);
    }
}

#[test]
fn next_word_prediction_uses_learned_transitions_only_when_learning_is_enabled() {
    let fixture = prediction_fixture();
    let store =
        crate::user_dictionary::ngram_store::PersonalNgramStore::for_journal(&fixture.journal());
    store
        .record(&[crate::lattice::personal::PersonalTransition {
            earlier: String::new(),
            previous: "吃".into(),
            word: "合成词".into(),
            times: 3,
        }])
        .unwrap();
    for learning in [false, true] {
        let mut session = fixture.session_with(|options| {
            options.next_word_prediction = true;
            options.learning = learning;
        });
        type_text(&mut session, "chi");
        select_word(&mut session, "吃");
        assert_eq!(
            session
                .snapshot()
                .candidates
                .iter()
                .any(|row| row.word == "合成词"),
            learning
        );
    }
}

#[test]
fn next_word_prediction_reset_does_not_learn_across_the_discarded_context() {
    let fixture = prediction_fixture();
    let mut session = fixture.session_with(|options| options.next_word_prediction = true);
    type_text(&mut session, "chi");
    select_word(&mut session, "吃");
    session.reset_context();
    type_text(&mut session, "fan");
    select_word(&mut session, "饭");
    let store =
        crate::user_dictionary::ngram_store::PersonalNgramStore::for_journal(&fixture.journal());
    assert!(store.next_words("吃", 8).is_empty());
}

#[test]
fn quanpin_retroflex_selection_consumes_raw_letters_and_learns_canonical_reading() {
    for (input, word, rest, canonical, caret) in [
        ("shdx", "上海大学", "", "shang'hai'da'xue", None),
        ("zhg", "中国", "", "zhong'guo", None),
        ("shdxni", "上海大学", "ni", "shang'hai'da'xue", None),
        ("shdxni", "上海大学", "ni", "shang'hai'da'xue", Some(4)),
    ] {
        let fixture = Fixture::new(
            "CREATE TABLE tbl_4_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_4_s VALUES('shang''hai''da''xue','shdx','上海大雪',11000),('shang''hai''da''xue','shdx','上海大学',10000);\
CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_z VALUES('zhong''guo','zg','忠国',11000),('zhong''guo','zg','中国',9000);\
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',8000);",
        );
        let mut session = fixture.session_with(|options| {
            options.helpcode = false;
            options.frequency.mode = FrequencyAdjustmentMode::Promote;
        });
        type_text(&mut session, input);
        if let Some(caret) = caret {
            session.set_caret(Some(caret));
        }
        let index = index_of(&session, word);
        assert!(index > 0, "调频回归需要明确选择非首选词");
        let row = &session.snapshot().candidates[index];
        assert_eq!(row.canonical_pinyin, canonical);
        assert_eq!(row.pinyin.replace('\'', "").len(), input.len() - rest.len());
        assert_eq!(session.select(index).commit.as_deref(), Some(word));
        assert_eq!(session.snapshot().editing_text, rest);
        let journal = Connection::open(fixture.journal()).unwrap();
        let learned: i64 = journal.query_row(
            "SELECT count(*) FROM user_dictionary_operations WHERE key=?1 AND value=?2 AND operation<>'delete'",
            [canonical, word], |row| row.get(0),
        ).unwrap();
        assert!(learned > 0, "简拼选择未按标准读音学习");
    }
}

#[test]
fn quanpin_fuzzy_selection_can_cross_the_literal_candidate_group() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_z VALUES('zi''qian','zq','自谦',300),('zi''qian','zq','自前',200),('zi''qian','zq','资遣',100);\
INSERT INTO tbl_2_z VALUES('zhi''qian','zq','之前',50);",
    );
    let mut session = Fixture::session_with(&fixture, |options| {
        options.helpcode = false;
        options.fuzzy_pinyin.rules = crate::types::fuzzy_rule::Z_ZH;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
    });
    type_text(&mut session, "ziqian");
    let initial = words(&session);
    let initial_index = index_of(&session, "之前");
    assert!(
        initial_index >= 3,
        "模糊候选必须先位于字面候选之后: {initial:?}"
    );
    assert_eq!(
        session.select(initial_index).commit.as_deref(),
        Some("之前")
    );

    let mut next = Fixture::session_with(&fixture, |options| {
        options.helpcode = false;
        options.fuzzy_pinyin.rules = crate::types::fuzzy_rule::Z_ZH;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
    });
    type_text(&mut next, "ziqian");
    let learned = words(&next);
    assert!(
        index_of(&next, "之前") < 3,
        "选择模糊候选后应能进入字面候选组前列: {learned:?}"
    );
}

#[test]
fn quanpin_alternative_series_selection_consumes_letters_and_learns_its_own_reading() {
    for (input, word, canonical, rest, caret) in [
        ("fanouer", "帆偶尔", "fan'ou'er", "", None),
        ("fanouer", "帆", "fan", "ouer", None),
        ("fanouerni", "帆偶尔", "fan'ou'er", "ni", Some(7)),
    ] {
        let fixture = Fixture::new(
            "CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_f VALUES('fa','f','发',300),('fan','f','帆',200);\
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('nou','n','耨',1),('ni','n','尼',100);\
CREATE TABLE tbl_1_o(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_o VALUES('ou','o','偶',100);\
CREATE TABLE tbl_1_e(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_e VALUES('er','e','尔',100);\
CREATE TABLE tbl_2_o(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_o VALUES('ou''er','oe','偶尔',1000);\
CREATE TABLE tbl_3_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);",
        );
        if word == "帆" {
            // 调频需要同读音的另一条高权重词，不能依靠默认接受也写日志。
            Connection::open(fixture.main_db())
                .unwrap()
                .execute("INSERT INTO tbl_1_f VALUES('fan','f','凡',300)", [])
                .unwrap();
        }
        let mut session = fixture.session_with(|options| {
            options.helpcode = false;
            options.autocorrect_types = 0;
            options.frequency.mode = FrequencyAdjustmentMode::Promote;
        });
        type_text(&mut session, input);
        if let Some(caret) = caret {
            session.set_caret(Some(caret));
        }
        let index = index_of(&session, word);
        let row = &session.snapshot().candidates[index];
        assert_eq!(
            row.pinyin.replace('\'', "").len(),
            if word == "帆" { 3 } else { 7 }
        );
        assert_eq!(row.canonical_pinyin, canonical);
        assert!(row.corrected_from.is_empty());
        let selected = session.select(index);
        assert_eq!(selected.diagnostic, None);
        assert_eq!(selected.commit.as_deref(), Some(word));
        assert_eq!(session.snapshot().editing_text, rest);
        let journal = Connection::open(fixture.journal()).unwrap();
        let learned: i64 = journal.query_row(
            "SELECT count(*) FROM user_dictionary_operations WHERE key=?1 AND value=?2 AND operation<>'delete'",
            [canonical, word], |row| row.get(0),
        ).unwrap();
        assert!(
            learned > 0,
            "{input}/{word}/{canonical}：备选切分必须按候选自己的标准读音学习"
        );
        if word == "帆" {
            assert_eq!(
                select_word(&mut session, "偶尔").commit.as_deref(),
                Some("偶尔")
            );
            assert!(session.snapshot().editing_text.is_empty());
        }
    }
}

#[test]
fn quanpin_boundaries_follow_the_display_separators() {
    assert_eq!(
        quanpin_raw_boundaries("nihaoma", "ni'hao'ma"),
        vec![0, 2, 5, 7]
    );
    assert_eq!(quanpin_raw_boundaries("ni'hao", "ni'hao"), vec![0, 3, 6]);
    assert_eq!(quanpin_raw_boundaries("ni'", "ni'"), vec![0, 3]);
    assert_eq!(quanpin_raw_boundaries("sahng", "sahng"), vec![0, 5]);
    // A display that does not spell the raw letters maps nothing rather than an arbitrary span.
    assert!(quanpin_raw_boundaries("nihao", "ni'ha").is_empty());
    assert!(quanpin_raw_boundaries("'", "'").is_empty());
}

/// 短词纠错消费整串原码；非法两键替换过同文前缀后，也不能留下一个键。
#[test]
fn selecting_short_touch_words_consumes_the_raw_code_and_learns_the_pair() {
    for (typed, position, delta, target, intended) in [
        ("gf", 1, (-5, -10), "关", "gr"),
        ("gq", 1, (14, 0), "给", "gw"),
        ("mwgf", 3, (-5, -10), "美观", "gr"),
    ] {
        let fixture = Fixture::new(
            "CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
            INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',2000000),('gei','g','给',1000000);
            CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
            INSERT INTO tbl_1_m VALUES('mei','m','没',1000);
            CREATE TABLE tbl_2_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
            INSERT INTO tbl_2_m VALUES('mei''guan','mg','美观',1000000);",
        );
        let mut session = fixture.session_with(touch_shuangpin);
        session.set_key_geometry(Some(qwerty_geometry()));
        for (index, byte) in typed.bytes().enumerate() {
            let (dx, dy) = if index == position { delta } else { (0, 0) };
            session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
            session.character(byte, false);
        }
        let snapshot = session.snapshot();
        let at = snapshot
            .candidates
            .iter()
            .position(|row| row.word == target && row.touch_supported)
            .expect("会话提供落点支持的短词纠错");
        assert!(at > 0);
        let result = session.select(at);
        assert_eq!(result.commit.as_deref(), Some(target));
        assert_eq!(result.diagnostic, None);
        assert!(session.snapshot().editing_text.is_empty());
        assert!(session.snapshot().preedit.is_empty());
        let pressed = &typed[typed.len() - 2..];
        let accepted: i64 = Connection::open(fixture.journal())
            .unwrap()
            .query_row(
                "SELECT accepted FROM shuangpin_typo_counts WHERE profile='xiaohe' AND typed=?1 AND intended=?2",
                [pressed, intended],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(accepted, 1);
    }
}

/// 个人上下文重排只排字面首组：上一个词之后常接的短词纠错再重，也不能凭原始词频挤掉触点罚分后仍领先的字面首选。
#[test]
fn personal_context_keeps_short_touch_words_behind_the_literal_leader() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',2000000),('gei','g','给',1000000);
        CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_m VALUES('mei','m','没',1000);",
    );
    let journal = crate::user_dictionary::journal::open_journal(&fixture.journal()).unwrap();
    journal
        .execute(
            "INSERT INTO personal_bigram(previous,word,count) VALUES('没','关',32)",
            [],
        )
        .unwrap();
    drop(journal);
    let mut session = fixture.session_with(|options| {
        touch_shuangpin(options);
        options.personal_context = true;
    });
    session.set_key_geometry(Some(qwerty_geometry()));
    for byte in b"mw" {
        session.set_key_touch(Some(crate::touch::KeyTouch {
            dx: 0,
            dy: 0,
            copy: 0,
        }));
        session.character(*byte, false);
    }
    select_word(&mut session, "没");
    for (byte, (dx, dy)) in b"gf".iter().zip([(0, 0), (-5, -10)]) {
        session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
        session.character(*byte, false);
    }
    assert_eq!(session.input.chain.previous.as_deref(), Some("没"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates[0].word, "跟");
    assert!(snapshot.candidates[0].corrected_from.is_empty());
    assert!(snapshot
        .candidates
        .iter()
        .skip(1)
        .any(|row| row.word == "关" && row.touch_supported));
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("跟")
    );
}

/// 短词纠错行不进个人上下文首组，但也不截断首组：排在它后面的字面同音字照样按上一个词重排，纠错行留在引擎给它的位置。
#[test]
fn personal_context_reranks_literal_words_behind_a_short_touch_word() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('gen','g','根',10),('guan','g','关',2000000),('gei','g','给',1000000);
        CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_m VALUES('mei','m','没',1000);",
    );
    let journal = crate::user_dictionary::journal::open_journal(&fixture.journal()).unwrap();
    journal
        .execute(
            "INSERT INTO personal_bigram(previous,word,count) VALUES('没','根',32)",
            [],
        )
        .unwrap();
    drop(journal);
    let mut session = fixture.session_with(|options| {
        touch_shuangpin(options);
        options.personal_context = true;
    });
    session.set_key_geometry(Some(qwerty_geometry()));
    for byte in b"mw" {
        session.set_key_touch(Some(crate::touch::KeyTouch {
            dx: 0,
            dy: 0,
            copy: 0,
        }));
        session.character(*byte, false);
    }
    select_word(&mut session, "没");
    for (byte, (dx, dy)) in b"gf".iter().zip([(0, 0), (-5, -10)]) {
        session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
        session.character(*byte, false);
    }
    assert_eq!(session.input.chain.previous.as_deref(), Some("没"));
    // 引擎把纠错行排在字面首选之后、「根」之前，这正是首组需要跳过它的情形。
    let ranking = session.input.ranking_list();
    let position = |list: &[crate::types::WordItem], word: &str| {
        list.iter()
            .position(|row| row.word == word && row.corrected_from.is_empty() == (word != "关"))
            .unwrap()
    };
    let corrected = position(ranking, "关");
    assert!(ranking[corrected].touch_supported);
    assert_eq!(ranking[0].word, "跟");
    assert!(corrected < position(ranking, "根"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates[0].word, "根");
    assert!(snapshot.candidates[0].corrected_from.is_empty());
    assert_eq!(snapshot.candidates[corrected].word, "关");
    assert!(snapshot.candidates[corrected].touch_supported);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("根")
    );
}

#[test]
fn capital_literal_partial_selection_consumes_only_its_raw_span_and_does_not_learn() {
    for (scheme, input, rest) in [
        (SchemeType::Quanpin, "Fnihao", "hao"),
        (SchemeType::Shuangpin, "Fnihc", "hc"),
    ] {
        let fixture = Fixture::new(QUANPIN_FIXTURE);
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
        });
        assert!(session.character(b'F', true).handled);
        type_text(&mut session, &input[1..]);
        let journal_before = journal_rows(&fixture.journal());
        let index = words(&session)
            .iter()
            .position(|word| word == "F你")
            .unwrap();
        assert!(!session.snapshot().candidate_answers_key[index]);
        assert!(!session.pin(index).handled);
        assert!(!session.remove(index).handled);
        assert_eq!(session.select(index).commit.as_deref(), Some("F你"));
        assert_eq!(session.snapshot().editing_text, rest);
        assert_eq!(journal_rows(&fixture.journal()), journal_before);
        assert_eq!(words(&session)[0], "好");
        assert_eq!(session.select(0).commit.as_deref(), Some("好"));
    }
}

#[test]
fn mixed_english_case_preserves_dictionary_identity_for_frequency_learning() {
    let fixture = Fixture::new(HELLO_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('observer','observer',200),('observable','observable',100);",
    );
    let mut session = fixture.session_with(|options| {
        options.english.mixed_candidates = true;
        options.english.minimum_prefix = 1;
        options.helpcode = false;
        options.frequency.mode = FrequencyAdjustmentMode::Linear;
    });
    assert!(session.character(b'O', true).handled);
    type_text(&mut session, "b");
    let index = words(&session)
        .iter()
        .position(|word| word == "Observable")
        .unwrap();
    let promoted = session.pin(index);
    assert!(promoted.handled);
    assert_eq!(promoted.diagnostic, None);
    let index = words(&session)
        .iter()
        .position(|word| word == "Observable")
        .unwrap();
    let result = session.select(index);
    assert_eq!(result.commit.as_deref(), Some("Observable"));
    assert_eq!(result.diagnostic, None);
    let (display, weight): (String, i64) =
        Connection::open(fixture.path().join(assets::ENGLISH_DICTIONARY))
            .unwrap()
            .query_row(
                "SELECT display, weight FROM english_words WHERE word='observable'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
    assert_eq!(display, "observable");
    assert!(weight > 100);
}

#[test]
fn converted_quanpin_correction_consumes_extra_typed_letter() {
    let fixture = Fixture::new(QUANPIN_EXTRA_LETTER_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
            | crate::types::autocorrect_type::NEIGHBOR;
    });
    type_text(&mut session, "shhanghao");
    let corrected = index_of(&session, "上好");

    assert!(session
        .input
        .move_conversion_from(Command::ConversionLeft, corrected)
        .is_some());
    assert_eq!(session.snapshot().conversion, "上好");
    assert!(session.select(index_of(&session, "好")).handled);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("上好")
    );
    assert_eq!(session.snapshot().preedit, "");
}

#[test]
fn selecting_a_quanpin_candidate_clones_only_needed_request_fields() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.learning = false;
        options.personal_context = false;
    });
    type_text(&mut session, "nihao");
    let index = index_of(&session, "你好");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));

    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(allocations <= 14, "候选选择分配次数：{allocations}");
}

#[test]
fn selecting_a_dictionary_candidate_does_not_build_context_row_vec() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.learning = true;
        options.personal_context = true;
    });
    type_text(&mut session, "ni");
    let index = index_of(&session, "甲");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));

    assert_eq!(result.commit.as_deref(), Some("甲"));
    assert!(
        allocations <= 71,
        "个人上下文记录的中间行分配了 {allocations} 次"
    );
}

#[test]
fn selecting_the_top_candidate_does_not_clone_an_unused_learning_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.personal_context = false;
    });
    type_text(&mut session, "nihao");
    let index = index_of(&session, "你好");
    assert_eq!(index, 0);

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert_eq!(session.input.learn_candidate(index), None);
    });

    assert_eq!(
        allocations, 0,
        "top-candidate learning allocated {allocations} unused buffers"
    );
}

#[test]
fn learning_a_non_top_candidate_does_not_clone_the_whole_ranking_list() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.personal_context = false;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    // 固定音节边界，单独约束学习字段复制，不把备选切分冷查询计入该预算。
    type_text(&mut session, "ni'hao");
    let index = index_of(&session, "拟好");
    assert_eq!(index, 1);

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert_eq!(session.input.learn_candidate(index), None);
    });

    assert!(
        allocations <= 411,
        "non-top learning allocated {allocations} buffers"
    );
    assert!(
        count(
            &fixture.main_db(),
            "SELECT weight FROM tbl_2_n WHERE value='拟好'"
        ) > 200
    );
}

#[test]
fn frequency_learning_borrows_an_existing_entry_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.personal_context = false;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    // 固定音节边界，单独约束学习字段复制，不把备选切分冷查询计入该预算。
    type_text(&mut session, "ni'hao");
    let index = index_of(&session, "拟好");
    assert_eq!(index, 1);

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert_eq!(session.input.learn_candidate(index), None);
    });

    assert!(
        allocations <= 410,
        "entry-key learning allocated {allocations} buffers"
    );
}

#[test]
fn removing_an_unsupported_candidate_does_not_clone_its_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'Y', true).handled);
    let before = session.snapshot();
    assert_eq!(before.candidate_sources, [CandidateSource::Fallback]);

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.remove(0));

    assert!(!result.handled && result.commit.is_none() && result.diagnostic.is_none());
    assert_eq!(session.snapshot(), before);
    assert_eq!(allocations, 0, "拒绝删除候选产生了 {allocations} 次分配");
}

#[test]
fn pinning_a_candidate_does_not_clone_the_full_learning_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.local_modes.temporary_english = true);
    assert!(session.character(b'Y', true).handled);
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Fallback
    );

    let (result, allocations) = crate::ime::personal_rerank::allocations::count(|| session.pin(0));

    assert!(!result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(
        allocations, 0,
        "pinning an unsupported candidate allocated {allocations} buffers"
    );
}

#[test]
fn removing_an_unsupported_candidate_does_not_clone_the_full_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.local_modes.temporary_english = true);
    assert!(session.character(b'Y', true).handled);
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Fallback
    );

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.remove(0));

    assert!(!result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(
        allocations, 0,
        "removing an unsupported candidate allocated {allocations} buffers"
    );
}

#[test]
fn position_context_borrows_normalized_pinyin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "n");

    assert!(matches!(
        session.input.position_context(false, false),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn pinyin_ranking_context_borrows_normalized_segmentation() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "n");

    assert!(matches!(
        session.input.pinyin_ranking_context(),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn generated_sentence_learning_borrows_candidate_fields() {
    let fixture = Fixture::new(
        &WUBI_ROUTING_FIXTURE.replace("INSERT INTO tbl_2_g VALUES('ge''ge','gg','哥哥',1000);", ""),
    );
    let mut session = wubi_mixed(&fixture);
    let index = session
        .snapshot()
        .candidates
        .iter()
        .position(|item| {
            item.scheme == SchemeType::Quanpin
                && item.source.is_generated_or_fallback()
                && item.word.chars().count() == 2
        })
        .unwrap();
    let sentence = session.snapshot().candidates[index].word.to_string();
    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));
    assert_eq!(result.commit.as_deref(), Some(sentence.as_str()));
    assert!(result.diagnostic.is_none());
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(
        count(
            &fixture.main_db(),
            &format!("SELECT count(*) FROM tbl_2_g WHERE key='ge''ge' AND value='{sentence}'")
        ),
        1
    );
    assert!(
        allocations <= 196,
        "生成句子提交产生了 {allocations} 次分配"
    );
}

/// On a one-letter code the fixed rows the capped list left out are put back through each producer's own lookup: a quanpin row fixed past the 24-row cap returns to its slot of the pinyin group, behind the wubi group.
#[test]
fn a_one_letter_mixed_code_reinserts_a_fixed_quanpin_row_through_the_pinyin_lookup() {
    let rows: Vec<String> = (0..30)
        .map(|i| {
            format!(
                "('ge','g','{}',{})",
                char::from_u32(0x4e00 + i).unwrap(),
                1000 - i
            )
        })
        .collect();
    let fixture = Fixture::new(&format!(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('g','王',100);\
CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_g VALUES{};",
        rows.join(",")
    ));
    let late = char::from_u32(0x4e00 + 29).unwrap().to_string();

    let mut quanpin = fixture.session();
    type_text(&mut quanpin, "g");
    assert!(!words(&quanpin).contains(&late));
    assert!(quanpin.expand_initial_candidates());
    let result = quanpin.fix_position(index_of(&quanpin, &late), 2);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    drop(quanpin);

    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "g");
    let snapshot = session.snapshot();
    let listed: Vec<(String, SchemeType)> = snapshot
        .candidates
        .iter()
        .map(|item| (item.word.to_string(), item.scheme))
        .collect();
    assert_eq!(listed[0], ("王".to_owned(), SchemeType::Wubi));
    // Slot 2 of the pinyin group, which starts after the one wubi row.
    assert_eq!(listed[2], (late.clone(), SchemeType::Quanpin), "{listed:?}");
    assert!(snapshot.candidate_answers_key[0]);
}

/// test_candidate_removal.cpp:166-194: a removal the journal refuses is reported, commits nothing, and leaves the composition and the row where they were, for pinyin and English rows alike.
#[test]
fn a_removal_the_journal_refuses_reports_and_keeps_the_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let before = session.snapshot();
    crate::user_dictionary::journal::ensure_user_database(&fixture.journal()).expect("journal");
    Connection::open(fixture.journal())
        .and_then(|journal| journal.execute_batch("CREATE TRIGGER reject_removal BEFORE INSERT ON user_dictionary_operations BEGIN SELECT RAISE(ABORT,'fixture rejection'); END;"))
        .expect("trigger");
    let result = session.remove(index_of(&session, "拟好"));
    assert!(result.handled);
    assert_eq!(result.commit, None);
    assert_eq!(
        result.diagnostic.as_deref(),
        Some(crate::diagnostics::REMOVAL_NOT_PERSISTED)
    );
    assert_eq!(session.snapshot(), before);
    assert_eq!(
        count(
            &fixture.main_db(),
            "SELECT count(*) FROM tbl_2_n WHERE value='拟好'"
        ),
        1
    );
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations"
        ),
        0
    );
    session.command(Command::Cancel);

    session.set_dedicated_english(true);
    type_text(&mut session, "help");
    let before = session.snapshot();
    let result = session.remove(index_of(&session, "Help"));
    assert!(result.handled);
    assert_eq!(result.commit, None);
    assert_eq!(
        result.diagnostic.as_deref(),
        Some(crate::diagnostics::REMOVAL_NOT_PERSISTED)
    );
    assert_eq!(session.snapshot(), before);
    let english = fixture.path().join(assets::ENGLISH_DICTIONARY);
    assert_eq!(
        count(
            &english,
            "SELECT count(*) FROM english_words WHERE word='help'"
        ),
        1
    );
}

#[test]
fn picks_within_ten_seconds_become_a_phrase() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    // The gap runs from one pick to the next, so it can outgrow ten seconds while the second word is being composed, without the eight second pause before a new composition ever applying.
    let pair = |session: &mut Session, clock: &TestClock, compose_after: u64, pick_after: u64| {
        type_text(session, "shan");
        select_word(session, "山");
        clock.advance(Duration::from_secs(compose_after));
        type_text(session, "shui");
        clock.advance(Duration::from_secs(pick_after));
        select_word(session, "水");
        session.reset_context();
    };
    let phrase = "SELECT count(*) FROM tbl_2_s WHERE key='shan''shui' AND value='山水'";

    let mut session = fixture.session();
    let clock = TestClock::install(&mut session);
    for _ in 0..3 {
        pair(&mut session, &clock, 5, 6);
    }
    assert_eq!(count(&fixture.main_db(), phrase), 0, "picks 11 s apart");

    for _ in 0..3 {
        pair(&mut session, &clock, 5, 5);
    }
    assert_eq!(count(&fixture.main_db(), phrase), 1, "picks 10 s apart");
}

#[test]
fn portable_selection_keeps_the_rest_and_learns_the_phrase() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "xi'te'le");
    assert_eq!(
        select_word(&mut session, "西").commit.as_deref(),
        Some("西")
    );
    assert_eq!(session.snapshot().preedit, "te'le");
    let result = select_word(&mut session, "特乐");
    assert_eq!(result.commit.as_deref(), Some("特乐"));
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(
        count(
            &fixture.main_db(),
            "SELECT count(*) FROM tbl_3_x WHERE key='xi''te''le' AND value='西特乐'"
        ),
        1
    );

    type_text(&mut session, "xi'te'le");
    select_word(&mut session, "西");
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("特乐，"));
}

#[test]
fn selection_completion_prediction_matches_the_selection() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut probe = fixture.session();
    type_text(&mut probe, "xi'te'le");
    let count = probe.snapshot().candidates.len();
    for index in 0..count {
        let mut session = fixture.session();
        type_text(&mut session, "xi'te'le");
        let predicted = session.snapshot().candidate_answers_key[index];
        session.select(index);
        assert_eq!(
            session.snapshot().preedit.is_empty(),
            predicted,
            "candidate {index}"
        );
    }
}

#[test]
fn clearing_one_online_source_removes_cached_rows_but_keeps_the_other_source() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90);",
    );
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidate(&query, "云候选", CandidateSource::CloudSuggestion));
    assert!(session.apply_online_candidate(&query, "AI候选", CandidateSource::AiSuggestion));
    assert!(words(&session).contains(&"云候选".to_owned()));
    assert!(words(&session).contains(&"AI候选".to_owned()));

    session.clear_online_candidates(CandidateSource::CloudSuggestion);
    assert!(!words(&session).contains(&"云候选".to_owned()));
    assert!(words(&session).contains(&"AI候选".to_owned()));

    session.command(Command::Cancel);
    type_text(&mut session, "ni");
    assert!(!words(&session).contains(&"云候选".to_owned()));
    assert!(words(&session).contains(&"AI候选".to_owned()));
}

#[test]
fn selecting_a_local_generated_candidate_does_not_clone_its_learning_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'Y', true).handled);
    type_text(&mut session, "he");
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Generated
    );

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(0));

    assert_eq!(result.commit.as_deref(), Some("he"));
    assert!(result.diagnostic.is_none());
    assert!(session.snapshot().preedit.is_empty());
    assert!(
        allocations <= 3,
        "本地生成候选提交产生了 {allocations} 次分配"
    );
}

#[test]
fn super_jianpin_bare_entry_keeps_capital_words_literal() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for text in ["JI", "JIT", "JNH", "JPEG", "JSON"] {
            let mut session = fixture.session_with(|options| options.scheme = scheme);
            for byte in text.bytes() {
                let result = session.character(byte, true);
                assert!(result.handled && result.commit.is_none());
            }
            let snapshot = session.snapshot();
            assert_eq!(
                snapshot.local_mode,
                LocalInputMode::None,
                "{scheme:?} {text}"
            );
            assert_eq!(snapshot.editing_text, text);
            assert_eq!(words(&session), [text]);
            assert_eq!(session.select(0).commit.as_deref(), Some(text));
        }
    }
}

#[test]
fn choosing_a_hanja_commits_it_and_learns_nothing() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Korean;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    });
    TestClock::install(&mut session);
    for _ in 0..2 {
        open_hanja(&mut session, "gks");
        let chosen = session.select(1);
        assert!(chosen.handled);
        assert_eq!(chosen.commit.as_deref(), Some("漢"));
        assert_eq!(chosen.diagnostic, None);
        let snapshot = session.snapshot();
        assert_eq!(snapshot.preedit, "");
        assert!(snapshot.candidates.is_empty());
    }
    // The order is the table's, not one the choices taught.
    open_hanja(&mut session, "gks");
    assert_eq!(words(&session)[..3], HAN_FIRST);
    // CommitCandidate takes the first Hanja while the list is open.
    let first = session.command(Command::CommitCandidate);
    assert!(first.handled);
    assert_eq!(first.commit.as_deref(), Some("韓"));
    // The engine's own candidate key picks from the list too.
    open_hanja(&mut session, "gks");
    assert_eq!(session.candidate_key(b'2').commit.as_deref(), Some("漢"));
    // Dropping the session writes whatever context learning it queued.
    drop(session);
    assert_eq!(journal_rows(&fixture.journal()), 0);
}

#[test]
fn the_conversion_candidates_cannot_be_pinned_or_removed() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    session.command(Command::ConversionLeft);
    assert!(!session.pin(1).handled);
    assert!(!session.remove(1).handled);
    assert!(!session.fix_position(1, 1).handled);
    assert!(!session.select_edge(1, CandidateEdge::FirstHan).handled);
    assert!(!session.expand_initial_candidates());
    assert_eq!(words(&session), ["景", "经", "京"]);
}

#[test]
fn contacts_lead_with_name_and_combination_without_learning() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, input) in [
        (SchemeType::Quanpin, "nihao"),
        (SchemeType::Quanpin, "ni'hao"),
        (SchemeType::Quanpin, "nh"),
        (SchemeType::Shuangpin, "nihc"),
    ] {
        for slot in 0..2 {
            let mut session = fixture.session_with(|options| {
                options.scheme = scheme;
                options.frequency.mode = FrequencyAdjustmentMode::Promote;
                options.mention_entries = vec![crate::types::MentionEntry {
                    text: "拟好".into(),
                    key: "ni'hao".into(),
                    phone: "202-555-0101".into(),
                }];
            });
            session.set_cloud_candidates_enabled(true);
            type_text(&mut session, input);
            let expected = ["拟好", "拟好 202-555-0101"];
            let view = session.snapshot();
            assert_eq!(&words(&session)[..2], expected, "{scheme:?}: {input}");
            assert!(view.candidate_sources[..2]
                .iter()
                .all(|source| *source == CandidateSource::Contact));
            assert!(view.candidate_answers_key[..2].iter().all(|answer| !answer));
            assert_eq!(
                words(&session)
                    .iter()
                    .filter(|word| *word == "拟好")
                    .count(),
                1
            );
            if let Some(query) = session.online_query() {
                session.apply_online_candidate(
                    &query,
                    "合成云词",
                    CandidateSource::CloudSuggestion,
                );
                assert_eq!(&words(&session)[..2], expected);
            }
            assert_eq!(session.select(slot).commit.as_deref(), Some(expected[slot]));
            assert!(session.snapshot().editing_text.is_empty());
            assert!(!fixture.journal().exists(), "联系人选择不得写入个人词库");
        }
    }
}
