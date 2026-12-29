use super::*;

// 日文混输行（来源 13）按英文的规矩坐：领先时保持首位（英文已领先时第二位），云候选、AI 候选到达不挪它；不领先时坐英文的优先座位，排在英文前面。AI 候选坐第一页最后一格，这里第一页排不满，紧跟在其余行之后（#6888）。
#[test]
fn mixed_japanese_rows_keep_their_seat_like_english() {
    let seated = |words: &[&str], sources: Vec<u8>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).into()).collect(),
                codes: (0..words.len()).map(|n| format!("code-{n}")).collect(),
                sources,
                ..Fixture::default()
            },
            9,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime)
            .view
            .candidates
            .into_iter()
            .map(|candidate| candidate.text)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        seated(
            &["おはよう", "噢哈有", "哦", "云候选", "AI联想"],
            vec![13, 8, 0, 2, 3]
        ),
        vec!["おはよう", "噢哈有", "云候选", "哦", "AI联想"]
    );
    assert_eq!(
        seated(
            &["hello", "へっぉ", "何咯", "和", "云候选"],
            vec![4, 13, 8, 0, 2]
        ),
        vec!["hello", "へっぉ", "何咯", "云候选", "和"]
    );
    assert_eq!(
        seated(
            &["开始", "開始", "kaishi", "开", "云候选", "AI联想"],
            vec![0, 13, 4, 0, 2, 3]
        ),
        vec!["开始", "云候选", "開始", "kaishi", "开", "AI联想"]
    );
}

// A held piece over an emptied reading is a composition: `/` ends it as a mark on every route instead of opening a mode behind it, and a host that reads the View's symbols (Harmony) sees none to compose or pick with.
#[test]
fn a_mode_symbol_behind_a_held_phrase_ends_the_phrase() {
    let emptied = || {
        let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
        runtime.engine.idle_symbols = "/@".into();
        let id = runtime.view().candidates[0].id;
        runtime.dispatch(Action::Select(id)).unwrap();
        let kept = runtime.dispatch(Action::SegmentBackspace).unwrap();
        assert_eq!(kept.view.phrase_prefix, "海滩");
        assert!(kept.view.editing_text.is_empty());
        assert!(kept.view.spelling_symbols.is_empty());
        runtime
    };
    for action in [
        Action::Character {
            value: b'/',
            shift: false,
        },
        Action::Punctuation(b'/'),
        Action::PunctuationAscii(b'/'),
    ] {
        let mut runtime = emptied();
        let ended = runtime.dispatch(action).unwrap();
        assert!(ended.handled);
        assert_eq!(ended.commit.as_deref(), Some("海滩/"));
        assert!(ended.view.phrase_prefix.is_empty());
        assert!(ended.view.editing_text.is_empty());
        assert_eq!(ended.view.spelling_symbols, "/@");
    }
}

#[test]
fn character_width_conversion_preserves_non_ascii_and_roundtrips_ascii() {
    let full = crate::character_width::to_fullwidth("A 1!");
    assert_eq!(full, "Ａ　１！");
    assert_eq!(crate::character_width::to_halfwidth(&full), "A 1!");
    assert_eq!(crate::character_width::to_fullwidth("中文"), "中文");
}

#[test]
fn direct_local_caret_preserves_the_mode_through_runtime_edits() {
    let directory = tempfile::tempdir().unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
        .dispatch(Action::Character {
            value: b'U',
            shift: true,
        })
        .unwrap();
    type_characters(&mut runtime, "0041");
    runtime.set_caret(Some(0)).unwrap();

    let inserted = character(&mut runtime, b'+');

    assert!(
        inserted.handled && inserted.commit.is_none(),
        "{inserted:?}"
    );
    assert_eq!(inserted.view.editing_text, "U+0041");
    assert_eq!(inserted.view.caret_position, 2);
    assert_eq!(texts(&inserted.view)[0], "A");
    runtime.set_caret(Some(0)).unwrap();
    let deleted = runtime
        .dispatch(Action::Command(Command::DeleteForward))
        .unwrap();
    assert!(deleted.handled && deleted.commit.is_none());
    assert_eq!(deleted.view.editing_text, "U0041");
    assert_eq!(deleted.view.caret_position, 1);
    assert_eq!(texts(&deleted.view)[0], "A");
    let committed = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(committed.commit.as_deref(), Some("U0041"));
    assert!(committed.view.editing_text.is_empty());
}

#[test]
fn local_mode_punctuation_action_still_commits_the_prefix_with_chinese_punctuation() {
    let directory = tempfile::tempdir().unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
        .dispatch(Action::Character {
            value: b'U',
            shift: true,
        })
        .unwrap();
    let transition = runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    assert!(transition.handled);
    assert_eq!(transition.commit.as_deref(), Some("U。"));
    assert_eq!(transition.view.local_mode, "none");
}

// `/fy` hands its English to the host as a request of its own and takes the answer back as a row that commits it, under the runtime's generation guard.
#[test]
fn the_translate_command_round_trips_through_the_runtime() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    character(&mut runtime, b'/');
    assert!(runtime.command_translation().is_none());
    for value in *b"fyhello" {
        character(&mut runtime, value);
    }
    runtime.dispatch(Action::Punctuation(b'\'')).unwrap();
    for value in *b"world" {
        character(&mut runtime, value);
    }
    assert!(runtime.online_query().unwrap().is_none());
    let query = runtime
        .command_translation()
        .expect("a translation request");
    assert_eq!(query.text, "hello world");
    assert_eq!(query.generation, runtime.generation());

    let mut stale = query.clone();
    stale.generation -= 1;
    assert!(!runtime
        .apply_command_translation(&stale, "你好世界")
        .unwrap());
    assert!(!runtime.apply_command_translation(&query, "").unwrap());
    let before = runtime.view().candidates[0].id;
    assert!(runtime
        .apply_command_translation(&query, "你好世界")
        .unwrap());
    let view = runtime.view();
    assert_eq!(view.candidates[0].text, "你好世界");
    assert_eq!(view.candidates[0].annotation, "翻译");
    assert_eq!(view.candidates[1].text, "hello world");
    assert!(view.candidates[0].translation.is_none());
    // The identity moved on, so the old page's first ID cannot pick the new first row.
    assert_ne!(view.candidates[0].id, before);
    // A second answer for the same request is stale.
    assert!(!runtime.apply_command_translation(&query, "你好").unwrap());
    // Answered, the text is not asked for again when the host plans requests for the new view.
    assert!(runtime.command_translation().is_none());
    let picked = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(picked.commit.as_deref(), Some("你好世界"));
    assert_eq!(picked.view.local_mode, "none");

    // A host that forwards the request through its candidate translation path hands the answer back the same way, and it still becomes the row rather than a gloss.
    character(&mut runtime, b'/');
    for value in *b"fycat" {
        character(&mut runtime, value);
    }
    let query = runtime
        .command_translation()
        .expect("a translation request");
    assert!(runtime.apply_translations(query.generation, [("cat".to_owned(), "猫".to_owned())]));
    let view = runtime.view();
    assert_eq!(view.candidates[0].text, "猫");
    assert!(view.candidates.iter().all(|row| row.translation.is_none()));
    // Glosses for other text stay glosses.
    let generation = runtime.generation();
    assert!(runtime.apply_translations(generation, [("猫".to_owned(), "cat".to_owned())]));
    assert_eq!(
        runtime.view().candidates[0].translation.as_deref(),
        Some("cat")
    );
}

// Whether `/` and `@` open a mode follows the punctuation mode, so the view the host and the punctuation route read changes with it at once rather than at the next key.
#[test]
fn punctuation_mode_changes_refresh_the_mode_symbols() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    assert_eq!(runtime.view().spelling_symbols, "/@");
    runtime.set_chinese_punctuation_enabled(false).unwrap();
    assert!(runtime.view().spelling_symbols.is_empty());
    runtime.set_chinese_punctuation_enabled(true).unwrap();
    assert_eq!(runtime.view().spelling_symbols, "/@");
    runtime.set_punctuation_lock(2).unwrap();
    assert!(runtime.view().spelling_symbols.is_empty());
    runtime.set_punctuation_lock(0).unwrap();
    let opened = runtime.dispatch(Action::Punctuation(b'/')).unwrap();
    assert_eq!(opened.view.local_mode, "command");
}

#[test]
fn slash_and_at_open_their_modes_only_with_nothing_composed() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    assert_eq!(runtime.view().spelling_symbols, "/@");

    // The explicit punctuation route opens the mode as the character route does.
    let opened = runtime.dispatch(Action::Punctuation(b'/')).unwrap();
    assert!(opened.handled && opened.commit.is_none());
    assert_eq!(opened.view.local_mode, "command");
    assert!(opened.view.spelling_symbols.is_empty());
    assert!(!opened.view.candidates.is_empty());
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();

    let opened = character(&mut runtime, b'@');
    assert_eq!(opened.view.local_mode, "mention");
    assert_eq!(opened.view.candidates[0].text, "张三");
    let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("张三"));
    assert!(!committed.commit_context.unwrap().typing_statistics);

    // A literal ASCII mark the host chose after weighing the surrounding text never opens a mode.
    let literal = runtime.dispatch(Action::PunctuationAscii(b'/')).unwrap();
    assert_eq!(literal.view.local_mode, "none");

    // With a composition `/` is punctuation: the composition is committed with the mark after it.
    for value in *b"ab" {
        character(&mut runtime, value);
    }
    assert!(!runtime.view().spelling_symbols.contains('/'));
    let finished = runtime.dispatch(Action::Punctuation(b'/')).unwrap();
    let commit = finished.commit.unwrap();
    assert!(commit.ends_with('/'), "{commit:?}");
    assert_eq!(finished.view.local_mode, "none");
    assert!(finished.commit_context.unwrap().typing_statistics);
}

/// A Chinese scheme's text is not converted inside the modes whose text is not Chinese, and a commit carries the mode it was made in even when committing leaves that mode.
#[test]
fn script_conversion_stays_off_in_unicode_and_temporary_japanese_modes() {
    for local_mode in ["unicode", "temporary_japanese"] {
        let mut runtime = scheme_runtime(0, local_mode);
        let typed = type_key(&mut runtime);
        assert!(typed.view.chinese_text);
        assert!(!typed.view.script_conversion, "{local_mode}");
        let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
        assert!(
            !committed.commit_context.unwrap().script_conversion,
            "{local_mode}"
        );
        // Selecting returned the fixture to no local mode.
        assert!(committed.view.script_conversion);
    }
    let typed = type_key(&mut scheme_runtime(0, "emoji"));
    assert!(typed.view.script_conversion);
}

/// The literal-mark route gives a scheme the marks it spells with, as the punctuation route does, while the keys that open a local mode with nothing composed stay literal.
#[test]
fn ascii_punctuation_reaches_a_scheme_that_spells_with_marks() {
    // A scheme that opens no local mode: its listed marks are spelling, idle or composing.
    let mut runtime = Runtime::new(
        SpellingMarksEngine {
            scheme: 3,
            symbols: ",.".into(),
            text: String::new(),
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    let idle = runtime.dispatch(Action::PunctuationAscii(b',')).unwrap();
    assert!(idle.handled && idle.commit.is_none());
    assert_eq!(idle.view.editing_text, ",");
    let composing = runtime.dispatch(Action::PunctuationAscii(b'.')).unwrap();
    assert!(composing.handled && composing.commit.is_none());
    assert_eq!(composing.view.editing_text, ",.");
    // A mark the scheme does not list still ends the composition with the literal mark.
    let ended = runtime.dispatch(Action::PunctuationAscii(b'!')).unwrap();
    assert_eq!(ended.commit.as_deref(), Some(",.!"));

    // A scheme whose idle symbols open modes: the literal route never opens one.
    let mut runtime = Runtime::new(
        SpellingMarksEngine {
            scheme: 0,
            symbols: "/".into(),
            text: String::new(),
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    let literal = runtime.dispatch(Action::PunctuationAscii(b'/')).unwrap();
    assert!(literal.commit.is_none());
    assert_eq!(literal.view.editing_text, "");
}

// runtime 在把标点交给引擎前会先结束组字；只有引擎在 `spelling_symbols` 里列出的触发键才改走 `character`，所以 `www` 后的 `.` 能进入网址模式而不是先上屏。
#[test]
fn url_mode_opens_on_the_punctuation_route() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    assert_eq!(runtime.view().spelling_symbols, ".@#$%&");
    let opened = runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    assert!(opened.handled && opened.commit.is_none(), "{opened:?}");
    assert_eq!(opened.view.local_mode, "url");
    assert_eq!(opened.view.editing_text, "www.");
    type_characters(&mut runtime, "google");
    let dot = runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    assert!(dot.handled && dot.commit.is_none(), "{dot:?}");
    type_characters(&mut runtime, "com");
    let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("www.google.com"));
    let context = committed.commit_context.unwrap();
    assert_eq!(context.local_mode, "url");
    // 网址是用户打出来的，计入打字统计。
    assert!(context.typing_statistics);
    assert_eq!(committed.view.local_mode, "none");
    assert!(committed.view.editing_text.is_empty());
}

// 宿主把 `:` 当作字符送来（Character 路由）时同样进入网址模式。
#[test]
fn url_mode_opens_on_the_character_route() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "https");
    let colon = character(&mut runtime, b':');
    assert!(colon.handled && colon.commit.is_none(), "{colon:?}");
    assert_eq!(colon.view.local_mode, "url");
    type_characters(&mut runtime, "//x.com:8080/a?b=1");
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(enter.commit.as_deref(), Some("https://x.com:8080/a?b=1"));
}

// 字面标点路由（PunctuationAscii）不负责入口：宿主在这条路由上要的是字面符号，组字中的 `.` 照旧结束组字。进入网址模式后，这条路由上的网址符号都是输入。
#[test]
fn url_mode_takes_symbols_on_the_punctuation_ascii_route() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    let literal = runtime.dispatch(Action::PunctuationAscii(b'.')).unwrap();
    assert!(literal
        .commit
        .as_deref()
        .is_some_and(|text| text.ends_with('.')));
    assert_eq!(literal.view.local_mode, "none");

    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    type_characters(&mut runtime, "a");
    for value in *b"./?=&#" {
        let transition = runtime.dispatch(Action::PunctuationAscii(value)).unwrap();
        assert!(
            transition.handled && transition.commit.is_none(),
            "{:?}: {transition:?}",
            value as char
        );
    }
    assert_eq!(runtime.view().editing_text, "www.a./?=&#");
    assert_eq!(runtime.view().local_mode, "url");
}
