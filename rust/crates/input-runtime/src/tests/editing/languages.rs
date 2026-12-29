use super::*;

/// 上屏日文混输行时不做简繁转换；前面暂存着中文词段时，暂存段和日文一起上屏，照旧转换。
#[test]
fn committing_a_mixed_japanese_row_skips_script_conversion() {
    let runtime_with = |remaining: Option<&str>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                local_mode: "none".into(),
                words: vec!["海滩".into(), "おはよう".into()],
                sources: vec![0, 13],
                remaining_after_select: remaining.map(str::to_owned),
                ..Fixture::default()
            },
            5,
        )
        .unwrap();
        runtime.set_phrase_preedit(true);
        runtime.focus(true).unwrap();
        type_key(&mut runtime);
        runtime
    };

    let mut runtime = runtime_with(None);
    let id = runtime.view().candidates[1].id;
    let committed = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("おはよう"));
    assert!(!committed.commit_context.unwrap().script_conversion);
    // 选中文行照旧转换。
    type_key(&mut runtime);
    let id = runtime.view().candidates[0].id;
    let committed = runtime.dispatch(Action::Select(id)).unwrap();
    assert!(committed.commit_context.unwrap().script_conversion);

    let mut runtime = runtime_with(Some("p"));
    let id = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    let id = runtime.view().candidates[1].id;
    let committed = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("海滩おはよう"));
    assert!(committed.commit_context.unwrap().script_conversion);
}

#[test]
fn temporary_japanese_long_vowels_are_spelling_on_both_host_routes() {
    for scheme in [0, 1] {
        for punctuation_route in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let mut options = real_engine_options(directory.path());
            options.scheme = scheme;
            let session = msime_engine::host::Session::new(&options).unwrap();
            let mut runtime = Runtime::new(session, 6).unwrap();
            runtime.focus(true).unwrap();
            runtime
                .dispatch(Action::Character {
                    value: b'R',
                    shift: true,
                })
                .unwrap();
            for byte in b"ko-hi-" {
                let action = if punctuation_route && *byte == b'-' {
                    Action::Punctuation(*byte)
                } else {
                    Action::Character {
                        value: *byte,
                        shift: false,
                    }
                };
                let transition = runtime.dispatch(action).unwrap();
                assert!(transition.handled, "{scheme}, {punctuation_route}, {byte}");
                assert!(transition.commit.is_none(), "{transition:?}");
                assert_eq!(transition.view.local_mode, "temporary_japanese");
            }
            let view = runtime.view();
            assert_eq!(view.editing_text, "Rko-hi-");
            assert_eq!(view.scheme, scheme);
            let candidate = view
                .candidates
                .iter()
                .find(|row| row.text == "コーヒー")
                .unwrap();
            let transition = runtime.dispatch(Action::Select(candidate.id)).unwrap();
            assert_eq!(transition.commit.as_deref(), Some("コーヒー"));
            assert_eq!(transition.view.scheme, scheme);
            assert_eq!(transition.view.local_mode, "none");
        }
    }
}

/// A host that draws half-composed phrases itself still receives every finished Korean syllable as a commit: the syllable is text, not a piece of a phrase.
#[test]
fn korean_syllables_are_never_held_as_a_phrase_prefix() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = KOREAN_SCHEME;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    assert_eq!(runtime.set_phrase_preedit(true), None);
    runtime.focus(true).unwrap();
    let mut commits = Vec::new();
    for value in *b"rksk" {
        let transition = runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
        assert!(transition.handled);
        assert_eq!(transition.view.phrase_prefix, "");
        commits.extend(transition.commit);
    }
    assert_eq!(commits, ["가"]);
    assert_eq!(runtime.view().preedit, "나");
}

#[test]
fn korean_romaja_focus_commits_the_reading_and_new_client_discards_old_keys() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = KOREAN_SCHEME;
    options.korean_layout = 1;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    assert_eq!(runtime.set_phrase_preedit(true), None);
    runtime.focus(true).unwrap();
    let mut committed = String::new();
    for value in *b"hangug" {
        let result = runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
        assert!(result.handled);
        assert!(result.view.phrase_prefix.is_empty());
        committed.push_str(result.commit.as_deref().unwrap_or_default());
    }
    assert_eq!(committed, "한");
    assert_eq!(runtime.view().preedit, "국");
    let blur = runtime.focus(false).unwrap();
    assert_eq!(blur.commit.as_deref(), Some("국"));
    assert!(blur.view.editing_text.is_empty());
    runtime.focus(true).unwrap();
    for value in *b"bang" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    assert_eq!(runtime.view().preedit, "방");
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert!(attached.view.editing_text.is_empty());
    runtime
        .dispatch(Action::Character {
            value: b'a',
            shift: false,
        })
        .unwrap();
    assert_eq!(runtime.view().preedit, "ㅏ");
    assert!(runtime
        .dispatch(Action::Command(Command::Cancel))
        .unwrap()
        .view
        .preedit
        .is_empty());
}

/// Escape and the trigger close the list and keep the syllable; a letter closes it and keeps composing. Every way of ending without a choice - punctuation, the host's finish key, leaving the client - commits the Hangul, whatever row is highlighted.
#[test]
fn closing_or_finishing_a_korean_hanja_list_keeps_the_hangul() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = korean_runtime(directory.path());

    open_korean_hanja(&mut runtime, "gks");
    let escape = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(escape.handled && escape.commit.is_none());
    assert_eq!(escape.view.preedit, "한");
    assert!(escape.view.candidates.is_empty());
    let toggled = runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    assert!(!toggled.view.candidates.is_empty());
    let closed = runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    assert!(closed.handled && closed.view.candidates.is_empty());
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    open_korean_hanja(&mut runtime, "gk");
    let letter = runtime
        .dispatch(Action::Character {
            value: b'r',
            shift: false,
        })
        .unwrap();
    assert!(letter.handled && letter.commit.is_none());
    assert_eq!(letter.view.preedit, "학");
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(runtime.view().editing_text, "");

    // Punctuation with the second row highlighted.
    open_korean_hanja(&mut runtime, "gks");
    runtime.dispatch(Action::NextCandidate).unwrap();
    let period = runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    assert!(period.handled);
    assert_eq!(period.commit.as_deref(), Some("한."));
    assert!(period.view.candidates.is_empty());

    // The host's finish key with the second row highlighted.
    open_korean_hanja(&mut runtime, "gks");
    runtime.dispatch(Action::NextCandidate).unwrap();
    let finished = runtime.dispatch(Action::Finish).unwrap();
    assert_eq!(finished.commit.as_deref(), Some("한"));
    assert!(finished.view.candidates.is_empty());

    // Leaving the client.
    open_korean_hanja(&mut runtime, "gks");
    runtime.dispatch(Action::NextCandidate).unwrap();
    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("한"));
    assert_eq!(left.view.editing_text, "");
    assert!(left.view.candidates.is_empty());
}

/// The view reports an open Hanja list from the Engine rather than leaving hosts to infer it, and discarding the composition with the list open still takes two Cancels: the first closes the list.
#[test]
fn an_open_korean_hanja_list_is_reported_and_discarded_with_two_cancels() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = korean_runtime(directory.path());
    let typed = character(&mut runtime, b'g');
    assert!(!typed.view.candidate_list_open);
    assert!(!typed.view.chinese_text && !typed.view.script_conversion);
    let opened = open_korean_hanja(&mut runtime, "ks");
    assert!(opened.view.candidate_list_open);
    assert!(!opened.view.candidates.is_empty());

    // Escape only closes the list.
    let closed = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(!closed.view.candidate_list_open);
    assert_eq!(closed.view.preedit, "한");

    // Leaving the client with the list open commits the Hangul (commits on blur), whatever is highlighted.
    open_korean_hanja(&mut runtime, "");
    runtime.dispatch(Action::NextCandidate).unwrap();
    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("한"));
    assert!(!left.view.candidate_list_open);

    // Attaching a client discards: the first Cancel closes the list and the second takes the syllable.
    runtime.focus(true).unwrap();
    open_korean_hanja(&mut runtime, "gks");
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");
    assert!(!attached.view.candidate_list_open);
}

/// Leaving the client commits the word as shown. The first Escape shows the raw keys again and keeps composing; the second drops the composition and commits nothing.
#[test]
fn vietnamese_blur_commits_and_escape_restores_then_cancels() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = vietnamese_runtime(directory.path(), 0);

    compose_vietnamese(&mut runtime, "vieejt");
    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("việt"));
    assert_eq!(left.view.editing_text, "");
    runtime.focus(true).unwrap();
    assert!(runtime.focus(false).unwrap().commit.is_none());

    // Attaching a new client discards a word left open in the previous one.
    runtime.focus(true).unwrap();
    compose_vietnamese(&mut runtime, "vieejt");
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");

    let typed = compose_vietnamese(&mut runtime, "coffee");
    assert_ne!(typed.view.editing_text, "coffee");
    let restored = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(restored.handled && restored.commit.is_none());
    assert_eq!(restored.view.editing_text, "coffee");
    let cancelled = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(cancelled.handled && cancelled.commit.is_none());
    assert_eq!(cancelled.view.editing_text, "");
    assert_eq!(runtime.view().editing_text, "");
}

/// Caps Lock (uppercase without Shift) and Shift both reach the word as uppercase, with the tone still placed on the right vowel; there is no case folding as in Korean.
#[test]
fn vietnamese_uppercase_comes_through() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = vietnamese_runtime(directory.path(), 0);

    for value in *b"VIEEJT" {
        let transition = runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
        assert!(transition.handled && transition.commit.is_none());
    }
    assert_eq!(runtime.view().editing_text, "VIỆT");
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(space.commit.as_deref(), Some("VIỆT"));

    let typed = compose_vietnamese(&mut runtime, "Vieejt");
    assert_eq!(typed.view.editing_text, "Việt");
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(space.commit.as_deref(), Some("Việt"));
}

/// 威利原文组字时显示转换后的藏文、没有候选；空格键上屏藏文加音节点并吞掉空格，`/` 上屏藏文加垂符，空闲时 `/` 单独上屏垂符。方案不是中文：不做繁简转换，宿主也没有智能标点可用。
#[test]
fn a_tibetan_syllable_commits_with_its_tsheg_and_shad() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = tibetan_runtime(directory.path());
    assert!(!runtime.punctuation_host_context_available(false));
    assert_eq!(runtime.view().spelling_symbols, "'/");

    let typed = compose_tibetan(&mut runtime, "bkra");
    assert_eq!(typed.view.scheme, TIBETAN_SCHEME);
    assert_eq!(typed.view.editing_text, "བཀྲ");
    assert!(typed.view.candidates.is_empty());
    assert!(!typed.view.candidate_list_open);
    assert!(!typed.view.chinese_text);
    assert!(!typed.view.script_conversion);
    assert_eq!(typed.view.spelling_symbols, "'+-./");
    assert!(runtime.online_query().unwrap().is_none());

    // 空格键（宿主的确认命令）上屏音节和音节点，空格本身被吞掉。
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("བཀྲ་"));
    let context = space.commit_context.unwrap();
    assert_eq!(context.scheme, TIBETAN_SCHEME);
    assert!(!context.script_conversion);
    assert_eq!(space.view.editing_text, "");

    // 作为字符送来的空格也一样。
    compose_tibetan(&mut runtime, "bkra");
    let space = character(&mut runtime, b' ');
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("བཀྲ་"));

    // 无论宿主走字符、标点还是 ASCII 标点路由，`/` 都交给 Engine 上屏垂符。
    compose_tibetan(&mut runtime, "shis");
    let shad = character(&mut runtime, b'/');
    assert!(shad.handled);
    assert_eq!(shad.commit.as_deref(), Some("ཤིས།"));
    compose_tibetan(&mut runtime, "shis");
    let shad = runtime.dispatch(Action::Punctuation(b'/')).unwrap();
    assert_eq!(shad.commit.as_deref(), Some("ཤིས།"));
    compose_tibetan(&mut runtime, "shis");
    let shad = runtime.dispatch(Action::PunctuationAscii(b'/')).unwrap();
    assert_eq!(shad.commit.as_deref(), Some("ཤིས།"));
    for action in [
        Action::Character {
            value: b'/',
            shift: false,
        },
        Action::Punctuation(b'/'),
        Action::PunctuationAscii(b'/'),
    ] {
        let alone = runtime.dispatch(action).unwrap();
        assert!(alone.handled);
        assert_eq!(alone.commit.as_deref(), Some("།"));
        assert_eq!(alone.view.local_mode, "none");
    }

    // 其他标点先上屏藏文，再跟半角标点；空闲时交回宿主。
    compose_tibetan(&mut runtime, "ka");
    let comma = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert_eq!(comma.commit.as_deref(), Some("ཀ,"));
    let idle = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert!(!idle.handled && idle.commit.is_none());

    // 回车只上屏藏文，不加音节点。
    compose_tibetan(&mut runtime, "ka");
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("ཀ"));
}

/// 拼写符号在组字时是输入：`+` 叠写、`.` 消歧、`'` 小阿、`-` 分隔都进入原文；大写字母不论 Caps Lock 还是 Shift 都是拼写。
#[test]
fn tibetan_spelling_symbols_and_capitals_compose() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = tibetan_runtime(directory.path());

    let stacked = compose_tibetan(&mut runtime, "pad+ma");
    assert_eq!(stacked.view.editing_text, "པདྨ");
    runtime.dispatch(Action::SelectHighlighted).unwrap();

    let disambiguated = compose_tibetan(&mut runtime, "g.yag");
    assert_eq!(disambiguated.view.editing_text, "གཡག");
    runtime.dispatch(Action::SelectHighlighted).unwrap();

    // 空闲时 `'` 也是拼写符号，用来打以小阿开头的音节。
    let achung = compose_tibetan(&mut runtime, "'od");
    assert_eq!(achung.view.editing_text, "འོད");
    runtime.dispatch(Action::SelectHighlighted).unwrap();

    let retroflex = compose_tibetan(&mut runtime, "Ta");
    assert_eq!(retroflex.view.editing_text, "ཊ");
    runtime.dispatch(Action::SelectHighlighted).unwrap();
    let shifted = runtime
        .dispatch(Action::Character {
            value: b'D',
            shift: true,
        })
        .unwrap();
    assert!(shifted.handled && shifted.commit.is_none());
    let vowel = compose_tibetan(&mut runtime, "a");
    assert_eq!(vowel.view.editing_text, "ཌ");

    // 数字结束组字并交回宿主，不转成藏文数字。
    let digit = character(&mut runtime, b'1');
    assert!(!digit.handled);
    assert_eq!(digit.commit.as_deref(), Some("ཌ"));
    let idle = character(&mut runtime, b'1');
    assert!(!idle.handled && idle.commit.is_none());
}

/// 退格删一个威利原文按键；离开客户端时按显示上屏；第一次 Esc 显示回原文并继续组字，第二次丢弃组字。
#[test]
fn tibetan_backspace_blur_and_escape() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = tibetan_runtime(directory.path());

    compose_tibetan(&mut runtime, "sangs");
    let backspace = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(backspace.handled && backspace.commit.is_none());
    assert_eq!(backspace.view.editing_text, "སང");

    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("སང"));
    assert_eq!(left.view.editing_text, "");
    runtime.focus(true).unwrap();

    // 接入新客户端时丢弃上一个客户端里没打完的音节。
    compose_tibetan(&mut runtime, "bkra");
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");

    compose_tibetan(&mut runtime, "bkra");
    let restored = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(restored.handled && restored.commit.is_none());
    assert_eq!(restored.view.editing_text, "bkra");
    let cancelled = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(cancelled.handled && cancelled.commit.is_none());
    assert_eq!(cancelled.view.editing_text, "");
    assert_eq!(runtime.view().editing_text, "");
}

/// The Dachen keys that are digits and marks spell even with nothing composed, on the character route and on both punctuation routes, while a tone key with nothing to complete is the host's to type. The scheme is Chinese but writes Traditional as stored, and the bopomofo keys overlap the host's smart punctuation, so the host has none.
#[test]
fn zhuyin_idle_phonetic_keys_compose_and_idle_tone_keys_type_themselves() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());
    assert!(!runtime.punctuation_host_context_available(false));
    let idle = runtime.view();
    assert_eq!(idle.scheme, ZHUYIN_SCHEME);
    assert_eq!(idle.spelling_symbols, "125890,./;-");
    assert!(idle.chinese_text);
    assert!(!idle.script_conversion);

    for (route, action) in [
        (
            "character 1",
            Action::Character {
                value: b'1',
                shift: false,
            },
        ),
        (
            "character ,",
            Action::Character {
                value: b',',
                shift: false,
            },
        ),
        (
            "character -",
            Action::Character {
                value: b'-',
                shift: false,
            },
        ),
        ("punctuation ,", Action::Punctuation(b',')),
        ("punctuation -", Action::Punctuation(b'-')),
        ("ascii punctuation ,", Action::PunctuationAscii(b',')),
        ("ascii punctuation -", Action::PunctuationAscii(b'-')),
    ] {
        let typed = runtime.dispatch(action).unwrap();
        assert!(typed.handled && typed.commit.is_none(), "{route}");
        assert_eq!(typed.view.editing_text.len(), 1, "{route}");
        assert!(!typed.view.preedit.is_empty(), "{route}");
        assert!(typed.view.spelling_symbols.contains(' '), "{route}");
        let cleared = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
        assert!(cleared.handled && cleared.commit.is_none(), "{route}");
        assert_eq!(cleared.view.editing_text, "", "{route}");
    }

    for value in *b"3467" {
        let typed = character(&mut runtime, value);
        assert!(
            !typed.handled && typed.commit.is_none(),
            "{}",
            value as char
        );
        assert_eq!(typed.view.editing_text, "", "{}", value as char);
    }
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(!space.handled && space.commit.is_none());
}

/// `su3cl3` converts to 你好 with the caret held at the end, and Enter commits the conversion and keeps the key. Nothing is script-converted on the way out.
#[test]
fn zhuyin_enter_commits_the_conversion() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());

    let typed = compose_zhuyin(&mut runtime, "su3cl3");
    assert_eq!(typed.view.editing_text, "su3cl3");
    assert_eq!(typed.view.caret_position, "su3cl3".len());
    assert_eq!(typed.view.preedit, "你好");
    assert!(typed.view.candidates.is_empty());
    assert!(!typed.view.candidate_list_open);
    assert_eq!(typed.view.spelling_symbols, "1234567890,./;- ");

    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("你好"));
    let context = enter.commit_context.unwrap();
    assert_eq!(context.scheme, ZHUYIN_SCHEME);
    assert!(!context.script_conversion);
    assert_eq!(enter.view.editing_text, "");
    assert_eq!(enter.view.spelling_symbols, "125890,./;-");
}

/// Space is a spelling key while the Engine lists it: with a syllable pending it is the first tone, and with none pending it opens the list, whether the host sends it as a character or as its Space command. Once the list is open it takes the highlighted row on either route, and it never commits on its own.
#[test]
fn zhuyin_space_is_the_first_tone_and_opens_the_list() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());

    for (route, space) in [
        (
            "character",
            (|| Action::Character {
                value: b' ',
                shift: false,
            }) as fn() -> Action,
        ),
        ("command", || Action::SelectHighlighted),
    ] {
        compose_zhuyin(&mut runtime, "j0");
        let toned = runtime.dispatch(space()).unwrap();
        assert!(toned.handled && toned.commit.is_none(), "{route}");
        assert_eq!(toned.view.preedit, "彎", "{route}");
        assert!(!toned.view.candidate_list_open, "{route}");
        assert!(toned.view.candidates.is_empty(), "{route}");

        let opened = runtime.dispatch(space()).unwrap();
        assert!(opened.handled && opened.commit.is_none(), "{route}");
        assert!(opened.view.candidate_list_open, "{route}");
        assert_eq!(texts(&opened.view), ["彎", "灣"], "{route}");
        assert_eq!(opened.view.spelling_symbols, "0,./;-", "{route}");
        assert_eq!(opened.view.preedit, "彎", "{route}");

        // With the list open Space takes the highlighted row into the conversion and commits nothing.
        runtime.dispatch(Action::NextCandidate).unwrap();
        let picked = runtime.dispatch(space()).unwrap();
        assert!(picked.handled && picked.commit.is_none(), "{route}");
        assert!(!picked.view.candidate_list_open, "{route}");
        assert!(picked.view.candidates.is_empty(), "{route}");
        assert_eq!(picked.view.preedit, "灣", "{route}");
        let enter = runtime
            .dispatch(Action::Command(Command::CommitRaw))
            .unwrap();
        assert_eq!(enter.commit.as_deref(), Some("灣"), "{route}");
    }
}

/// A Shift punctuation key commits the conversion followed by its full-width mark, through the character route and the punctuation route alike, whatever the host's punctuation context.
#[test]
fn zhuyin_shift_punctuation_commits_then_inserts_the_full_width_mark() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());

    compose_zhuyin(&mut runtime, "su3cl3");
    let comma = runtime
        .dispatch(Action::Character {
            value: b'<',
            shift: true,
        })
        .unwrap();
    assert!(comma.handled);
    assert_eq!(comma.commit.as_deref(), Some("你好，"));
    assert_eq!(comma.view.editing_text, "");
    assert!(!comma.commit_context.unwrap().script_conversion);

    compose_zhuyin(&mut runtime, "su3");
    let question = runtime.dispatch(Action::Punctuation(b'?')).unwrap();
    assert!(question.handled);
    assert_eq!(question.commit.as_deref(), Some("你？"));
    assert_eq!(question.view.editing_text, "");
}

/// Leaving the client commits the conversion, and attaching a new one discards a conversion left open in the previous one.
#[test]
fn zhuyin_blur_commits_the_conversion() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());

    compose_zhuyin(&mut runtime, "su3cl3");
    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("你好"));
    assert_eq!(left.view.editing_text, "");
    runtime.focus(true).unwrap();
    assert!(runtime.focus(false).unwrap().commit.is_none());

    runtime.focus(true).unwrap();
    compose_zhuyin(&mut runtime, "su3");
    runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");
    assert!(!attached.view.candidate_list_open);
}

/// A host that draws held phrase pieces still sees the Zhuyin spelling symbols: the View hides them only behind a held piece, and a Zhuyin pick from the open list joins the conversion rather than starting a phrase, so no piece is ever held.
#[test]
fn zhuyin_spelling_symbols_stay_visible_with_phrase_preedit() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());
    runtime.set_phrase_preedit(true);
    assert_eq!(runtime.view().spelling_symbols, "125890,./;-");

    let typed = compose_zhuyin(&mut runtime, "su3cl3");
    assert_eq!(typed.view.spelling_symbols, "1234567890,./;- ");
    let opened = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(opened.view.candidate_list_open);
    assert_eq!(opened.view.spelling_symbols, "0,./;-");
    assert_eq!(texts(&opened.view), ["你好", "好", "郝"]);

    let picked = character(&mut runtime, b'3');
    assert!(picked.handled && picked.commit.is_none());
    assert_eq!(picked.view.phrase_prefix, "");
    assert_eq!(picked.view.preedit, "你郝");
    assert_eq!(picked.view.spelling_symbols, "1234567890,./;- ");

    // A phonetic mark still spells on every route, where a held piece would have turned it into punctuation.
    let mark = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert!(mark.handled && mark.commit.is_none());
    assert_eq!(mark.view.phrase_prefix, "");
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(enter.commit.as_deref(), Some("你郝"));
    assert_eq!(enter.view.phrase_prefix, "");
}
