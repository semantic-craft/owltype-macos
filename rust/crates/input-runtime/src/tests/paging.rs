use super::*;

#[test]
fn second_third_candidate_shortcuts_select_current_page_on_all_character_routes() {
    for route in 0..3 {
        for (key, slot) in [(b';', 1), (b'\'', 2)] {
            let mut runtime = second_third_runtime(6);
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
fn display_page_only_holds_for_its_own_generation() {
    let mut runtime = second_third_runtime(10);
    let generation = runtime.view().generation;
    // 过期的一代、越界的座位都不接受，原有显示页保持不变。
    assert!(!runtime.set_display_page(generation + 1, vec![4, 5]));
    assert!(!runtime.set_display_page(generation, vec![4, 10]));
    assert!(runtime.display_page.is_none());
    assert!(runtime.set_display_page(generation, vec![4, 5, 6]));
    // 空列表清掉，回到固定页。
    assert!(runtime.set_display_page(generation, Vec::new()));
    assert_eq!(
        runtime.translation_candidates().unwrap().candidates.len(),
        3
    );
    // 组字推进到新的一代后，旧的显示页不再起作用。
    assert!(runtime.set_display_page(generation, vec![4, 5, 6]));
    runtime
        .dispatch(Action::Character {
            value: b'a',
            shift: false,
        })
        .unwrap();
    assert_ne!(runtime.view().generation, generation);
    let texts: Vec<_> = runtime
        .translation_candidates()
        .unwrap()
        .candidates
        .into_iter()
        .map(|candidate| candidate.text)
        .collect();
    assert_eq!(texts, ["合成候选0", "合成候选1", "合成候选2"]);
}

/// #6888：第一条 AI 候选坐第一页最后一格（下标 `page_size - 1`），回答到达时这一页前面的格子一格都不动，原来在最后一格的候选挪到下一页；第一页排不满时紧跟在其余行之后，多出来的 AI 候选排在整个列表最后。每页只有一格时坐下标 1，不顶掉首选。
#[test]
fn the_first_ai_candidate_takes_the_last_slot_of_the_first_page() {
    // （词，来源，固定位置）
    let listed = |page_size: u8, rows: &[(&str, u8, u8)]| -> Vec<String> {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                local_mode: "none".into(),
                words: rows.iter().map(|(word, _, _)| (*word).into()).collect(),
                codes: (0..rows.len()).map(|n| format!("code-{n}")).collect(),
                sources: rows.iter().map(|(_, source, _)| *source).collect(),
                positions: rows.iter().map(|(_, _, position)| *position).collect(),
                ..Fixture::default()
            },
            page_size,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        type_key(&mut runtime);
        runtime.cached.candidates.clone()
    };
    // 回答到达之前的列表：同一个引擎答案去掉 AI 行。
    let before = |page_size: u8, rows: &[(&str, u8, u8)]| {
        let local: Vec<(&str, u8, u8)> = rows
            .iter()
            .copied()
            .filter(|(_, source, _)| *source != 3)
            .collect();
        listed(page_size, &local)
    };
    let local = |words: &[&'static str]| -> Vec<(&'static str, u8, u8)> {
        words.iter().map(|word| (*word, 0, 0)).collect()
    };
    let ai = |words: &[&'static str]| -> Vec<(&'static str, u8, u8)> {
        words.iter().map(|word| (*word, 3, 0)).collect()
    };

    let mut rows = local(&[
        "本一", "本二", "本三", "本四", "本五", "本六", "本七", "本八",
    ]);
    rows.extend(ai(&["智一", "智二", "智三"]));
    let after = listed(5, &rows);
    assert_eq!(
        after,
        [
            "本一", "本二", "本三", "本四", "智一", "本五", "本六", "本七", "本八", "智二", "智三"
        ]
    );
    assert_eq!(after[..4], before(5, &rows)[..4]);
    // 每页九个（Windows、iOS、HarmonyOS 的上限）时坐下标 8；每页十个时第一页排不满，紧跟在本地候选之后。
    assert_eq!(listed(9, &rows)[8], "智一");
    assert_eq!(listed(10, &rows)[8..11], ["智一", "智二", "智三"]);
    assert_eq!(listed(10, &rows)[..8], before(10, &rows)[..]);
    // 每页一个：不顶掉首选，坐下标 1。
    assert_eq!(listed(1, &rows)[..3], ["本一", "智一", "本二"]);

    // 引擎把 AI 行排在别处时照样归位。
    let scattered = [
        ("本一", 0, 0),
        ("智一", 3, 0),
        ("本二", 0, 0),
        ("本三", 0, 0),
        ("本四", 0, 0),
        ("本五", 0, 0),
        ("本六", 0, 0),
        ("智二", 3, 0),
    ];
    assert_eq!(
        listed(5, &scattered),
        ["本一", "本二", "本三", "本四", "智一", "本五", "本六", "智二"]
    );

    // 有云候选时其余行照常按云候选的座位排，AI 行不进那张表，第一页前四格与回答到达之前相同。
    let mixed = [
        ("本一", 0, 0),
        ("云", 2, 0),
        ("本二", 0, 0),
        ("英一", 4, 0),
        ("😀", 6, 0),
        ("本三", 0, 0),
        ("本四", 0, 0),
        ("本五", 0, 0),
        ("智一", 3, 0),
        ("智二", 3, 0),
    ];
    let after = listed(5, &mixed);
    assert_eq!(
        after,
        [
            "本一", "云", "英一", "😀", "智一", "本二", "本三", "本四", "本五", "智二"
        ]
    );
    assert_eq!(after[..4], before(5, &mixed)[..4]);

    // 固定位置的英文只在其余行里归位，第一条 AI 候选仍在第一页最后一格。
    let fixed = |position: u8| {
        [
            ("本一", 0, 0),
            ("云", 2, 0),
            ("本二", 0, 0),
            ("本三", 0, 0),
            ("本四", 0, 0),
            ("本五", 0, 0),
            ("英", 4, position),
            ("智", 3, 0),
        ]
    };
    let after = listed(5, &fixed(2));
    assert_eq!(
        after,
        ["本一", "英", "云", "本二", "智", "本三", "本四", "本五"]
    );
    assert_eq!(after[..4], before(5, &fixed(2))[..4]);
    // 固定在第一页最后一格的英文和那里的本地候选一样，回答到达后让到下一页。
    assert_eq!(
        before(5, &fixed(5)),
        ["本一", "云", "本二", "本三", "英", "本四", "本五"]
    );
    assert_eq!(
        listed(5, &fixed(5)),
        ["本一", "云", "本二", "本三", "智", "英", "本四", "本五"]
    );
}

#[test]
fn candidate_codes_follow_candidates_in_page_and_complete_snapshots() {
    let mut runtime = Runtime::new(
        Fixture {
            scheme: 2,
            dedicated_english: false,
            key_grid: None,
            nine_key_spellings: Vec::new(),
            local_mode: "none".into(),
            words: vec!["甲".into(), "乙".into()],
            codes: vec!["ab".into(), "ac".into()],
            text: String::new(),
            snapshot_fails: false,
            balanced_openings: Vec::new(),
            cache_resets: 0,
            context_resets: 0,
            withheld: Vec::new(),
            sources: Vec::new(),
            remaining_after_select: None,
            positions: Vec::new(),
            contests: Vec::new(),
            static_evidence: Vec::new(),
            reading: String::new(),
            spelling_symbols: String::new(),
            microsoft_shuangpin: false,
            first_page_rows: 0,
            grid_limit: 0,
            multilingual_conversion: None,
            edge_commits: None,
            grid_helpcode_constrained: false,
        },
        2,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view;
    assert_eq!(page.candidates[0].code, "ab");
    assert_eq!(page.candidates[1].code, "ac");
    let snapshot = runtime.all_candidates();
    assert_eq!(snapshot.candidates[0].code, "ab");
    assert_eq!(snapshot.candidates[1].code, "ac");
    assert!(snapshot.reading.is_empty());
    let serialized = serde_json::to_value(snapshot).unwrap();
    assert_eq!(serialized["candidates"][1]["code"], "ac");
    assert_eq!(serialized["reading"], "");
}

#[test]
fn paging_and_selection_use_global_engine_indices() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let page = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(page.page, 1);
    assert_eq!(page.page_count, 3);
    assert_eq!(page.candidates[0].annotation, "(5)");
    assert_eq!(page.candidates[0].text, "candidate-5");
    let result = runtime
        .dispatch(Action::Select(page.candidates[2].id))
        .unwrap();
    assert_eq!(result.commit.as_deref(), Some("candidate-7"));
    assert!(result.view.candidates.is_empty());
}

#[test]
fn punctuation_finishes_highlighted_candidate_and_remaining_segments() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    let result = runtime
        .dispatch(Action::Character {
            value: b',',
            shift: false,
        })
        .unwrap();
    assert_eq!(
        result.commit.as_deref(),
        Some("candidate-5-remaining-segments，")
    );
    assert!(result.handled && result.view.editing_text.is_empty());
}

#[test]
fn ascii_punctuation_finishes_highlighted_candidate_for_keypad_marks() {
    for mark in *b".-+/*" {
        let mut runtime = runtime();
        runtime.focus(true).unwrap();
        type_key(&mut runtime);
        let result = runtime.dispatch(Action::PunctuationAscii(mark)).unwrap();
        let expected = format!("candidate-0-remaining-segments{}", mark as char);
        assert_eq!(result.commit.as_deref(), Some(expected.as_str()));
        assert!(result.handled && result.view.editing_text.is_empty());
    }
}

#[test]
fn number_keys_select_the_visible_page_and_pass_through_when_idle() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    assert!(
        !runtime
            .dispatch(Action::Character {
                value: b'2',
                shift: false
            })
            .unwrap()
            .handled
    );
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    let result = runtime
        .dispatch(Action::Character {
            value: b'2',
            shift: false,
        })
        .unwrap();
    assert_eq!(result.commit.as_deref(), Some("candidate-6"));
}

#[test]
fn fourteen_key_raw_commit_variants_use_the_real_highlighted_candidate() {
    for command in [Command::CommitRaw, Command::CommitRawWithoutLearning] {
        let directory = tempfile::tempdir().unwrap();
        let mut runtime = ai_answer_runtime(directory.path(), 5);
        runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
        runtime.dispatch(Action::GridKey(b'n')).unwrap();
        runtime.dispatch(Action::GridKey(b'i')).unwrap();
        let highlighted = runtime.dispatch(Action::NextCandidate).unwrap().view;
        let expected = highlighted.candidates[1].text.clone();
        assert!(highlighted.candidates[1].highlighted);
        assert_ne!(expected, highlighted.candidates[0].text);

        let committed = runtime.dispatch(Action::Command(command)).unwrap();

        assert_eq!(
            committed.commit.as_deref(),
            Some(expected.as_str()),
            "{command:?}"
        );
        assert!(committed.view.editing_text.is_empty());
        assert!(committed.view.candidates.is_empty());

        // 九键数字与 14 键布局下的硬件字母仍按原文上屏。
        runtime.set_key_grid(Some(KeyGrid::NineKey)).unwrap();
        type_characters(&mut runtime, "64");
        let digits = runtime.dispatch(Action::Command(command)).unwrap();
        assert_eq!(digits.commit.as_deref(), Some("64"));
        runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
        type_characters(&mut runtime, "ni");
        let letters = runtime.dispatch(Action::Command(command)).unwrap();
        assert_eq!(letters.commit.as_deref(), Some("ni"));
    }
}

#[test]
fn unavailable_numeric_slot_does_not_jump_back_to_first_page() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    runtime.dispatch(Action::NextPage).unwrap();
    let result = runtime
        .dispatch(Action::Character {
            value: b'9',
            shift: false,
        })
        .unwrap();
    assert!(result.handled && result.commit.is_none());
    assert_eq!(result.view.page, 2);
}

#[test]
fn engine_mode_is_authoritative_and_resets_old_highlight() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    runtime.engine.local_mode = "unicode".into();
    let result = runtime
        .dispatch(Action::Character {
            value: b'0',
            shift: false,
        })
        .unwrap();
    assert_eq!(result.view.local_mode, "unicode");
    assert_eq!(result.view.page, 0);
    assert!(!result.view.editing_text.starts_with('U'));
}

#[test]
fn dedicated_english_state_resets_highlight_without_guessing_from_text() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    let text = runtime.view().editing_text;
    assert!(!runtime.view().dedicated_english);
    assert_eq!(runtime.view().page, 1);
    runtime.engine.dedicated_english = true;
    runtime.refresh().unwrap();
    assert!(runtime.view().dedicated_english);
    assert_eq!(runtime.view().page, 0);
    assert_eq!(runtime.view().editing_text, text);
    assert_eq!(runtime.view().local_mode, "none");
    runtime.engine.dedicated_english = false;
    runtime.refresh().unwrap();
    assert!(!runtime.view().dedicated_english);
}

/// 固定到后面的槽位会把被操作的行挪走；高亮必须跟着它，下一次取消才会删同一条。
#[test]
fn fixing_a_candidate_to_a_later_slot_keeps_it_highlighted_and_cancel_acts_on_it() {
    for position in 2..=5u8 {
        let directory = tempfile::tempdir().unwrap();
        let mut options = real_engine_options(directory.path());
        options.learning = true;
        let database = std::path::Path::new(&options.dictionaries).join("msime-pinyin.db");
        rusqlite::Connection::open(database)
            .unwrap()
            .execute_batch(
                "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
                 INSERT INTO tbl_1_n VALUES('neng','n','恁',100),('neng','n','能',50),\
                 ('neng','n','嫩',10),('neng','n','内',5),('neng','n','那',1);",
            )
            .unwrap();
        let engine = msime_engine::host::Session::new(&options).unwrap();
        let mut runtime = Runtime::new(engine, 5).unwrap();
        runtime.focus(true).unwrap();
        type_characters(&mut runtime, "neng");

        let before = runtime.view();
        let target = before
            .candidates
            .iter()
            .find(|candidate| candidate.text == "恁")
            .expect("合成词库里有「恁」");
        assert!(
            target.id.index + 1 < usize::from(position),
            "起始位置不在目标槽位之后，移动才可观察"
        );
        let id = target.id;
        drop(before);

        runtime
            .dispatch(Action::FixCandidatePosition(id, position))
            .unwrap();
        let fixed = runtime.view();
        let moved = fixed
            .candidates
            .iter()
            .find(|candidate| candidate.text == "恁")
            .expect("固定后仍在候选里");
        assert_eq!(
            moved.id.index + 1,
            usize::from(position),
            "固定到第 {position} 位后应坐在对应行"
        );
        assert_eq!(moved.fixed_position, position);
        assert!(moved.highlighted, "被固定的那一行应保持高亮");
        let clear_id = moved.id;
        drop(fixed);

        runtime
            .dispatch(Action::ClearCandidatePosition(clear_id))
            .unwrap();
        let cleared = runtime.view();
        assert!(
            cleared
                .candidates
                .iter()
                .all(|candidate| candidate.fixed_position == 0),
            "第 {position} 位取消固定必须作用于同一行"
        );
    }
}

#[test]
fn a_long_sentence_keeps_three_readings_together_on_the_first_page() {
    let mut runtime = lattice_runtime(&[
        ("根据官方新闻稿", 8),
        ("根据", 0),
        ("跟", 0),
        ("根据官房新闻稿", 8),
        ("根据关防新闻稿", 8),
        ("根据官方新闻高", 8),
        ("根据官方新闻告", 8),
    ]);
    assert_eq!(
        candidate_texts(&mut runtime),
        [
            "根据官方新闻稿",
            "根据官房新闻稿",
            "根据关防新闻稿",
            "根据",
            "跟",
            "根据官方新闻高",
            "根据官方新闻告",
        ]
    );
}

#[test]
fn next_word_prediction_passes_return_and_digits_past_the_page_to_the_editor() {
    for action in [
        Action::Command(Command::CommitRaw),
        Action::Character {
            value: b'5',
            shift: false,
        },
        Action::Command(Command::Backspace),
        Action::Finish,
    ] {
        let (_directory, mut runtime) = prediction_runtime();
        let transition = runtime.dispatch(action).unwrap();
        assert!(!transition.handled && transition.commit.is_none());
        assert!(transition.view.candidates.is_empty());
    }
}

/// The Hanja list pages and navigates like any candidate list: Space takes the highlighted row, a digit the row on the visible page, and the arrows move the highlight. The table's order is kept.
#[test]
fn a_korean_hanja_list_pages_and_selects_through_the_runtime() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = korean_runtime(directory.path());
    let opened = open_korean_hanja(&mut runtime, "gks");
    assert_eq!(texts(&opened.view)[..3], ["韓", "漢", "寒"]);
    assert_eq!(
        opened.view.candidates[0].annotation,
        "나라 이름 한, 한나라 한"
    );
    assert_eq!(opened.view.preedit, "한");
    assert!(opened.view.page_count > 2);
    assert!(opened.view.candidates[0].highlighted);

    // Next and previous candidate move the highlight; Space commits it.
    runtime.dispatch(Action::NextCandidate).unwrap();
    let moved = runtime.dispatch(Action::NextCandidate).unwrap();
    assert!(moved.handled);
    assert!(moved.view.candidates[2].highlighted);
    runtime.dispatch(Action::PreviousCandidate).unwrap();
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(space.handled);
    assert_eq!(space.commit.as_deref(), Some("漢"));
    assert_eq!(
        space.commit_context.as_ref().map(|context| context.scheme),
        Some(KOREAN_SCHEME)
    );
    assert_eq!(space.view.editing_text, "");
    assert!(space.view.candidates.is_empty());

    // A digit picks from the page on screen, so the Hangul is not committed first and the choice is not lost.
    open_korean_hanja(&mut runtime, "gks");
    let paged = runtime.dispatch(Action::NextPage).unwrap();
    assert_eq!(paged.view.page, 1);
    let second_on_page = paged.view.candidates[1].text.clone();
    let digit = runtime
        .dispatch(Action::Character {
            value: b'2',
            shift: false,
        })
        .unwrap();
    assert!(digit.handled);
    assert_eq!(digit.commit.as_deref(), Some(second_on_page.as_str()));
    assert_eq!(digit.view.editing_text, "");

    // A digit past the end of the page is swallowed and the syllable keeps composing.
    open_korean_hanja(&mut runtime, "rmf");
    let outside = runtime
        .dispatch(Action::Character {
            value: b'9',
            shift: false,
        })
        .unwrap();
    assert!(outside.handled && outside.commit.is_none());
    assert_eq!(outside.view.preedit, "글");
    // 0 is not a selection: it commits the Hangul and goes to the host.
    let zero = runtime
        .dispatch(Action::Character {
            value: b'0',
            shift: false,
        })
        .unwrap();
    assert!(!zero.handled);
    assert_eq!(zero.commit.as_deref(), Some("글"));
}

/// 每页十个时数字键 0 选第十个；每页不到十个时 0 不是选词键，照旧交回宿主，和改动前一样。#6679
#[test]
fn zero_picks_the_tenth_candidate_only_on_a_page_of_ten() {
    let words: Vec<String> = (1..=12).map(|index| format!("词{index}")).collect();
    let type_h = |runtime: &mut Runtime<Fixture>| {
        runtime
            .dispatch(Action::Character {
                value: b'h',
                shift: false,
            })
            .unwrap();
    };
    let zero = Action::Character {
        value: b'0',
        shift: false,
    };

    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: words.clone(),
            ..Fixture::default()
        },
        10,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    type_h(&mut runtime);
    assert_eq!(runtime.view().candidates.len(), 10);
    let picked = runtime.dispatch(zero).unwrap();
    assert!(picked.handled);
    assert_eq!(picked.commit.as_deref(), Some("词10"));

    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words,
            ..Fixture::default()
        },
        9,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    type_h(&mut runtime);
    let passed = runtime
        .dispatch(Action::Character {
            value: b'0',
            shift: false,
        })
        .unwrap();
    assert!(!passed.handled);
    assert!(passed.commit.is_none());
    assert_eq!(runtime.view().candidates.len(), 9);
}

#[test]
fn page_size_accepts_one_to_ten() {
    assert!(matches!(
        Runtime::new(Fixture::default(), 0),
        Err(RuntimeError::InvalidPageSize)
    ));
    assert!(matches!(
        Runtime::new(Fixture::default(), 11),
        Err(RuntimeError::InvalidPageSize)
    ));
    let mut runtime = Runtime::new(Fixture::default(), 10).unwrap();
    assert!(runtime.set_page_size(10).is_ok());
    assert!(matches!(
        runtime.set_page_size(11),
        Err(RuntimeError::InvalidPageSize)
    ));
}

/// 引擎的首屏门槛问的是「首页放得下几行」，和分页同源。宿主在 fcitx5 的「9 个候选」这类菜单里改了每页候选数时不会重建引擎，不在这里下发，门槛就一直是重建时那一份：每页从 6 改成 9，有 6 到 8 个精确同音词的输入整组补全词都被丢掉，而窗口其实有 9 个座位。
#[test]
fn resizing_the_page_tells_the_engine_its_first_page_gate() {
    let mut runtime = Runtime::new(Fixture::default(), 6).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 6);
    runtime.set_page_size(9).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 9);
    runtime.set_page_size(3).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 3);
}

/// 建立 runtime 和换引擎时同样要把分页交给引擎，不靠调用方在引擎选项里另设一份。原先只有 `set_page_size` 下发：直接 `Runtime::new(engine, 9)` 的示例、测试和评测工具（`convert_eval`、`parity.rs`）分页是 9，引擎的门槛却停在 `prepare_options` 的默认 6 行，有 6 到 8 个精确同音词的输入首页和任何宿主都不一样。
#[test]
fn constructing_or_replacing_the_engine_tells_it_the_first_page_gate() {
    let runtime = Runtime::new(Fixture::default(), 9).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 9);
    let mut runtime =
        Runtime::new_with_touch_layout(Fixture::default(), 7, TouchKeyboardLayout::NineKey)
            .unwrap();
    assert_eq!(runtime.engine.first_page_rows, 7);
    runtime.replace_engine(Fixture::default(), 5).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 5);
    runtime
        .replace_engine_with_touch_layout(Fixture::default(), 8, TouchKeyboardLayout::TwentySixKey)
        .unwrap();
    assert_eq!(runtime.engine.first_page_rows, 8);
    // 页数和原来相同时 `set_page_size` 什么也不做，换上来的引擎照样不能留在 0。
    runtime.replace_engine(Fixture::default(), 8).unwrap();
    assert_eq!(runtime.engine.first_page_rows, 8);
}

#[test]
fn paging_reaches_candidates_the_engine_withheld() {
    // Twelve offered at five a page is two full pages and a short third. Without the expansion the
    // third page is the end of the road, and the eight held back are unreachable by any key.
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert_eq!(runtime.view().page_count, 3);
    let second = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(second.page, 1);
    // Entering the short last page is where the expansion belongs: the page is filled before it is
    // shown, rather than appearing short and then growing under the user.
    let third = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(third.page, 2);
    assert_eq!(third.page_count, 4);
    assert_eq!(third.candidates.len(), 5);
    let fourth = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(fourth.page, 3);
    assert_eq!(
        fourth.candidates.first().map(|c| c.text.as_str()),
        Some("candidate-15")
    );
}

/// 停在不满的末页再按 `+`，展开会把隐藏的候选放出来，末页随之后移。展开之后这一页已经不是
/// 末页了，高亮必须真的前进，否则候选窗换了一帧、页码还停在旧页，数字键 1 选到的是翻页前
/// 那一页的第一个候选（#9517）。
#[test]
fn paging_past_the_short_last_page_moves_the_highlight() {
    // 三个候选、每页五个：只有一页，而且不满。按 `+` 会展开隐藏的七个，候选数从 3 变成 10，
    // 末页从第 0 页后移到第 1 页——这一页已经不再是末页，高亮必须跟着走。
    let mut runtime = withholding_runtime(3, 7, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert_eq!(runtime.view().page_count, 1);
    let past = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(
        past.page, 1,
        "展开长出了新页之后高亮必须前进，否则数字键选的是翻页前那一页"
    );
    // 候选窗看到的第一行，和按 1 选中的第一个候选必须是同一行。
    assert!(!past.candidates.is_empty());
    let shown_first = past.candidates[0].text.clone();
    let first = past.candidates[0].id;
    let committed = runtime.dispatch(Action::Select(first)).unwrap();
    assert_eq!(committed.commit.as_deref(), Some(shown_first.as_str()));
}

/// 高亮那一条若只剩更前一页上的副本，不跟回去。翻开的页留在原地。
#[test]
fn a_promoted_candidate_does_not_pull_an_open_page_back() {
    let mut runtime = cloud_page_runtime();
    runtime.dispatch(Action::NextPage).unwrap();
    runtime.engine.words = (0..12)
        .map(|n| match n {
            1 => "词5".to_owned(),
            5 => "词1".to_owned(),
            n => format!("词{n}"),
        })
        .collect();
    runtime.engine.codes = (0..12)
        .map(|n| match n {
            1 => "ci5".to_owned(),
            5 => "ci1".to_owned(),
            n => format!("ci{n}"),
        })
        .collect();
    runtime.engine.sources = vec![0; 12];
    runtime.refresh().unwrap();
    let view = runtime.view();
    assert_eq!(view.page, 1);
    assert_eq!(view.candidates[0].text, "词1");
    assert!(view.candidates[0].highlighted);
    assert!(view
        .candidates
        .iter()
        .all(|candidate| candidate.text != "词5"));
}

#[test]
fn candidate_page_len_matches_the_published_page_without_building_rows() {
    let mut short = withholding_runtime(3, 4, 5);
    short.focus(true).unwrap();
    type_key(&mut short);
    assert_eq!(short.candidate_page_len(), 3);
    let next = short.dispatch(Action::NextPage).unwrap().view;
    // 展开后长出第二页，当前页只有剩余两行；轻量计数必须与发布页一致。
    assert_eq!(next.page, 1);
    assert_eq!(short.candidate_page_len(), 2);
    assert_eq!(short.candidate_page_len(), next.candidates.len());

    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert_eq!(runtime.candidate_page_len(), 5);
    runtime.dispatch(Action::NextPage).unwrap();
    assert_eq!(runtime.candidate_page_len(), 5);
    runtime.dispatch(Action::NextPage).unwrap();
    assert_eq!(runtime.candidate_page_len(), 5);
}

#[test]
fn expansion_that_fills_the_current_page_does_not_advance_past_it() {
    // 展开只补满当前页、没有长出新页时留在原页；长出新页的场景由相邻的翻页回归覆盖。
    let mut runtime = withholding_runtime(3, 2, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let filled = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(filled.page, 0);
    assert_eq!(filled.page_count, 1);
    assert_eq!(filled.candidates.len(), 5);
    assert_eq!(
        filled.candidates.first().map(|c| c.text.as_str()),
        Some("candidate-0")
    );
    // 所有候选已展开，再按下一页也不能越过唯一一页。
    assert_eq!(runtime.dispatch(Action::NextPage).unwrap().view.page, 0);
}

#[test]
fn walking_the_highlight_off_the_end_reaches_candidates_the_engine_withheld() {
    // Ten offered at five a page is two full pages, so the partial-last-page rule below never fires
    // and this exercises the end of the list on its own. Walking down one candidate at a time - an
    // arrow key, a wheel notch - used to stop dead on the tenth, while page-down on the same query
    // walked past it. The cap is the Engine's single-letter limit, and selection has to release it
    // for the same reason paging does.
    let mut runtime = withholding_runtime(10, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for _ in 0..9 {
        runtime.dispatch(Action::NextCandidate).unwrap();
    }
    let last_offered = runtime.view();
    assert_eq!(last_offered.page_count, 2);
    let expanded = runtime.dispatch(Action::NextCandidate).unwrap().view;
    assert_eq!(expanded.page, 2);
    assert_eq!(expanded.page_count, 4);
    assert_eq!(
        expanded
            .candidates
            .iter()
            .find(|candidate| candidate.highlighted)
            .map(|candidate| candidate.text.as_str()),
        Some("candidate-10")
    );
}

#[test]
fn stepping_into_the_partial_last_page_fills_it_first() {
    // The page-down path already fills the short last page before entering it. Arriving at the same
    // page by selection has to look the same, or the page appears short and then grows under a
    // highlight that is already sitting in it.
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for _ in 0..9 {
        runtime.dispatch(Action::NextCandidate).unwrap();
    }
    let entered = runtime.dispatch(Action::NextCandidate).unwrap().view;
    assert_eq!(entered.page, 2);
    assert_eq!(entered.candidates.len(), 5);
    assert_eq!(
        entered.candidates.first().map(|c| c.text.as_str()),
        Some("candidate-10")
    );
}

#[test]
fn the_highlight_stops_at_the_last_candidate_once_nothing_is_withheld() {
    // Expansion is not a wrap: when the Engine has nothing left, the selection stays where it is
    // rather than moving or reordering the list under it.
    let mut runtime = withholding_runtime(3, 0, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for _ in 0..2 {
        runtime.dispatch(Action::NextCandidate).unwrap();
    }
    let end = runtime.dispatch(Action::NextCandidate).unwrap().view;
    assert_eq!(end.candidates.len(), 3);
    assert_eq!(
        end.candidates
            .iter()
            .position(|candidate| candidate.highlighted),
        Some(2)
    );
}

#[test]
fn walking_the_highlight_backwards_never_asks_for_more() {
    // Only forward motion runs into the cap. Asking the Engine to expand while moving up would
    // reorder the list the user is reading back through.
    let mut runtime = withholding_runtime(10, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for _ in 0..8 {
        runtime.dispatch(Action::NextCandidate).unwrap();
    }
    runtime.dispatch(Action::PreviousCandidate).unwrap();
    assert_eq!(runtime.view().page_count, 2);
}

#[test]
fn an_engine_withholding_nothing_pages_exactly_as_before() {
    let mut runtime = withholding_runtime(12, 0, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    for expected in [1, 2, 2, 2] {
        assert_eq!(
            runtime.dispatch(Action::NextPage).unwrap().view.page,
            expected
        );
    }
    assert_eq!(runtime.view().page_count, 3);
}

/// #6888：真 Engine 上的 AI 回答。等回答时没有占位行，第一页全是本地候选；回答到达后第一条 AI 候选坐第一页最后一格，前面的候选一个都不挪，原来在最后一格的候选是第二页的第一个；翻页回来它还在那里，数字键按的就是画出来的那一格。
#[test]
fn the_ai_answer_takes_the_last_slot_of_the_first_page_without_moving_the_rest() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    type_characters(&mut runtime, "ni");
    let before = runtime.view();
    assert_eq!(texts(&before), ["你", "拟", "妮", "倪", "泥"]);
    assert!(before
        .candidates
        .iter()
        .all(|candidate| candidate.source != 3 && candidate.source != 12));

    assert!(apply_ai_answer(
        &mut runtime,
        &["合成一", "合成二", "合成三"]
    ));
    let after = runtime.view();
    assert_eq!(texts(&after), ["你", "拟", "妮", "倪", "合成一"]);
    assert_eq!(after.candidates[4].source, 3);
    let all: Vec<String> = runtime
        .all_candidates()
        .candidates
        .into_iter()
        .map(|candidate| candidate.text)
        .collect();
    assert_eq!(
        all,
        [
            "你",
            "拟",
            "妮",
            "倪",
            "合成一",
            "泥",
            "尼",
            "合成二",
            "合成三"
        ]
    );

    let second = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(texts(&second)[0], "泥");
    let first = runtime.dispatch(Action::PreviousPage).unwrap().view;
    assert_eq!(texts(&first), texts(&after));
    let digit = character(&mut runtime, b'5');
    assert_eq!(digit.commit.as_deref(), Some("合成一"));
}

/// 第一页排不满时 AI 候选紧跟在本地候选之后，什么都不挪；回答的词都已在列表里时列表不变。
#[test]
fn a_short_first_page_takes_the_ai_answer_after_its_last_row() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 9);
    type_characters(&mut runtime, "ni");
    let before = texts(&runtime.view());
    assert_eq!(before, ["你", "拟", "妮", "倪", "泥", "尼"]);

    assert!(apply_ai_answer(&mut runtime, &["妮"]));
    assert_eq!(texts(&runtime.view()), before);

    assert!(apply_ai_answer(&mut runtime, &["合成一", "合成二"]));
    assert_eq!(
        texts(&runtime.view()),
        ["你", "拟", "妮", "倪", "泥", "尼", "合成一", "合成二"]
    );
}
