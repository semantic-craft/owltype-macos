use super::*;

#[test]
fn next_word_prediction_clears_for_new_input_layout_mode_and_external_context() {
    let fixture = prediction_fixture();
    for action in 0..6 {
        let mut session = fixture.session_with(|options| options.next_word_prediction = true);
        type_text(&mut session, "chi");
        select_word(&mut session, "吃");
        match action {
            0 => {
                assert!(!session.character(b'1', false).handled);
            }
            1 => {
                session.character(b'n', false);
            }
            2 => session.set_key_grid(Some(KeyGrid::NineKey)),
            3 => session.set_dedicated_english(true),
            4 => session.reset_context(),
            _ => {
                session.punctuation(b',');
            }
        }
        assert!(!session.snapshot().prediction);
    }
}

#[test]
fn short_exact_mixed_english_keeps_chinese_first_and_commits_without_a_mode_switch() {
    // 权重取自 dict-v2.0.41 的 Google 计数：两到四个字母的输入能切成完整音节时，只有常见的英文坐首选之后的位置（`english::takes_priority_slot`）。
    let fixture = Fixture::new(HELLO_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('he','HE',842847219),('hello','Hello',32960381);",
    );
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.english.mixed_candidates = true;
            options.english.minimum_prefix = 5;
            options.helpcode = false;
        });
        for _ in 0..2 {
            type_text(&mut session, "he");
            assert_eq!(&words(&session)[..2], ["和", "HE"]);
            assert!(!words(&session).contains(&"Hello".to_owned()));
            assert_eq!(session.select(1).commit.as_deref(), Some("HE"));
            assert!(session.snapshot().preedit.is_empty());
        }
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.english.mixed_candidates = false;
            options.english.minimum_prefix = 5;
            options.helpcode = false;
        });
        type_text(&mut session, "he");
        assert!(!words(&session).contains(&"HE".to_owned()));
    }
}

#[test]
fn super_jianpin_lowercase_entry_and_unicode_hex_stay_available() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        session.character(b'J', true);
        type_text(&mut session, "nh");
        assert_eq!(session.snapshot().local_mode, LocalInputMode::SuperJianpin);
        assert!(words(&session).contains(&"你好".to_owned()));
        let at = words(&session)
            .iter()
            .position(|word| word == "你好")
            .unwrap();
        assert_eq!(session.select(at).commit.as_deref(), Some("你好"));

        session.character(b'U', true);
        session.character(b'F', true);
        assert_eq!(session.snapshot().local_mode, LocalInputMode::Unicode);
        type_text(&mut session, "F21");
        assert_eq!(session.snapshot().local_mode, LocalInputMode::Unicode);
        assert!(words(&session).contains(&"Ａ".to_owned()));
    }
}

#[test]
fn rejected_local_mode_characters_commit_raw_and_return_the_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, spelling, rejected) in [
        (b'U', "0041", b'I'),
        (b'U', "0041", b'g'),
        (b'T', "rq", b'1'),
        (b'K', "ab", b'1'),
        (b'E', "xiao", b'0'),
        (b'M', "xiao", b'0'),
        (b'J', "nh", b'0'),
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
        let raw = session.input.preedit();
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
fn direct_caret_keeps_zero_for_modes_without_an_entry_marker() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (typed, dedicated, expected) in [
        ("ni", false, "i"),
        ("ab", true, "b"),
        ("www.example", false, "ww.example"),
    ] {
        let mut session = fixture.session();
        session.set_dedicated_english(dedicated);
        type_text(&mut session, typed);
        let mode = session.snapshot().local_mode;
        session.set_caret(Some(0));
        assert_eq!(session.snapshot().caret_position, 0);

        let result = session.command(Command::DeleteForward);

        assert!(result.handled && result.commit.is_none());
        let snapshot = session.snapshot();
        assert_eq!(snapshot.editing_text, expected);
        assert_eq!(snapshot.caret_position, 0);
        assert_eq!(snapshot.local_mode, mode);
    }
}

#[test]
fn accepted_local_mode_characters_keep_spelling_until_enter() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, spelling) in [(b'U', "+4e2d"), (b'T', "rq"), (b'K', "ab")] {
        let mut session = fixture.session();
        assert!(session.character(entry, true).handled);
        for value in spelling.bytes() {
            let result = session.character(value, value.is_ascii_uppercase());
            assert!(result.handled);
            assert!(result.commit.is_none());
        }
        let raw = format!("{}{spelling}", entry as char);
        assert_eq!(session.snapshot().preedit, raw);
        assert_eq!(
            session.command(Command::CommitRaw).commit.as_deref(),
            Some(raw.as_str())
        );
    }
}

#[test]
fn a_full_local_mode_commits_its_text_instead_of_swallowing_the_next_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.local_modes.chaizi = true);
    session.character(b'C', true);
    let spelling = "a".repeat(crate::local::GENERATED_MODE_INPUT_LIMIT - 1);
    type_text(&mut session, &spelling);
    let result = session.character(b'b', false);
    assert!(!result.handled);
    assert_eq!(result.commit, Some(format!("C{spelling}")));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn temporary_local_modes_keep_their_composition_when_returning_a_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (entry, caret) in [(b'Y', None), (b'R', None), (b'Y', Some(1)), (b'R', Some(1))] {
        let mut session = fixture.session();
        assert!(session.character(entry, true).handled);
        type_text(&mut session, "ka");
        session.set_caret(caret);
        let before = session.snapshot();
        let result = session.character(b'0', false);
        assert!(!result.handled);
        assert!(result.commit.is_none());
        assert_eq!(session.input.preedit(), before.preedit);
        assert_eq!(session.snapshot().local_mode, before.local_mode);
        assert_eq!(session.snapshot().caret_position, before.caret_position);
    }
}

#[test]
fn disabled_local_modes_leave_the_key_to_pinyin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.local_modes.temporary_english = false;
        options.local_modes.unicode = false;
    });
    for &letter in b"YU" {
        assert!(session.character(letter, true).handled);
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert_eq!(session.snapshot().preedit, (letter as char).to_string());
        session.command(Command::Cancel);
    }
    assert!(session.character(b'K', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::QuickPhrase);
}

#[test]
fn chaizi_inserts_letters_and_separators_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |_| {});
    session.character(b'C', true);
    type_text(&mut session, "huohuo");
    session.command(Command::MoveHome);
    assert_eq!(session.snapshot().caret_position, 1);
    // 入口字母之后不能插 `'`。
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("Chuohuo"));
    assert!(session.snapshot().editing_text.is_empty());
    session.character(b'C', true);
    type_text(&mut session, "huohuo");
    session.command(Command::MoveHome);
    session.command(Command::MoveRight);
    session.command(Command::MoveRight);
    session.command(Command::MoveRight);
    assert!(session.character(b'\'', false).handled);
    assert_eq!(session.snapshot().editing_text, "Chuo'huo");
    // 紧挨着已有的 `'` 再插一个被吞掉。
    session.character(b'\'', false);
    assert_eq!(session.snapshot().editing_text, "Chuo'huo");
    session.command(Command::MoveEnd);
    type_text(&mut session, "huo");
    assert_eq!(session.snapshot().editing_text, "Chuo'huohuo");
    assert_eq!(words(&session)[0], "焱");
    // 插在中间的字母同样收下。
    session.command(Command::MoveHome);
    assert!(session.character(b'x', false).handled);
    assert_eq!(session.snapshot().editing_text, "Cxhuo'huohuo");
}

#[test]
fn chaizi_leaves_english_words_and_unmatched_input_as_typed() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |_| {});
    // `CPU`：有大写字母就不查表；`Chen`、`Cpan`：只打了一个部件，不补全。
    for (rest, typed) in [
        ("PU", "CPU"),
        ("hen", "Chen"),
        ("pan", "Cpan"),
        ("xyz", "Cxyz"),
    ] {
        session.character(b'C', true);
        type_text(&mut session, rest);
        assert_eq!(
            chaizi_rows(&session),
            [(typed.to_owned(), CandidateSource::Fallback)],
            "{typed}"
        );
        // 空格选中原样行，上屏的就是键入的原文。
        assert_eq!(session.select(0).commit.as_deref(), Some(typed));
        assert_eq!(session.input.local_mode, LocalInputMode::None);
    }
}

#[test]
fn chaizi_drops_rows_that_convert_to_the_same_traditional_form() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut plain = chaizi_session(&fixture, |_| {});
    plain.character(b'C', true);
    type_text(&mut plain, "yanyi");
    assert!(words(&plain).contains(&"議".to_owned()));
    let mut traditional =
        chaizi_session(&fixture, |options| options.chaizi_traditional_output = true);
    traditional.character(b'C', true);
    type_text(&mut traditional, "yanyi");
    let rows = words(&traditional);
    assert!(
        rows.contains(&"议".to_owned()) && !rows.contains(&"議".to_owned()),
        "{rows:?}"
    );
}

#[test]
fn chaizi_ignores_an_apostrophe_left_right_after_the_entry_letter() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |_| {});
    session.character(b'C', true);
    type_text(&mut session, "huo'huohuo");
    // 删掉 `'` 之前的部件，`'` 就紧挨着入口字母。
    session.command(Command::MoveHome);
    for _ in 0..3 {
        session.command(Command::MoveRight);
    }
    for _ in 0..3 {
        session.command(Command::Backspace);
    }
    assert_eq!(session.snapshot().editing_text, "C'huohuo");
    assert!(
        words(&session).contains(&"炎".to_owned()),
        "{:?}",
        words(&session)
    );
}

#[test]
fn english_online_edits_revocation_and_mode_changes_reject_old_answers() {
    for dedicated in [true, false] {
        let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
        let mut session = generated_modes_session(&fixture);
        session.set_english_online_candidates_enabled(true);
        if dedicated {
            session.set_dedicated_english(true);
        } else {
            session.character(b'Y', true);
        }
        type_text(&mut session, "accessability");
        let old = session.online_query().unwrap();
        assert!(session.apply_online_candidate(
            &old,
            "accessibility",
            CandidateSource::AiSuggestion
        ));
        session.character(b'x', false);
        assert!(!words(&session).contains(&"accessibility".to_owned()));
        session.command(Command::Backspace);
        assert!(!session.apply_online_candidate(
            &old,
            "accessibility",
            CandidateSource::AiSuggestion
        ));
        let current = session.online_query().unwrap();
        assert!(session.apply_online_candidate(
            &current,
            "accessibility",
            CandidateSource::AiSuggestion
        ));
        session.command(Command::MoveHome);
        session.command(Command::DeleteForward);
        assert!(!words(&session).contains(&"accessibility".to_owned()));
        assert!(!session.apply_online_candidate(
            &current,
            "accessibility",
            CandidateSource::AiSuggestion
        ));
        let current = session.online_query().unwrap();
        assert!(session.apply_online_candidate(
            &current,
            "accessible",
            CandidateSource::AiSuggestion
        ));
        session.set_english_online_candidates_enabled(false);
        assert!(session.online_query().is_none());
        assert!(!words(&session).contains(&"accessible".to_owned()));
        assert!(!session.apply_online_candidate(
            &current,
            "accessible",
            CandidateSource::AiSuggestion
        ));
        session.set_english_online_candidates_enabled(true);
        assert!(!session.apply_online_candidate(
            &current,
            "accessible",
            CandidateSource::AiSuggestion
        ));
        let current = session.online_query().unwrap();
        session.set_dedicated_english(!dedicated);
        assert!(!session.apply_online_candidate(
            &current,
            "accessible",
            CandidateSource::AiSuggestion
        ));
    }
}

#[test]
fn generated_modes_are_off_by_default() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(session.snapshot().spelling_symbols.is_empty());
    assert!(session.character(b'V', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert_eq!(session.snapshot().preedit, "V");
    session.command(Command::Cancel);
    assert!(!session.character(b'/', false).handled);
    assert!(!session.character(b'@', false).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    // `/` still has no Chinese mark and goes to the host as typed.
    assert!(!session.punctuation(b'/').handled);
}

#[test]
fn expression_mode_evaluates_what_follows_shift_v() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    assert!(session.character(b'V', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Expression);
    assert_eq!(snapshot.spelling_symbols, "0123456789+-*/.()%^#$&");
    assert_eq!(words(&session), ["V"]);
    // 数字之前的字母不能表示单位，入口和它一起转回普通组字（#10123），不提前上屏。
    let rejected = session.character(b'x', false);
    assert!(
        rejected.handled && rejected.commit.is_none(),
        "{rejected:?}"
    );
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.editing_text, "Vx");
    assert!(session.command(Command::Cancel).handled);

    session.character(b'V', true);
    assert!(session.character(b'1', false).handled);
    // An operator reported as punctuation extends the expression instead of finishing it.
    let plus = session.punctuation(b'+');
    assert!(plus.handled && plus.commit.is_none(), "{plus:?}");
    assert!(session.character(b'2', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "V1+2");
    assert_eq!(words(&session), ["3", "1+2=3", "叁元整"]);
    assert!(snapshot.candidate_annotations.iter().all(String::is_empty));
    assert!(session.online_query().is_none());

    let result = session.select(1);
    assert_eq!(result.commit.as_deref(), Some("1+2=3"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
}

#[test]
fn expression_mode_commits_finite_results_near_the_float_limit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    for (input, expected) in [
        ("(2^1023)*1.9999999999999998", "1.79769313486232e308"),
        ("(2^1023)*-1.9999999999999998", "-1.79769313486232e308"),
    ] {
        assert!(session.character(b'V', true).handled);
        type_text(&mut session, input);
        assert_eq!(
            words(&session),
            [expected.to_owned(), format!("{input}={expected}")]
        );
        assert_eq!(session.select(0).commit.as_deref(), Some(expected));
    }
}

#[test]
fn expression_mode_converts_units_after_a_number() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'V', true);
    // 单位字母之前的撇号不是分隔符，提交原文并退出。
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("V"));
    session.character(b'V', true);
    type_text(&mut session, "3jin");
    // A host that reports the apostrophe as punctuation still gets the separator.
    let apostrophe = session.punctuation(b'\'');
    assert!(
        apostrophe.handled && apostrophe.commit.is_none(),
        "{apostrophe:?}"
    );
    // 第二个撇号同样交还宿主；重新进入后继续验证正常单位转换。
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("V3jin'"));
    session.character(b'V', true);
    type_text(&mut session, "3jin'g");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "V3jin'g");
    assert_eq!(words(&session), ["1500克", "1500", "3斤=1500克"]);
    assert!(snapshot
        .candidates
        .iter()
        .all(|candidate| candidate.source == CandidateSource::Generated));
    assert!(session.online_query().is_none());
    assert_eq!(session.select(2).commit.as_deref(), Some("3斤=1500克"));

    // Input the unit table cannot read keeps the expression path and its raw fallback.
    session.character(b'V', true);
    type_text(&mut session, "3xyz");
    assert_eq!(words(&session), ["V3xyz"]);
}

#[test]
fn expression_mode_converts_signed_measurements() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    for (input, expected) in [
        ("-10cf", vec!["14℉", "14", "-10℃=14℉"]),
        ("+0.5kg'g", vec!["500克", "500", "+0.5千克=500克"]),
    ] {
        session.character(b'V', true);
        for byte in input.bytes() {
            let result = if matches!(byte, b'-' | b'+' | b'.' | b'\'') {
                session.punctuation(byte)
            } else {
                session.character(byte, false)
            };
            assert!(
                result.handled && result.commit.is_none(),
                "{input}: {result:?}"
            );
        }
        assert_eq!(session.snapshot().preedit, format!("V{input}"));
        assert_eq!(words(&session), expected);
        assert_eq!(
            session.select(2).commit.as_deref(),
            expected.get(2).copied()
        );
    }
}

#[test]
fn expression_mode_keeps_an_unfinished_input_as_raw_text_and_bounds_it() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'V', true);
    type_text(&mut session, "12*");
    assert_eq!(words(&session), ["V12*"]);
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Fallback
    );
    // The caret inserts spelling symbols too.
    session.command(Command::Cancel);
    session.character(b'V', true);
    type_text(&mut session, "12");
    session.set_caret(Some(2));
    assert!(session.character(b'+', false).handled);
    assert_eq!(session.snapshot().preedit, "V1+2");
    assert_eq!(words(&session)[0], "3");

    session.command(Command::Cancel);
    session.character(b'V', true);
    for _ in 1..crate::local::GENERATED_MODE_INPUT_LIMIT {
        assert!(session.character(b'9', false).handled);
    }
    let raw = session.snapshot().preedit;
    assert_eq!(raw.len(), crate::local::GENERATED_MODE_INPUT_LIMIT);
    let rejected = session.character(b'9', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some(raw.as_str()));
    assert!(session.snapshot().preedit.is_empty());
}

#[test]
fn expression_mode_inserts_unit_letters_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'V', true);
    type_text(&mut session, "3g");
    session.set_caret(Some(2));

    let result = session.character(b'k', false);

    assert!(result.handled, "{result:?}");
    assert!(result.commit.is_none(), "{result:?}");
    assert_eq!(session.snapshot().preedit, "V3kg");
    assert_eq!(session.snapshot().caret_position, 3);
    assert!(words(&session).contains(&"3000克".to_owned()));
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "V3g");
    assert_eq!(session.snapshot().caret_position, 2);
}

#[test]
fn expression_mode_inserts_a_unit_separator_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (text, caret, raw, expected) in [
        ("3jinkg", 5, "V3jin'kg", ["1.5千克", "1.5", "3斤=1.5千克"]),
        ("3kgjin", 4, "V3kg'jin", ["6斤", "6", "3千克=6斤"]),
        ("3gkg", 3, "V3g'kg", ["0.003千克", "0.003", "3克=0.003千克"]),
    ] {
        for punctuation in [false, true] {
            let mut session = generated_modes_session(&fixture);
            session.character(b'V', true);
            type_text(&mut session, text);
            session.set_caret(Some(caret));
            assert!(session.takes_local_separator());

            let result = if punctuation {
                session.punctuation(b'\'')
            } else {
                session.character(b'\'', false)
            };

            assert!(result.handled, "{result:?}");
            assert!(result.commit.is_none(), "{result:?}");
            assert_eq!(session.snapshot().preedit, raw);
            assert_eq!(session.snapshot().caret_position, caret + 1);
            assert_eq!(words(&session), expected);
            assert!(!session.takes_local_separator());
            assert_eq!(session.select(2).commit.as_deref(), Some(expected[2]));

            session.character(b'V', true);
            type_text(&mut session, &raw[1..]);
            session.set_caret(Some(caret + 1));
            let rejected = session.character(b'\'', false);
            assert!(!rejected.handled);
            assert_eq!(rejected.commit.as_deref(), Some(raw));
            assert!(session.snapshot().editing_text.is_empty());
        }
    }
}

#[test]
fn expression_mode_does_not_accept_a_unit_letter_before_the_number_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    for (text, caret) in [("3g", 1), ("-3g", 2)] {
        session.character(b'V', true);
        type_text(&mut session, text);
        session.set_caret(Some(caret));
        let before = session.snapshot();

        let result = session.character(b'k', false);

        assert!(!result.handled, "{result:?}");
        assert_eq!(result.commit.as_deref(), Some(before.preedit.as_str()));
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert!(session.snapshot().editing_text.is_empty());
        assert!(!session.takes_local_separator());
        session.command(Command::Cancel);
    }
}

#[test]
fn expression_mode_limits_unit_insertions_at_the_caret() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for value in *b"k'" {
        let mut session = generated_modes_session(&fixture);
        session.character(b'V', true);
        type_text(&mut session, "3g");
        while session.snapshot().preedit.len() < crate::local::GENERATED_MODE_INPUT_LIMIT {
            assert!(session.character(b'g', false).handled);
        }
        session.set_caret(Some(3));
        let before = session.snapshot();
        let result = session.character(value, false);
        assert!(!result.handled);
        assert_eq!(result.commit.as_deref(), Some(before.preedit.as_str()));
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert!(session.snapshot().editing_text.is_empty());
    }
}

#[test]
fn expression_mode_needs_a_pinyin_scheme_and_an_empty_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    type_text(&mut session, "ni");
    // With a composition an uppercase letter is a helpcode, not a mode entry.
    session.character(b'V', true);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    session.command(Command::Cancel);
    session.switch_scheme(SchemeType::Wubi).unwrap();
    assert!(!session.character(b'V', true).handled);
    assert!(session.character(b'/', false).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Command);
    session.command(Command::Cancel);
    assert!(session.character(b'@', false).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Mention);
    session.command(Command::Cancel);
    assert!(session.character(b'K', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::QuickPhrase);
}

#[test]
fn symbol_entries_follow_the_punctuation_mode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.set_chinese_punctuation_enabled(false);
    assert!(session.snapshot().spelling_symbols.is_empty());
    assert!(!session.character(b'/', false).handled);
    session.set_chinese_punctuation_enabled(true);
    session.set_punctuation_lock(2).unwrap();
    assert!(!session.character(b'@', false).handled);
    session.set_punctuation_lock(0).unwrap();
    assert!(session.character(b'@', false).handled);
    // Shift+V opens the expression mode whatever the punctuation mode is.
    session.command(Command::Cancel);
    session.set_chinese_punctuation_enabled(false);
    assert!(session.character(b'V', true).handled);
}

#[test]
fn at_lists_the_mention_list_and_letters_filter_it() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    assert!(session.character(b'@', false).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Mention);
    assert_eq!(words(&session), ["张三", "深圳市"]);
    // Rows are names, not spellings: no helpcode beside them.
    assert!(session
        .snapshot()
        .candidate_annotations
        .iter()
        .all(String::is_empty));
    type_text(&mut session, "szs");
    assert_eq!(words(&session), ["深圳市"]);
    assert_eq!(session.select(0).commit.as_deref(), Some("深圳市"));

    // The list can be replaced while the mode is open.
    session.character(b'@', false);
    session.set_mention_entries(&[crate::types::MentionEntry {
        phone: String::new(),
        text: "李四".to_owned(),
        key: "li'si".to_owned(),
    }]);
    assert_eq!(words(&session), ["李四"]);
    session.command(Command::Cancel);
    session.character(b'/', false);
    session.set_command_table(&[]);
    assert_eq!(
        words(&session),
        [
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
}

#[test]
fn mention_mode_offers_places_after_the_list_when_switched_on() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.character(b'@', false);
    type_text(&mut session, "chongqing");
    assert_eq!(words(&session), ["@chongqing"]);

    // Switching on while the mode is open refreshes the list.
    assert_eq!(session.set_mention_places(true), None);
    assert_eq!(words(&session), ["重庆市"]);
    assert_eq!(session.snapshot().candidate_annotations, [""]);
    session.command(Command::Cancel);

    session.character(b'@', false);
    type_text(&mut session, "sz");
    let snapshot = session.snapshot();
    let candidates: Vec<&str> = snapshot
        .candidates
        .iter()
        .map(|candidate| candidate.word.as_str())
        .collect();
    // The user's own 深圳市 leads and is not repeated by the place of the same name.
    assert_eq!(candidates[0], "深圳市");
    assert_eq!(
        candidates.iter().filter(|text| **text == "深圳市").count(),
        1
    );
    assert_eq!(snapshot.candidate_annotations[0], "");
    let suzhou = candidates
        .iter()
        .position(|text| *text == "苏州市")
        .unwrap();
    assert_eq!(snapshot.candidate_annotations[suzhou], "江苏省");
    assert_eq!(session.select(suzhou).commit.as_deref(), Some("苏州市"));

    session.set_mention_places(false);
    session.character(b'@', false);
    type_text(&mut session, "sz");
    assert_eq!(words(&session), ["深圳市"]);
}

#[test]
fn mention_place_annotation_uses_the_shown_row_when_a_list_name_does_not_match() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    session.set_mention_entries(&[crate::types::MentionEntry {
        phone: String::new(),
        text: "深圳市".to_owned(),
        key: "other".to_owned(),
    }]);
    session.set_mention_places(true);
    session.character(b'@', false);
    type_text(&mut session, "shenzhenshi");

    let snapshot = session.snapshot();
    let shenzhen = snapshot
        .candidates
        .iter()
        .position(|candidate| candidate.word == "深圳市")
        .expect("embedded place should be offered");
    assert_eq!(snapshot.candidates[shenzhen].pinyin, "shen'zhen'shi");
    assert_eq!(snapshot.candidate_annotations[shenzhen], "广东省");
}

#[test]
fn generated_mode_commits_are_never_learned() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.local_modes.expression = true;
        options.local_modes.command = true;
        options.local_modes.mention = true;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
        options.mention_entries = vec![crate::types::MentionEntry {
            phone: String::new(),
            text: "张三".to_owned(),
            key: "zhang'san".to_owned(),
        }];
    });
    TestClock::install(&mut session);
    session.character(b'V', true);
    type_text(&mut session, "123");
    assert_eq!(session.select(2).commit.as_deref(), Some("壹佰贰拾叁元整"));
    session.character(b'/', false);
    assert!(session.select(1).commit.is_some());
    session.character(b'@', false);
    assert_eq!(session.select(0).commit.as_deref(), Some("张三"));
    session.character(b'V', true);
    type_text(&mut session, "1+");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("V1+")
    );
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT COUNT(*) FROM user_dictionary_operations"
        ),
        0
    );
}

/// 符号模式（Shift+S）的分组码 `xl` 出希腊字母。
#[test]
fn symbol_mode_group_xl_gives_greek_letters() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let rows = symbol_mode_rows(&fixture, "xl");
    assert_eq!(rows[..3], ["α", "β", "γ"], "{rows:?}");
}

/// 分组码 `sx` 出数学符号。
#[test]
fn symbol_mode_group_sx_gives_math_symbols() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let rows = symbol_mode_rows(&fixture, "sx");
    assert!(rows.iter().any(|text| text == "∑"), "{rows:?}");
    assert!(rows.iter().any(|text| text == "√"), "{rows:?}");
}

/// 分组码 `jt` 出箭头。
#[test]
fn symbol_mode_group_jt_gives_arrows() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let rows = symbol_mode_rows(&fixture, "jt");
    assert!(rows.iter().any(|text| text == "→"), "{rows:?}");
}

#[test]
fn symbol_mode_commits_reported_special_characters() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (code, characters) in [
        ("ld", &["Ø", "ø"][..]),
        ("wjx", &["★", "☆"]),
        ("jh", &["▲", "△", "□", "■"]),
        ("dw", &["℃"]),
        ("oslash", &["⊘"]),
    ] {
        for &character in characters {
            let mut session = fixture.session();
            assert!(session.character(b'S', true).handled);
            type_text(&mut session, code);
            let result = session.select(index_of(&session, character));
            assert_eq!(result.commit.as_deref(), Some(character), "{code}");
        }
    }
}

/// 符号名 `alpha` 出 α；符号名在分组码之后给，不重复。
#[test]
fn symbol_mode_name_alpha_gives_the_letter() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let rows = symbol_mode_rows(&fixture, "alpha");
    assert_eq!(rows[0], "α", "{rows:?}");
    assert_eq!(rows.iter().filter(|text| *text == "α").count(), 1);
}

/// 选中符号行整段上屏并结束组字；与 emoji 行一样不学习、不调频。
#[test]
fn symbol_mode_commits_the_row_and_ends_the_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    assert!(session.character(b'S', true).handled);
    type_text(&mut session, "xl");
    // 符号模式只收字母，数字交还宿主：选中高亮那一行走 `CommitCandidate`。
    let result = session.command(Command::CommitCandidate);
    assert_eq!(result.commit.as_deref(), Some("α"), "{result:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert!(snapshot.preedit.is_empty());
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT COUNT(*) FROM user_dictionary_operations"
        ),
        0
    );
}

/// 关掉偏好后 Shift+S 不再进入符号模式，照常打出一个大写 S（或开始拼音组字）。
#[test]
fn disabled_symbol_mode_leaves_shift_s_to_the_scheme() {
    let fixture = Fixture::new(HELLO_FIXTURE);
    // 同一份夹具下开着偏好时确实进模式，关掉后那条断言才不是空的。
    let mut on = fixture.session();
    assert!(on.character(b'S', true).handled);
    assert_eq!(on.snapshot().local_mode, LocalInputMode::Symbol);
    let mut session = fixture.session_with(|options| options.local_modes.symbol = false);
    assert!(session.character(b'S', true).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "S");
    assert!(snapshot.candidates.iter().all(|item| item.word != "α"));
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("S")
    );
}

#[test]
fn local_modes_never_ask_for_online_candidates() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = generated_modes_session(&fixture);
    // The same session does ask while composing pinyin, so the checks below are not vacuous.
    type_text(&mut session, "ni");
    assert!(session.online_query().is_some());
    session.command(Command::Cancel);
    for (entry, shift, input) in [
        (b'U', true, "4e2d"),
        (b'T', true, "rq"),
        (b'K', true, "ab"),
        (b'E', true, "xl"),
        (b'M', true, "hx"),
        (b'J', true, "nh"),
        (b'Y', true, "hello"),
        (b'V', true, "1+2"),
        (b'V', true, "3jin'g"),
        (b'/', false, "si"),
        (b'@', false, "zs"),
        // The translate trigger means nothing outside `/`.
        (b'@', false, "fyhello"),
        (b'Y', true, "fyhello"),
        (b'E', true, "fyhello"),
        (b'/', false, "fyhello'world"),
    ] {
        assert!(session.character(entry, shift).handled, "{}", entry as char);
        let mode = session.snapshot().local_mode;
        assert_ne!(mode, LocalInputMode::None, "{}", entry as char);
        assert!(session.online_query().is_none(), "{mode:?} on entry");
        assert!(
            session.command_translation_query().is_none(),
            "{mode:?} on entry"
        );
        for byte in input.bytes() {
            session.character(byte, false);
            assert!(session.online_query().is_none(), "{mode:?} after {input:?}");
            // `/fy` is the one local input with a request of its own: a translation, never cloud or AI candidates.
            let translation = session.command_translation_query();
            let typed = session.snapshot().preedit;
            assert_eq!(
                translation.is_some(),
                mode == LocalInputMode::Command && typed.len() > "/fy".len(),
                "{mode:?} at {typed:?}"
            );
        }
        session.command(Command::Cancel);
    }
    // 网址模式从组字进入，不在上面的入口键里。
    type_text(&mut session, "www");
    assert!(session.punctuation(b'.').handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Url);
    assert!(session.online_query().is_none(), "Url on entry");
    type_text(&mut session, "github");
    assert!(session.online_query().is_none(), "Url after typing");
    assert!(session.command_translation_query().is_none());
}

#[test]
fn a_whole_symbol_name_offers_its_symbol_after_the_name() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut session = symbol_session(&fixture, |_| {});
    type_text(&mut session, "zhengfu");
    assert_eq!(words(&session)[..3], ["政府", "正负", "±"]);
    assert_eq!(symbol_index(&session, "±"), Some(2));
    session.command(Command::Cancel);
    // 没打完整的名称不出。
    type_text(&mut session, "zhengf");
    assert_eq!(symbol_index(&session, "±"), None, "{:?}", words(&session));
    session.command(Command::Cancel);

    // 双拼小鹤 vgfu 归一成 zhengfu。
    let mut shuangpin = symbol_session(&fixture, |options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
    });
    type_text(&mut shuangpin, "vgfu");
    assert!(
        symbol_index(&shuangpin, "±").is_some(),
        "{:?}",
        words(&shuangpin)
    );

    // 开关关着时没有符号行。
    let mut off = fixture.session();
    type_text(&mut off, "zhengfu");
    assert_eq!(symbol_index(&off, "±"), None);
}

#[test]
fn committing_a_symbol_ends_the_composition_and_learns_nothing() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut session = symbol_session(&fixture, |options| {
        options.frequency.mode = FrequencyAdjustmentMode::Promote;
        options.frequency.trigger_count = 1;
    });
    // 先上屏一个中文词，个人上下文链有了上一个词。
    type_text(&mut session, "zhengfu");
    assert_eq!(session.select(0).commit.as_deref(), Some("政府"));
    assert_eq!(session.input.chain.previous.as_deref(), Some("政府"));
    // 个人上下文由后台线程延迟写入，并行的测试随时可能 `flush_all` 把它提前写下；比较前先写完，前后差的才只是选符号这一步。
    flush_all();
    let before = journal_rows(&fixture.journal());

    type_text(&mut session, "zhengfu");
    let index = symbol_index(&session, "±").unwrap();
    assert!(!session.pin(index).handled);
    assert!(!session.remove(index).handled);
    assert!(!session.fix_position(index, 1).handled);
    assert_eq!(symbol_index(&session, "±"), Some(index));
    assert!(!session
        .input
        .is_editable_source(&session.snapshot().candidates[index]));
    let ranking = session.input.ranking_index(index).unwrap();
    assert_eq!(session.input.learn_candidate(ranking), None);

    let result = session.select(index);
    assert_eq!(result.commit.as_deref(), Some("±"));
    let snapshot = session.snapshot();
    assert!(snapshot.editing_text.is_empty() && snapshot.candidates.is_empty());
    assert_eq!(session.input.chain.previous, None);
    flush_all();
    assert_eq!(journal_rows(&fixture.journal()), before);
}

#[test]
fn a_symbol_after_a_partial_pick_makes_no_word() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut session = symbol_session(&fixture, |_| {});
    type_text(&mut session, "zhengfudayu");
    select_word(&mut session, "正负");
    assert!(!session.snapshot().editing_text.is_empty());
    flush_all();
    let before = journal_rows(&fixture.journal());
    let index = symbol_index(&session, "＞").unwrap_or_else(|| panic!("{:?}", words(&session)));
    let result = session.select(index);
    assert!(
        result
            .commit
            .as_deref()
            .is_some_and(|text| text.ends_with('＞')),
        "{result:?}"
    );
    assert!(session.snapshot().editing_text.is_empty());
    flush_all();
    assert_eq!(journal_rows(&fixture.journal()), before);
    type_text(&mut session, "zhengfudayu");
    assert!(!words(&session).iter().any(|word| word.contains('＞')));
}

/// 符号跟在名称词后面，名称词被挪走时符号不能顶到首位：只出单字筛掉了多字的名称词，或者用户把名称词固定到了后面的位置。两种情况下空格都不能直接上屏符号。
#[test]
fn a_symbol_never_leads_once_its_name_moves_away() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut single = symbol_session(&fixture, |options| options.single_character_only = true);
    type_text(&mut single, "zhengfu");
    assert_eq!(words(&single)[0], "正");
    assert!(
        symbol_index(&single, "±").is_some_and(|index| index > 0),
        "{:?}",
        words(&single)
    );
    single.command(Command::Cancel);
    type_text(&mut single, "dayu");
    assert_eq!(words(&single)[0], "大");
    single.command(Command::Cancel);

    let mut session = symbol_session(&fixture, |_| {});
    type_text(&mut session, "dayu");
    assert_eq!(words(&session)[..3], ["大于", ">", "＞"]);
    let result = session.fix_position(0, 3);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    // 名称词留在固定的第 3 位，首位换成后面第一个没固定的词，符号依次补进空位。
    let listed = words(&session);
    assert_eq!(listed[..4], ["大", ">", "大于", "＞"], "{listed:?}");
    assert_eq!(
        session.snapshot().candidates[0].source,
        CandidateSource::Database
    );
}

#[test]
fn literal_symbol_keeps_pinyin_uncommitted_with_one_raw_candidate() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for prefix in ["C", "Something", "nihao"] {
            for symbol in *b"#$%&" {
                for punctuation_route in [false, true] {
                    let mut session = fixture.session_with(|options| {
                        options.scheme = scheme;
                        // `S` 是已启用的符号入口；本用例验证普通英文字母串，模式自身内容另测。
                        options.local_modes.symbol = false;
                    });
                    for value in prefix.bytes() {
                        assert!(session.character(value, value.is_ascii_uppercase()).handled);
                    }
                    let result = if punctuation_route {
                        session.punctuation(symbol)
                    } else {
                        session.character(symbol, false)
                    };
                    assert!(
                        result.handled && result.commit.is_none(),
                        "{prefix} {symbol} {result:?}"
                    );
                    let expected = format!("{prefix}{}", char::from(symbol));
                    assert_eq!(session.snapshot().editing_text, expected);
                    assert_eq!(words(&session), vec![expected.clone()]);
                    assert_eq!(session.select(0).commit.as_deref(), Some(expected.as_str()));
                    assert!(session.snapshot().editing_text.is_empty());
                }
            }
        }
    }
}

#[test]
fn literal_symbol_deletion_and_caret_editing_restore_pinyin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, raw) in [
        (SchemeType::Quanpin, "nihao"),
        (SchemeType::Shuangpin, "nihc"),
    ] {
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        type_text(&mut session, raw);
        assert!(session.character(b'#', false).handled);
        assert_eq!(words(&session), vec![format!("{raw}#")]);
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, raw);
        assert_eq!(words(&session)[0], "你好");
        session.command(Command::MoveHome);
        assert!(session.punctuation(b'#').commit.is_none());
        assert_eq!(session.snapshot().editing_text, format!("#{raw}"));
        session.command(Command::MoveHome);
        session.command(Command::DeleteForward);
        session.command(Command::MoveEnd);
        assert_eq!(words(&session)[0], "你好");
    }
}

#[test]
fn literal_symbol_stops_chinese_queries_and_does_not_learn() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let query = session.online_query().unwrap();
    assert!(session.character(b'#', false).handled);
    type_text(&mut session, "nihao");
    assert_eq!(words(&session), vec!["nihao#nihao"]);
    assert!(session.online_query().is_none());
    assert!(!session.apply_online_candidate(
        &query,
        "合成旧响应",
        CandidateSource::CloudSuggestion
    ));
    let journal_before = journal_rows(&fixture.journal());
    assert!(session.snapshot().candidate_answers_key[0]);
    assert!(!session.pin(0).handled);
    assert!(!session.remove(0).handled);
    assert_eq!(session.finish(0).commit.as_deref(), Some("nihao#nihao"));
    assert_eq!(journal_rows(&fixture.journal()), journal_before);
}

#[test]
fn literal_symbol_keeps_mode_content_and_sentence_punctuation_boundaries() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for initial in *b"UCS" {
        let mut session = fixture.session_with(|options| options.local_modes.chaizi = true);
        assert!(session.character(initial, true).handled);
        assert_ne!(session.snapshot().local_mode, LocalInputMode::None);
        let symbol = session.character(b'#', false);
        assert!(symbol.handled && symbol.commit.is_none());
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
        assert_eq!(words(&session), vec![format!("{}#", char::from(initial))]);
    }
    let mut session = fixture.session();
    assert!(!session.character(b'#', false).handled);
    session.character(b'C', true);
    session.character(b'#', false);
    type_text(&mut session, "nihao");
    assert_eq!(
        session.punctuation(b',').commit.as_deref(),
        Some("C#nihao，")
    );
    session.character(b'U', true);
    type_text(&mut session, "4e2d");
    assert!(session.character(b'#', false).commit.is_some());
    session.command(Command::Cancel);
    type_text(&mut session, "nihao");
    assert_eq!(session.punctuation(b'.').commit.as_deref(), Some("你好。"));
}
