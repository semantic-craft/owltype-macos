use super::*;

#[test]
fn selecting_a_prefix_candidate_exits_prefix_mode() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihaoshijie");
    session.set_caret(Some(6));
    assert_eq!(session.prefix_end(), 5);
    let result = select_word(&mut session, "你好");
    assert_eq!(result.commit.as_deref(), Some("你好"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "shijie");
    assert_eq!(snapshot.caret_position, snapshot.editing_text.len());
    assert_eq!(session.prefix_end(), "shijie".len());
    assert!(words(&session).contains(&"是".to_owned()));
}

#[test]
fn url_entry_readiness_at_the_end_does_not_build_the_preedit_twice() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.character(b'.', false));

    assert!(result.handled);
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 6);
}

#[test]
fn url_trigger_reversion_reuses_the_remaining_text_buffer() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    assert!(session.punctuation(b'.').handled);

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.command(Command::Backspace));

    assert!(result.handled);
    assert_eq!(session.snapshot().preedit, "www");
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert!(
        allocations <= 33,
        "URL trigger reversion allocations: {allocations}"
    );
}

/// test_input_session.cpp:1388-1401: the whole date list on the pinned clock, lunar date last, and a selected row commits and leaves the mode.
#[test]
fn a_date_row_commits_and_leaves_date_time_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    TestClock::install(&mut session);
    assert!(session.character(b'T', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::DateTime);
    type_text(&mut session, "rq");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "Trq");
    assert_eq!(snapshot.candidates.len(), 20);
    assert_eq!(snapshot.candidates[0].word, "2026年8月9日");
    assert_eq!(snapshot.candidates[16].word, "丙午年六月二十七日");
    assert!(snapshot
        .candidates
        .iter()
        .all(|item| item.source == CandidateSource::Generated));
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("2026年8月9日"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert!(snapshot.preedit.is_empty());

    // 农历关键词：首行是农历日期，后面是带星期的写法。
    session.character(b'T', true);
    type_text(&mut session, "nongli");
    assert_eq!(
        words(&session),
        [
            "丙午年六月二十七日",
            "丙午年六月二十七日 星期日",
            "丙午年六月二十七日 周日"
        ]
    );
    assert_eq!(
        session.select(1).commit.as_deref(),
        Some("丙午年六月二十七日 星期日")
    );
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    // The pinned clock reads 14:30:00, as the reference fixture's did.
    session.character(b'T', true);
    type_text(&mut session, "sj");
    assert!(
        words(&session).contains(&"2026-08-09 14:30:00".to_owned()),
        "{:?}",
        words(&session)
    );
}

#[test]
fn date_time_mode_restores_keyword_letters_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (keyword, index) in [
        ("rq", 0),
        ("riqi", 1),
        ("date", 2),
        ("sj", 0),
        ("shijian", 3),
        ("time", 1),
        ("xq", 0),
        ("xingqi", 2),
        ("week", 1),
        ("nl", 0),
        ("nongli", 2),
        ("yinli", 3),
    ] {
        let mut session = fixture.session();
        TestClock::install(&mut session);
        assert!(session.character(b'T', true).handled);
        type_text(&mut session, keyword);
        let expected = words(&session);
        assert!(!expected.is_empty(), "{keyword}");
        session.command(Command::MoveHome);
        for _ in 0..index {
            session.command(Command::MoveRight);
        }
        assert_eq!(session.snapshot().caret_position, index + 1);
        assert!(session.command(Command::DeleteForward).handled);
        let mut missing = keyword.to_owned();
        let letter = missing.remove(index);
        assert_eq!(session.snapshot().preedit, format!("T{missing}"));

        let result = session.character(letter as u8, false);

        assert!(result.handled, "{keyword}: {result:?}");
        assert!(result.commit.is_none(), "{keyword}: {result:?}");
        let snapshot = session.snapshot();
        assert_eq!(snapshot.local_mode, LocalInputMode::DateTime);
        assert_eq!(snapshot.preedit, format!("T{keyword}"));
        assert_eq!(snapshot.caret_position, index + 2);
        assert_eq!(words(&session), expected);
        assert!(snapshot
            .candidates
            .iter()
            .all(|item| item.source == CandidateSource::Generated));
        assert_eq!(
            session.select(0).commit.as_deref(),
            Some(expected[0].as_str())
        );
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert!(session.snapshot().preedit.is_empty());
    }
}

#[test]
fn date_time_mode_still_rejects_non_lowercase_insertions() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for value in *b"A'1;" {
        let mut session = fixture.session();
        TestClock::install(&mut session);
        session.character(b'T', true);
        type_text(&mut session, "rq");
        session.command(Command::MoveLeft);
        let before = session.snapshot();

        let result = session.character(value, false);

        assert!(!result.handled, "{result:?}");
        assert_eq!(result.commit.as_deref(), Some(before.preedit.as_str()));
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert!(session.snapshot().editing_text.is_empty());
    }
}

/// 26 键打 `riqi`、`ri'qi`、`sj`、`xingqi`、`nongli`：当前日期、时间、星期、农历接在对应的词后面，词前后的其他候选不动。
#[test]
fn date_time_keywords_add_rows_after_their_word() {
    let fixture = Fixture::new(INLINE_DATE_TIME_FIXTURE);
    let mut session = fixture.session();
    TestClock::install(&mut session);
    let date = [
        "日期",
        "2026年8月9日",
        "📅日期",
        "2026-08-09",
        "2026年8月9日 星期日",
    ];
    for keyword in ["riqi", "ri'qi"] {
        type_text(&mut session, keyword);
        assert_eq!(words(&session)[..5], date, "{keyword}");
        let snapshot = session.snapshot();
        assert_eq!(snapshot.candidates[1].source, CandidateSource::Generated);
        assert_eq!(snapshot.candidates[1].pinyin, keyword);
        assert!(snapshot.candidate_answers_key[1]);
        session.command(Command::Cancel);
    }

    type_text(&mut session, "sj");
    let sj = words(&session);
    let at = sj.iter().position(|word| word == "时间").expect("时间");
    assert_eq!(sj[..at], ["手机"]);
    assert_eq!(
        sj[at + 1..at + 5],
        ["14:30", "🕒时间", "14:30:00", "下午2:30"]
    );
    session.command(Command::Cancel);

    type_text(&mut session, "xingqi");
    assert_eq!(words(&session)[..4], ["星期", "星期日", "📅星期", "周日"]);
    session.command(Command::Cancel);

    type_text(&mut session, "nongli");
    assert_eq!(
        words(&session)[..3],
        ["农历", "丙午年六月二十七日", "📅日期"]
    );
    session.command(Command::Cancel);

    // 不是关键词的组字、关键词的一部分都不加。
    for typed in ["ri", "riq", "shou"] {
        type_text(&mut session, typed);
        assert!(
            words(&session).iter().all(|word| !word.contains("2026")
                && !word.contains("14:30")
                && !word.starts_with("星期日")),
            "{typed}: {:?}",
            words(&session)
        );
        session.command(Command::Cancel);
    }
}

/// `utility.date_time_candidates`：行内日期时间混入与 T 模式是两个开关。混入关着时关键词只出它本来的词，T 模式仍照常；T 模式关着而混入开着时日期行照出。
#[test]
fn inline_date_time_is_a_separate_switch_from_the_mode() {
    let fixture = Fixture::new(INLINE_DATE_TIME_FIXTURE);
    let mut session = fixture.session_with(|options| options.local_modes.date_time_inline = false);
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    assert!(
        !words(&session)
            .iter()
            .any(|word| word.contains("2026") || word.contains("14:30") || word.starts_with("📅")),
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);

    let mut session = fixture.session_with(|options| {
        options.local_modes.date_time = false;
        options.local_modes.date_time_inline = true;
    });
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    assert_eq!(
        words(&session)[..5],
        [
            "日期",
            "2026年8月9日",
            "📅日期",
            "2026-08-09",
            "2026年8月9日 星期日"
        ]
    );
    session.command(Command::Cancel);
}

/// 选中日期行上屏它的文字并结束组字；它不是拼音读出的词，打开学习时也不写进词库和日志。
#[test]
fn a_date_time_row_commits_without_learning() {
    let fixture = Fixture::new(INLINE_DATE_TIME_FIXTURE);
    let mut session = fixture.session_with(|options| options.learning = true);
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    let result = select_word(&mut session, "2026-08-09");
    assert_eq!(result.commit.as_deref(), Some("2026-08-09"));
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations"
        ),
        0
    );
    assert_eq!(count(&fixture.main_db(), "SELECT count(*) FROM tbl_2_r"), 1);
}

/// `utility.date_time_menu`：「📅日期」入口跟在第一条行内日期行后面（锚定词在首位时是第三位），选中它不上屏、候选窗换成这一组的全部格式；再选一条格式上屏并结束组字；其他键先换回原来的候选再照常处理。
#[test]
fn date_time_menu_opens_the_full_format_list() {
    let fixture = Fixture::new(INLINE_DATE_TIME_FIXTURE);
    let mut session = fixture.session();
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    let first = words(&session);
    assert_eq!(first[2], "📅日期", "{first:?}");
    let menu = &session.snapshot().candidates[2];
    assert_eq!(menu.source, CandidateSource::Fallback);
    assert_eq!(menu.pinyin, "menu:riqi");
    assert!(!session.snapshot().candidate_answers_key[2]);

    // 选中入口：不上屏，候选窗换成 T 模式的整组格式，组字原样留着。
    let result = session.select(2);
    assert!(result.handled);
    assert!(result.commit.is_none());
    let page = words(&session);
    assert_eq!(page.len(), 20, "{page:?}");
    assert_eq!(page[0], "2026年8月9日");
    assert_eq!(page[16], "丙午年六月二十七日");
    assert!(!session.snapshot().preedit.is_empty());
    assert!(!session.expand_initial_candidates());
    assert_eq!(words(&session), page);

    // 页里选一条格式：照常上屏并结束组字。
    assert_eq!(session.select(1).commit.as_deref(), Some("2026-08-09"));
    assert!(session.snapshot().preedit.is_empty());

    // 非选词键先换回原来的候选再照常处理：退格删掉最后一个字母，候选跟着变。
    type_text(&mut session, "riqi");
    session.select(2);
    assert_eq!(words(&session).len(), 20);
    assert!(session.command(Command::Backspace).handled);
    let after = words(&session);
    assert!(
        !after.contains(&"丙午年六月二十七日".to_owned()),
        "{after:?}"
    );
    assert!(!after.contains(&"📅日期".to_owned()), "{after:?}");
    session.command(Command::Cancel);

    // 星期、时间的入口文案与参考一致；锚定词不在首位时入口仍在第一条行内行后面。
    type_text(&mut session, "sj");
    let sj = words(&session);
    let at = sj.iter().position(|word| word == "时间").expect("时间");
    assert_eq!(sj[at + 2], "🕒时间", "{sj:?}");
    session.command(Command::Cancel);
    type_text(&mut session, "xingqi");
    assert_eq!(words(&session)[2], "📅星期");
    session.command(Command::Cancel);
    type_text(&mut session, "nongli");
    assert_eq!(words(&session)[2], "📅日期");
    session.command(Command::Cancel);

    // 关掉开关时只有行内日期行，没有入口。
    let mut session = fixture.session_with(|options| options.local_modes.date_time_menu = false);
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    assert_eq!(
        words(&session)[..4],
        ["日期", "2026年8月9日", "2026-08-09", "2026年8月9日 星期日"]
    );
}

/// 词库里没有锚定词时什么都不加；关掉行内日期时间混入（`date_time_inline`）时 26 键、九宫格都不加。
#[test]
fn date_time_rows_need_their_word_and_the_date_time_switch() {
    let fixture = Fixture::new(&INLINE_DATE_TIME_FIXTURE.replace(
        "INSERT INTO tbl_2_x VALUES('xing''qi','xq','星期',500);",
        "",
    ));
    let mut session = fixture.session();
    TestClock::install(&mut session);
    type_text(&mut session, "xingqi");
    assert!(!words(&session).contains(&"星期日".to_owned()));
    session.command(Command::Cancel);

    let mut session = fixture.session_with(|options| options.local_modes.date_time_inline = false);
    TestClock::install(&mut session);
    type_text(&mut session, "riqi");
    assert_eq!(words(&session)[..1], ["日期"]);
    assert!(!words(&session).contains(&"2026年8月9日".to_owned()));
    session.command(Command::Cancel);
    session.set_nine_key_enabled(true);
    type_text(&mut session, "7474");
    assert!(words(&session).contains(&"日期".to_owned()));
    assert!(!words(&session).contains(&"2026年8月9日".to_owned()));
}

#[test]
fn english_online_batches_replace_sources_and_validate_query_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    session.set_english_online_candidates_enabled(true);
    session.set_dedicated_english(true);
    type_text(&mut session, "HE");
    let query = session.online_query().unwrap();
    let mut wrong_mode = query.clone();
    wrong_mode.mode = crate::OnlineInputMode::Pinyin;
    assert!(!session.apply_online_candidate(&wrong_mode, "Helper", CandidateSource::AiSuggestion));
    assert!(session.apply_online_candidates(
        &query,
        &["Helper".into()],
        CandidateSource::AiSuggestion
    ));
    assert!(session.apply_online_candidate(&query, "Hero", CandidateSource::CloudSuggestion));
    assert!(!session.apply_online_candidates(&query, &[], CandidateSource::AiSuggestion));
    assert!(words(&session).contains(&"Helper".to_owned()));
    // 同源批次即使只重复本地词，也必须撤回旧在线行。
    assert!(session.apply_online_candidates(
        &query,
        &["Hello".into()],
        CandidateSource::AiSuggestion
    ));
    assert!(!words(&session).contains(&"Helper".to_owned()));
    assert_eq!(
        words(&session)
            .iter()
            .filter(|word| *word == "Hello")
            .count(),
        1
    );
    session.clear_online_candidates(CandidateSource::CloudSuggestion);
    assert!(!words(&session).contains(&"Hero".to_owned()));
    assert!(!session.apply_online_candidate(&query, "Hero", CandidateSource::CloudSuggestion));
}

#[test]
fn url_mark_outside_the_url_ends_it() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    type_url(&mut session, ".a.com");
    // 网址不收的键作为字符时交还宿主，组字不变；runtime 接着走标点路径。
    let typed = session.character(b'"', false);
    assert!(!typed.handled && typed.commit.is_none(), "{typed:?}");
    assert_eq!(session.snapshot().preedit, "www.a.com");
    let quote = session.punctuation(b'"');
    assert!(quote.handled);
    assert_eq!(quote.commit.as_deref(), Some("www.a.com\u{201c}"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    // 空格也不是网址的一部分。
    type_text(&mut session, "www");
    type_url(&mut session, ".a");
    assert!(!session.character(b' ', false).handled);
    assert_eq!(session.snapshot().preedit, "www.a");
}

#[test]
fn url_backspace_past_the_trigger_restores_the_code() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "www");
    type_url(&mut session, ".a");
    // 删掉字母时仍在网址模式。
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "www.");
    assert_eq!(words(&session), ["www."]);

    // 删掉触发键后退回组字，误触发时还能选回“众”。
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "www");
    assert_eq!(snapshot.editing_text, "www");
    assert_eq!(words(&session), ["众", "www."]);
    assert_eq!(session.select(0).commit.as_deref(), Some("众"));
}

#[test]
fn url_caret_delete_of_the_trigger_restores_the_code() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "www");
    type_url(&mut session, ".");
    assert!(session.command(Command::MoveLeft).handled);
    assert_eq!(session.snapshot().caret_position, 3);
    // 光标处删掉触发键与行末退格同一条规则：退回组字，还能选回“众”。
    assert!(session.command(Command::DeleteForward).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "www");
    assert_eq!(snapshot.spelling_symbols, ".@");
    assert_eq!(words(&session), ["众", "www."]);
}

/// 退回组字只是进入的逆操作：删掉中间的 `.` 后剩下的 `wwwexample` 不是触发词，留在网址模式。
#[test]
fn url_deleting_a_middle_dot_keeps_the_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    type_url(&mut session, ".example");
    for _ in 0.."example".len() {
        assert!(session.command(Command::MoveLeft).handled);
    }
    assert_eq!(session.snapshot().caret_position, 4);
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "wwwexample");
}

/// 光标在中间且网址已到长度上限时，网址收的键被吞掉而不是交还宿主；网址不收的键照旧交还。
#[test]
fn url_caret_insert_at_the_limit_is_swallowed() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    assert!(session.punctuation(b'.').handled);
    while session.snapshot().preedit.len() < crate::local::url::INPUT_LIMIT {
        assert!(session.character(b'a', false).handled);
    }
    assert!(session.command(Command::MoveLeft).handled);
    let before = session.snapshot().preedit;
    let digit = session.character(b'1', false);
    assert!(digit.handled && digit.commit.is_none(), "{digit:?}");
    assert!(session.punctuation(b'/').handled);
    assert_eq!(session.snapshot().preedit, before);
    assert!(!session.character(b'|', false).handled);
}

#[test]
fn url_backspace_keeps_the_mode_when_the_rest_is_not_lowercase_letters() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    type_url(&mut session, ".A.");
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "www.A");
}

#[test]
fn url_digits_and_uppercase_are_kept() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    assert!(session.punctuation(b'.').handled);
    assert!(session.character(b'1', false).handled);
    assert!(session.character(b'G', true).handled);
    assert_eq!(session.snapshot().preedit, "www.1G");
    // Shift+数字行的符号全是输入，不选候选。
    type_url(&mut session, "!@#$%^&*()");
    assert_eq!(session.snapshot().preedit, "www.1G!@#$%^&*()");
    // 数字作为选候选键时同样是输入。
    assert!(session.character(b'2', false).handled);
    assert_eq!(session.snapshot().preedit, "www.1G!@#$%^&*()2");
}

#[test]
fn url_input_commits_at_the_limit_and_returns_the_overflow_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    assert!(session.punctuation(b'.').handled);
    for _ in 4..crate::local::url::INPUT_LIMIT {
        assert!(session.character(b'a', false).handled);
    }
    let raw = session.snapshot().preedit;
    assert_eq!(raw.len(), crate::local::url::INPUT_LIMIT);
    let rejected = session.character(b'a', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some(raw.as_str()));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn url_spelling_symbols_follow_the_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    for (raw, keys) in [
        ("www", ".@#$%&"),
        ("ftp", ".:@#$%&"),
        ("http", ":@#$%&"),
        ("https", ":@#$%&"),
        // 不是触发词的字母和数字仍能做邮箱的本地部分。
        ("ni", "@#$%&"),
        ("wwww", "@#$%&"),
        // 大写的辅助码不算触发词。
        ("wwW", "@#$%&"),
        ("xi'an", "#$%&"),
    ] {
        type_text(&mut session, raw);
        assert_eq!(session.snapshot().spelling_symbols, keys, "{raw}");
        session.command(Command::Cancel);
    }
    // 空闲时不变：生成类模式默认关闭，没有任何符号。
    assert!(session.snapshot().spelling_symbols.is_empty());

    // 光标不在末尾时只发布字面符号，按下的 `.` 不进入网址模式。
    type_text(&mut session, "www");
    session.command(Command::MoveLeft);
    assert_eq!(session.snapshot().spelling_symbols, "#$%&");
    assert!(!session.character(b'.', false).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    session.command(Command::Cancel);

    // 专用英文不识别网址。
    session.set_dedicated_english(true);
    type_text(&mut session, "www");
    assert!(session.snapshot().spelling_symbols.is_empty());
    session.set_dedicated_english(false);

    // 不识别网址的方案不发布。
    let mut korean = fixture.session_with(|options| options.scheme = SchemeType::Korean);
    korean.character(b'd', false);
    assert!(!korean.snapshot().spelling_symbols.contains('.'));
}

#[test]
fn url_at_after_a_local_part_offers_email_suffixes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "zhangsan");
    assert_eq!(session.snapshot().spelling_symbols, "@#$%&");
    let at = session.punctuation(b'@');
    assert!(at.handled && at.commit.is_none(), "{at:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "zhangsan@");
    // 打的网址留在第一行，空格和结束网址的标点上屏的仍是它；后缀按表的顺序接在后面。
    let expected: Vec<String> = crate::local::url::EMAIL_SUFFIXES
        .iter()
        .map(|suffix| format!("zhangsan{suffix}"))
        .collect();
    assert_eq!(words(&session)[0], "zhangsan@");
    assert_eq!(url_completions(&session), expected);
    assert!(snapshot
        .candidate_sources
        .iter()
        .all(|source| *source == CandidateSource::Fallback));
    assert!(snapshot.candidate_answers_key[0]);
    assert!(!snapshot.candidate_answers_key[1..].contains(&true));

    // 后缀显示着时数字照样是网址的一部分，不选候选，并按已打的域名缩小范围。
    let digit = session.character(b'1', false);
    assert!(digit.handled && digit.commit.is_none(), "{digit:?}");
    assert_eq!(
        url_completions(&session),
        [
            "zhangsan@163.com",
            "zhangsan@126.com",
            "zhangsan@139.com",
            "zhangsan@189.cn"
        ]
    );
    // 已经打成一个完整后缀时不再补全。
    type_url(&mut session, "63.com");
    assert_eq!(words(&session), ["zhangsan@163.com"]);

    // 选中后缀上屏整个邮箱并结束网址模式。
    for _ in 0..".com".len() {
        assert!(session.command(Command::Backspace).handled);
    }
    assert_eq!(words(&session), ["zhangsan@163", "zhangsan@163.com"]);
    let picked = session.select(1);
    assert_eq!(picked.commit.as_deref(), Some("zhangsan@163.com"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert!(session.snapshot().preedit.is_empty());

    // 空格不是网址的一部分：交还 runtime，由它上屏高亮的第一行，也就是打的网址。
    type_text(&mut session, "abc");
    assert!(session.character(b'@', true).handled);
    assert!(!session.character(b' ', false).handled);
    assert_eq!(session.select(0).commit.as_deref(), Some("abc@"));
}

#[test]
fn url_email_backspace_over_the_at_returns_to_the_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    assert!(session.punctuation(b'@').handled);
    assert_eq!(session.snapshot().preedit, "nihao@");
    // 删掉 `@` 退回组字，误触发后还能选回“你好”。
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.editing_text, "nihao");
    assert_eq!(words(&session)[0], "你好");
    assert_eq!(session.select(0).commit.as_deref(), Some("你好"));

    // 只有删掉末尾的 `@` 才是进入的逆操作：`abc@def` 删掉中间的 `@` 留在网址模式。
    type_text(&mut session, "abc");
    assert!(session.punctuation(b'@').handled);
    type_url(&mut session, "def");
    for _ in 0.."def".len() {
        assert!(session.command(Command::MoveLeft).handled);
    }
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "abcdef");
}

#[test]
fn url_at_needs_a_plain_local_part() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    // 带撇号的组字不是邮箱：`@` 照旧结束组字。
    type_text(&mut session, "ni'hao");
    assert!(!session.snapshot().spelling_symbols.contains('@'));
    assert!(!session.character(b'@', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.editing_text, "ni'hao");
}

#[test]
fn url_scheme_completions_enter_url_mode_when_picked() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "htt");
    // 第一行是词典里的词（`h` 的“好”）时补全排在它后面。
    assert_eq!(words(&session)[..3], ["好", "https://", "http://"]);
    let snapshot = session.snapshot();
    assert!(!snapshot.candidate_answers_key[1] && !snapshot.candidate_answers_key[2]);

    // 选中补全不上屏，以它为预编辑进入网址模式，接着打网址。
    let picked = session.select(1);
    assert!(picked.handled && picked.commit.is_none(), "{picked:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "https://");
    assert_eq!(snapshot.caret_position, "https://".len());
    assert_eq!(words(&session), ["https://"]);
    type_url(&mut session, "github");
    assert_eq!(
        url_completions(&session),
        [
            "https://github.com",
            "https://github.cn",
            "https://github.net",
            "https://github.org",
            "https://github.com.cn"
        ]
    );
    // 选中顶级域名同样不上屏，还可以接着打路径。
    let tld = session.select(1);
    assert!(tld.handled && tld.commit.is_none(), "{tld:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "https://github.com");
    assert_eq!(words(&session), ["https://github.com"]);
    type_url(&mut session, "/a");
    let committed = session.select(0);
    assert_eq!(committed.commit.as_deref(), Some("https://github.com/a"));

    for (raw, completions) in [
        ("ht", &["https://", "http://"][..]),
        ("http", &["https://", "http://"]),
        ("https", &["https://"]),
        ("ww", &["www."]),
        ("www", &["www."]),
        ("ft", &["ftp://"]),
    ] {
        type_text(&mut session, raw);
        let shown = words(&session);
        assert!(
            shown
                .windows(completions.len())
                .any(|window| window == completions),
            "{raw}: {shown:?}"
        );
        session.command(Command::Cancel);
    }
    // 一个字母、别的拼音都不给。
    for raw in ["h", "w", "nihao"] {
        type_text(&mut session, raw);
        assert!(
            !words(&session)
                .iter()
                .any(|word| word.contains("://") || word == "www."),
            "{raw}"
        );
        session.command(Command::Cancel);
    }
}

#[test]
fn url_scheme_completion_is_not_taken_by_finishing() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    // 码表里没有 `ft`：补全是唯一的行，排在最前面。
    type_text(&mut session, "ft");
    assert_eq!(words(&session), ["ftp://"]);
    // 结束组字（标点、失焦）时高亮停在补全上不算选中：没有别的行，上屏原文。
    let finished = session.finish(0);
    assert_eq!(finished.commit.as_deref(), Some("ft"));
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "ft");
    let comma = session.punctuation(b',');
    assert_eq!(comma.commit.as_deref(), Some("ft，"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    // 后面有组字自己的行时上屏那一行。
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "htt");
    let finished = session.finish(1);
    assert!(finished.commit.is_some_and(|text| text.starts_with('好')));
}

#[test]
fn url_caret_editing_reaches_the_first_character_and_an_empty_url_leaves_the_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "www");
    // 删掉 `.` 时剩下的不是触发词，留在网址模式，才能删到空。
    type_url(&mut session, ".A");
    session.command(Command::MoveHome);
    assert_eq!(session.snapshot().caret_position, 0);
    // 光标在中间时插入同样按网址规则：数字、符号接受，网址不收的键交还。
    assert!(session.character(b'1', false).handled);
    assert!(session.character(b'\'', false).handled);
    assert!(session.character(b'\'', false).handled);
    assert!(!session.character(b'|', false).handled);
    assert_eq!(session.snapshot().preedit, "1''www.A");
    session.command(Command::MoveHome);
    for _ in 0..7 {
        assert!(session.command(Command::DeleteForward).handled);
    }
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Url);
    assert_eq!(session.snapshot().preedit, "A");
    assert!(session.command(Command::DeleteForward).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert!(snapshot.preedit.is_empty());
    assert!(snapshot.spelling_symbols.is_empty());
    // 退出后数字不再被吞掉。
    assert!(!session.character(b'1', false).handled);
}
