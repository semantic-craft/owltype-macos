use super::*;

#[test]
fn ai_context_keeps_the_recent_tail_on_a_character_boundary() {
    let mut runtime = runtime();
    runtime.focused = true;
    runtime.remember_commit("你好");
    runtime.remember_commit("世界");
    assert_eq!(runtime.ai_context, "你好世界");

    // Bounded at 1024 bytes, because query_candidates refuses anything
    // longer outright rather than trimming it.
    for _ in 0..400 {
        runtime.remember_commit("字");
    }
    assert!(runtime.ai_context.len() <= 1024);
    // The cut lands on a character boundary, so the context is still valid
    // UTF-8 and does not start with half a character.
    assert!(runtime.ai_context.is_char_boundary(0));
    assert!(std::str::from_utf8(runtime.ai_context.as_bytes()).is_ok());
    assert!(runtime.ai_context.ends_with('字'));
    // It is the tail that is kept, not the head.
    assert!(!runtime.ai_context.starts_with("你好"));
}

#[test]
fn ai_context_does_not_leak_between_clients() {
    let mut runtime = runtime();
    runtime.focused = true;
    runtime.remember_commit("上一个应用里的句子");
    assert!(!runtime.ai_context.is_empty());

    // A commit while unfocused is not context at all, and clears what was
    // there: the user has left.
    runtime.focused = false;
    runtime.remember_commit("anything");
    assert!(runtime.ai_context.is_empty());
}

/// 整句改字时 Home 只回到首选：刚进改字时高亮就在首选，发 `MoveHome` 会让引擎退出改字、丢掉钉住的段。
#[test]
fn home_key_keeps_sentence_conversion() {
    let mut engine = PhraseEngine::new(Vec::new());
    engine.conversion = "你好吗".into();
    let mut runtime = Runtime::new(engine, 5).unwrap();
    runtime.focus(true).unwrap();
    for value in *b"nihaoma" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }

    let home = runtime.dispatch(Action::FirstCandidateOrHome).unwrap().view;
    assert_eq!(home.conversion, "你好吗");
    assert_eq!(home.caret_position, 7);
    assert!(home.candidates[0].highlighted);
}

// A Ctrl+Backspace that empties the reading does not end the phrase: the chosen piece stays in the composition with its selection, as the reference's `keep_creating_word_after_empty_raw` keeps it (MSIME-Windows server/src/ipc/event_listener.cpp, pinned by `ShouldRetreatCreatingWordSelection(true, false, true, 0, 0, 1)` and `ShouldDropCreatingWordSegment(true, false, true, 0, 1)` in test_input_key_policy.cpp). Every follow-up key then acts on that phrase.
#[test]
fn a_segment_backspace_that_empties_the_reading_keeps_the_phrase() {
    let emptied = || {
        let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
        let id = runtime.view().candidates[0].id;
        let held = runtime.dispatch(Action::Select(id)).unwrap();
        assert_eq!(held.view.phrase_prefix, "海滩");
        assert_eq!(held.view.editing_text, "paobu");
        let kept = runtime.dispatch(Action::SegmentBackspace).unwrap();
        assert_eq!(kept.commit, None);
        assert!(kept.handled);
        assert_eq!(kept.view.phrase_prefix, "海滩");
        assert!(kept.view.editing_text.is_empty());
        runtime
    };

    // Backspace takes the selection back: the reading it consumed returns.
    let mut runtime = emptied();
    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.commit, None);
    assert!(back.view.phrase_prefix.is_empty());
    assert_eq!(back.view.editing_text, "haitan");

    // A second Ctrl+Backspace deletes the chosen piece, which ends the composition with nothing sent.
    let mut runtime = emptied();
    let dropped = runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert_eq!(dropped.commit, None);
    assert!(dropped.handled);
    assert!(dropped.view.phrase_prefix.is_empty());
    assert!(dropped.view.editing_text.is_empty());

    // Enter sends the phrase, and the key does not also reach the application.
    let mut runtime = emptied();
    let committed = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(committed.commit.as_deref(), Some("海滩"));
    assert!(committed.handled);
    assert!(committed.view.phrase_prefix.is_empty());

    // Escape throws it away.
    let mut runtime = emptied();
    let cancelled = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(cancelled.commit, None);
    assert!(cancelled.handled);
    assert!(cancelled.view.phrase_prefix.is_empty());

    // Leaving the client still sends the phrase.
    let mut runtime = emptied();
    let blurred = runtime.focus(false).unwrap();
    assert_eq!(blurred.commit.as_deref(), Some("海滩"));
}

#[test]
fn enabling_phrase_preedit_again_preserves_phrase_after_segment_backspace() {
    let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();

    assert_eq!(runtime.set_phrase_preedit(true), None);
    let kept = runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert_eq!(kept.commit, None);
    assert_eq!(kept.view.phrase_prefix, "海滩");
    assert!(kept.view.editing_text.is_empty());

    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.commit, None);
    assert!(back.view.phrase_prefix.is_empty());
    assert_eq!(back.view.editing_text, "haitan");
}

#[test]
fn unsupported_punctuation_is_appended_only_after_a_composition() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let idle = runtime
        .dispatch(Action::Character {
            value: b'@',
            shift: false,
        })
        .unwrap();
    assert!(!idle.handled && idle.commit.is_none());
    type_key(&mut runtime);
    let result = runtime
        .dispatch(Action::Character {
            value: b'@',
            shift: false,
        })
        .unwrap();
    assert_eq!(
        result.commit.as_deref(),
        Some("candidate-0-remaining-segments@")
    );
}

#[test]
fn punctuation_failure_does_not_lose_an_already_finished_commit() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let result = runtime
        .dispatch(Action::Character {
            value: b'!',
            shift: false,
        })
        .unwrap();
    assert_eq!(
        result.commit.as_deref(),
        Some("candidate-0-remaining-segments!")
    );
    assert!(result
        .diagnostic
        .unwrap()
        .contains("injected punctuation failure"));
}

#[test]
fn punctuation_host_context_uses_the_applied_runtime_state() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    assert!(runtime.punctuation_host_context_available(false));
    assert!(!runtime.punctuation_host_context_available(true));

    runtime.engine.dedicated_english = true;
    runtime.refresh().unwrap();
    assert!(!runtime.punctuation_host_context_available(false));

    runtime.engine.dedicated_english = false;
    runtime.engine.local_mode = "unicode".into();
    runtime.refresh().unwrap();
    assert!(!runtime.punctuation_host_context_available(false));
}

#[test]
fn switching_the_language_drops_the_composition_being_spelled() {
    // The source pairs `SetEnglishInputMode` with `ClearState`, and the engine does the same inside
    // `set_dedicated_english_mode`: letters spelled for Chinese are not what the user wants sitting
    // in an English composition. The hosts reach this through `msime_client_set_english_mode`, which
    // is what every mode-switch chord ends up calling -- Shift, a Ctrl tap, Ctrl+Alt+Space and
    // Ctrl+Shift+E alike.
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert!(!runtime.view().editing_text.is_empty());
    runtime.set_dedicated_english(true).unwrap();
    assert!(runtime.view().dedicated_english);
    assert_eq!(runtime.view().editing_text, "");
    // Setting the same mode again is not a change, so there is nothing to reset and nothing to lose.
    type_key(&mut runtime);
    let spelled = runtime.view().editing_text.clone();
    assert!(!spelled.is_empty());
    runtime.set_dedicated_english(true).unwrap();
    assert_eq!(runtime.view().editing_text, spelled);
}

/// 键位几何由 runtime 持有：宿主空闲时重建引擎（`replace_engine`）之后新引擎照样拿到它，带触点的按键照样按落点给纠错整句计价。代次不符、坐标不是有限数或清除几何之后，这一键不带触点。合成词库里小鹤 mw gr xi 是没关系，r 按成左下方的邻键 f 就成了 gen。
#[test]
fn key_geometry_survives_an_engine_replacement() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = 1;
    rusqlite::Connection::open(
        std::path::Path::new(&options.dictionaries).join(msime_engine::assets::MAIN_DICTIONARY),
    )
    .unwrap()
    .execute_batch(
        "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_m VALUES('mei','m','没',1000);\
         CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',500);\
         CREATE TABLE tbl_1_x(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_x VALUES('xi','x','系',1000);\
         CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_g VALUES('guan''xi','gx','关系',100000);",
    )
    .unwrap();
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    // QWERTY 字母键，键宽 10、键高 14，每排比上一排右移半个键。
    let mut keys = [[0.0f32; 4]; 26];
    for (letters, left, y) in [
        ("qwertyuiop", 5.0, 7.0),
        ("asdfghjkl", 10.0, 21.0),
        ("zxcvbnm", 20.0, 35.0),
    ] {
        for (column, letter) in letters.bytes().enumerate() {
            keys[usize::from(letter - b'a')] = [left + 10.0 * column as f32, y, 10.0, 14.0];
        }
    }
    let center = |key: u8| {
        let [x, y, _, _] = keys[usize::from(key - b'a')];
        (x, y)
    };
    runtime.set_key_geometry(Some(
        msime_engine::touch::KeyGeometry::new(9, &keys, None, &[]).unwrap(),
    ));
    assert_eq!(runtime.key_geometry_id(), Some(9));
    let (x, y) = center(b'f');
    assert_eq!(runtime.key_touch(b'f', 8, x, y), None);
    assert_eq!(runtime.key_touch(b'f', 9, f32::NAN, y), None);
    // f 那一键落在 f 和左上方的 r 之间。
    assert_eq!(
        runtime.key_touch(b'f', 9, x - 2.5, y - 7.0),
        Some(msime_engine::touch::KeyTouch {
            dx: -5,
            dy: -10,
            copy: 0
        })
    );
    let type_mwgfxi = |runtime: &mut Runtime<msime_engine::host::Session>| {
        runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
        for byte in *b"mwgfxi" {
            let (x, y) = center(byte);
            let (x, y) = if byte == b'f' {
                (x - 2.5, y - 7.0)
            } else {
                (x, y)
            };
            let touch = runtime.key_touch(byte, 9, x, y);
            runtime.set_key_touch(touch);
            runtime
                .dispatch(Action::Character {
                    value: byte,
                    shift: false,
                })
                .unwrap();
            runtime.set_key_touch(None);
        }
        // 落点支持的那一行在运行时重排之后仍然对得上自己的标记。
        let cached = &runtime.cached;
        let supported: Vec<&str> = cached
            .candidate_touch_supported
            .iter()
            .zip(&cached.candidates)
            .filter(|(supported, _)| **supported)
            .map(|(_, text)| text.as_str())
            .collect();
        assert!(
            cached.candidate_touch_supported.is_empty()
                || cached.candidate_touch_supported.len() == cached.candidates.len()
        );
        supported == ["没关系"]
    };

    runtime
        .replace_engine(msime_engine::host::Session::new(&options).unwrap(), 5)
        .unwrap();
    assert!(type_mwgfxi(&mut runtime));
    assert!(texts(&runtime.view()).contains(&"没关系".to_owned()));

    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    runtime.set_key_geometry(None);
    assert_eq!(runtime.key_geometry_id(), None);
    assert_eq!(runtime.key_touch(b'f', 9, x, y), None);
    assert!(!type_mwgfxi(&mut runtime));
}

#[test]
fn focus_changes_end_the_engine_context() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    assert_eq!(runtime.engine.context_resets, 1);
    type_key(&mut runtime);
    runtime.focus(false).unwrap();
    assert_eq!(runtime.engine.context_resets, 2);
    runtime.focus(true).unwrap();
    assert_eq!(runtime.engine.context_resets, 3);
}

#[test]
fn unfocused_keys_pass_through_and_blur_cancels_composition() {
    let mut runtime = runtime();
    assert!(!type_key(&mut runtime).handled);
    runtime.focus(true).unwrap();
    let id = type_key(&mut runtime).view.candidates[0].id;
    assert!(runtime.focus(false).unwrap().view.preedit.is_empty());
    assert!(!type_key(&mut runtime).handled);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert!(matches!(
        runtime.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
}

#[test]
fn a_two_character_reading_keeps_only_the_first() {
    let mut runtime =
        lattice_runtime(&[("你好", 8), ("倪好", 8), ("你号", 8), ("你", 0), ("尼", 0)]);
    assert_eq!(
        candidate_texts(&mut runtime),
        ["你好", "你", "尼", "倪好", "你号"]
    );
}

#[test]
fn single_character_lattice_rows_are_left_alone() {
    // Japanese kana: あ and ア are both Generated and both one character.
    let mut runtime = lattice_runtime(&[("あ", 8), ("ア", 8), ("阿", 0)]);
    assert_eq!(candidate_texts(&mut runtime), ["あ", "ア", "阿"]);
}

#[test]
fn a_regrouped_reading_commits_what_its_seat_shows() {
    let mut runtime = lattice_runtime(&[
        ("根据官方新闻稿", 8),
        ("根据", 0),
        ("根据官房新闻稿", 8),
        ("根据关防新闻稿", 8),
        ("根据官方新闻高", 8),
    ]);
    let view = runtime.view();
    assert_eq!(view.candidates[1].text, "根据官房新闻稿");
    assert_eq!(view.candidates[3].text, "根据");
    let transition = runtime
        .dispatch(Action::Select(view.candidates[1].id))
        .unwrap();
    assert_eq!(transition.commit.as_deref(), Some("根据官房新闻稿"));

    let mut runtime = lattice_runtime(&[
        ("根据官方新闻稿", 8),
        ("根据", 0),
        ("根据官房新闻稿", 8),
        ("根据关防新闻稿", 8),
        ("根据官方新闻高", 8),
    ]);
    let view = runtime.view();
    let transition = runtime
        .dispatch(Action::Select(view.candidates[3].id))
        .unwrap();
    assert_eq!(transition.commit.as_deref(), Some("根据"));
}

#[test]
fn committed_text_reaches_the_engine_rescoring_context() {
    let mut runtime = Runtime::new(recording_engine(), 5).unwrap();
    runtime.focus(true).unwrap();
    assert_eq!(runtime.engine.contexts.last().map(String::as_str), Some(""));

    runtime.seed_context("明天开");
    assert_eq!(
        runtime.engine.contexts.last().map(String::as_str),
        Some("明天开")
    );

    runtime
        .dispatch(Action::Character {
            value: b'h',
            shift: false,
        })
        .unwrap();
    let transition = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(transition.commit.as_deref(), Some("会议"));
    assert_eq!(
        runtime.engine.contexts.last().map(String::as_str),
        Some("明天开会议")
    );
    assert_eq!(runtime.ai_context, "明天开会议");

    // Leaving the client ends the sentence for the Engine's models as it does for the AI provider.
    runtime.focus(false).unwrap();
    assert_eq!(runtime.engine.contexts.last().map(String::as_str), Some(""));
}

#[test]
fn clearing_the_context_starts_the_next_seed_from_nothing() {
    let mut runtime = Runtime::new(recording_engine(), 5).unwrap();
    runtime.focus(true).unwrap();
    runtime.seed_context("第一句");
    // Cancel keeps what was committed, which is why a per-case seed needs the explicit clear.
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(runtime.ai_context, "第一句");

    runtime.clear_context();
    assert!(runtime.ai_context.is_empty());
    assert_eq!(runtime.engine.contexts.last().map(String::as_str), Some(""));

    runtime.seed_context("第二句");
    assert_eq!(runtime.ai_context, "第二句");
    assert_eq!(
        runtime.engine.contexts.last().map(String::as_str),
        Some("第二句")
    );
}

#[test]
fn a_replacement_engine_inherits_the_committed_text() {
    let mut runtime = Runtime::new(recording_engine(), 5).unwrap();
    runtime.focus(true).unwrap();
    runtime.seed_context("上一句");
    runtime.replace_engine(recording_engine(), 5).unwrap();
    assert_eq!(runtime.engine.contexts, ["上一句"]);
}

/// 联想候选栏上的关闭键（#10078）送 Cancel：建议清空、报已处理，宿主因此不往编辑器补任何字符。
#[test]
fn next_word_prediction_cancel_clears_suggestions_without_reaching_the_editor() {
    let (_directory, mut runtime) = prediction_runtime();
    let id = runtime.view().candidates[0].id;
    let transition = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(transition.handled && transition.commit.is_none());
    assert!(transition.view.candidates.is_empty());
    assert!(!transition.view.prediction);
    assert!(runtime.is_idle() && !runtime.has_composition());
    assert!(matches!(
        runtime.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
}

#[test]
fn next_word_prediction_does_not_survive_focus_or_a_new_generation() {
    let (_directory, mut runtime) = prediction_runtime();
    let id = runtime.view().candidates[0].id;
    runtime
        .dispatch(Action::Character {
            value: b'n',
            shift: false,
        })
        .unwrap();
    assert!(matches!(
        runtime.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
    let (_directory, mut runtime) = prediction_runtime();
    let transition = runtime.focus(false).unwrap();
    assert!(transition.commit.is_none() && transition.view.candidates.is_empty());
}

#[test]
fn next_word_prediction_privacy_gate_clears_and_suppresses_suggestions_immediately() {
    let (_directory, mut runtime) = prediction_runtime();
    let id = runtime.view().candidates[0].id;
    runtime.set_prediction_allowed(false).unwrap();
    assert!(runtime.view().candidates.is_empty());
    assert!(matches!(
        runtime.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
    for value in b"chi" {
        runtime
            .dispatch(Action::Character {
                value: *value,
                shift: false,
            })
            .unwrap();
    }
    let id = runtime
        .view()
        .candidates
        .iter()
        .find(|row| row.text == "吃")
        .unwrap()
        .id;
    assert_eq!(
        runtime
            .dispatch(Action::Select(id))
            .unwrap()
            .commit
            .as_deref(),
        Some("吃")
    );
    assert!(runtime.view().candidates.is_empty());
}

#[test]
fn next_word_prediction_is_not_held_as_a_phrase_piece() {
    let (_directory, mut runtime) = prediction_runtime();
    runtime.set_phrase_preedit(true);
    let composition_epoch = runtime.composition_epoch();
    let id = runtime.view().candidates[0].id;
    let transition = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(transition.commit.as_deref(), Some("饭"));
    assert!(transition.view.editing_text.is_empty());
    assert!(runtime.is_idle());
    assert_eq!(runtime.composition_epoch(), composition_epoch);
    assert!(runtime.focus(false).unwrap().commit.is_none());
}

#[test]
fn rejected_local_key_commits_the_prefix_and_passes_the_current_key_to_the_host() {
    for (entry, spelling, rejected) in [
        (b'U', "0", b'I'),
        (b'U', "0", b'g'),
        (b'E', "", b'1'),
        (b'U', "", b'!'),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let session =
            msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime
            .dispatch(Action::Character {
                value: entry,
                shift: true,
            })
            .unwrap();
        type_characters(&mut runtime, spelling);
        let transition = runtime
            .dispatch(Action::Character {
                value: rejected,
                shift: rejected.is_ascii_uppercase(),
            })
            .unwrap();
        assert!(!transition.handled);
        assert_eq!(
            transition.commit.as_deref(),
            Some(format!("{}{spelling}", entry as char).as_str())
        );
        assert_eq!(transition.view.local_mode, "none");
        assert!(transition.view.editing_text.is_empty());
        assert!(transition.view.candidates.is_empty());
    }
}

#[test]
fn caret_rejected_local_keys_keep_the_commit_and_pass_the_key_to_the_host() {
    for (entry, spelling, rejected) in [(b'E', "ab", b'1'), (b'U', "0041", b'g')] {
        let directory = tempfile::tempdir().unwrap();
        let session =
            msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime
            .dispatch(Action::Character {
                value: entry,
                shift: true,
            })
            .unwrap();
        for value in spelling.bytes() {
            runtime
                .dispatch(Action::Character {
                    value,
                    shift: false,
                })
                .unwrap();
        }
        runtime
            .dispatch(Action::Command(Command::MoveHome))
            .unwrap();

        let transition = runtime
            .dispatch(Action::Character {
                value: rejected,
                shift: false,
            })
            .unwrap();
        assert!(!transition.handled);
        assert_eq!(
            transition.commit,
            Some(format!("{}{spelling}", entry as char))
        );
        assert_eq!(transition.view.local_mode, "none");
        assert!(transition.view.editing_text.is_empty());
        assert!(transition.view.candidates.is_empty());
    }
}

// The operators of the expression mode arrive as punctuation on hosts that classify Shift+= and Shift+8 that way. The runtime finishes a composition before it translates punctuation, which here would commit the half-typed expression; the Engine's `spelling_symbols` is what routes them back to the Engine as characters.
#[test]
fn expression_operators_sent_as_punctuation_extend_the_expression() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    let entered = character(&mut runtime, b'V');
    assert_eq!(entered.view.local_mode, "expression");
    assert_eq!(entered.view.spelling_symbols, "0123456789+-*/.()%^#$&");
    character(&mut runtime, b'1');
    for (action, value) in [
        (Action::Punctuation(b'+'), b'2'),
        (Action::PunctuationAscii(b'*'), b'3'),
        (Action::Punctuation(b'('), b'4'),
    ] {
        let transition = runtime.dispatch(action).unwrap();
        assert!(transition.handled && transition.commit.is_none());
        assert_eq!(transition.view.local_mode, "expression");
        // A digit is input here, never a candidate shortcut.
        let transition = character(&mut runtime, value);
        assert!(transition.commit.is_none(), "{value} picked a candidate");
    }
    runtime.dispatch(Action::Punctuation(b')')).unwrap();
    assert_eq!(runtime.view().editing_text, "V1+2*3(4)");
    assert!(runtime.online_query().unwrap().is_none());

    // A mark the mode does not spell with still ends the composition.
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    character(&mut runtime, b'V');
    for value in *b"2*3" {
        character(&mut runtime, value);
    }
    assert_eq!(runtime.view().candidates[0].text, "6");
    let committed = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("6，"));
    let context = committed.commit_context.unwrap();
    assert_eq!(context.local_mode, "expression");
    assert!(!context.typing_statistics);
    assert_eq!(committed.view.local_mode, "none");
}

/// Android 设备验收「26 键五笔第五码顶字（混输开）」在运行时的对应：`wqiy` 的简拼前缀不挡顶字，`a` 选掉「你」并开始下一组编码。宿主开着 `phrase_preedit`（安卓、现代 Windows）时「你」留在暂存词段、不立即上屏，下一段选词时连同它一起上屏。
#[test]
fn a_fifth_letter_after_wqiy_commits_the_topped_word_even_with_phrase_preedit() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = 2;
    options.wubi_mixed_pinyin = true;
    options.mixed_english = false;
    rusqlite::Connection::open(
        std::path::Path::new(&options.dictionaries).join(msime_engine::assets::MAIN_DICTIONARY),
    )
    .unwrap()
    .execute_batch(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
            INSERT INTO wubi86 VALUES('wqiy','你',100),('aaaa','工',100),('aaaa','式',50),
            ('ggll','五',100),('ggll','吾',50);
            CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);
            INSERT INTO tbl_2_w VALUES('wan''qi','wq','晚期',1000);",
    )
    .unwrap();
    let mut runtime = Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 1).unwrap();
    runtime.set_phrase_preedit(true);
    runtime.set_wubi_fifth_code_top_commit(true);
    runtime.focus(true).unwrap();
    let type_key = |runtime: &mut Runtime<msime_engine::host::Session>, value: u8| {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap()
    };
    for value in b"wqiy" {
        assert!(type_key(&mut runtime, *value).commit.is_none());
    }
    assert_eq!(runtime.view().candidates[0].text, "你");
    // 顶字是用户定下的字，不是造词中途的选词：直接上屏，`a` 开始下一组编码。
    let topped = type_key(&mut runtime, b'a');
    assert_eq!(topped.commit.as_deref(), Some("你"), "{topped:?}");
    assert_eq!(topped.view.phrase_prefix, "");
    assert_eq!(topped.view.editing_text, "a");
    assert_eq!(topped.view.candidates[0].text, "工");
    // 连续顶字：每个完整四码后的字母都顶一次，续打的码不会被截在四码外丢掉。
    for value in b"aaa" {
        assert!(type_key(&mut runtime, *value).commit.is_none());
    }
    let second = type_key(&mut runtime, b'g');
    assert_eq!(second.commit.as_deref(), Some("工"), "{second:?}");
    assert_eq!(second.view.editing_text, "g");
    for value in b"gll" {
        assert!(type_key(&mut runtime, *value).commit.is_none());
    }
    assert_eq!(runtime.view().editing_text, "ggll");
    // Esc 只取消还没上屏的这组编码，已经顶下来的字都在文档里。
    let cancelled = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(cancelled.commit.is_none(), "{cancelled:?}");
    assert_eq!(cancelled.view.phrase_prefix, "");
    assert_eq!(cancelled.view.editing_text, "");
}

#[test]
fn a_blur_commit_survives_a_failed_refresh() {
    let mut runtime = Runtime::new(
        FailsAfterCommit {
            inner: Fixture {
                scheme: KOREAN_SCHEME,
                words: vec!["合成音节".into()],
                local_mode: "none".into(),
                ..Fixture::default()
            },
            committed: false,
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime
        .dispatch(Action::Character {
            value: b'k',
            shift: false,
        })
        .unwrap();

    let blurred = runtime.focus(false).unwrap();
    assert_eq!(
        blurred.commit.as_deref(),
        Some("合成音节-remaining-segments")
    );
    assert_eq!(
        blurred.commit_context.as_ref().unwrap().scheme,
        KOREAN_SCHEME
    );
    assert!(!blurred.view.focused);
    assert!(blurred
        .diagnostic
        .as_deref()
        .is_some_and(|diagnostic| diagnostic.starts_with("Candidate refresh failed")));
}

/// A Telex word is shown with its diacritics and no candidates, and Space commits the word and then leaves the space itself to the host, so the text reads `việt ` in that order. The scheme is not Chinese: nothing is script-converted and the host has no smart punctuation to apply.
#[test]
fn a_telex_word_commits_before_the_space_that_ends_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = vietnamese_runtime(directory.path(), 0);
    assert!(!runtime.punctuation_host_context_available(false));

    let typed = compose_vietnamese(&mut runtime, "vieejt");
    assert_eq!(typed.view.scheme, VIETNAMESE_SCHEME);
    assert_eq!(typed.view.editing_text, "việt");
    assert_eq!(typed.view.caret_position, "việt".len());
    assert_eq!(typed.view.reading, "");
    assert!(typed.view.candidates.is_empty());
    assert!(!typed.view.candidate_list_open);
    assert!(!typed.view.chinese_text);
    assert!(!typed.view.script_conversion);
    assert!(!runtime.punctuation_host_context_available(false));
    assert!(runtime.online_query().unwrap().is_none());

    // Space commits the word and passes through, so the host inserts the space after it.
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(!space.handled);
    assert_eq!(space.commit.as_deref(), Some("việt"));
    let context = space.commit_context.unwrap();
    assert_eq!(context.scheme, VIETNAMESE_SCHEME);
    assert!(!context.script_conversion);
    assert_eq!(space.view.editing_text, "");

    // Punctuation ends the word and stays ASCII after it.
    compose_vietnamese(&mut runtime, "nam");
    let period = character(&mut runtime, b'.');
    assert!(period.handled);
    assert_eq!(period.commit.as_deref(), Some("nam."));
    compose_vietnamese(&mut runtime, "nam");
    let comma = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert_eq!(comma.commit.as_deref(), Some("nam,"));
    let idle = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert!(!idle.handled && idle.commit.is_none());

    // Enter commits the word and passes through.
    compose_vietnamese(&mut runtime, "xin");
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(!enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("xin"));
}

/// With nothing composed only h s p n z start a composition: the wildcard, the other letters and the digits go back to the host to type. While composing the wildcard appends a stroke that matches any one, other letters are swallowed without touching the composition, Backspace drops the last stroke and Escape clears it all.
#[test]
fn stroke_wildcard_and_other_letters_follow_the_composition() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = stroke_runtime(directory.path());

    for value in *b"xa1" {
        let typed = character(&mut runtime, value);
        assert!(
            !typed.handled && typed.commit.is_none(),
            "{}",
            value as char
        );
        assert_eq!(typed.view.editing_text, "", "{}", value as char);
    }

    compose_stroke(&mut runtime, "hs");
    for value in *b"aqy" {
        let swallowed = character(&mut runtime, value);
        assert!(
            swallowed.handled && swallowed.commit.is_none(),
            "{}",
            value as char
        );
        assert_eq!(swallowed.view.editing_text, "hs", "{}", value as char);
        assert_eq!(swallowed.view.preedit, "一丨", "{}", value as char);
    }

    let wildcard = character(&mut runtime, b'x');
    assert!(wildcard.handled && wildcard.commit.is_none());
    assert_eq!(wildcard.view.editing_text, "hsx");
    assert_eq!(wildcard.view.preedit, "一丨＊");
    assert_eq!(texts(&wildcard.view), ["土"]);

    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(back.handled && back.commit.is_none());
    assert_eq!(back.view.editing_text, "hs");
    assert_eq!(texts(&back.view), ["十", "土"]);

    // A wildcard in the middle matches any one stroke there.
    let middle = compose_stroke(&mut runtime, "xh");
    assert_eq!(middle.view.preedit, "一丨＊一");
    assert_eq!(texts(&middle.view), ["土"]);

    let cleared = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(cleared.handled && cleared.commit.is_none());
    assert_eq!(cleared.view.editing_text, "");
    assert!(cleared.view.candidates.is_empty());
}

/// Space takes the highlighted row, Enter commits the typed letters, and a composition with no match commits its letters on Space as well. Leaving the client commits nothing.
#[test]
fn stroke_space_picks_and_enter_commits_the_letters() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = stroke_runtime(directory.path());

    compose_stroke(&mut runtime, "hh");
    runtime.dispatch(Action::NextCandidate).unwrap();
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("三"));
    assert_eq!(space.commit_context.unwrap().scheme, STROKE_SCHEME);
    assert_eq!(space.view.editing_text, "");

    compose_stroke(&mut runtime, "pn");
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("pn"));
    assert_eq!(enter.view.editing_text, "");

    let unmatched = compose_stroke(&mut runtime, "zzz");
    assert!(unmatched.view.candidates.is_empty());
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("zzz"));
    assert_eq!(space.view.editing_text, "");

    compose_stroke(&mut runtime, "hs");
    let left = runtime.focus(false).unwrap();
    assert!(left.commit.is_none());
}

/// Punctuation while composing commits the top row followed by the full-width mark.
#[test]
fn stroke_punctuation_commits_the_top_row_then_the_mark() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = stroke_runtime(directory.path());

    compose_stroke(&mut runtime, "pn");
    let comma = runtime
        .dispatch(Action::Character {
            value: b',',
            shift: false,
        })
        .unwrap();
    assert!(comma.handled);
    assert_eq!(comma.commit.as_deref(), Some("人，"));
    assert_eq!(comma.view.editing_text, "");

    compose_stroke(&mut runtime, "hpn");
    let question = runtime.dispatch(Action::Punctuation(b'?')).unwrap();
    assert!(question.handled);
    assert_eq!(question.commit.as_deref(), Some("大？"));
    assert_eq!(question.view.editing_text, "");

    // The apostrophe separates no syllables under Stroke, so it is punctuation like the rest: the Windows Server and the Linux hosts send it here rather than as composition input.
    compose_stroke(&mut runtime, "pn");
    let apostrophe = runtime.dispatch(Action::Punctuation(b'\'')).unwrap();
    assert!(apostrophe.handled);
    let written = apostrophe.commit.unwrap();
    assert!(
        written.starts_with('人') && written.chars().count() == 2,
        "{written}"
    );
    assert_eq!(apostrophe.view.editing_text, "");
}

// 网址不收的符号结束网址：先上屏网址，再接上中文标点。
#[test]
fn url_mark_outside_the_url_commits_it_before_the_mark() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    type_characters(&mut runtime, "a");
    let quote = character(&mut runtime, b'"');
    assert_eq!(quote.commit.as_deref(), Some("www.a\u{201c}"));
    assert_eq!(quote.view.local_mode, "none");
}

// 删掉触发键退回组字。
#[test]
fn url_backspace_past_the_trigger_returns_to_the_composition() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(back.handled && back.commit.is_none());
    assert_eq!(back.view.local_mode, "none");
    assert_eq!(back.view.editing_text, "www");
    assert_eq!(back.view.spelling_symbols, ".@#$%&");
}

// 空格上屏网址本身，不在末尾带空格；Esc 丢弃网址不上屏，回到没有本地模式的状态。
#[test]
fn url_space_commits_the_url_alone_and_escape_discards_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    type_characters(&mut runtime, "a");
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled, "{space:?}");
    assert_eq!(space.commit.as_deref(), Some("www.a"));
    assert_eq!(space.view.local_mode, "none");
    assert!(space.view.editing_text.is_empty());

    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    type_characters(&mut runtime, "a");
    let escape = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(escape.commit.is_none(), "{escape:?}");
    assert_eq!(escape.view.local_mode, "none");
    assert!(escape.view.editing_text.is_empty());
}

/// 整句改字：左右键在整句的汉字之间移动，选中的候选替换光标处那一段，确认后上屏改好的整句。
#[test]
fn the_sentence_is_corrected_in_place_and_committed_whole() {
    let directory = tempfile::tempdir().unwrap();
    let dictionaries = directory.path().join("dictionaries");
    std::fs::create_dir_all(&dictionaries).unwrap();
    rusqlite::Connection::open(dictionaries.join(msime_engine::assets::MAIN_DICTIONARY))
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_w VALUES('wo','w','我',9000);\
             CREATE TABLE tbl_1_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_q VALUES('qu','q','去',9000);\
             CREATE TABLE tbl_1_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_b VALUES('bei','b','被',9000),('bei','b','北',5000);\
             CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_j VALUES('jing','j','经',9000),('jing','j','京',3000);\
             CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_2_b VALUES('bei''jing','bj','背景',30000),('bei''jing','bj','北京',20000);",
        )
        .unwrap();
    let options = real_engine_options(directory.path());
    let mut runtime = Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 5).unwrap();
    runtime.focus(true).unwrap();
    type_characters(&mut runtime, "woqubeijing");
    assert_eq!(texts(&runtime.view())[0], "我去背景");
    assert!(runtime.view().conversion.is_empty());

    let entered = runtime
        .dispatch(Action::Command(Command::ConversionLeft))
        .unwrap();
    assert_eq!(entered.view.conversion, "我去背景");
    assert_eq!(
        (
            entered.view.conversion_focus_start,
            entered.view.conversion_focus_end
        ),
        (3, 4)
    );
    let json = serde_json::to_value(&entered.view).unwrap();
    assert_eq!(json["conversion"], "我去背景");
    assert_eq!(json["conversion_focus_start"], 3);

    // 换了焦点，高亮回到第一个候选。
    runtime.dispatch(Action::NextCandidate).unwrap();
    let moved = runtime
        .dispatch(Action::Command(Command::ConversionLeft))
        .unwrap();
    assert_eq!(texts(&moved.view)[..2], ["背景", "北京"]);
    assert_eq!(moved.view.candidates[0].id.index, 0);
    assert_eq!(runtime.highlighted, 0);

    // 数字 2 选「北京」：替换这一段，不上屏。
    let picked = character(&mut runtime, b'2');
    assert!(picked.commit.is_none());
    assert_eq!(picked.view.conversion, "我去北京");
    assert_eq!(picked.view.conversion_focus_start, 4);
    assert!(picked.view.candidates.is_empty());
    let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("我去北京"));
    assert!(committed.view.conversion.is_empty());
    assert!(committed.view.editing_text.is_empty());

    // 回车上屏改好的汉字；它不是拼出来的英文单词，不去学英文词库（这里没有英文词库，学了就会报诊断）。
    type_characters(&mut runtime, "woqubeijing");
    runtime
        .dispatch(Action::Command(Command::ConversionLeft))
        .unwrap();
    runtime
        .dispatch(Action::Command(Command::ConversionLeft))
        .unwrap();
    character(&mut runtime, b'2');
    let entered = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(entered.commit.as_deref(), Some("我去北京"));
    assert_eq!(entered.diagnostic, None);
}

#[test]
fn moving_the_caret_does_not_change_engine_after_generation_exhaustion() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    type_characters(&mut runtime, "ni");
    runtime.generation = u64::MAX;
    let before = runtime.engine.snapshot().unwrap();

    assert!(matches!(
        runtime.set_caret(Some(1)),
        Err(RuntimeError::IdentityExhausted)
    ));
    assert_eq!(runtime.engine.snapshot().unwrap(), before);
    assert_eq!(runtime.view().caret_position, 2);
}

/// View 报告宿主设下的标点样式，缺省是弯引号、实心括号；换样式不动组字和候选。
#[test]
fn view_reports_the_applied_punctuation_marks() {
    let mut runtime = runtime();
    let json = serde_json::to_value(runtime.view()).unwrap();
    assert_eq!(
        json["punctuation_marks"],
        serde_json::json!({
            "quotes": "curly",
            "brackets": "solid",
            "enumeration_comma_backslash": true,
            "enumeration_comma_slash": false,
            "preserve_english_punctuation": [],
        })
    );
    let before = runtime.view().generation;
    runtime.set_punctuation_marks(PunctuationMarks {
        quotes: QuoteMarks::Corner,
        brackets: msime_client_core::preferences::BracketStyle::Hollow,
        ..PunctuationMarks::default()
    });
    let view = runtime.view();
    assert_eq!(view.generation, before);
    assert_eq!(
        serde_json::to_value(&view).unwrap()["punctuation_marks"],
        serde_json::json!({
            "quotes": "corner",
            "brackets": "hollow",
            "enumeration_comma_backslash": true,
            "enumeration_comma_slash": false,
            "preserve_english_punctuation": [],
        })
    );
}

#[test]
fn literal_symbol_survives_runtime_punctuation_without_early_commit() {
    for scheme in [0, 1] {
        for symbol in *b"#$%&" {
            for action in [
                Action::Character {
                    value: symbol,
                    shift: false,
                },
                Action::Punctuation(symbol),
                Action::PunctuationAscii(symbol),
            ] {
                let directory = tempfile::tempdir().unwrap();
                let mut options = real_engine_options(directory.path());
                options.scheme = scheme;
                let session = msime_engine::host::Session::new(&options).unwrap();
                let mut runtime = Runtime::new(session, 5).unwrap();
                runtime.focus(true).unwrap();
                character(&mut runtime, b'C');
                let added = runtime.dispatch(action).unwrap();
                assert!(added.handled && added.commit.is_none(), "{added:?}");
                let expected = format!("C{}", char::from(symbol));
                assert_eq!(added.view.editing_text, expected);
                assert_eq!(added.view.candidates.len(), 1);
                assert_eq!(added.view.candidates[0].text, expected);
                let selected = runtime.dispatch(Action::SelectHighlighted).unwrap();
                assert_eq!(selected.commit.as_deref(), Some(expected.as_str()));
                assert!(selected.view.editing_text.is_empty());
            }
        }
    }
}
