use super::*;

#[test]
fn wubi_candidate_shortcuts_select_current_page_on_all_character_routes() {
    for route in 0..3 {
        for (key, slot) in [(b';', 1), (b'\'', 2)] {
            let mut runtime = wubi_shortcut_runtime(6);
            runtime.dispatch(Action::NextPage).unwrap();
            let action = match route {
                0 => Action::Character {
                    value: key,
                    shift: false,
                },
                1 => Action::Punctuation(key),
                _ => Action::PunctuationAscii(key),
            };
            let transition = runtime.dispatch(action).unwrap();
            assert_eq!(transition.commit, Some(format!("合成候选{}", 3 + slot)));
            assert!(transition.view.editing_text.is_empty());
            assert!(runtime.facts().selection.is_some());
        }
    }
}

#[test]
fn wubi_candidate_shortcuts_keep_punctuation_when_disabled_or_target_is_missing() {
    for count in [0, 1, 2, 3, 4] {
        for key in *b";'" {
            let mut enabled = wubi_shortcut_runtime(count);
            let mut plain = wubi_shortcut_runtime(count);
            plain.set_wubi_candidate_selection(Default::default());
            if count > 3 {
                enabled.dispatch(Action::NextPage).unwrap();
                plain.dispatch(Action::NextPage).unwrap();
            }
            let slot = if key == b';' { 1 } else { 2 };
            let on_page = if count > 3 { count - 3 } else { count };
            if slot < on_page {
                continue;
            }
            let original = plain.dispatch(Action::PunctuationAscii(key)).unwrap();
            let actual = enabled.dispatch(Action::PunctuationAscii(key)).unwrap();
            assert_eq!(actual.handled, original.handled);
            assert_eq!(actual.commit, original.commit);
            assert_eq!(actual.view.editing_text, original.view.editing_text);
            if count == 0 {
                assert!(!actual.handled);
            } else {
                assert!(actual
                    .commit
                    .as_deref()
                    .is_some_and(|text| text.ends_with(char::from(key))));
            }
        }
    }
}

#[test]
fn wubi_candidate_shortcuts_respect_scheme_mode_focus_and_live_custom_keys() {
    for excluded in 0..4 {
        let mut runtime = wubi_shortcut_runtime(3);
        match excluded {
            0 => runtime.cached.scheme = 0,
            1 => runtime.cached.dedicated_english = true,
            2 => runtime.cached.local_mode = "url".into(),
            _ => {
                runtime.focus(false).unwrap();
            }
        }
        let result = runtime.dispatch(Action::PunctuationAscii(b';')).unwrap();
        assert_ne!(result.commit.as_deref(), Some("合成候选1"));
    }
    let mut runtime = wubi_shortcut_runtime(3);
    runtime.set_wubi_candidate_selection(
        msime_client_core::preferences::WubiCandidateSelectionPreferences {
            enabled: true,
            second_key: "/".into(),
            third_key: "?".into(),
        },
    );
    assert_eq!(runtime.wubi_candidate_selection().slot(b';'), None);
    assert_eq!(
        runtime
            .dispatch(Action::Character {
                value: b'?',
                shift: true
            })
            .unwrap()
            .commit
            .as_deref(),
        Some("合成候选2")
    );
}

#[test]
fn unique_complete_wubi_code_auto_commits_unless_a_phrase_is_being_built() {
    let create = |fixture| {
        let mut runtime = Runtime::new(fixture, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime
    };
    let mut unique = create(Fixture {
        scheme: 2,
        words: vec!["合成候选".into()],
        ..Fixture::default()
    });
    let mut last = None;
    for value in b"wqaa" {
        last = Some(
            unique
                .dispatch(Action::Character {
                    value: *value,
                    shift: false,
                })
                .unwrap(),
        );
    }
    let last = last.unwrap();
    assert_eq!(last.commit.as_deref(), Some("合成候选"));
    assert!(last.view.editing_text.is_empty());

    // The next physical key belongs to a new composition. Windows carries the
    // committed prefix through its TSF continuation payload, then replays this
    // key into the fresh composition instead of dropping it with the automatic
    // four-code commit.
    let fifth = unique
        .dispatch(Action::Character {
            value: b'b',
            shift: false,
        })
        .unwrap();
    assert!(fifth.commit.is_none());
    assert_eq!(fifth.view.editing_text, "b");

    let mut ambiguous = create(Fixture {
        scheme: 2,
        words: vec!["合成甲".into(), "合成乙".into()],
        ..Fixture::default()
    });
    for value in b"wqab" {
        ambiguous
            .dispatch(Action::Character {
                value: *value,
                shift: false,
            })
            .unwrap();
    }
    assert_eq!(ambiguous.view().editing_text, "wqab");

    let mut phrase = create(Fixture {
        scheme: 2,
        words: vec!["合成候选".into()],
        ..Fixture::default()
    });
    phrase.phrase_prefix = "合成前缀".into();
    for value in b"wqaa" {
        phrase
            .dispatch(Action::Character {
                value: *value,
                shift: false,
            })
            .unwrap();
    }
    assert_eq!(phrase.view().editing_text, "wqaa");
    assert_eq!(phrase.view().phrase_prefix, "合成前缀");
}

#[test]
fn turning_off_wubi_auto_commit_keeps_the_unique_four_code_in_the_candidate_list() {
    let create = |fixture| {
        let mut runtime = Runtime::new(fixture, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime
    };
    let type_all = |runtime: &mut Runtime<Fixture>, keys: &[u8]| {
        let mut last = None;
        for value in keys {
            last = Some(
                runtime
                    .dispatch(Action::Character {
                        value: *value,
                        shift: false,
                    })
                    .unwrap(),
            );
        }
        last.unwrap()
    };
    let unique = || Fixture {
        scheme: 2,
        words: vec!["合成候选".into()],
        ..Fixture::default()
    };

    let mut off = create(unique());
    off.set_wubi_auto_commit_unique(false);
    let last = type_all(&mut off, b"wqaa");
    assert!(last.commit.is_none());
    assert_eq!(last.view.editing_text, "wqaa");
    // 词还在候选里，等用户自己选——和关掉之前唯一的差别。
    assert_eq!(last.view.candidates.len(), 1);

    // 换回开，同一个会话里的下一个四码照旧自动上屏。
    off.set_wubi_auto_commit_unique(true);
    off.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(
        type_all(&mut off, b"wqaa").commit.as_deref(),
        Some("合成候选")
    );
}

#[test]
fn a_letter_after_a_complete_wubi_code_commits_the_first_candidate_and_starts_the_next() {
    let create = |fixture| {
        let mut runtime = Runtime::new(fixture, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime
    };
    let type_all = |runtime: &mut Runtime<Fixture>, keys: &[u8]| {
        let mut last = None;
        for value in keys {
            last = Some(
                runtime
                    .dispatch(Action::Character {
                        value: *value,
                        shift: false,
                    })
                    .unwrap(),
            );
        }
        last.unwrap()
    };

    // An ambiguous four-letter code stays open on its fourth key, and the fifth letter commits
    // the first candidate and becomes the next composition instead of being dropped.
    let mut ambiguous = create(Fixture {
        scheme: 2,
        words: vec!["合成甲".into(), "合成乙".into()],
        local_mode: "none".into(),
        ..Fixture::default()
    });
    let fourth = type_all(&mut ambiguous, b"wqab");
    assert!(fourth.commit.is_none());
    assert_eq!(fourth.view.editing_text, "wqab");
    let fifth = type_all(&mut ambiguous, b"x");
    assert_eq!(fifth.commit.as_deref(), Some("合成甲"));
    assert_eq!(
        fifth.commit_context.as_ref().map(|context| context.scheme),
        Some(2)
    );
    assert_eq!(fifth.view.editing_text, "x");

    // Shorter codes, other schemes, local modes, dedicated English and a held phrase keep the
    // letter in the composition.
    let mut short = create(Fixture {
        scheme: 2,
        words: vec!["合成甲".into(), "合成乙".into()],
        local_mode: "none".into(),
        ..Fixture::default()
    });
    let shorter = type_all(&mut short, b"wqa");
    assert_eq!(shorter.view.editing_text, "wqa");
    for (case, fixture) in [
        Fixture {
            scheme: 0,
            words: vec!["候选".into(), "后续".into()],
            local_mode: "none".into(),
            ..Fixture::default()
        },
        Fixture {
            scheme: 2,
            local_mode: "unicode".into(),
            words: vec!["合成甲".into(), "合成乙".into()],
            ..Fixture::default()
        },
        Fixture {
            scheme: 2,
            dedicated_english: true,
            words: vec!["wqab".into(), "wqabx".into()],
            local_mode: "none".into(),
            ..Fixture::default()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let mut other = create(fixture);
        let last = type_all(&mut other, b"wqabx");
        assert!(last.commit.is_none(), "case {case}");
        assert_eq!(last.view.editing_text, "wqabx", "case {case}");
    }
    let mut phrase = create(Fixture {
        scheme: 2,
        words: vec!["合成甲".into(), "合成乙".into()],
        local_mode: "none".into(),
        ..Fixture::default()
    });
    phrase.phrase_prefix = "合成前缀".into();
    let held = type_all(&mut phrase, b"wqabx");
    assert!(held.commit.is_none());
    assert_eq!(held.view.editing_text, "wqabx");

    // A four-letter code with nothing to commit is not a complete code.
    let mut unanswered = create(Fixture {
        scheme: 2,
        words: Vec::new(),
        local_mode: "none".into(),
        ..Fixture::default()
    });
    let empty = type_all(&mut unanswered, b"wqabx");
    assert!(empty.commit.is_none());
    assert_eq!(empty.view.editing_text, "wqabx");
}

#[test]
fn touch_layout_changes_atomically_with_engine_replacement() {
    let mut active = runtime();
    assert_eq!(
        active.view().touch_keyboard_layout,
        TouchKeyboardLayout::TwentySixKey
    );
    active.focus(true).unwrap();
    type_key(&mut active);
    assert!(matches!(
        active.replace_engine_with_touch_layout(runtime().engine, 2, TouchKeyboardLayout::NineKey),
        Err(RuntimeError::CompositionActive)
    ));
    assert_eq!(
        active.view().touch_keyboard_layout,
        TouchKeyboardLayout::TwentySixKey
    );
    active.dispatch(Action::Command(Command::Cancel)).unwrap();
    active
        .replace_engine_with_touch_layout(runtime().engine, 2, TouchKeyboardLayout::NineKey)
        .unwrap();
    assert_eq!(
        active.view().touch_keyboard_layout,
        TouchKeyboardLayout::NineKey
    );
    active
        .replace_engine_with_touch_layout(runtime().engine, 2, TouchKeyboardLayout::Handwriting)
        .unwrap();
    assert_eq!(
        active.view().touch_keyboard_layout,
        TouchKeyboardLayout::Handwriting
    );
}

/// 九宫格组码到上限后再按一键：先选掉首选，再把这一键接着打，按键不丢。
#[test]
fn grid_key_at_the_limit_picks_the_first_candidate_and_keeps_the_key() {
    let digit = |value| Action::Character {
        value,
        shift: false,
    };
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    runtime.set_nine_key_enabled(true).unwrap();
    runtime.engine.grid_limit = 3;
    for value in *b"644" {
        assert!(runtime.dispatch(digit(value)).unwrap().commit.is_none());
    }
    // 首选占用了全部组码：它上屏，新按的 2 开始下一段组字。
    let topped = runtime.dispatch(digit(b'2')).unwrap();
    assert!(topped.handled);
    assert_eq!(topped.commit.as_deref(), Some("candidate-0"));
    assert_eq!(topped.view.editing_text, "2");
    let selection = runtime.facts().selection.unwrap();
    assert_eq!(selection.how, SelectionHow::GridLimit);
    assert_eq!(selection.outcome, SelectionOutcome::Committed);

    // 首选只占用了一部分：剩下的组码留着，新的一键接在后面，这次选择算部分选择。
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    for value in *b"644" {
        runtime.dispatch(digit(value)).unwrap();
    }
    runtime.engine.remaining_after_select = Some("4".into());
    let partial = runtime.dispatch(digit(b'2')).unwrap();
    assert_eq!(partial.commit.as_deref(), Some("candidate-0"));
    assert_eq!(partial.view.editing_text, "42");
    assert_eq!(
        runtime.facts().selection.unwrap().outcome,
        SelectionOutcome::Partial
    );

    // 自己画词段的宿主把选掉的首选暂存进词段，和用户自己点选一样，不直接写进文档。
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    runtime.set_phrase_preedit(true);
    for value in *b"644" {
        runtime.dispatch(digit(value)).unwrap();
    }
    let held = runtime.dispatch(digit(b'2')).unwrap();
    assert!(held.handled && held.commit.is_none());
    assert_eq!(held.view.phrase_prefix, "candidate-0");
    assert_eq!(held.view.editing_text, "2");

    // 没到上限时数字照常进组码。
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    runtime.set_phrase_preedit(false);
    runtime.engine.grid_limit = 0;
    for value in *b"6442" {
        assert!(runtime.dispatch(digit(value)).unwrap().commit.is_none());
    }
    assert_eq!(runtime.view().editing_text, "6442");
}

#[test]
fn nine_key_mode_owns_digits_and_spelling_choices_are_generation_scoped() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let original_generation = runtime.view().generation;
    runtime.set_nine_key_enabled(true).unwrap();
    assert!(runtime.view().nine_key && runtime.view().generation > original_generation);
    let typed = runtime
        .dispatch(Action::Character {
            value: b'6',
            shift: false,
        })
        .unwrap();
    assert!(typed.handled && typed.commit.is_none());
    assert_eq!(
        typed.view.nine_key_spellings,
        vec!["ni".to_owned(), "mi".to_owned()]
    );
    let invalid_digit = runtime
        .dispatch(Action::Character {
            value: b'1',
            shift: false,
        })
        .unwrap();
    assert!(!invalid_digit.handled && invalid_digit.commit.is_none());
    let separator = runtime
        .dispatch(Action::Character {
            value: b'\'',
            shift: false,
        })
        .unwrap();
    assert!(!separator.handled && separator.commit.is_none());
    let generation = separator.view.generation;
    let stale = NineKeySpellingId {
        session: separator.view.session,
        generation: generation - 1,
        index: 0,
    };
    assert!(matches!(
        runtime.dispatch(Action::ChooseNineKeySpelling(stale)),
        Err(RuntimeError::StaleNineKeySpelling)
    ));
    let invalid = NineKeySpellingId {
        session: separator.view.session,
        generation,
        index: 2,
    };
    assert!(matches!(
        runtime.dispatch(Action::ChooseNineKeySpelling(invalid)),
        Err(RuntimeError::StaleNineKeySpelling)
    ));
    let selected = runtime
        .dispatch(Action::ChooseNineKeySpelling(NineKeySpellingId {
            session: separator.view.session,
            generation,
            index: 1,
        }))
        .unwrap();
    assert!(selected.handled && selected.view.editing_text == "mi");
    assert!(matches!(
        runtime.set_nine_key_enabled(false),
        Err(RuntimeError::CompositionActive)
    ));
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    runtime.set_nine_key_enabled(false).unwrap();
    assert!(!runtime.view().nine_key);
    runtime.engine.scheme = 1;
    runtime.refresh().unwrap();
    assert!(matches!(
        runtime.set_nine_key_enabled(true),
        Err(RuntimeError::InvalidNineKeyScheme)
    ));
}

/// 退格收回 14 键里的一次选词：读音是组码字母，要从 `grid_key` 打回网格，从 `character` 进就成了全拼 26 键的组字，之后 14 键的键全都不处理。同一个 14 键布局下用硬件键盘打的 26 键组字，照样从 `character` 打回去。
#[test]
fn retreating_a_fourteen_key_selection_types_the_codes_back_on_the_grid() {
    let start = |grid_keys: bool| {
        let mut runtime = runtime();
        runtime.set_phrase_preedit(true);
        runtime.focus(true).unwrap();
        runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
        runtime.engine.remaining_after_select = Some("g".into());
        for &letter in b"bug" {
            let typed = if grid_keys {
                runtime.dispatch(Action::GridKey(letter))
            } else {
                runtime.dispatch(Action::Character {
                    value: letter,
                    shift: false,
                })
            };
            assert!(typed.unwrap().handled);
        }
        let first = runtime.view().candidates[0].id;
        let held = runtime.dispatch(Action::Select(first)).unwrap();
        assert_eq!(held.view.phrase_prefix, "candidate-0");
        assert_eq!(held.view.editing_text, "g");
        runtime
    };

    let mut grid = start(true);
    let restored = grid.dispatch(Action::Command(Command::Backspace)).unwrap();
    assert!(restored.handled && restored.commit.is_none());
    assert_eq!(restored.view.key_grid, "fourteen_key");
    assert_eq!(restored.view.editing_text, "bu");
    assert!(restored.view.phrase_prefix.is_empty());
    assert_eq!(restored.view.nine_key_spellings, ["ni", "bi"]);

    let mut hardware = start(false);
    let restored = hardware
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(restored.view.editing_text, "bu");
    assert!(restored.view.nine_key_spellings.is_empty());
}

/// 九键要求方案能打九键，14 键只给全拼；组字中不能换网格。
#[test]
fn key_grid_checks_the_scheme_and_the_composition() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for grid in [None, Some(KeyGrid::NineKey), Some(KeyGrid::FourteenKey)] {
        assert!(matches!(
            runtime.set_key_grid(grid),
            Err(RuntimeError::CompositionActive)
        ));
    }
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    runtime.engine.scheme = msime_engine::SchemeType::Shuangpin as u8;
    runtime.refresh().unwrap();
    for grid in [Some(KeyGrid::NineKey), Some(KeyGrid::FourteenKey)] {
        assert!(matches!(
            runtime.set_key_grid(grid),
            Err(RuntimeError::InvalidNineKeyScheme)
        ));
    }
    runtime.engine.scheme = msime_engine::SchemeType::Zhuyin as u8;
    runtime.refresh().unwrap();
    assert!(matches!(
        runtime.set_key_grid(Some(KeyGrid::FourteenKey)),
        Err(RuntimeError::InvalidNineKeyScheme)
    ));
}

/// 九键双拼只给全拼；它的数字和九键一样是组码，引擎没有收下的数字（米旮旯 2 不用的 1 以外的键也一样）也不当选词键，而不用网格时同一个数字会选词。
#[test]
fn nine_key_shuangpin_grid_is_quanpin_only_and_its_digits_never_pick() {
    use msime_engine::{resolve_nine_key_shuangpin, NineKeyShuangpinKind};
    let table = resolve_nine_key_shuangpin(NineKeyShuangpinKind::Migala2, None).unwrap();
    let grid = Some(KeyGrid::NineKeyShuangpin(table));
    let digit = || Action::Character {
        value: b'1',
        shift: false,
    };

    let mut plain = runtime();
    plain.focus(true).unwrap();
    type_key(&mut plain);
    assert!(plain.dispatch(digit()).unwrap().commit.is_some());

    let mut grid_runtime = runtime();
    grid_runtime.focus(true).unwrap();
    grid_runtime.set_key_grid(grid).unwrap();
    assert_eq!(grid_runtime.view().key_grid, "nine_key_shuangpin");
    assert!(!grid_runtime.view().nine_key);
    type_key(&mut grid_runtime);
    let result = grid_runtime.dispatch(digit()).unwrap();
    assert!(result.commit.is_none(), "{:?}", result.commit);

    grid_runtime
        .dispatch(Action::Command(Command::Cancel))
        .unwrap();
    grid_runtime.set_key_grid(None).unwrap();
    for scheme in [
        msime_engine::SchemeType::Shuangpin,
        msime_engine::SchemeType::Zhuyin,
    ] {
        grid_runtime.engine.scheme = scheme as u8;
        grid_runtime.refresh().unwrap();
        assert!(matches!(
            grid_runtime.set_key_grid(grid),
            Err(RuntimeError::InvalidNineKeyScheme)
        ));
    }
}

#[test]
fn repeated_dedicated_english_preserves_real_grid_candidates() {
    for grid in [KeyGrid::NineKey, KeyGrid::FourteenKey] {
        let directory = tempfile::tempdir().unwrap();
        let mut runtime = ai_answer_runtime(directory.path(), 5);
        runtime.set_key_grid(Some(grid)).unwrap();
        if grid == KeyGrid::FourteenKey {
            runtime.dispatch(Action::GridKey(b'n')).unwrap();
            runtime.dispatch(Action::GridKey(b'i')).unwrap();
        } else {
            type_characters(&mut runtime, "64");
        }
        let before = runtime.view();
        assert!(!before.editing_text.is_empty());
        assert!(!before.nine_key_spellings.is_empty());
        let expected = before.candidates[0].text.clone();

        runtime.set_dedicated_english(false).unwrap();

        let after = runtime.view();
        assert_eq!(after.editing_text, before.editing_text, "{grid:?}");
        assert_eq!(after.nine_key_spellings, before.nine_key_spellings);
        assert_eq!(texts(&after), texts(&before));
        let picked = runtime
            .dispatch(Action::Select(after.candidates[0].id))
            .unwrap();
        assert_eq!(picked.commit.as_deref(), Some(expected.as_str()));
    }
}

/// 首选规则（#10018 PR3）经 runtime 到视图：引擎把落点支持、明显更优的双拼纠错整句放在第一位时，重排器不把它换下去（模型偏爱字面整句也一样），字面整句留在前三，视图只给第一位那一行标 `confident_correction`，序列化成 JSON 时也只有它带这个字段。默认参数（m_sp 无穷大）下一行都不标，JSON 与没有这个字段时相同。
#[test]
fn a_confident_shuangpin_correction_leads_the_view_and_only_it_is_marked() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = 1;
    options.autocorrect_transposition = true;
    options.autocorrect_neighbor = true;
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
    let typed = |tuning: Option<msime_engine::touch::TouchTuning>| {
        let mut session = msime_engine::host::Session::new(&options).unwrap();
        if let Some(tuning) = tuning {
            session.set_touch_tuning(tuning);
        }
        let mut runtime = Runtime::new(session, 5).unwrap();
        // 模型偏爱字面整句「没跟系」的字：它若能重排，就会把字面整句提到第一位。
        let model = favouring_model(&['没', '跟', '关', '系'], &['跟']);
        runtime.set_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
        runtime.focus(true).unwrap();
        runtime.set_key_geometry(Some(
            msime_engine::touch::KeyGeometry::new(9, &keys, None, &[]).unwrap(),
        ));
        for byte in *b"mwgfxi" {
            let [x, y, _, _] = keys[usize::from(byte - b'a')];
            // f 那一键落在 r 的键心上。
            let (x, y) = if byte == b'f' {
                (x - 5.0, y - 14.0)
            } else {
                (x, y)
            };
            let touch = runtime.key_touch(byte, 9, x, y);
            assert!(touch.is_some());
            runtime.set_key_touch(touch);
            runtime
                .dispatch(Action::Character {
                    value: byte,
                    shift: false,
                })
                .unwrap();
            runtime.set_key_touch(None);
        }
        runtime.view()
    };
    let marks = |view: &View| {
        view.candidates
            .iter()
            .map(|candidate| {
                let json = serde_json::to_value(candidate).unwrap();
                assert_eq!(
                    json.get("confident_correction").is_some(),
                    candidate.confident_correction
                );
                candidate.confident_correction
            })
            .collect::<Vec<_>>()
    };

    let tuning = msime_engine::touch::TouchTuning {
        lead_margin: 0.0,
        lead_penalty: 10.0,
        ..msime_engine::touch::TouchTuning::default()
    };
    let view = typed(Some(tuning));
    let words = texts(&view);
    assert_eq!(words[0], "没关系", "{words:?}");
    assert!(view.candidates[0].corrected);
    assert_eq!(view.candidates[0].annotation, "mwgfxi");
    assert!(words[..3].contains(&"没跟系".to_owned()), "{words:?}");
    let marked = marks(&view);
    assert!(marked[0] && marked[1..].iter().all(|marked| !marked));

    let view = typed(None);
    let words = texts(&view);
    assert_ne!(words[0], "没关系", "{words:?}");
    assert!(marks(&view).iter().all(|marked| !marked));
}

/// #10731：辅助码前导键进了视图，宿主画按键原文时才能把它插回去；两位码齐了就从 JSON 里消失。
#[test]
fn helpcode_trigger_reaches_the_view_json() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.helpcode = true;
    options.helpcode_trigger_key = Some(b';');
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    let mut press = |value: u8| {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap()
    };
    press(b'n');
    let typed = press(b'i');
    assert!(serde_json::to_value(&typed.view).unwrap()["helpcode_trigger"].is_null());
    let entered = press(b';');
    assert!(entered.handled);
    assert_eq!(entered.view.editing_text, "ni");
    assert_eq!(entered.view.preedit, "ni;");
    assert_eq!(entered.view.preedit_caret, 3);
    assert_eq!(
        serde_json::to_value(&entered.view).unwrap()["helpcode_trigger"],
        serde_json::json!({"key": ";", "position": 2})
    );
    let one = press(b'f');
    assert_eq!(one.view.editing_text, "niF");
    assert_eq!(one.view.preedit, "ni';F");
    let two = press(b'r');
    assert_eq!(two.view.helpcode_trigger, None);
    assert!(serde_json::to_value(&two.view)
        .unwrap()
        .get("helpcode_trigger")
        .is_none());
}

#[test]
fn wubi_literal_marks_do_not_open_table_modes() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = 2;
    options.local_command = true;
    options.local_mention = true;
    options.command_table = vec![msime_engine::CommandTableEntry {
        trigger: "sig".into(),
        title: "签名".into(),
        template: "张三".into(),
    }];
    options.mention_entries = vec![msime_engine::MentionEntry {
        phone: String::new(),
        text: "张三".into(),
        key: "zhang'san".into(),
    }];
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    assert_eq!(runtime.view().spelling_symbols, "/@");

    let literal = runtime.dispatch(Action::PunctuationAscii(b'/')).unwrap();
    assert_eq!(literal.view.local_mode, "none");
    let opened = runtime.dispatch(Action::Punctuation(b'/')).unwrap();
    assert_eq!(opened.view.local_mode, "command");
}

#[test]
fn a_wubi_wildcard_four_code_never_tops_on_the_fifth_key() {
    for profile in [0, 1, 2] {
        for mixed in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let mut options = real_engine_options(directory.path());
            options.scheme = 2;
            options.wubi_profile = profile;
            options.wubi_z_wildcard = true;
            options.wubi_mixed_pinyin = mixed;
            options.mixed_english = false;
            rusqlite::Connection::open(
                std::path::Path::new(&options.dictionaries)
                    .join(msime_engine::assets::MAIN_DICTIONARY),
            )
            .unwrap()
            .execute_batch(
                "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO wubi86 VALUES('wqty','合成甲',100),('wqry','合成乙',90);
                 CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO wubi98 SELECT * FROM wubi86;
                 CREATE TABLE wubixsj(key TEXT,value TEXT,weight INTEGER);
                 INSERT INTO wubixsj SELECT * FROM wubi86;",
            )
            .unwrap();
            let mut runtime =
                Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 5).unwrap();
            runtime.focus(true).unwrap();
            for value in b"wqzy" {
                assert!(character(&mut runtime, *value).commit.is_none());
            }
            assert_eq!(runtime.view().editing_text, "wqzy");
            assert_eq!(runtime.view().candidates[0].text, "合成甲");
            let next = character(&mut runtime, b'e');
            assert!(next.commit.is_none(), "{next:?}");
            // 纯五笔保留四码上限；混输可以继续增长，但都不能把猜码当作已确认编码提交。
            assert!(next.view.editing_text.starts_with("wqzy"));
        }
    }
}

#[test]
fn mixed_wubi_continues_a_pinyin_reading_past_a_native_four_code() {
    for profile in [0, 1, 2] {
        for mixed in [false, true] {
            for (next, shift, continues) in [
                (b'i', false, true),
                (b'x', false, false),
                (b'I', true, false),
            ] {
                let directory = tempfile::tempdir().unwrap();
                let mut options = real_engine_options(directory.path());
                options.scheme = 2;
                options.wubi_profile = profile;
                options.wubi_mixed_pinyin = mixed;
                options.mixed_english = false;
                rusqlite::Connection::open(
                    std::path::Path::new(&options.dictionaries)
                        .join(msime_engine::assets::MAIN_DICTIONARY),
                )
                .unwrap()
                .execute_batch(
                    "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                        INSERT INTO wubi86 VALUES('guiy','合成甲',100),('guiy','合成乙',90);
                        CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
                        INSERT INTO wubi98 SELECT * FROM wubi86;
                        CREATE TABLE wubixsj(key TEXT,value TEXT,weight INTEGER);
                        INSERT INTO wubixsj SELECT * FROM wubi86;
                        CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                        INSERT INTO tbl_2_g VALUES('gui''yi','gy','合成',1000);",
                )
                .unwrap();
                let mut runtime =
                    Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 1).unwrap();
                runtime.focus(true).unwrap();
                for value in b"guiy" {
                    let typed = runtime
                        .dispatch(Action::Character {
                            value: *value,
                            shift: false,
                        })
                        .unwrap();
                    assert!(typed.commit.is_none());
                }
                assert!(runtime
                    .view()
                    .candidates
                    .iter()
                    .all(|row| row.text != "合成"));
                let typed = runtime
                    .dispatch(Action::Character { value: next, shift })
                    .unwrap();
                if mixed && continues {
                    assert!(typed.commit.is_none(), "{typed:?}");
                    assert_eq!(typed.view.editing_text, "guiyi");
                    assert!(typed.view.candidates.iter().any(|row| row.text == "合成"));
                    let id = typed
                        .view
                        .candidates
                        .iter()
                        .find(|row| row.text == "合成")
                        .unwrap()
                        .id;
                    let selected = runtime.dispatch(Action::Select(id)).unwrap();
                    assert_eq!(selected.commit.as_deref(), Some("合成"));
                } else {
                    assert!(typed.commit.as_deref().unwrap().starts_with("合成甲"));
                    assert_ne!(typed.view.editing_text, "guiyi");
                }
            }
        }
    }
}

/// #10696：四码唯一自动上屏和第五码顶字是两个开关。只关前者时，完整四码之后再敲字母仍按顶字上屏首选，看起来像自动上屏没关掉；两个都关、混输开着时，这串字母才整串留在组字里，回车按原样上屏，空格仍选首选。混输关着时纯五笔没有地方放第五个字母，照旧顶字，不丢键。
#[test]
fn wubi_fifth_letter_stays_in_the_composition_only_when_top_commit_is_off_and_mixed_is_on() {
    let start = |mixed: bool, unique: bool, top: bool| {
        let directory = tempfile::tempdir().unwrap();
        let mut options = real_engine_options(directory.path());
        options.scheme = 2;
        options.wubi_mixed_pinyin = mixed;
        options.mixed_english = false;
        rusqlite::Connection::open(
            std::path::Path::new(&options.dictionaries).join(msime_engine::assets::MAIN_DICTIONARY),
        )
        .unwrap()
        .execute_batch(
            "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                INSERT INTO wubi86 VALUES('wqaa','合成甲',100),('eeee','合成乙',100);",
        )
        .unwrap();
        let mut runtime =
            Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 5).unwrap();
        runtime.set_wubi_auto_commit_unique(unique);
        runtime.set_wubi_fifth_code_top_commit(top);
        runtime.focus(true).unwrap();
        (directory, runtime)
    };
    let type_key = |runtime: &mut Runtime<msime_engine::host::Session>, value: u8| {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap()
    };

    // 出厂设置（两个开关都开）：第四键就把唯一的词上屏。
    let (_directory, mut runtime) = start(true, true, true);
    let committed: Vec<_> = b"wqaa"
        .iter()
        .filter_map(|value| type_key(&mut runtime, *value).commit)
        .collect();
    assert_eq!(committed, ["合成甲"]);

    for mixed in [false, true] {
        for top in [false, true] {
            // 自动上屏关掉：四码停在候选里。
            let (_directory, mut runtime) = start(mixed, false, top);
            for value in b"wqaa" {
                assert!(type_key(&mut runtime, *value).commit.is_none());
            }
            assert_eq!(runtime.view().editing_text, "wqaa");
            assert_eq!(runtime.view().candidates[0].text, "合成甲");
            let fifth = type_key(&mut runtime, b'e');
            if mixed && !top {
                assert!(fifth.commit.is_none(), "{fifth:?}");
                assert_eq!(fifth.view.editing_text, "wqaae");
                let raw = runtime
                    .dispatch(Action::Command(Command::CommitRaw))
                    .unwrap();
                assert_eq!(raw.commit.as_deref(), Some("wqaae"));
            } else {
                // 顶字：首选上屏，第五个字母开始下一组编码。
                assert_eq!(
                    fifth.commit.as_deref(),
                    Some("合成甲"),
                    "mixed={mixed} top={top}"
                );
                assert_eq!(fifth.view.editing_text, "e");
            }
        }
    }
}

#[test]
fn a_capital_after_a_complete_wubi_code_commits_the_word_and_keeps_the_letter() {
    let directory = tempfile::tempdir().unwrap();
    let dictionaries = directory.path().join("dictionaries");
    std::fs::create_dir_all(&dictionaries).unwrap();
    rusqlite::Connection::open(dictionaries.join(msime_engine::assets::MAIN_DICTIONARY))
        .unwrap()
        .execute_batch(
            "CREATE TABLE wubi86(key TEXT, value TEXT, weight INTEGER);\
             INSERT INTO wubi86 VALUES('gege','工',100),('gege','或',50);",
        )
        .unwrap();
    let wubi = |quick_phrase: bool| {
        let mut options = real_engine_options(directory.path());
        options.scheme = 2;
        options.local_quick_phrase = quick_phrase;
        let mut runtime =
            Runtime::new(msime_engine::host::Session::new(&options).unwrap(), 5).unwrap();
        runtime.focus(true).unwrap();
        type_characters(&mut runtime, "gege");
        assert_eq!(runtime.view().editing_text, "gege");
        assert_eq!(texts(&runtime.view())[..2], ["工", "或"]);
        runtime
    };

    let mut off = wubi(false);
    for value in *b"AK" {
        let topped = character(&mut off, value);
        let letter = char::from(value);
        assert!(topped.handled, "{letter}: {topped:?}");
        assert_eq!(
            topped.commit.as_deref(),
            Some(format!("工{letter}").as_str()),
            "{letter}"
        );
        assert_eq!(
            topped.commit_context.as_ref().map(|context| context.scheme),
            Some(2),
            "{letter}"
        );
        assert!(topped.view.editing_text.is_empty(), "{letter}: {topped:?}");
        assert_eq!(topped.view.local_mode, "none", "{letter}");
        type_characters(&mut off, "gege");
    }
    let next = character(&mut off, b'g');
    assert_eq!(next.commit.as_deref(), Some("工"));
    assert_eq!(next.view.editing_text, "g");

    let mut on = wubi(true);
    let opened = character(&mut on, b'K');
    assert!(opened.handled, "{opened:?}");
    assert_eq!(opened.commit.as_deref(), Some("工"));
    assert_eq!(opened.view.local_mode, "quick_phrase");
    assert_eq!(opened.view.editing_text, "K");
}

/// 双拼的纠错整句不抢首选（#6034）：同一张带纠错行的表在双拼下，纠错行既不会被模型提到首位，也不会让词典命中失去豁免；全拼下两者都会发生。
#[test]
fn a_shuangpin_correction_is_never_promoted_and_keeps_the_dictionary_exemption() {
    let shuangpin = msime_engine::SchemeType::Shuangpin as u8;
    // 模型偏爱纠错行：全拼允许它领先，双拼不允许。
    assert_eq!(typed_dyn_favouring(0, false, &['顿']), ["顿", "态", "太快"]);
    assert_eq!(
        typed_dyn_favouring(shuangpin, false, &['顿']),
        ["态", "太快", "顿"]
    );
    // 模型偏爱另一条未纠错的行：全拼下纠错行撤掉了态的豁免，双拼下态仍是受信任的词典命中。
    assert_eq!(
        typed_dyn_with_reranker(shuangpin, false),
        ["态", "太快", "顿"]
    );
}

#[test]
fn a_wubi_auto_commit_survives_a_failed_refresh() {
    let mut runtime = Runtime::new(
        FailsAfterCommit {
            inner: Fixture {
                scheme: 2,
                words: vec!["合成候选".into()],
                ..Fixture::default()
            },
            committed: false,
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    let mut last = None;
    for value in b"wqaa" {
        last = Some(
            runtime
                .dispatch(Action::Character {
                    value: *value,
                    shift: false,
                })
                .unwrap(),
        );
    }
    let last = last.unwrap();
    assert_eq!(last.commit.as_deref(), Some("合成候选"));
    assert!(last
        .diagnostic
        .as_deref()
        .is_some_and(|diagnostic| diagnostic.starts_with("Candidate refresh failed")));
}

/// #10085：粤语双拼打 `sxcr` 后点「上」，经宿主点选候选同一条 `Action::Select` 路线上屏的是「上」，不是编码 `sx`；剩下的 `cr` 继续组字并给出「傳」。「粤语」自动识别和独立「粤语双拼」两个入口都走一遍。
#[test]
fn cantonese_shuangpin_tap_commits_the_word_and_keeps_the_rest_composing() {
    for force in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("msime-cantonese.db");
        {
            use msime_engine::language_dictionary::{
                FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA,
            };
            let connection = rusqlite::Connection::open(&path).unwrap();
            connection.execute_batch(SCHEMA).unwrap();
            connection
                .execute(
                    "INSERT INTO metadata VALUES (?1, ?2)",
                    (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
                )
                .unwrap();
            connection
                .execute_batch(
                    "INSERT INTO syllables VALUES ('soeng'),('soek'),('cyun'),('cyut'),('cuk');\
                     INSERT INTO entries VALUES ('soeng cyun','相傳',978),('soeng','上',9000),('soeng','相',5000),('soek','削',200),('cyun','傳',3000),('cuk','速',2000);",
                )
                .unwrap();
        }
        let mut options = real_engine_options(directory.path());
        options.scheme = CANTONESE_SCHEME;
        options.cantonese_dictionary = path.to_str().unwrap().to_owned();
        options.force_cantonese_shuangpin = force;
        let session = msime_engine::host::Session::new(&options).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();

        let typed = compose_cantonese(&mut runtime, "sxcr");
        assert_eq!(typed.view.editing_text, "sx cr", "force={force}");
        assert_eq!(
            texts(&typed.view),
            ["相傳", "上", "相", "削"],
            "force={force}"
        );
        let id = typed.view.candidates[1].id;
        let picked = runtime.dispatch(Action::Select(id)).unwrap();
        assert_eq!(picked.commit.as_deref(), Some("上"), "force={force}");
        assert_eq!(picked.view.editing_text, "cr", "force={force}");
        assert_eq!(texts(&picked.view), ["傳", "速"], "force={force}");
        let id = picked.view.candidates[0].id;
        let rest = runtime.dispatch(Action::Select(id)).unwrap();
        assert_eq!(rest.commit.as_deref(), Some("傳"), "force={force}");
        assert_eq!(rest.view.editing_text, "", "force={force}");
    }
}

/// 注音九键：方案 6 接受九键模式，数字和声调字母拼音节，空格命令是一声；候选读音和全拼九键一样按代次校验，选读音只钉住读音、不提交。
#[test]
fn zhuyin_nine_key_spells_with_digits_and_scopes_reading_choices_by_generation() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());
    runtime.set_nine_key_enabled(true).unwrap();
    let idle = runtime.view();
    assert!(idle.nine_key);
    assert_eq!(idle.spelling_symbols, "1234567890");

    let typed = compose_zhuyin(&mut runtime, "28c39c17");
    assert_eq!(typed.view.preedit, "你好17");
    assert_eq!(typed.view.spelling_symbols, "1234567890 ");
    // 空格命令在九键下也是一声。
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled && space.commit.is_none());
    assert_eq!(space.view.preedit, "你好媽");
    assert_eq!(space.view.editing_text, "28c39c17 ");
    assert_eq!(space.view.nine_key_spellings, ["ㄋㄧˇ", "ㄌㄧˇ"]);
    assert!(space.view.candidates.is_empty());

    let generation = space.view.generation;
    let id = |generation, index| NineKeySpellingId {
        session: space.view.session,
        generation,
        index,
    };
    assert!(matches!(
        runtime.dispatch(Action::ChooseNineKeySpelling(id(generation - 1, 0))),
        Err(RuntimeError::StaleNineKeySpelling)
    ));
    assert!(matches!(
        runtime.dispatch(Action::ChooseNineKeySpelling(id(generation, 2))),
        Err(RuntimeError::StaleNineKeySpelling)
    ));
    let chosen = runtime
        .dispatch(Action::ChooseNineKeySpelling(id(generation, 1)))
        .unwrap();
    assert!(chosen.handled && chosen.commit.is_none());
    assert_eq!(chosen.view.preedit, "李好媽");
    assert!(chosen.view.nine_key_spellings.is_empty());

    assert!(matches!(
        runtime.set_nine_key_enabled(false),
        Err(RuntimeError::CompositionActive)
    ));
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(enter.commit.as_deref(), Some("李好媽"));
    runtime.set_nine_key_enabled(false).unwrap();
    assert!(!runtime.view().nine_key);
    assert_eq!(runtime.view().spelling_symbols, "125890,./;-");
}

// 五笔码长上限是 4，`http` 后的 `s` 本会被拒绝；这里直接进入网址模式，空码的 `http` 也不会被顶字上屏。
#[test]
fn url_https_opens_on_the_fifth_wubi_letter() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 2);
    type_characters(&mut runtime, "http");
    assert_eq!(runtime.view().editing_text, "http");
    let s = character(&mut runtime, b's');
    assert!(s.handled && s.commit.is_none(), "{s:?}");
    assert_eq!(s.view.local_mode, "url");
    assert_eq!(s.view.editing_text, "https");
    let colon = runtime.dispatch(Action::Punctuation(b':')).unwrap();
    assert!(colon.handled && colon.commit.is_none(), "{colon:?}");
    assert_eq!(runtime.view().editing_text, "https:");
}

#[test]
fn wubi_fourteen_key_reports_the_grid_and_the_top_code() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = wubi_grid_runtime(directory.path());
    let view = grid_keys(&mut runtime, b"wq").view;
    assert_eq!(view.key_grid, "fourteen_key");
    assert_eq!(view.candidates[0].text, "你");
    assert_eq!(view.nine_key_reading, "wq");
    assert!(view.nine_key_spellings.is_empty());
    assert_eq!(view.editing_text, "qq");
}

/// 四码之后的一键先顶首选，再开始下一组编码；「第五码顶字」关着也一样，因为 14 键没有混输拼音可以容纳这一键。
#[test]
fn wubi_fourteen_key_tops_the_first_candidate_on_a_fifth_key() {
    for top_commit in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let mut runtime = wubi_grid_runtime(directory.path());
        runtime.set_wubi_fifth_code_top_commit(top_commit);
        grid_keys(&mut runtime, b"wqiy");
        let topped = runtime.dispatch(Action::GridKey(b'v')).unwrap();
        assert_eq!(topped.commit.as_deref(), Some("你"), "{top_commit}");
        assert_eq!(topped.view.editing_text, "c");
        let next = runtime.dispatch(Action::GridKey(b'b')).unwrap();
        assert_eq!(next.view.candidates[0].text, "好");
    }
}

#[test]
fn wubi_fourteen_key_auto_commits_a_unique_fourth_code() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = wubi_grid_runtime(directory.path());
    let committed = grid_keys(&mut runtime, b"zxzx");
    assert_eq!(committed.commit.as_deref(), Some("纟"));
    assert!(committed.view.editing_text.is_empty());

    runtime.set_wubi_auto_commit_unique(false);
    let kept = grid_keys(&mut runtime, b"zxzx");
    assert!(kept.commit.is_none());
    assert_eq!(kept.view.editing_text, "xxxx");
}

/// 14 键的组码不是可上屏的字母：原样上屏从高亮行结束组字，与全拼 14 键相同。
#[test]
fn wubi_fourteen_key_commit_raw_finishes_from_the_highlighted_row() {
    for command in [Command::CommitRaw, Command::CommitRawWithoutLearning] {
        let directory = tempfile::tempdir().unwrap();
        let mut runtime = wubi_grid_runtime(directory.path());
        grid_keys(&mut runtime, b"wq");
        let highlighted = runtime.dispatch(Action::NextCandidate).unwrap().view;
        let expected = highlighted.candidates[1].text.clone();
        assert_eq!(expected, "多");
        let committed = runtime.dispatch(Action::Command(command)).unwrap();
        assert_eq!(committed.commit.as_deref(), Some("多"), "{command:?}");
        assert!(committed.view.editing_text.is_empty());
    }
}

#[test]
fn the_fourteen_key_grid_is_offered_to_quanpin_and_wubi_only() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = wubi_grid_runtime(directory.path());
    runtime.set_key_grid(None).unwrap();
    assert!(runtime.set_key_grid(Some(KeyGrid::FourteenKey)).is_ok());
    assert!(matches!(
        runtime.set_key_grid(Some(KeyGrid::EighteenKey)),
        Err(RuntimeError::InvalidNineKeyScheme)
    ));
}
