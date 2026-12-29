use super::*;

#[test]
fn mixed_candidate_refresh_reuses_rows_for_engine_and_caret_prefix() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihc");
    let word_pointer = session.input.mixed_candidates[0].word.as_ptr();
    let before = session.snapshot();
    session.input.update_mixed_candidates();
    assert_eq!(
        session.input.mixed_candidates[0].word.as_ptr(),
        word_pointer
    );
    assert_eq!(session.snapshot(), before);

    session.set_caret(Some(2));
    assert!(session.input.prefix_active);
    let word_pointer = session.input.mixed_candidates[0].word.as_ptr();
    let before = session.snapshot();
    session.input.update_mixed_candidates();
    assert_eq!(
        session.input.mixed_candidates[0].word.as_ptr(),
        word_pointer
    );
    assert_eq!(session.snapshot(), before);
}

#[test]
fn caret_prefix_decodes_only_the_complete_units_before_the_caret() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let typed = |text: &str| {
        let mut other = fixture.session();
        type_text(&mut other, text);
        words(&other)
    };
    let mut session = fixture.session();
    let sentence = "ni'hao'shi'jie";
    type_text(&mut session, sentence);
    let full = words(&session);
    assert_eq!(session.prefix_end(), sentence.len());
    assert_eq!(session.pending_suffix(), "");

    for caret in [5, 6] {
        session.set_caret(Some(caret));
        assert_eq!(session.prefix_end(), 3, "caret {caret}");
        assert_eq!(session.pending_suffix(), "hao'shi'jie");
        assert!(words(&session).contains(&"你".to_owned()));
        assert_eq!(words(&session), typed("ni"));
    }

    session.set_caret(Some(7));
    assert_eq!(session.prefix_end(), 7);
    assert_eq!(session.pending_suffix(), "shi'jie");
    let at_hao = words(&session);
    assert_eq!(at_hao, typed("ni'hao"));
    session.set_caret(Some(9));
    assert_eq!(session.prefix_end(), 7);
    assert_eq!(words(&session), at_hao);

    // A caret inside the first unit has no whole unit before it, so the whole-input list stays (904bd0976) instead of an empty prefix query.
    for caret in [0, 1, 2] {
        session.set_caret(Some(caret));
        assert_eq!(words(&session), full, "caret {caret}");
        assert_eq!(session.prefix_end(), 0, "caret {caret}");
        assert_eq!(session.pending_suffix(), sentence, "caret {caret}");
    }
    session.set_caret(Some(0));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, sentence);
    assert_eq!(snapshot.caret_position, 0);
    assert_eq!(snapshot.preedit, sentence);

    session.set_caret(Some(sentence.len() + 10));
    assert_eq!(session.snapshot().caret_position, sentence.len());
    assert_eq!(session.prefix_end(), sentence.len());
    assert_eq!(words(&session), full);
}

#[test]
fn caret_prefix_leaves_schemes_without_pinyin_units_alone() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Wubi);
    type_text(&mut session, "aaaa");
    let native = words(&session);
    assert!(native.contains(&"工".to_owned()));
    session.set_caret(Some(0));
    assert_eq!(session.prefix_end(), 4);
    assert_eq!(session.pending_suffix(), "");
    assert_eq!(words(&session), native);
}

/// 904bd0976: the prefix list goes through the same personal context reorder as the whole input, and a pinned leader keeps its seat there too.
#[test]
fn caret_prefix_follows_the_personal_context_order_and_its_pins() {
    let fixture = Fixture::new(CONTEXT_FIXTURE);
    let mut session = fixture.session();
    // 子 is followed by 乙, never by 甲, however often.
    for _ in 0..4 {
        type_text(&mut session, "hao");
        select_word(&mut session, "子");
        type_text(&mut session, "ni");
        select_word(&mut session, "乙");
        session.punctuation(b',');
    }
    type_text(&mut session, "ni");
    assert_eq!(words(&session).first().map(String::as_str), Some("甲"));
    session.command(Command::Cancel);

    type_text(&mut session, "hao");
    select_word(&mut session, "子");
    type_text(&mut session, "nihao");
    session.set_caret(Some(2));
    assert_eq!(session.prefix_end(), 2);
    assert_eq!(
        words(&session).first().map(String::as_str),
        Some("乙"),
        "after 子 the prefix ni leads with 乙: {:?}",
        words(&session)
    );
    let result = session.pin(index_of(&session, "甲"));
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(session.prefix_end(), 2);
    assert_eq!(
        words(&session).first().map(String::as_str),
        Some("甲"),
        "the pinned leader was moved: {:?}",
        words(&session)
    );
}

/// Paging past a lone initial's capped prefix list widens that list, the one on screen, not the hidden whole-input list.
#[test]
fn caret_prefix_expands_its_own_initial_list() {
    let fixture = initial_fixture();
    let mut session = fixture.session();
    type_text(&mut session, "nhao");
    let full = words(&session);
    session.set_caret(Some(1));
    assert_eq!(session.prefix_end(), 1);
    let capped = session.snapshot().candidates;
    assert_eq!(capped.len(), 24);
    assert!(capped.iter().all(|item| item.pinyin == "n"));

    let (grew, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.expand_initial_candidates());
    assert!(grew);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 207, "光标前缀展开申请次数：{allocations}");
    let widened = words(&session);
    assert_eq!(widened.len(), 30);
    assert!(widened.contains(&"丝".to_owned()), "{widened:?}");
    assert_eq!(session.prefix_end(), 1);
    assert!(
        !session.expand_initial_candidates(),
        "the widened list is not capped any more"
    );

    session.command(Command::MoveEnd);
    assert_eq!(words(&session), full);
    assert_eq!(full.first().map(String::as_str), Some("你好"));
}

/// Expanding the whole input's list writes the whole input's series slot, not the slot of the caret prefix decoded just before it on the same dictionary.
#[test]
fn a_whole_input_expansion_leaves_the_prefix_slot_alone() {
    let fixture = initial_fixture();
    let mut session = fixture.session();
    type_text(&mut session, "nhao");
    session.set_caret(Some(1));
    let prefix = words(&session);
    assert_eq!(prefix.len(), 24);
    session.command(Command::MoveEnd);
    assert!(session.expand_initial_candidates());
    assert!(words(&session).len() > prefix.len() + 1);

    session.set_caret(Some(1));
    assert_eq!(words(&session), prefix);
    session.command(Command::Cancel);
    type_text(&mut session, "n");
    assert_eq!(words(&session), prefix);
}

/// A removal or pin made while the prefix is decoded re-queries the prefix instead of showing the list from before the edit.
#[test]
fn caret_prefix_requeries_after_a_removal_a_pin_and_a_fixed_position() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100),('ni''hao','nh','拟好',90),('ni''hao','nh','泥好',80),('ni''hao','nh','妮好',70);\
CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shi''jie','sj','世界',100);",
    );
    let mut session = fixture.session();
    type_text(&mut session, "nihaoshijie");
    session.set_caret(Some(5));
    assert_eq!(session.prefix_end(), 5);
    assert_eq!(words(&session)[..4], ["你好", "拟好", "泥好", "妮好"]);

    let result = session.remove(index_of(&session, "你好"));
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(session.prefix_end(), 5);
    assert!(
        !words(&session).contains(&"你好".to_owned()),
        "{:?}",
        words(&session)
    );

    // With no previous commit the personal context cannot reorder the list, so only a re-query shows the new weight.
    let result = session.pin(index_of(&session, "泥好"));
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(session.prefix_end(), 5);
    assert_eq!(words(&session).first().map(String::as_str), Some("泥好"));

    let result = session.fix_position(index_of(&session, "妮好"), 1);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(session.prefix_end(), 5);
    assert_eq!(words(&session).first().map(String::as_str), Some("妮好"));
}

/// Mixed English rows are looked up for the decoded prefix, not for the whole raw input.
#[test]
fn caret_prefix_mixes_english_for_the_prefix_only() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE)
        .with_english("INSERT INTO english_words VALUES('nice','nice',100);");
    let mut session = fixture.session_with(|options| options.english.mixed_candidates = true);
    type_text(&mut session, "nihao");
    assert!(!words(&session).contains(&"nice".to_owned()));
    session.set_caret(Some(2));
    assert_eq!(session.prefix_end(), 2);
    assert!(
        words(&session).contains(&"nice".to_owned()),
        "{:?}",
        words(&session)
    );
    session.command(Command::MoveEnd);
    assert!(!words(&session).contains(&"nice".to_owned()));
}

#[test]
fn capital_literal_prefix_keeps_the_following_lowercase_chinese_conversion() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, tail) in [
        (SchemeType::Quanpin, "nihao"),
        (SchemeType::Shuangpin, "nihc"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
        });
        assert!(session.character(b'F', true).handled);
        type_text(&mut session, tail);
        assert!(
            words(&session).contains(&"F你好".to_owned()),
            "{:?}",
            words(&session)
        );
        assert!(!words(&session).contains(&"你好".to_owned()));
        let index = words(&session)
            .iter()
            .position(|word| word == "F你好")
            .unwrap();
        assert_eq!(session.select(index).commit.as_deref(), Some("F你好"));
    }
}

#[test]
fn capital_literal_caret_selection_preserves_the_unselected_suffix() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, input, caret, rest) in [
        (SchemeType::Quanpin, "FniXhao", 3, "Xhao"),
        (SchemeType::Shuangpin, "FniXhc", 3, "Xhc"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
        });
        assert!(session.character(b'F', true).handled);
        type_text(&mut session, &input[1..]);
        session.set_caret(Some(caret));
        assert_eq!(words(&session)[0], "F你");
        assert_eq!(session.select(0).commit.as_deref(), Some("F你"));
        assert_eq!(session.snapshot().editing_text, rest);
        assert_eq!(
            session.command(Command::CommitCandidate).commit.as_deref(),
            Some("X好")
        );
    }
}

/// The prefix request carries the session's fuzzy rules.
#[test]
fn caret_prefix_applies_fuzzy_pinyin() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_z(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_z VALUES('zhi','z','之',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100);",
    );
    for (rules, expected) in [(crate::types::fuzzy_rule::Z_ZH, true), (0, false)] {
        let mut session = fixture.session_with(|options| options.fuzzy_pinyin.rules = rules);
        type_text(&mut session, "zihao");
        session.set_caret(Some(2));
        assert_eq!(session.prefix_end(), 2, "rules {rules}");
        assert_eq!(
            words(&session).contains(&"之".to_owned()),
            expected,
            "rules {rules}: {:?}",
            words(&session)
        );
    }
}

/// The prefix request carries the autocorrect switches, and the suppression a raw commit of the prefix recorded.
#[test]
fn caret_prefix_applies_autocorrect_and_its_suppression() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',100);\
CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_h VALUES('hao','h','好',100);",
    );
    let transposition = |options: &mut SessionOptions| {
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION;
    };
    let mut session = fixture.session_with(transposition);
    type_text(&mut session, "hoani");
    session.set_caret(Some(3));
    assert_eq!(session.prefix_end(), 3);
    assert!(
        words(&session).contains(&"好".to_owned()),
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);

    let mut plain = fixture.session();
    type_text(&mut plain, "hoani");
    plain.set_caret(Some(3));
    assert!(
        !words(&plain).contains(&"好".to_owned()),
        "{:?}",
        words(&plain)
    );

    type_text(&mut session, "hoa");
    assert!(words(&session).contains(&"好".to_owned()));
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("hoa")
    );
    type_text(&mut session, "hoani");
    session.set_caret(Some(3));
    assert_eq!(session.prefix_end(), 3);
    assert!(
        !words(&session).contains(&"好".to_owned()),
        "{:?}",
        words(&session)
    );
}

#[test]
fn typing_at_the_end_does_not_build_the_preedit_twice_for_caret_detection() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");

    let (result, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.handle_character(b'h', false)
    });

    assert!(result.handled);
    let matched_rows = session
        .snapshot()
        .candidates
        .iter()
        .filter(|row| row.pinyin == "ni'h")
        .count();
    assert_eq!(matched_rows, 5);
    // SharedString 克隆只增加引用计数，候选行重建的分配预算低于旧实现。
    assert_eq!(allocations, 98);
}

#[test]
fn backspacing_at_the_end_does_not_build_the_preedit_twice_for_caret_detection() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.command(Command::Backspace));

    assert!(result.handled);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 11);
}

#[test]
fn prefix_end_does_not_build_editing_text_to_clamp_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    session.set_caret(Some(2));

    let (prefix_end, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.prefix_end());

    assert_eq!(prefix_end, 2);
    assert_eq!(allocations, 1);
}

#[test]
fn setting_the_caret_does_not_build_editing_text_to_clamp_it() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.set_caret(Some(2));
    });

    assert_eq!(session.snapshot().caret_position, 2);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 18);
}

#[test]
fn moving_the_caret_does_not_build_the_preedit_twice() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.command(Command::MoveLeft));

    assert!(result.handled);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(
        allocations, 18,
        "光标移动复用编辑文本长度后的分配次数：{allocations}"
    );
}

#[test]
fn typing_at_a_caret_reuses_the_editing_text_length() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    session.command(Command::MoveLeft);

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.character(b'x', false));

    assert!(result.handled);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 164, "光标处输入的分配次数：{allocations}");
}

#[test]
fn shifted_letter_inserts_at_caret_without_committing_quanpin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.helpcode = false);
    type_text(&mut session, "nihao");
    session.set_caret(Some(2));

    let shifted = session.character(b'O', true);
    assert!(shifted.handled);
    assert!(shifted.commit.is_none());
    assert_eq!(session.snapshot().preedit, "niOhao");
}

#[test]
fn caret_editing_keeps_the_local_marker() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'K', true).handled);
    type_text(&mut session, "ab");
    session.command(Command::MoveHome);
    assert_eq!(session.snapshot().caret_position, 1);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "Kab");
    session.command(Command::MoveLeft);
    assert_eq!(session.snapshot().caret_position, 1);
    session.command(Command::Cancel);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    type_text(&mut session, "ni");
    session.command(Command::MoveHome);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "ni");
    session.command(Command::MoveRight);
    session.character(b'\'', false);
    session.character(b'\'', false);
    assert_eq!(session.snapshot().editing_text, "n'i");
    session.command(Command::MoveEnd);
    assert!(session.command(Command::DeleteForward).handled);
    assert_eq!(session.snapshot().editing_text, "n'i");
}

/// test_runtime_isolation.cpp:257-268: moving the caret changes no query field, so an answer to the unchanged composition is still accepted.
#[test]
fn caret_only_movement_keeps_the_online_generation() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    for command in [
        Command::MoveHome,
        Command::MoveRight,
        Command::MoveLeft,
        Command::MoveEnd,
    ] {
        session.command(command);
        assert_eq!(
            session.online_query().map(|live| live.generation),
            Some(query.generation),
            "{command:?}"
        );
    }
    session.command(Command::MoveHome);
    // Nothing precedes the caret, so Backspace edits nothing (C++ :265-266).
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "ni");
    assert_eq!(
        session.online_query().map(|live| live.generation),
        Some(query.generation)
    );
    session.command(Command::MoveEnd);
    assert!(session.apply_online_candidate(&query, "妮", CandidateSource::CloudSuggestion));
    assert!(words(&session).contains(&"妮".to_owned()));
}

/// While a caret prefix is decoded, an answer to the whole input goes into the whole input's list, which is not on screen: the call reports false, and the row shows once the caret returns to the end.
#[test]
fn caret_prefix_defers_a_whole_input_answer_until_move_end() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let query = session.online_query().expect("a quanpin query");
    session.set_caret(Some(2));
    assert_eq!(session.prefix_end(), 2);
    assert!(!session.apply_online_candidate(&query, "妮好", CandidateSource::CloudSuggestion));
    assert!(!words(&session).contains(&"妮好".to_owned()));
    session.command(Command::MoveEnd);
    let snapshot = session.snapshot();
    let row = snapshot
        .candidates
        .iter()
        .find(|item| item.word == "妮好")
        .expect("the answer shows at the end");
    assert_eq!(row.source, CandidateSource::CloudSuggestion);
}

#[test]
fn temporary_english_shows_its_prefix_until_a_word_matches() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'Y', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "Y");
    assert_eq!(snapshot.local_mode, LocalInputMode::TemporaryEnglish);
    assert_eq!(snapshot.candidates.len(), 1);
    assert_eq!(snapshot.candidates[0].word, "Y");
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Fallback);
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("Y，"));

    session.character(b'Y', true);
    type_text(&mut session, "he");
    let snapshot = session.snapshot();
    assert!(snapshot
        .candidates
        .iter()
        .all(|item| item.source != CandidateSource::Fallback));
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Generated);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("Yhe")
    );

    session.character(b'Y', true);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("Y")
    );
    session.character(b'Y', true);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
}

#[test]
fn caret_rejected_local_characters_commit_raw_and_return_the_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, spelling, rejected) in [
        (b'U', "0041", b'g'),
        (b'T', "rq", b'A'),
        (b'K', "ab", b'A'),
        (b'E', "xiao", b'1'),
        (b'M', "xiao", b'1'),
        (b'J', "nh", b'1'),
        (b'C', "huo", b'1'),
        (b'V', "1", b'Z'),
        (b'/', "uuid", b'A'),
        (b'@', "user", b'A'),
    ] {
        let mut session = fixture.session_with(|options| {
            options.local_modes.chaizi = true;
            options.local_modes.expression = true;
            options.local_modes.command = true;
            options.local_modes.mention = true;
        });
        assert!(session.character(entry, entry.is_ascii_uppercase()).handled);
        type_text(&mut session, spelling);
        session.command(Command::MoveHome);
        let raw = session.snapshot().editing_text;
        assert_eq!(raw, format!("{}{spelling}", entry as char));

        let result = session.character(rejected, rejected.is_ascii_uppercase());
        assert!(
            !result.handled,
            "{} rejected {}",
            entry as char, rejected as char
        );
        assert_eq!(result.commit.as_deref(), Some(raw.as_str()));
        let snapshot = session.snapshot();
        assert_eq!(snapshot.local_mode, LocalInputMode::None);
        assert!(snapshot.preedit.is_empty());
        assert!(snapshot.candidates.is_empty());
    }
}

#[test]
fn direct_local_caret_keeps_the_entry_marker_when_deleting() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, spelling) in [
        (b'U', "0041"),
        (b'T', "rq"),
        (b'K', "ab"),
        (b'E', "xiao"),
        (b'M', "xiao"),
        (b'J', "nh"),
        (b'C', "huo"),
        (b'V', "12"),
        (b'/', "uuid"),
        (b'@', "user"),
        (b'Y', "ab"),
        (b'R', "ka"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.local_modes.chaizi = true;
            options.local_modes.expression = true;
            options.local_modes.command = true;
            options.local_modes.mention = true;
        });
        assert!(session.character(entry, entry.is_ascii_uppercase()).handled);
        type_text(&mut session, spelling);
        let mode = session.snapshot().local_mode;
        assert_ne!(mode, LocalInputMode::None);
        session.set_caret(Some(0));

        let result = session.command(Command::DeleteForward);

        assert!(
            result.handled && result.commit.is_none(),
            "{entry}: {result:?}"
        );
        let snapshot = session.snapshot();
        assert_eq!(
            snapshot.editing_text,
            format!("{}{}", entry as char, &spelling[1..])
        );
        assert_eq!(snapshot.local_mode, mode);
        assert_eq!(snapshot.caret_position, 1);
        let before = snapshot;
        assert!(session.command(Command::Backspace).handled);
        assert_eq!(session.snapshot(), before);
    }
}

#[test]
fn direct_local_caret_inserts_after_the_entry_marker() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, spelling, value) in [(b'U', "0041", b'+'), (b'Y', "ab", b'x'), (b'R', "ka", b'a')] {
        let mut session = fixture.session();
        assert!(session.character(entry, true).handled);
        type_text(&mut session, spelling);
        let mode = session.snapshot().local_mode;
        session.set_caret(Some(0));

        let result = session.character(value, false);

        assert!(
            result.handled && result.commit.is_none(),
            "{entry}: {result:?}"
        );
        let snapshot = session.snapshot();
        assert_eq!(
            snapshot.editing_text,
            format!("{}{}{spelling}", entry as char, value as char)
        );
        assert_eq!(snapshot.local_mode, mode);
        assert_eq!(snapshot.caret_position, 2);
    }
}

#[test]
fn direct_local_caret_keeps_end_clamping_and_bare_marker_exit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    session.character(b'U', true);
    session.set_caret(Some(0));
    assert_eq!(session.snapshot().caret_position, 1);
    assert!(session.command(Command::DeleteForward).handled);
    assert_eq!(session.snapshot().editing_text, "U");
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert!(session.snapshot().editing_text.is_empty());

    session.character(b'U', true);
    type_text(&mut session, "0041");
    session.set_caret(Some(usize::MAX));
    assert_eq!(session.snapshot().caret_position, 5);
    session.set_caret(Some(0));
    session.set_caret(None);
    assert_eq!(session.snapshot().caret_position, 5);
    let result = session.character(b'2', false);
    assert!(result.handled && result.commit.is_none());
    assert_eq!(session.snapshot().editing_text, "U00412");
}

#[test]
fn dedicated_english_caret_rejects_nonletters_without_releasing_the_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    session.set_dedicated_english(true);
    type_text(&mut session, "HE");
    session.command(Command::MoveLeft);
    let before = session.snapshot();
    assert_eq!(before.caret_position, 1);

    for value in *b"0123456789 !\t" {
        let result = session.character(value, false);
        assert!(result.handled, "{value:?}: {result:?}");
        assert!(result.commit.is_none(), "{value:?}: {result:?}");
        assert_eq!(session.snapshot(), before, "{value:?}");
    }

    assert!(session.character(b'L', true).handled);
    assert_eq!(session.snapshot().preedit, "HLE");
    assert_eq!(session.snapshot().caret_position, 2);
}

#[test]
fn a_digit_in_the_open_hanja_list_is_left_to_page_selection() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    open_hanja(&mut session, "gks");
    // Unhandled with nothing committed: the runtime picks the row on the visible page, and the Hangul is still there if it does not.
    let digit = session.character(b'2', false);
    assert!(!digit.handled);
    assert_eq!(digit.commit, None);
    assert_eq!(session.snapshot().preedit, "한");
    assert_eq!(words(&session)[..3], HAN_FIRST);
    // 0 and Space are not selections: they commit the Hangul and go to the host, as with the list closed.
    for key in *b"0 " {
        let result = session.character(key, false);
        assert!(!result.handled);
        assert_eq!(result.commit.as_deref(), Some("한"));
        assert!(session.snapshot().candidates.is_empty());
        open_hanja(&mut session, "gks");
    }
}

#[test]
fn a_mark_on_a_bare_prefix_types_punctuation_instead_of_a_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'/', false);
    let result = session.punctuation(b'/');
    let commit = result.commit.expect("bare slash commits");
    assert_eq!(commit, "//");
    assert_eq!(commit.capacity(), commit.len());
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    session.character(b'/', false);
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("/，"));
    session.character(b'/', false);
    assert_eq!(session.punctuation(b'\\').commit.as_deref(), Some("/、"));
    session.character(b'@', false);
    assert_eq!(session.punctuation(b'@').commit.as_deref(), Some("@@"));
    // The character route reaches the same answer instead of swallowing the key.
    session.character(b'@', false);
    assert_eq!(
        session.character(b'.', false).commit.as_deref(),
        Some("@。")
    );
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    // 有关键词后不接受的标点先提交原文，再交还当前键。
    session.character(b'/', false);
    type_text(&mut session, "rq");
    let rejected = session.character(b',', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("/rq"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    // Space still picks the first row and Enter the literal prefix.
    session.command(Command::Cancel);
    session.character(b'/', false);
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("张三 2026-08-09")
    );
    session.character(b'/', false);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("/")
    );
}

#[test]
fn a_glide_is_left_to_the_host_outside_quanpin_composition() {
    let fixture = Fixture::new(GLIDE_FIXTURE);
    let mut session = fixture.session();
    session.set_dedicated_english(true);
    assert!(!glide(&mut session, "zhong").handled);
    assert!(session.snapshot().editing_text.is_empty());

    let mut session = fixture.session();
    let mut broken = crate::pinyin::glide::tests::keyboard();
    broken.key_width = 0.0;
    let points = crate::pinyin::glide::tests::stroke("zhong", 0.0, &[]);
    assert!(!session.glide(&broken, &points).handled);
    assert!(session.snapshot().editing_text.is_empty());
}

#[test]
fn the_left_key_enters_the_sentence_and_moves_by_character() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    assert!(session.command(Command::ConversionLeft).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.conversion, "我去背景");
    // 光标在最后一个字「景」前，候选替换的是从它到词尾这一段，先列当前的字。
    assert_eq!(snapshot.conversion_focus, (3, 4));
    assert_eq!(words(&session), ["景", "经", "京"]);
    // 组字原文和字母光标不动。
    assert_eq!(snapshot.editing_text, "woqubeijing");
    assert_eq!(snapshot.caret_position, 11);

    session.command(Command::ConversionLeft);
    assert_eq!(session.snapshot().conversion_focus, (2, 4));
    // 光标在词首：先是整个词，再是更短的单字。
    assert_eq!(words(&session), ["背景", "北京", "被", "北", "背"]);

    for _ in 0..5 {
        session.command(Command::ConversionLeft);
    }
    assert_eq!(session.snapshot().conversion_focus, (0, 1));
    for _ in 0..6 {
        session.command(Command::ConversionRight);
    }
    // 句末没有候选，空格（选择或 CommitCandidate）上屏整句。
    assert_eq!(session.snapshot().conversion_focus, (4, 4));
    assert!(words(&session).is_empty());
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("我去背景")
    );
    assert!(session.snapshot().conversion.is_empty());
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn without_a_sentence_the_conversion_keys_move_the_letter_caret() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = fixture.session();
    // 读音不完整，首选不是一个字对一个完整音节的整句。
    type_text(&mut session, "woqub");
    assert!(session.command(Command::ConversionLeft).handled);
    let snapshot = session.snapshot();
    assert!(snapshot.conversion.is_empty());
    assert_eq!(snapshot.caret_position, 4);
    assert!(session.command(Command::ConversionRight).handled);
    assert_eq!(session.snapshot().caret_position, 5);
    session.command(Command::Cancel);

    // 右移不进入改字；单字也不进入。
    type_text(&mut session, "woqubeijing");
    session.command(Command::ConversionRight);
    assert!(session.snapshot().conversion.is_empty());
    session.command(Command::Cancel);
    type_text(&mut session, "wo");
    session.command(Command::ConversionLeft);
    assert!(session.snapshot().conversion.is_empty());
    assert_eq!(session.snapshot().caret_position, 1);
    session.command(Command::Cancel);

    // 光标在中间时首选是光标前那段的候选，不覆盖整个组字，也不进入改字。
    type_text(&mut session, "woqubeijing");
    session.command(Command::MoveLeft);
    session.command(Command::MoveLeft);
    session.command(Command::MoveLeft);
    session.command(Command::MoveLeft);
    session.command(Command::ConversionLeft);
    assert!(session.snapshot().conversion.is_empty());
}

#[test]
fn punctuation_marks_reach_the_bare_prefix_route() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.punctuation_marks = CORNER_HOLLOW;
        options.local_modes.command = true;
    });
    session.character(b'/', false);
    assert_eq!(session.punctuation(b'\'').commit.as_deref(), Some("/「"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert_eq!(session.punctuation(b'\'').commit.as_deref(), Some("」"));
    assert_eq!(session.punctuation(b'[').commit.as_deref(), Some("〖"));
    // 组字后带标点也按样式出字。
    type_text(&mut session, "nihao");
    assert_eq!(session.punctuation(b'"').commit.as_deref(), Some("你好『"));
}

#[test]
fn contacts_refresh_live_and_do_not_replace_caret_prefixes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    session.set_mention_entries(&[crate::types::MentionEntry {
        text: "拟好".into(),
        key: "ni'hao".into(),
        phone: "202-555-0102".into(),
    }]);
    assert_eq!(&words(&session)[..2], ["拟好", "拟好 202-555-0102"]);
    session.set_caret(Some(2));
    assert!(!session
        .snapshot()
        .candidate_sources
        .contains(&CandidateSource::Contact));
    session.set_caret(None);
    assert_eq!(words(&session)[0], "拟好");
    session.set_mention_entries(&[]);
    assert!(!session
        .snapshot()
        .candidate_sources
        .contains(&CandidateSource::Contact));
    assert_eq!(words(&session)[0], "你好");
}
