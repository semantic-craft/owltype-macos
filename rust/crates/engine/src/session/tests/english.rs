use super::*;

#[test]
fn capital_literal_manual_delimiters_are_consumed_without_becoming_commit_text() {
    for (scheme, input, expected) in [
        (SchemeType::Quanpin, "F'ni'hao", "F你好"),
        (SchemeType::Shuangpin, "F'ni'hc", "F你好"),
        (SchemeType::Quanpin, "ni'hao'F", "你好F"),
        (SchemeType::Shuangpin, "ni'hc'F", "你好F"),
    ] {
        let fixture = Fixture::new(QUANPIN_FIXTURE);
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
        });
        assert!(session.character(input.as_bytes()[0], true).handled);
        type_text(&mut session, &input[1..]);
        assert_eq!(words(&session)[0], expected);
        assert_eq!(session.select(0).commit.as_deref(), Some(expected));
        assert!(session.snapshot().editing_text.is_empty());
    }
}

#[test]
fn capital_literal_deletion_reenables_lowercase_conversion() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.helpcode = false);
    assert!(session.character(b'F', true).handled);
    type_text(&mut session, "nihao");
    session.set_caret(Some(1));
    assert!(session.command(Command::Backspace).handled);
    session.set_caret(None);
    assert_eq!(session.snapshot().editing_text, "nihao");
    assert_eq!(words(&session)[0], "你好");
    assert!(session.online_query().is_some());
}

#[test]
fn capital_literal_english_word_wins_over_chinese_and_keeps_completion() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('python','python',100),('pythonic','pythonic',90);",
    );
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
            options.english.mixed_candidates = true;
        });
        assert!(session.character(b'P', true).handled);
        type_text(&mut session, "ython");
        assert_eq!(words(&session)[0], "Python");
        assert_eq!(
            words(&session)
                .iter()
                .filter(|word| *word == "Python")
                .count(),
            1
        );
        assert!(words(&session).contains(&"Pythonic".to_owned()));
        assert_eq!(session.select(0).commit.as_deref(), Some("Python"));
    }
}

#[test]
fn mixed_master_switch_keeps_capital_literal_without_dictionary_completions() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('python','python',100),('pythonic','pythonic',90);",
    );
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
            options.mixed_candidates = false;
            options.english.mixed_candidates = true;
        });
        assert!(session.character(b'P', true).handled);
        type_text(&mut session, "ython");
        assert!(!session
            .snapshot()
            .candidates
            .iter()
            .any(|row| row.source == CandidateSource::EnglishDictionary));
        assert!(!words(&session).contains(&"Pythonic".to_owned()));
        let index = index_of(&session, "Python");
        assert_eq!(session.select(index).commit.as_deref(), Some("Python"));
    }
}

#[test]
fn mixed_english_completion_and_commit_keep_typed_case_without_changing_lookup_key() {
    let fixture = Fixture::new(HELLO_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('observable','observable',100),('openai','OpenAI',90);",
    );
    for (input, expected, key) in [
        ("O", "Observable", "observable"),
        ("Ob", "Observable", "observable"),
        ("OBS", "OBSERVABLE", "observable"),
        ("oBs", "oBservable", "observable"),
        ("open", "OpenAI", "openai"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.english.mixed_candidates = true;
            options.english.minimum_prefix = 1;
            options.helpcode = false;
        });
        assert!(session.character(input.as_bytes()[0], true).handled);
        type_text(&mut session, &input[1..]);
        let snapshot = session.snapshot();
        let index = snapshot
            .candidates
            .iter()
            .position(|item| {
                item.source == CandidateSource::EnglishDictionary && item.word == expected
            })
            .unwrap_or_else(|| panic!("英文补全未保留 {input:?} 的大小写：{:?}", words(&session)));
        assert_eq!(snapshot.candidates[index].pinyin, key);
        assert_eq!(snapshot.preedit, input);
        assert_eq!(session.select(index).commit.as_deref(), Some(expected));
    }
}

/// 英文领先时紧跟着的第二行才是拼音的首选，选它仍是默认选择：不调词频，不写日志。
#[test]
fn picking_the_chinese_row_behind_a_leading_english_word_is_the_default_pick() {
    let fixture = Fixture::new(HELLO_FIXTURE)
        .with_english("INSERT INTO english_words VALUES('hello','hello',100);");
    let mut session = fixture.session_with(|options| {
        options.english.mixed_candidates = true;
        options.personal_context = false;
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    type_text(&mut session, "hello");
    assert_eq!(
        candidate_sources(&session)[0],
        CandidateSource::EnglishDictionary
    );
    let index = session.input.ranking_index(1).unwrap();
    assert_eq!(index, 1);
    assert!(session.input.ranking_list()[1].source.is_dictionary());

    let (learned, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.input.learn_candidate(index));

    assert_eq!(learned, None);
    assert_eq!(allocations, 0, "默认选择走了调词频：{allocations} 次分配");
    assert!(!fixture.journal().exists());
}

#[test]
fn repeated_dedicated_english_preserves_english_t9_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    session.set_nine_key_enabled(true);
    session.set_dedicated_english(true);
    type_text(&mut session, "435");
    let before = session.snapshot();
    assert!(session.grid_composing());
    assert!(!before.candidates.is_empty());

    session.set_dedicated_english(true);

    assert_eq!(session.snapshot(), before);
    assert_eq!(
        session.select(0).commit,
        Some(before.candidates[0].word.to_string())
    );

    type_text(&mut session, "435");
    session.set_dedicated_english(false);
    assert!(!session.grid_composing());
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "64");
    session.set_dedicated_english(true);
    assert!(!session.grid_composing());
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn selecting_a_temporary_english_candidate_does_not_clone_full_ranking_rows() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    });
    assert!(session.character(b'Y', true).handled);
    type_text(&mut session, "he");
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Generated
    );
    assert_eq!(
        session.snapshot().candidates[2].source,
        CandidateSource::EnglishDictionary
    );

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(2));

    assert_eq!(result.commit.as_deref(), Some("Help"));
    assert!(result.diagnostic.is_none(), "{result:?}");
    assert!(session.snapshot().preedit.is_empty());
    let english = fixture.path().join(assets::ENGLISH_DICTIONARY);
    assert!(
        count(
            &english,
            "SELECT weight FROM english_words WHERE word='help' AND display='Help'"
        ) > 90
    );
    assert!(
        allocations <= 67,
        "temporary English frequency selection allocations: {allocations}"
    );
}

#[test]
fn rejected_capital_after_bare_shortcut_keeps_both_letters_composing() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for (entry, continuation) in [
            (b'U', b'V'),
            (b'U', b'I'),
            (b'T', b'A'),
            (b'K', b'A'),
            (b'V', b'Z'),
        ] {
            let mut session = fixture.session_with(|options| {
                options.scheme = scheme;
                options.local_modes.expression = true;
            });
            assert!(session.character(entry, true).handled);
            assert_ne!(session.snapshot().local_mode, LocalInputMode::None);
            let result = session.character(continuation, true);
            assert!(
                result.handled,
                "{scheme:?}: {}{}",
                entry as char, continuation as char
            );
            assert!(result.commit.is_none());
            let expected = String::from_utf8(vec![entry, continuation]).unwrap();
            let snapshot = session.snapshot();
            assert_eq!(snapshot.local_mode, LocalInputMode::None);
            assert_eq!(snapshot.preedit, expected);
            assert_eq!(
                session.command(Command::CommitRaw).commit.as_deref(),
                Some(expected.as_str())
            );
        }
    }
}

/// #10123：大写字母入口后只打了字母，模式不收的字母（小写或大写）把整串转回普通组字，驼峰英文不会在中途上屏。
#[test]
fn rejected_letter_after_letter_only_shortcut_keeps_the_whole_word_composing() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for text in [
            "TextBlock",
            "TxB",
            "TbU",
            "UbU",
            "TuU",
            "Uu",
            "Ui",
            "Uq",
            "Uw",
            "Uo",
            "Ur",
            "Uy",
            "Ut",
            "Up",
            "KabA",
            "Trq",
        ] {
            let mut session = fixture.session_with(|options| options.scheme = scheme);
            for byte in text.bytes() {
                let result = session.character(byte, byte.is_ascii_uppercase());
                assert!(
                    result.handled && result.commit.is_none(),
                    "{scheme:?} {text}: {} gave {result:?}",
                    byte as char
                );
            }
            let snapshot = session.snapshot();
            // `Trq` 全是日期时间模式收的小写，留在模式里；其余都在第一个被拒字母处转回普通组字。
            let expected_mode = if text == "Trq" {
                LocalInputMode::DateTime
            } else {
                LocalInputMode::None
            };
            assert_eq!(snapshot.local_mode, expected_mode, "{scheme:?} {text}");
            assert_eq!(snapshot.editing_text, text, "{scheme:?} {text}");
            assert_eq!(
                session.command(Command::CommitRaw).commit.as_deref(),
                Some(text),
                "{scheme:?} {text}"
            );
        }

        // 转回后退格只删最后一个字母，仍是普通组字，不回到模式。
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        assert!(session.character(b'U', true).handled);
        assert!(session.character(b'i', false).handled);
        assert!(session.command(Command::Backspace).handled);
        let snapshot = session.snapshot();
        assert_eq!(snapshot.local_mode, LocalInputMode::None);
        assert_eq!(snapshot.editing_text, "U");

        // 十六进制字母仍是 Unicode 码位。
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        assert!(session.character(b'U', true).handled);
        for byte in *b"ae" {
            assert!(session.character(byte, false).handled);
        }
        assert_eq!(session.snapshot().local_mode, LocalInputMode::Unicode);
        assert_eq!(session.snapshot().editing_text, "Uae");
    }
}

#[test]
fn shift_letter_entry_switch_off_types_every_capital() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.local_modes.shift_letter_entry = false;
        options.local_modes.expression = true;
        options.local_modes.command = true;
        options.local_modes.chaizi = true;
    });
    // 总开关关掉：每个入口字母都交还宿主打出大写，不进模式，也不留组字。
    for letter in *b"UTKEMJYRVC" {
        let result = session.character(letter, true);
        assert!(!result.handled, "{}", letter as char);
        assert_eq!(session.input.local_mode, LocalInputMode::None);
        assert!(!session.input.has_composition());
    }
    // 各模式自己的开关没被改动；`/` 不是 Shift+字母，照常打开指令模式。
    assert!(session.input.local_mode_options.date_time);
    assert!(session.character(b'/', false).handled);
    assert_eq!(session.input.local_mode, LocalInputMode::Command);

    // 对照：总开关开着时同一个键进入日期时间模式。
    let mut session = fixture.session();
    assert!(session.character(b'T', true).handled);
    assert_eq!(session.input.local_mode, LocalInputMode::DateTime);
}

#[test]
fn dedicated_english_offers_the_typed_word_when_unknown() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    session.set_dedicated_english(true);
    // Every non-letter is swallowed, even with nothing composed.
    assert!(session.character(b'1', false).handled);
    type_text(&mut session, "HE");
    assert_eq!(words(&session)[..2], ["HE".to_owned(), "Hello".to_owned()]);
    session.command(Command::Cancel);
    type_text(&mut session, "Codex");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates.len(), 1);
    assert_eq!(snapshot.candidates[0].word, "Codex");
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Generated);
    let result = session.command(Command::CommitRaw);
    assert_eq!(result.commit.as_deref(), Some("Codex"));
    assert!(result.diagnostic.is_none(), "{result:?}");
    assert!(session.snapshot().dedicated_english);
}

#[test]
fn dedicated_english_refresh_reuses_candidate_row_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut old_style = fixture.session();
    old_style.set_dedicated_english(true);
    type_text(&mut old_style, "HE");
    let (_, old_allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let prefix =
            crate::ime::queries::lowercase_prefix(&old_style.input.dedicated_english_preedit);
        let mut candidates = old_style
            .input
            .queries
            .english_dictionary()
            .query_prefix(&prefix, crate::ime::queries::MODE_ENGLISH_LIMIT);
        old_style.input.apply_candidate_positions(&mut candidates);
        old_style.input.dedicated_english_candidates = candidates;
    });

    let mut session = fixture.session();
    session.set_dedicated_english(true);
    type_text(&mut session, "HE");
    assert!(session.input.dedicated_english_candidates.len() >= 2);
    let pointer = session.input.dedicated_english_candidates.as_ptr();
    let capacity = session.input.dedicated_english_candidates.capacity();
    let words = crate::ime::personal_rerank::allocations::unshared_rows(
        &session.input.dedicated_english_candidates,
    );

    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.update_dedicated_english_candidates();
    });

    assert_eq!(session.input.dedicated_english_candidates, words);
    assert_eq!(session.input.dedicated_english_candidates.as_ptr(), pointer);
    assert_eq!(
        session.input.dedicated_english_candidates.capacity(),
        capacity
    );
    assert!(
        allocations < old_allocations,
        "专用英文热刷新分配 {allocations} 次，旧路径为 {old_allocations} 次"
    );
}

#[test]
fn dedicated_english_writes_ascii_punctuation_unless_locked_to_chinese() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session();
    session.set_dedicated_english(true);
    // 组字中：结束组字，接半角句号，不是「。」。
    type_text(&mut session, "HE");
    let period = session.punctuation(b'.');
    assert!(period.handled);
    let commit = period.commit.unwrap_or_default();
    assert!(commit.ends_with('.') && !commit.contains('。'), "{commit}");
    assert!(!session.input.has_composition());
    // 空闲：交还宿主，由宿主插入按键本身。
    let idle = session.punctuation(b'.');
    assert!(!idle.handled && idle.commit.is_none(), "{idle:?}");
    assert!(!session.punctuation(b',').handled);

    // 「始终使用中文标点」（lock 1）在英文模式下也给中文标点。
    session.set_punctuation_lock(1).unwrap();
    assert_eq!(session.punctuation(b'.').commit.as_deref(), Some("。"));
    // 「始终使用英文标点」（lock 2）同样是半角。
    session.set_punctuation_lock(2).unwrap();
    assert!(!session.punctuation(b'.').handled);

    // 中文模式不受影响：默认跟随中英文状态时仍是中文标点。
    session.set_punctuation_lock(0).unwrap();
    session.set_dedicated_english(false);
    assert_eq!(session.punctuation(b'.').commit.as_deref(), Some("。"));
}

#[test]
fn a_letter_closes_the_hanja_list_and_keeps_composing() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    open_hanja(&mut session, "rk");
    let typed = session.character(b'r', false);
    assert!(typed.handled && typed.commit.is_none());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "각");
    assert!(snapshot.candidates.is_empty());
    // A letter that starts the next syllable commits the Hangul, never a Hanja.
    open_hanja(&mut session, "");
    assert_eq!(words(&session)[0], "各");
    let next = session.character(b'k', false);
    assert_eq!(next.commit.as_deref(), Some("가"));
    assert_eq!(session.snapshot().preedit, "가");
    assert!(session.snapshot().candidates.is_empty());
}

#[test]
fn typing_or_escaping_leaves_the_sentence_and_keeps_the_letters() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = conversion_session(&fixture);
    session.command(Command::ConversionLeft);
    session.command(Command::ConversionLeft);
    session.select(index_of(&session, "北京"));

    // Esc 和退格回到拼音，组字和原来的候选都在，钉住的段丢掉。
    assert!(session.command(Command::Cancel).handled);
    let snapshot = session.snapshot();
    assert!(snapshot.conversion.is_empty());
    assert_eq!(snapshot.conversion_focus, (0, 0));
    assert_eq!(snapshot.editing_text, "woqubeijing");
    assert_eq!(words(&session)[0], "我去背景");
    session.command(Command::ConversionLeft);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "woqubeijing");
    assert!(session.snapshot().conversion.is_empty());

    // 数字和空格不是组字的键：交回去由选择处理，不退出改字。
    session.command(Command::ConversionLeft);
    assert!(!session.character(b'1', false).handled);
    assert!(!session.character(b' ', false).handled);
    assert_eq!(session.snapshot().conversion, "我去背景");
    // 字母退出改字，接在拼音末尾。
    assert!(session.character(b'a', false).handled);
    assert!(session.snapshot().conversion.is_empty());
    assert_eq!(session.snapshot().editing_text, "woqubeijinga");
    session.command(Command::Backspace);

    // 字母光标命令（Ctrl+左右）退出改字后照常移字母光标。
    session.command(Command::ConversionLeft);
    assert!(session.command(Command::MoveLeft).handled);
    assert!(session.snapshot().conversion.is_empty());
    assert_eq!(session.snapshot().caret_position, 10);
}

/// 契约第 7 版的按键保留英文（#11890）：空闲时集合里的键交回宿主按 ASCII 输出，组字中先上屏组字再跟这个 ASCII 键；其余键照旧出中文标点。日文表不看这个集合。
#[test]
fn preserved_english_keys_stay_ascii_in_chinese_punctuation() {
    let preserved = crate::punctuation::PunctuationMarks {
        preserve_english: crate::punctuation::PreservedEnglish::from_keys(*b"`\\(\"<,"),
        ..crate::punctuation::PunctuationMarks::default()
    };
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.punctuation_marks = preserved);
    for key in *b"`\\(\"<" {
        let idle = session.punctuation(key);
        assert!(
            !idle.handled && idle.commit.is_none(),
            "key {}",
            key as char
        );
    }
    assert_eq!(session.punctuation(b')').commit.as_deref(), Some("）"));
    assert_eq!(session.punctuation(b'\'').commit.as_deref(), Some("‘"));
    assert_eq!(session.punctuation(b'>').commit.as_deref(), Some("》"));
    type_text(&mut session, "nihao");
    let composed = session.punctuation(b'`');
    assert!(composed.handled);
    assert_eq!(composed.commit.as_deref(), Some("你好`"));
    assert!(!session.input.has_composition());

    // 日语方案的 `,` `(` 仍走日文表。
    let mut japanese = fixture.session_with(|options| {
        options.punctuation_marks = preserved;
        options.scheme = SchemeType::JapaneseRomaji;
    });
    assert_eq!(japanese.punctuation(b',').commit.as_deref(), Some("、"));
    assert_eq!(japanese.punctuation(b'(').commit.as_deref(), Some("（"));
    assert_eq!(japanese.punctuation(b'\\').commit.as_deref(), Some("、"));
}

/// #7616：已经透传给宿主的大写串不会中途进入快捷模式；未启用的 Shift 入口则在同一拼音组字里继续。
#[test]
fn only_the_first_letter_of_an_uppercase_run_opens_a_shortcut() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.enabled_schemes = SchemeSet::of(&[
            SchemeType::Quanpin,
            SchemeType::Shuangpin,
            SchemeType::JapaneseRomaji,
        ]);
        options.local_modes.temporary_japanese = true;
        // 关闭颜文字后，Shift+M 应进入普通拼音组字。
        options.local_modes.kaomoji = false;
    });

    assert!(session.character(b'M', true).handled);
    assert!(session.character(b'R', true).handled);
    assert!(session.character(b'E', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("MRE")
    );

    // 非 Shift 大写先透传，后续入口键继续交给宿主。
    assert!(!session.character(b'M', false).handled);
    // 临时日文的 `R` 和表情的 `E` 都是入口键，但都在 `M` 之后，所以照常当大写字母交给宿主。
    assert!(!session.character(b'R', true).handled);
    assert!(!session.character(b'E', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    // 换应用、失焦、上屏这类边界之后这一串结束，入口键照旧进模式。
    session.reset_context();
    assert!(session.character(b'R', true).handled);
    assert_eq!(
        session.snapshot().local_mode,
        LocalInputMode::TemporaryJapanese
    );
    assert!(session.command(Command::Cancel).handled);

    // 命令同样结束这一串：回车之后的第一枚字母重新算第一枚。
    assert!(!session.character(b'M', false).handled);
    assert!(!session.command(Command::CommitRaw).handled);
    assert!(session.character(b'E', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Emoji);
}

/// #7616：本地模式里回车上屏的是屏幕上的预编辑原文，入口字母算在内；只有入口字母时就是它自己。以前两个临时模式回车会把入口字母当标记丢掉，空输入时什么都不上屏。
#[test]
fn enter_commits_the_local_preedit_with_its_entry_letter() {
    let enters = |letter: u8, typed: &str| {
        let fixture = Fixture::new(QUANPIN_FIXTURE);
        let mut session = fixture.session_with(|options| {
            options.enabled_schemes = SchemeSet::of(&[
                SchemeType::Quanpin,
                SchemeType::Shuangpin,
                SchemeType::JapaneseRomaji,
            ]);
            options.local_modes.chaizi = true;
        });
        assert!(session.character(letter, true).handled);
        type_text(&mut session, typed);
        session.command(Command::CommitRaw).commit
    };

    assert_eq!(enters(b'R', "").as_deref(), Some("R"));
    assert_eq!(enters(b'R', "ka").as_deref(), Some("Rka"));
    assert_eq!(enters(b'Y', "").as_deref(), Some("Y"));
    assert_eq!(enters(b'Y', "he").as_deref(), Some("Yhe"));
    // 其它本地模式本来就是原样上屏含入口字母，这条规则没有改变它们。
    assert_eq!(enters(b'T', "rq").as_deref(), Some("Trq"));
    assert_eq!(enters(b'C', "ab").as_deref(), Some("Cab"));
}

/// #7616：宿主结束组字那条路（`Action::Finish`、失焦结束、macOS 的 `Cmd+A` 走 `MSIME_FINISH_COMPOSITION`）也要结束大写串。它调用 `InputSession::finish`，不经过 `handle_command`；runtime 的字面标点路由（`Action::PunctuationAscii`，runtime.rs:2226 与 2416）同样调 `Session::finish`，所以这里直接覆盖这个入口。
#[test]
fn a_host_finish_ends_the_uppercase_run() {
    let setup = || {
        let fixture = Fixture::new(QUANPIN_FIXTURE);
        fixture.session_with(|options| {
            options.enabled_schemes = SchemeSet::of(&[
                SchemeType::Quanpin,
                SchemeType::Shuangpin,
                SchemeType::JapaneseRomaji,
            ]);
            // 非 Shift 大写交还宿主，用它建立一串已透传的大写。
            options.local_modes.kaomoji = false;
            options.local_modes.temporary_english = true;
        })
    };

    let mut session = setup();
    assert!(!session.character(b'M', false).handled);
    session.finish(0);
    assert!(session.character(b'Y', true).handled);
    assert_eq!(
        session.snapshot().local_mode,
        LocalInputMode::TemporaryEnglish
    );

    // 引擎侧的标点路由本来就结束这一串，一并钉住。
    let mut session = setup();
    assert!(!session.character(b'M', false).handled);
    session.punctuation(b'.');
    assert!(session.character(b'Y', true).handled);
    assert_eq!(
        session.snapshot().local_mode,
        LocalInputMode::TemporaryEnglish
    );
}
