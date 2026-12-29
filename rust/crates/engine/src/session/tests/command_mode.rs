use super::*;

#[test]
fn caret_commands_redecode_and_selection_returns_to_the_end() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "i");
    session.command(Command::MoveHome);
    assert!(session.character(b'n', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "ni");
    assert_eq!(snapshot.caret_position, 1);
    // The caret sits inside the only unit, so there is no complete prefix to decode and the whole input answers.
    let whole: Vec<String> = snapshot
        .candidates
        .into_iter()
        .map(|item| item.word.into_string())
        .collect();
    assert_eq!(whole.first().map(String::as_str), Some("你"));
    session.command(Command::MoveEnd);
    assert_eq!(words(&session), whole);
    session.command(Command::Cancel);

    type_text(&mut session, "nihao");
    let full = words(&session);
    let prefix_index = index_of(&session, "你");
    session.command(Command::MoveHome);
    assert_eq!(words(&session), full);
    session.command(Command::MoveRight);
    assert_eq!(words(&session), full);
    session.command(Command::MoveEnd);
    let selected = session.select(prefix_index);
    assert_eq!(selected.commit.as_deref(), Some("你"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "hao");
    assert_eq!(snapshot.caret_position, 3);
}

#[test]
fn slash_opens_the_command_list_and_letters_filter_it() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    assert_eq!(session.snapshot().spelling_symbols, "/@");
    assert!(session.character(b'/', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Command);
    assert!(snapshot.spelling_symbols.is_empty());
    assert_eq!(
        words(&session),
        [
            "张三 2026-08-09",
            "2026年8月9日",
            "14:30",
            "星期日",
            "丙午年六月二十七日",
            "2026年第3季度",
            "已过220天/剩145天",
            "已过31周/剩22周",
            "马年"
        ]
    );
    assert_eq!(
        snapshot.candidate_annotations,
        ["签名", "日期", "时间", "星期", "农历", "季度", "天数", "周", "生肖"]
    );

    type_text(&mut session, "si");
    assert_eq!(words(&session), ["张三 2026-08-09"]);
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("张三 2026-08-09"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    // 内置日期触发词输入完整后，列出全部格式。
    session.character(b'/', false);
    type_text(&mut session, "rq");
    assert_eq!(words(&session).len(), 20);

    // Nothing matches: the literal text is the only row, and Enter commits it too.
    session.command(Command::Cancel);
    session.character(b'/', false);
    type_text(&mut session, "zz");
    assert_eq!(words(&session), ["/zz"]);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("/zz")
    );
}

#[test]
fn translate_command_inserts_word_separators_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (text, caret, expected) in [
        ("fyhelloworld", 8, "hello world"),
        ("fanyihelloworld", 11, "hello world"),
        ("translatehelloworld", 15, "hello world"),
        ("fyab", 4, "a b"),
        ("fyhelloworld'", 8, "hello world"),
    ] {
        for punctuation in [false, true] {
            let mut session = generated_modes_session(&fixture);
            session.character(b'/', false);
            type_text(&mut session, text);
            session.set_caret(Some(caret));
            assert!(session.takes_local_separator(), "{text} at {caret}");

            let result = if punctuation {
                session.punctuation(b'\'')
            } else {
                session.character(b'\'', false)
            };

            assert!(result.handled, "{result:?}");
            assert!(result.commit.is_none(), "{result:?}");
            let mut raw = format!("/{text}");
            raw.insert(caret, '\'');
            assert_eq!(session.snapshot().preedit, raw);
            assert_eq!(session.snapshot().caret_position, caret + 1);
            assert_eq!(session.command_translation_query().unwrap().text, expected);
            assert_eq!(words(&session), [expected]);
            session.command(Command::Backspace);
            assert_eq!(session.snapshot().preedit, format!("/{text}"));
            assert_eq!(session.snapshot().caret_position, caret);
        }
    }
}

#[test]
fn translate_command_checks_the_caret_before_accepting_a_separator() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (text, caret) in [
        ("fyhello", 1),
        ("fyhello", 2),
        ("fyhello", 3),
        ("fanyihello", 6),
        ("translatehello", 10),
        ("fyhello'world", 9),
    ] {
        let mut session = generated_modes_session(&fixture);
        session.character(b'/', false);
        type_text(&mut session, text);
        session.set_caret(Some(caret));
        assert!(!session.takes_local_separator(), "{text} at {caret}");
        let before = session.snapshot();
        let rejected = session.character(b'\'', false);
        assert!(!rejected.handled);
        assert_eq!(rejected.commit.as_deref(), Some(before.preedit.as_str()));
        assert!(session.snapshot().editing_text.is_empty());
    }
}

#[test]
fn translate_command_preserves_separator_insertion_limits() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for punctuation in [false, true] {
        let mut session = generated_modes_session(&fixture);
        session.character(b'/', false);
        type_text(&mut session, "fyhello'world");
        session.set_caret(Some(8));
        let before = session.snapshot();
        let result = if punctuation {
            session.punctuation(b'\'')
        } else {
            session.character(b'\'', false)
        };
        assert!(result.handled && result.commit.is_none(), "{result:?}");
        assert_eq!(session.snapshot(), before);

        session.command(Command::Cancel);
        session.character(b'/', false);
        type_text(&mut session, "fyhello");
        while session.snapshot().preedit.len() < crate::local::GENERATED_MODE_INPUT_LIMIT {
            assert!(session.character(b'a', false).handled);
        }
        session.set_caret(Some(8));
        let before = session.snapshot();
        let rejected = session.character(b'\'', false);
        assert!(!rejected.handled);
        assert_eq!(rejected.commit.as_deref(), Some(before.preedit.as_str()));
        assert!(session.snapshot().editing_text.is_empty());
    }

    for (entry, text, caret) in [(b'@', "fyhello", 4), (b'/', "sighello", 5)] {
        let mut session = generated_modes_session(&fixture);
        session.character(entry, false);
        type_text(&mut session, text);
        session.set_caret(Some(caret));
        assert!(!session.takes_local_separator());
        let before = session.snapshot();
        let rejected = session.character(b'\'', false);
        assert!(!rejected.handled);
        assert_eq!(rejected.commit.as_deref(), Some(before.preedit.as_str()));
        assert!(session.snapshot().editing_text.is_empty());
    }
}

#[test]
fn the_translate_command_asks_for_its_english_and_commits_the_answer() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'/', false);
    type_text(&mut session, "fyhello");
    // 宿主当标点送来的撇号同样能分隔单词；连续撇号则提交原文并退出。
    let apostrophe = session.punctuation(b'\'');
    assert!(
        apostrophe.handled && apostrophe.commit.is_none(),
        "{apostrophe:?}"
    );
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("/fyhello'"));
    assert!(session.command_translation_query().is_none());
    session.character(b'/', false);
    type_text(&mut session, "fyhello'world");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "/fyhello'world");
    assert_eq!(words(&session), ["hello world"]);
    assert_eq!(snapshot.candidate_annotations, ["翻译"]);
    let query = session
        .command_translation_query()
        .expect("a translation request");
    assert_eq!(query.text, "hello world");

    // Answers that do not fit a row, or that belong to another session or another text, are refused.
    for translation in ["", "  ", "你好\n世界", &"字".repeat(200)] {
        assert!(
            !session.apply_command_translation(&query, translation),
            "{translation:?}"
        );
    }
    let mut other_session = query.clone();
    other_session.session_id += 1;
    assert!(!session.apply_command_translation(&other_session, "你好世界"));
    let mut other_text = query.clone();
    other_text.text = "hello".to_owned();
    assert!(!session.apply_command_translation(&other_text, "你好"));
    assert_eq!(words(&session), ["hello world"]);

    assert!(session.apply_command_translation(&query, "你好世界"));
    assert_eq!(words(&session), ["你好世界", "hello world"]);
    assert_eq!(session.snapshot().candidate_annotations, ["翻译", "翻译"]);
    // The same answer twice adds nothing.
    assert!(!session.apply_command_translation(&query, "你好世界"));
    assert_eq!(session.select(0).commit.as_deref(), Some("你好世界"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    // The mode is gone, and with it the request.
    assert!(!session.apply_command_translation(&query, "你好世界"));

    // A late answer for text since edited is refused.
    session.character(b'/', false);
    type_text(&mut session, "fyhello");
    let query = session
        .command_translation_query()
        .expect("a translation request");
    session.character(b'x', false);
    assert!(!session.apply_command_translation(&query, "你好"));
    assert_eq!(words(&session), ["hellox"]);
}

/// `arguments = "extended"` 的指令：完整打出触发词之后数字和运算符号是参数，引擎收下并列进 `spelling_symbols`（宿主照它把数字当输入、不当选词键）；触发词没打完、或者是只收字母的指令时，什么都和以前一样。
#[test]
fn extended_plugin_commands_take_digits_and_operators_after_the_trigger() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |options| {
        options.plugin_commands.push(crate::types::PluginCommand {
            extended: true,
            ..plugin_command("calc", "计算")
        });
    });
    assert!(session.character(b'/', false).handled);
    type_text(&mut session, "cal");
    assert_eq!(session.snapshot().spelling_symbols, "");
    type_text(&mut session, "c");
    let symbols = session.snapshot().spelling_symbols;
    assert_eq!(symbols, "0123456789.+-*/%()=,");
    for byte in b"12+3*(4)/5%=6,7.8-9" {
        assert!(
            session.character(*byte, false).handled,
            "{}",
            char::from(*byte)
        );
    }
    let query = session
        .plugin_command_query()
        .expect("a plugin command query");
    assert_eq!(query.preedit, "/calc12+3*(4)/5%=6,7.8-9");
    assert_eq!(
        (query.trigger.as_str(), query.argument.as_str()),
        ("calc", "12+3*(4)/5%=6,7.8-9")
    );
    // 光标挪回触发词里：数字不再列出、也不收。
    for _ in 0.."12+3*(4)/5%=6,7.8-9".len() + 1 {
        session.command(Command::MoveLeft);
    }
    assert_eq!(session.snapshot().spelling_symbols, "");
    // 光标在触发词里时数字不是参数：引擎上屏打出的原文，把数字交还宿主（和以前一样）。
    let typed = session.character(b'1', false);
    assert!(!typed.handled);
    assert_eq!(typed.commit.as_deref(), Some("/calc12+3*(4)/5%=6,7.8-9"));

    // 只收字母的指令：数字照旧交还宿主。
    session.command(Command::Cancel);
    session.character(b'/', false);
    type_text(&mut session, "uuid");
    assert_eq!(session.snapshot().spelling_symbols, "");
    let typed = session.character(b'4', false);
    assert!(!typed.handled);
    assert_eq!(typed.commit.as_deref(), Some("/uuid"));
}

#[test]
fn plugin_rows_replace_the_fallback_row() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    assert_eq!(query.preedit, "/uuid");
    assert_eq!(query.trigger, "uuid");
    assert_eq!(query.argument, "");
    // 用不了的行被丢掉：同文、空白、控制字符、超过 199 个码元。
    let long = "字".repeat(200);
    assert!(session.apply_plugin_command_rows(
        &query,
        &plugin_rows(&[
            ("a-b", "小写"),
            ("A-B", "大写"),
            ("a-b", "重复"),
            (" ", "空白"),
            ("x\ny", "换行"),
            (&long, "太长"),
        ]),
    ));
    assert_eq!(words(&session), ["a-b", "A-B"]);
    let snapshot = session.snapshot();
    assert!(snapshot
        .candidates
        .iter()
        .all(|item| item.source == CandidateSource::Plugin && item.pinyin == "uuid"));
    // 标题和插件注释由 runtime 画在插件注释格里，引擎注释格留空。
    assert_eq!(snapshot.candidate_annotations, ["", ""]);
    // 同一份预编辑串问过了，不再问；同一个查询再交一次被拒绝。
    assert!(session.plugin_command_query().is_none());
    assert!(!session.apply_plugin_command_rows(&query, &plugin_rows(&[("c", "")])));
    assert_eq!(words(&session), ["a-b", "A-B"]);

    // 参数跟在触发词后面。
    session.command(Command::Cancel);
    session.character(b'/', false);
    type_text(&mut session, "czhuohuo");
    let query = session
        .plugin_command_query()
        .expect("a plugin command query");
    assert_eq!(
        (query.trigger.as_str(), query.argument.as_str()),
        ("cz", "huohuo")
    );
}

#[test]
fn plugin_row_filter_does_not_allocate_a_second_text_index() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    let rows = plugin_rows(&[("甲", ""), ("乙", ""), ("甲", "重复")]);
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert!(session.apply_plugin_command_rows(&query, &rows));
    });
    assert_eq!(
        allocations, 12,
        "插件行过滤不应为临时文本索引多分配存储：{allocations}"
    );
    assert_eq!(words(&session), ["甲", "乙"]);
}

#[test]
fn cached_plugin_rows_do_not_allocate_a_temporary_row_vector() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for count in [1, 2, crate::local::command::RESULT_LIMIT] {
        let mut session = plugin_session(&fixture, |_| {});
        let query = open_uuid(&mut session);
        let rows: Vec<_> = (0..count)
            .map(|index| (format!("合成行{index}"), String::new()))
            .collect();
        assert!(session.apply_plugin_command_rows(&query, &rows));
        let cached = session.input.plugin_rows.as_ref().unwrap().1.clone();

        for _ in 0..2 {
            let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
                assert!(session.input.update_local_candidates().is_none());
            });
            // 缓存行的 `SharedString` 字段克隆只加引用计数，只剩输出向量一次申请。
            assert_eq!(
                allocations, 1,
                "{count} 行缓存插件候选重建产生了 {allocations} 次分配"
            );
            assert_eq!(session.input.local_candidates, cached);
            assert_eq!(session.input.plugin_rows.as_ref().unwrap().1, cached);
            assert!(session.plugin_command_query().is_none());
        }

        session.input.local_candidates[0].word.push('改');
        assert_eq!(session.input.plugin_rows.as_ref().unwrap().1, cached);
        session.input.update_local_candidates();
        assert_eq!(session.input.local_candidates, cached);
    }
}

#[test]
fn zero_plugin_rows_keep_the_fallback_and_are_not_asked_again() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &[]));
    assert_eq!(words(&session), ["/uuid"]);
    assert!(session.plugin_command_query().is_none());
    // 只剩不能用的行，也按 0 行缓存。
    session.command(Command::Cancel);
    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("", "")])));
    assert_eq!(words(&session), ["/uuid"]);
    assert!(session.plugin_command_query().is_none());
}

/// 方向键和列表重建不丢行、不再问；退一个字母再打回来是新的一份预编辑串，重新问（`/uuid` 删掉重打换一个 UUID）。
#[test]
fn plugin_rows_survive_caret_moves_and_rebuilds_but_not_an_edit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", ""), ("乙", "")])));
    session.command(Command::MoveLeft);
    session.command(Command::MoveRight);
    assert_eq!(words(&session), ["甲", "乙"]);
    assert!(session.input.update_local_candidates().is_none());
    assert_eq!(words(&session), ["甲", "乙"]);
    assert!(session.plugin_command_query().is_none());

    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "/uui");
    assert!(session.plugin_command_query().is_none());
    assert_eq!(words(&session), ["/uui"]);
    type_text(&mut session, "d");
    assert_eq!(words(&session), ["/uuid"]);
    let again = session.plugin_command_query().expect("asked again");
    assert_eq!(again, query);
    assert!(session.apply_plugin_command_rows(&again, &plugin_rows(&[("丙", "")])));
    assert_eq!(words(&session), ["丙"]);
}

#[test]
fn replacing_the_plugin_commands_or_the_command_table_drops_the_cached_rows() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", "")])));
    assert_eq!(session.set_plugin_commands(&plugin_commands()), None);
    assert_eq!(words(&session), ["/uuid"]);
    let query = session.plugin_command_query().expect("asked again");
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", "")])));
    assert_eq!(session.set_command_table(&[]), None);
    assert_eq!(words(&session), ["/uuid"]);
    assert!(session.plugin_command_query().is_some());

    // 用户的指令表有 `uu`：插件的 `uuid` 不再生效。
    assert_eq!(
        session.set_command_table(&[crate::types::CommandTableEntry {
            trigger: "uu".to_owned(),
            title: "我的".to_owned(),
            template: "我的".to_owned(),
        }]),
        None
    );
    assert!(session.plugin_command_query().is_none());
    assert_eq!(session.set_command_table(&[]), None);
    // 授权撤销：插件指令清空之后 `/uuid` 什么都不问。
    assert_eq!(session.set_plugin_commands(&[]), None);
    assert!(session.plugin_command_query().is_none());
    assert_eq!(words(&session), ["/uuid"]);
}

#[test]
fn stale_plugin_command_answers_are_refused() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    let query = open_uuid(&mut session);
    let mut other_session = query.clone();
    other_session.session_id += 1;
    assert!(!session.apply_plugin_command_rows(&other_session, &plugin_rows(&[("甲", "")])));
    // 预编辑串变了。
    type_text(&mut session, "x");
    assert!(!session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", "")])));
    assert_eq!(words(&session), ["/uuidx"]);
    // 模式已经关了。
    session.command(Command::Cancel);
    assert!(!session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", "")])));
    assert!(session.snapshot().candidates.is_empty());
}

/// 不属于插件指令的 `/` 输入照旧：内置和用户的指令照常列出、带标题，从不要宿主去问插件。插件指令也不在 `/u` 这样的前缀里列出。
#[test]
fn other_commands_are_untouched_by_plugin_commands() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |_| {});
    session.character(b'/', false);
    assert!(session.plugin_command_query().is_none());
    type_text(&mut session, "u");
    assert_eq!(words(&session), ["/u"]);
    assert!(session.plugin_command_query().is_none());
    session.command(Command::Cancel);
    session.character(b'/', false);
    type_text(&mut session, "rq");
    assert!(session.plugin_command_query().is_none());
    assert_eq!(session.snapshot().candidate_annotations[0], "日期");
    assert!(candidate_sources(&session)
        .iter()
        .all(|source| *source == CandidateSource::Generated));
}

/// 选中插件行只上屏这一行的文字，不学习、不能置顶固定删除；开着个人上下文和词频调整时，选中前后用户日志的行数和主词库的字节都不变。指令模式的上屏不计打字统计。
///
/// 能从外面看出来的是调词频这条路：插件行要是被当成词库行（`is_dictionary`），选中会去调词频，而 `/` 模式没有拼音可作键，调词频失败、带回诊断，所以这里要求没有诊断。整句学习那条路看不出来：`can_learn_sentence_candidate` 在本地模式里一律拒绝，来源 14 误进 `is_sentence_learning` 也不会写任何东西，那条由 `types.rs` 的 `plugin_rows_match_no_predicate` 守着。
#[test]
fn selecting_a_plugin_row_commits_its_text_and_learns_nothing() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = plugin_session(&fixture, |options| {
        options.personal_context = true;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    type_text(&mut session, "nihao");
    assert_eq!(session.select(0).commit.as_deref(), Some("你好"));
    let journal_before = journal_rows(&fixture.journal());
    let dictionary_before = std::fs::read(fixture.main_db()).unwrap();

    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("甲", ""), ("乙", "")])));
    assert!(!session.pin(1).handled);
    assert!(!session.remove(1).handled);
    assert!(!session.fix_position(1, 1).handled);
    assert_eq!(words(&session), ["甲", "乙"]);
    let item = session.snapshot().candidates[1].clone();
    assert!(!session.input.is_editable_source(&item));

    // 选第二行，不是首选：开着 Promote、触发次数 1，词库行在这里会调词频。
    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("乙"));
    assert_eq!(result.diagnostic, None);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert!(session.plugin_command_query().is_none());
    assert_eq!(journal_rows(&fixture.journal()), journal_before);
    assert_eq!(std::fs::read(fixture.main_db()).unwrap(), dictionary_before);
    assert!(!crate::host::local_mode_counts_as_typing(
        LocalInputMode::Command.name()
    ));

    // 再进 `/uuid` 是一次新的组字：重新问插件。
    let query = open_uuid(&mut session);
    assert!(session.apply_plugin_command_rows(&query, &plugin_rows(&[("丁", "")])));
    assert_eq!(session.select(0).commit.as_deref(), Some("丁"));
}

/// K 模式先列数据库里的短语，再接上宿主短语表里编码匹配的行；文本重复的不再列出。短语表可以在 K 模式打开时实时替换。
#[test]
fn quick_phrase_mode_appends_the_host_table_after_the_database_rows() {
    let fixture = Fixture::new(
        "CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('dh','电话',10);",
    );
    let phrase = |key: &str, text: &str| crate::types::QuickPhraseEntry {
        key: key.into(),
        text: text.into(),
        position: None,
    };
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_table = vec![phrase("dh", "电话"), phrase("dhhm", "电话号码")];
    });
    assert!(session.character(b'K', true).handled);
    type_text(&mut session, "dh");
    assert_eq!(words(&session), ["电话", "电话号码"]);
    assert!(session
        .snapshot()
        .candidates
        .iter()
        .all(|row| row.source == CandidateSource::QuickPhrase));

    assert_eq!(
        session.set_quick_phrase_table(&[phrase("dhh", "大户号")]),
        None
    );
    assert_eq!(words(&session), ["电话", "大户号"]);
    assert_eq!(session.set_quick_phrase_table(&[]), None);
    assert_eq!(words(&session), ["电话"]);
}

/// macOS 的普通组字把编码匹配的快捷短语追加到原有候选之后，选中后直接上屏。
#[test]
fn macos_quick_phrase_candidates_join_regular_composition() {
    let fixture = Fixture::new(
        "CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('dh','电话',20);",
    );
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
    });
    type_text(&mut session, "dh");
    assert!(words(&session).contains(&"电话".to_owned()));
    let phrase = session
        .snapshot()
        .candidates
        .iter()
        .position(|item| item.word == "电话")
        .expect("quick phrase candidate");
    assert_eq!(session.select(phrase).commit.as_deref(), Some("电话"));
}

/// 普通组字只认整个编码：K 模式按前缀列表，普通候选若也按前缀，单个字母就会带出以它开头的所有短语。数据库行和宿主短语表都一样。
#[test]
fn regular_composition_matches_quick_phrase_keys_exactly() {
    let fixture = Fixture::new(
        "CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('dh','电话',20);\
INSERT INTO quick_parases VALUES('dhx','电话线',30);",
    );
    let phrase = |key: &str, text: &str| crate::types::QuickPhraseEntry {
        key: key.into(),
        text: text.into(),
        position: None,
    };
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.quick_phrase_table = vec![phrase("d", "地址"), phrase("dhh", "电话号码")];
    });
    type_text(&mut session, "dh");
    let regular = words(&session);
    assert!(regular.contains(&"电话".to_owned()), "{regular:?}");
    for prefixed in ["电话线", "电话号码", "地址"] {
        assert!(!regular.contains(&prefixed.to_owned()), "{regular:?}");
    }
    session.command(Command::Cancel);

    type_text(&mut session, "d");
    let single = words(&session);
    assert!(single.contains(&"地址".to_owned()), "{single:?}");
    assert!(!single.contains(&"电话".to_owned()), "{single:?}");
}

#[test]
fn regular_composition_uses_imported_quick_phrase_positions() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',200),('ni''hao','nh','拟好',100),\
('ni''hao','nh','逆好',90),('ni''hao','nh','泥号',80),('ni''hao','nh','溺号',70),\
('ni''hao','nh','腻号',60);\
CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('nihao','合成短语',10);",
    );
    let phrase = |key: &str, text: &str, position| crate::types::QuickPhraseEntry {
        key: key.into(),
        text: text.into(),
        position: Some(position),
    };
    let table = vec![
        phrase("nihao", "か", 7),
        phrase("nihao", "카", 8),
        phrase("nihao", "☆", 6),
        phrase("xq", "か", 98),
        phrase("xq", "카", 99),
    ];
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.quick_phrase_frequency = true;
        options.quick_phrase_table = table.clone();
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            ..Default::default()
        };
    });

    type_text(&mut session, "ni");
    assert!(!words(&session).iter().any(|row| row == "か"));
    type_text(&mut session, "hao");
    assert_eq!(&words(&session)[5..8], ["☆", "か", "카"]);
    assert_eq!(session.select(6).commit.as_deref(), Some("か"));
    assert_eq!(
        crate::user_dictionary::ranking::quick_phrase_slot(session.input.journal_path(), "nihao"),
        None,
    );
    type_text(&mut session, "xq");
    let rows = words(&session);
    assert_eq!(&rows[rows.len() - 2..], ["か", "카"]);
    session.command(Command::Cancel);

    assert!(session.character(b'K', true).handled);
    type_text(&mut session, "nihao");
    assert_eq!(words(&session), ["合成短语", "か", "카", "☆"]);

    let mut disabled = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.local_modes.quick_phrase = false;
        options.quick_phrase_table = table;
    });
    type_text(&mut disabled, "nihao");
    assert!(!words(&disabled).iter().any(|row| row == "か"));
}

/// 「快捷短语放最前」只挪没有指定位置的短语组；码表写了位置的行仍按名次摆放。
#[test]
fn quick_phrase_first_keeps_imported_positions() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',200),('ni''hao','nh','拟好',100),\
('ni''hao','nh','逆好',90),('ni''hao','nh','泥号',80),('ni''hao','nh','溺号',70),\
('ni''hao','nh','腻号',60);",
    );
    let phrase = |key: &str, text: &str, position| crate::types::QuickPhraseEntry {
        key: key.into(),
        text: text.into(),
        position,
    };
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.quick_phrase_first = true;
        options.quick_phrase_table = vec![
            phrase("nihao", "合成短语", None),
            phrase("nihao", "か", Some(7)),
            phrase("nihao", "☆", Some(6)),
        ];
    });

    type_text(&mut session, "nihao");
    let rows = words(&session);
    assert_eq!(rows[0], "合成短语", "{rows:?}");
    assert_eq!(&rows[5..7], ["☆", "か"], "{rows:?}");
}

/// 设置页的「快捷短语」开关同时管两种入口：关掉后普通候选里也不出现短语。
#[test]
fn the_quick_phrase_switch_also_keeps_phrases_out_of_regular_candidates() {
    let fixture = Fixture::new(
        "CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('dh','电话',20);",
    );
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.local_modes.quick_phrase = false;
    });
    type_text(&mut session, "dh");
    assert!(!words(&session).contains(&"电话".to_owned()));
}

/// `quick_phrase_frequency` 开着（`mixed_input.quick_phrase_frequency`，Windows `utility.quick_phrase_frequency`）：选中组内快捷短语让整组按调频规则前移，越过它选普通候选让整组后退一格。
#[test]
fn quick_phrase_frequency_moves_the_group_on_selection() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '你好', 200);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '拟好', 100);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '逆好', 90);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '泥号', 80);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '溺号', 70);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '腻号', 60);\
CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('nihao','号码一',10);\
INSERT INTO quick_parases VALUES('nihao','号码二',20);",
    );
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.quick_phrase_frequency = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
        options.first_page_rows = 10;
        options.personal_context = false;
    });
    let group_at = |session: &Session| {
        session
            .snapshot()
            .candidates
            .iter()
            .position(|item| item.word == "号码一")
            .expect("quick phrase group")
    };
    type_text(&mut session, "nihao");
    let before = group_at(&session);
    assert_eq!(
        before, 7,
        "普通候选不满一页，整组接在它们之后（组内按权重排序）"
    );

    // 选中组内一条：整组按调频规则前移（Promote 把组的位置拉到第四格），选中的这条升到同码最高权重、排到组首。
    assert_eq!(session.select(before).commit.as_deref(), Some("号码一"));
    type_text(&mut session, "nihao");
    let promoted = group_at(&session);
    assert_eq!(promoted, 4, "整组前移后落在第五格");
    assert_eq!(
        words(&session)[promoted..promoted + 2],
        ["号码一", "号码二"],
        "整组一起挪"
    );

    // 越过整组选排在后面的普通候选：整组后退一格。
    session.select(7);
    type_text(&mut session, "nihao");
    assert_eq!(group_at(&session), 5, "越过组选普通候选后整组后退一格");

    // 再越过一次：组退到末尾，再往后没有普通候选可越。
    session.select(7);
    type_text(&mut session, "nihao");
    assert_eq!(group_at(&session), 6, "整组退到末尾");
    assert_eq!(words(&session)[6..], ["号码一", "号码二"]);
}

/// `quick_phrase_frequency` 关着时，整组固定在普通候选末尾：选中短语、越过它选普通候选，位置都不变。
#[test]
fn the_group_stays_at_the_end_when_quick_phrase_frequency_is_off() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '你好', 200);\
INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '拟好', 100);\
CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('nihao','号码一',10);",
    );
    let mut session = fixture.session_with(|options| {
        options.quick_phrase_candidates = true;
        options.quick_phrase_frequency = false;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
        options.personal_context = false;
    });
    let group_at = |session: &Session| {
        session
            .snapshot()
            .candidates
            .iter()
            .position(|item| item.word == "号码一")
            .expect("quick phrase group")
    };
    type_text(&mut session, "nihao");
    let position = group_at(&session);
    assert_eq!(session.select(position).commit.as_deref(), Some("号码一"));
    type_text(&mut session, "nihao");
    assert_eq!(group_at(&session), position, "关掉调频后选中短语不挪组");
    let last = session.snapshot().candidates.len() - 1;
    session.select(last);
    type_text(&mut session, "nihao");
    assert_eq!(group_at(&session), position, "关掉调频后越过组不挪组");
}

/// #9702：普通候选有一页以上时，没有学习记录的快捷短语落在首页最后一格，而不是排到 83 个普通候选之后（每页 6 个时在第 14 页）。首选仍是普通候选，每页 5、6、9 个都一样；调频关着时也是这个默认位置。
#[test]
fn an_unlearned_quick_phrase_takes_the_last_slot_of_the_first_page() {
    let fixture = zan_fixture(83, &["「」"]);
    for frequency in [
        FrequencyAdjustmentMode::Promote,
        FrequencyAdjustmentMode::Disabled,
    ] {
        for page in [5, 6, 9] {
            let mut session = zan_session(&fixture, page, frequency);
            type_text(&mut session, "zj");
            let words = words(&session);
            assert_eq!(words.len(), 84, "{frequency:?} {page}: {words:?}");
            assert_eq!(
                quick_phrase_group_at(&session),
                page - 1,
                "{frequency:?} 每页 {page} 个"
            );
            assert_eq!(words[page - 1], "「」");
            assert_eq!(words[0], "一", "首选仍是普通候选");
            // 被挤下去的普通候选接在短语后面，相对顺序不变。
            let ordinary: Vec<&String> = words.iter().filter(|word| *word != "「」").collect();
            assert_eq!(ordinary.len(), 83);
            assert!(ordinary.iter().enumerate().all(|(index, word)| **word
                == char::from_u32(0x4E00 + index as u32).unwrap().to_string()));
        }
    }
}

/// 默认落位之后，学习规则照旧：选中短语整组前移（Promote 从首页末格拉到第 4 个普通候选之后，再选一次到第 3 个之后）；越过整组选后面的普通候选，整组最多退回首页末位，不会再退到首页之外。
#[test]
fn learning_still_moves_the_quick_phrase_group_from_its_default_slot() {
    let fixture = zan_fixture(83, &["「」"]);
    let mut session = zan_session(&fixture, 6, FrequencyAdjustmentMode::Promote);
    type_text(&mut session, "zj");
    assert_eq!(quick_phrase_group_at(&session), 5);

    assert_eq!(session.select(5).commit.as_deref(), Some("「」"));
    type_text(&mut session, "zj");
    assert_eq!(quick_phrase_group_at(&session), 4, "选中一次前移一格");
    assert_eq!(session.select(4).commit.as_deref(), Some("「」"));
    type_text(&mut session, "zj");
    assert_eq!(quick_phrase_group_at(&session), 3, "再选一次继续前移");

    // 越过整组选后面的普通候选：在首页末位时不再后退；前移过一格的组退回首页末位就停。
    let fixture = zan_fixture(83, &["「」"]);
    let mut session = zan_session(&fixture, 6, FrequencyAdjustmentMode::Promote);
    type_text(&mut session, "zj");
    session.select(20);
    type_text(&mut session, "zj");
    assert_eq!(quick_phrase_group_at(&session), 5, "默认位置已是首页末位");
    assert_eq!(session.select(5).commit.as_deref(), Some("「」"));
    type_text(&mut session, "zj");
    assert_eq!(quick_phrase_group_at(&session), 4);
    for _ in 0..2 {
        session.select(20);
        type_text(&mut session, "zj");
        assert_eq!(quick_phrase_group_at(&session), 5, "最多退回首页末位");
    }
}

/// 同码有多条短语：组内顺序不变、整组连在一起，首页最多让出一半（向下取整）的格子给它们，普通候选的前一半（向上取整）留在首页；放不下的接在下一页开头。每页只有 1 个时首页不让格子，整组紧跟首选。
#[test]
fn several_quick_phrases_share_the_tail_of_the_first_page() {
    let phrases = ["甲短语", "乙短语", "丙短语", "丁短语", "戊短语"];
    // (每页候选数, 短语条数, 组的起点)
    for (page, count, start) in [
        (6, 3, 3),
        (5, 3, 3),
        (9, 3, 6),
        (9, 5, 5),
        (6, 2, 4),
        (2, 3, 1),
        (1, 1, 1),
    ] {
        let fixture = zan_fixture(83, &phrases[..count]);
        let mut session = zan_session(&fixture, page, FrequencyAdjustmentMode::Disabled);
        type_text(&mut session, "zj");
        let words = words(&session);
        assert_eq!(
            words[start..start + count],
            phrases[..count],
            "每页 {page} 个、{count} 条短语: {words:?}"
        );
        assert_eq!(words[0], "一");
    }
}

/// 普通候选不满一页时短语照旧接在普通候选之后，不把任何普通候选挤到下一页。
#[test]
fn quick_phrases_follow_fewer_than_a_page_of_candidates() {
    let phrases = ["甲短语", "乙短语", "丙短语"];
    for (ordinary, count) in [(3, 1), (3, 3), (5, 3), (0, 1)] {
        let fixture = zan_fixture(ordinary, &phrases[..count]);
        let mut session = zan_session(&fixture, 6, FrequencyAdjustmentMode::Promote);
        type_text(&mut session, "zj");
        let words = words(&session);
        let start = words.len() - count;
        assert_eq!(
            words[start..],
            phrases[..count],
            "{ordinary} 个普通候选: {words:?}"
        );
        assert_eq!(quick_phrase_group_at(&session), start);
    }
}

/// K 模式只列快捷短语，不经过混输落位，每页候选数也不改变它的顺序。
#[test]
fn quick_phrase_mode_is_unaffected_by_the_first_page_default() {
    let fixture = zan_fixture(83, &["甲短语", "乙短语", "丙短语"]);
    for page in [1, 5, 6, 9] {
        let mut session = zan_session(&fixture, page, FrequencyAdjustmentMode::Promote);
        assert!(session.character(b'K', true).handled);
        type_text(&mut session, "zj");
        assert_eq!(
            words(&session),
            ["甲短语", "乙短语", "丙短语"],
            "每页 {page} 个"
        );
    }
}

// 顿号开关不能抢占词首的命令模式；组字和裸前缀提交仍按相同的标点表出字。
#[test]
fn enumeration_comma_respects_command_prefix_and_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.local_modes.command = true;
        options.punctuation_marks.enumeration_comma_slash = true;
    });
    session.character(b'/', false);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Command);
    assert_eq!(session.punctuation(b',').commit.as_deref(), Some("、，"));
    type_text(&mut session, "nihao");
    assert_eq!(session.punctuation(b'/').commit.as_deref(), Some("你好、"));
    let mut disabled = fixture.session_with(|options| {
        options.local_modes.command = false;
        options.punctuation_marks.enumeration_comma_slash = true;
    });
    assert_eq!(disabled.punctuation(b'/').commit.as_deref(), Some("、"));
}
