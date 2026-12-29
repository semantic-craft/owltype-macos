use super::*;

#[test]
fn second_third_candidate_shortcuts_keep_original_route_when_disabled_or_target_is_missing() {
    for count in [0, 1, 2, 3, 4] {
        for key in *b";'" {
            let mut enabled = second_third_runtime(count);
            let mut plain = second_third_runtime(count);
            plain.set_second_third_candidate(Default::default());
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
                // 目标候选不在当前页时键不接管：走原标点路径，上屏组字高亮行后接这个键。
                assert!(actual
                    .commit
                    .as_deref()
                    .is_some_and(|text| text.ends_with(char::from(key))));
            }
        }
    }
}

#[test]
fn second_third_candidate_shortcuts_respect_scheme_mode_focus_and_engine_input() {
    // 方案排除照 Windows `second_third_candidate_scheme`：日文，以及韩文、注音、越南文、
    // 藏文这些由宿主自己组字或自己开候选列表的方案不接管。
    for scheme in [3u8, 4, 6, 7, 8] {
        let mut runtime = second_third_runtime(3);
        runtime.cached.scheme = scheme;
        let result = runtime.dispatch(Action::PunctuationAscii(b';')).unwrap();
        assert_ne!(
            result.commit.as_deref(),
            Some("合成候选1"),
            "scheme {scheme} should keep ';' on its original route"
        );
    }
    // 全拼、双拼、五笔、粤语、笔画照常接管。
    for scheme in [0u8, 1, 2, 5, 9] {
        let mut runtime = second_third_runtime(3);
        runtime.cached.scheme = scheme;
        let result = runtime.dispatch(Action::PunctuationAscii(b';')).unwrap();
        assert_eq!(
            result.commit.as_deref(),
            Some("合成候选1"),
            "scheme {scheme} should select with ';'"
        );
    }
    for excluded in 0..3 {
        let mut runtime = second_third_runtime(3);
        match excluded {
            0 => runtime.cached.dedicated_english = true,
            1 => runtime.cached.local_mode = "url".into(),
            _ => {
                runtime.focus(false).unwrap();
            }
        }
        let result = runtime.dispatch(Action::PunctuationAscii(b';')).unwrap();
        assert_ne!(result.commit.as_deref(), Some("合成候选1"));
    }
    // 网址模式或方案拼写里的 `;`/`'` 是输入：引擎在 `spelling_symbols` 里列出时不接管。
    for key in *b";'" {
        let mut runtime = second_third_runtime(3);
        runtime.cached.spelling_symbols = String::from_utf8(vec![key]).unwrap();
        let result = runtime.dispatch(Action::PunctuationAscii(key)).unwrap();
        assert_ne!(result.commit.as_deref(), Some("合成候选1"));
        assert_ne!(result.commit.as_deref(), Some("合成候选2"));
    }
    // 微软双拼声母后（自上一个 `'` 起奇数长度的片段）的 `;` 是韵母 ing；偶数长度后是选词键。
    // 与 Windows `microsoft_shuangpin_final_position`、引擎 `accepts_ing_key` 同一条判断。
    let mut runtime = Runtime::new(
        Fixture {
            scheme: 1,
            microsoft_shuangpin: true,
            local_mode: "none".into(),
            words: (0..3).map(|i| format!("合成候选{i}")).collect(),
            ..Fixture::default()
        },
        3,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime.set_second_third_candidate(
        msime_client_core::preferences::SecondThirdCandidatePreferences {
            enabled: true,
            ..Default::default()
        },
    );
    // 组字是 "n"：刚打完声母的奇数长度片段，`;` 留给引擎当 ing，不会选第二个候选。
    runtime
        .dispatch(Action::Character {
            value: b'n',
            shift: false,
        })
        .unwrap();
    let kept = runtime
        .dispatch(Action::Character {
            value: b';',
            shift: false,
        })
        .unwrap();
    assert_ne!(kept.commit.as_deref(), Some("合成候选1"));
    // 片段自上一个 `'` 重新计数：`ni'i` 的最后一段仍奇数，`;` 还是 ing。
    runtime.engine.text = "ni'i".into();
    runtime.refresh().unwrap();
    let kept_after_apostrophe = runtime
        .dispatch(Action::Character {
            value: b';',
            shift: false,
        })
        .unwrap();
    assert_ne!(kept_after_apostrophe.commit.as_deref(), Some("合成候选1"));
    // 偶数长度的片段：`;` 照常选第二个候选。
    runtime.engine.text = "ni".into();
    runtime.refresh().unwrap();
    let picked = runtime
        .dispatch(Action::Character {
            value: b';',
            shift: false,
        })
        .unwrap();
    assert_eq!(picked.commit.as_deref(), Some("合成候选1"));
}

// Windows `input.escape_keeps_selected_word`（出厂关）：开着时造词中第一次 Esc 只丢掉还没选的拼写，
// 已经选好的词留在组字里，再按一次才整体取消（小狼毫的 ClearNonConfirmedComposition）；关着时照旧整体取消。
#[test]
fn escape_keeps_the_selected_word_when_the_preference_is_on() {
    let start = |keeps: bool| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                local_mode: "none".into(),
                words: vec!["海滩".into(), "跑步".into()],
                remaining_after_select: Some("paobu".into()),
                ..Fixture::default()
            },
            5,
        )
        .unwrap();
        runtime.set_phrase_preedit(true);
        runtime.set_escape_keeps_selected_word(keeps);
        runtime.focus(true).unwrap();
        runtime
    };
    let pick = |runtime: &mut Runtime<Fixture>| {
        let id = runtime.view().candidates[0].id;
        runtime.dispatch(Action::Select(id)).unwrap()
    };

    // 关（Windows 出厂值）：Esc 把拼写和已选词一起丢掉。
    let mut off = start(false);
    type_key(&mut off);
    pick(&mut off);
    let cancelled = off.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(cancelled.commit, None);
    assert!(cancelled.view.phrase_prefix.is_empty());

    // 开：第一次 Esc 只丢掉拼写，词留在组字里；第二次 Esc 才整体取消。
    let mut on = start(true);
    type_key(&mut on);
    pick(&mut on);
    assert_eq!(on.view().editing_text, "paobu");
    let kept = on.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(kept.commit, None);
    assert!(kept.handled);
    assert_eq!(kept.view.phrase_prefix, "海滩");
    assert!(kept.view.editing_text.is_empty());
    let ended = on.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(ended.commit, None);
    assert!(ended.view.phrase_prefix.is_empty());
}

#[test]
fn real_engine_escape_preserves_selection_history_and_followup_actions() {
    for action in [
        Action::Command(Command::Cancel),
        Action::Command(Command::Backspace),
        Action::SegmentBackspace,
        Action::Command(Command::CommitRaw),
        Action::Command(Command::CommitCandidate),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let mut runtime = ai_answer_runtime(directory.path(), 5);
        rusqlite::Connection::open(
            directory
                .path()
                .join("dictionaries")
                .join(msime_engine::assets::MAIN_DICTIONARY),
        )
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER); \
            INSERT INTO tbl_1_h VALUES('hao','h','好',100);",
        )
        .unwrap();
        runtime.set_phrase_preedit(true);
        runtime.set_escape_keeps_selected_word(true);
        type_characters(&mut runtime, "nihao");
        runtime.set_caret(Some(2)).unwrap();
        let id = runtime
            .view()
            .candidates
            .iter()
            .find(|row| row.text == "你")
            .unwrap()
            .id;
        let selected = runtime.dispatch(Action::Select(id)).unwrap();
        assert_eq!(selected.commit, None);
        assert_eq!(selected.view.phrase_prefix, "你");
        assert_eq!(selected.view.editing_text, "hao");
        let kept = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
        assert!(kept.handled);
        assert_eq!(kept.commit, None);
        assert_eq!(kept.view.phrase_prefix, "你");
        assert!(kept.view.editing_text.is_empty());
        assert_eq!(runtime.phrase_selections.len(), 1);
        let restored = matches!(action, Action::Command(Command::Backspace));
        let committed = matches!(
            action,
            Action::Command(Command::CommitRaw | Command::CommitCandidate)
        );
        let result = runtime.dispatch(action).unwrap();
        assert!(result.handled);
        assert_eq!(result.commit.as_deref(), committed.then_some("你"));
        assert!(result.view.phrase_prefix.is_empty());
        assert_eq!(result.view.editing_text, if restored { "ni" } else { "" });
        assert!(runtime.phrase_selections.is_empty());
    }
}

/// `navigation.left_right`：首选上 ← 编辑输入串，→ 先把光标送回输入串末尾、到了末尾才选下一个；高亮不在首选时左右键只移动候选，与 ↑/↓ 走同一段代码。关着时两个键都还是普通光标命令。
#[test]
fn left_right_edits_only_on_the_first_candidate() {
    let highlighted = |view: &View| {
        view.candidates
            .iter()
            .find(|candidate| candidate.highlighted)
            .map(|candidate| candidate.text.clone())
    };
    // 每页两个，第三个候选是第二页的第一个，但不是首选。
    let mut engine = PhraseEngine::new(Vec::new());
    engine.words = vec!["你好吗".into(), "你好".into(), "妮好吗".into()];
    let mut runtime = Runtime::new(engine, 2).unwrap();
    runtime.focus(true).unwrap();
    for value in *b"nihaoma" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    let mut press = |action: Action| runtime.dispatch(action).unwrap().view;

    // 关着时右键在输入串末尾什么也不做，高亮留在首选。
    let closed = press(Action::Command(Command::MoveRight));
    assert_eq!(closed.caret_position, 7);
    assert_eq!(highlighted(&closed).as_deref(), Some("你好吗"));

    runtime.set_left_right_navigation(true);
    let mut press = |action: Action| runtime.dispatch(action).unwrap().view;

    // 首选、光标在末尾：← 是修改输入串。
    let edited = press(Action::Command(Command::MoveLeft));
    assert_eq!(edited.caret_position, 6);
    assert_eq!(highlighted(&edited).as_deref(), Some("你好吗"));

    // 首选、光标不在末尾：→ 先把光标送回末尾，不选候选。
    let restored = press(Action::Command(Command::MoveRight));
    assert_eq!(restored.caret_position, 7);
    assert_eq!(highlighted(&restored).as_deref(), Some("你好吗"));

    // 首选、光标在末尾：→ 选下一个。
    let next = press(Action::Command(Command::MoveRight));
    assert_eq!(next.caret_position, 7);
    assert_eq!(highlighted(&next).as_deref(), Some("你好"));
    assert_eq!(next.editing_text, "nihaoma");

    // 不在首选：← 回到上一个候选，不动输入串。
    let back = press(Action::Command(Command::MoveLeft));
    assert_eq!(back.caret_position, 7);
    assert_eq!(highlighted(&back).as_deref(), Some("你好吗"));

    // 光标不在末尾时用 ↓ 离开首选，左右键也只移动候选。
    press(Action::Command(Command::MoveLeft));
    let down = press(Action::NextCandidate);
    assert_eq!(down.caret_position, 6);
    assert_eq!(highlighted(&down).as_deref(), Some("你好"));
    let right = press(Action::Command(Command::MoveRight));
    assert_eq!(right.caret_position, 6);
    assert_eq!(highlighted(&right).as_deref(), Some("妮好吗"));

    // 第二页的第一个不是首选：← 翻回上一页的最后一个，而不是编辑输入串。
    let left = press(Action::Command(Command::MoveLeft));
    assert_eq!(left.caret_position, 6);
    assert_eq!(highlighted(&left).as_deref(), Some("你好"));
    let first = press(Action::Command(Command::MoveLeft));
    assert_eq!(first.caret_position, 6);
    assert_eq!(highlighted(&first).as_deref(), Some("你好吗"));

    // 回到首选后 ← 又是编辑输入串，到了开头就停住，不再移高亮。
    press(Action::Command(Command::MoveHome));
    let home = press(Action::Command(Command::MoveLeft));
    assert_eq!(home.caret_position, 0);
    assert_eq!(highlighted(&home).as_deref(), Some("你好吗"));
}

/// 竖排候选窗里左右键与候选的排列方向垂直：`navigation.left_right` 开着也只编辑输入串，高亮交给 ↑/↓。
#[test]
fn vertical_candidates_leave_left_right_to_the_input_string() {
    let highlighted = |view: &View| {
        view.candidates
            .iter()
            .position(|candidate| candidate.highlighted)
    };
    let mut runtime = phrase_runtime("nihaoma", Vec::new());
    runtime.set_left_right_navigation(true);
    runtime.set_vertical_candidates(true);

    // 首选、光标在末尾：→ 不选下一个。
    let right = runtime
        .dispatch(Action::Command(Command::MoveRight))
        .unwrap()
        .view;
    assert_eq!(right.caret_position, 7);
    assert_eq!(highlighted(&right), Some(0));

    // 不在首选：← 仍是编辑输入串，高亮不动。
    runtime.dispatch(Action::NextCandidate).unwrap();
    let left = runtime
        .dispatch(Action::Command(Command::MoveLeft))
        .unwrap()
        .view;
    assert_eq!(left.caret_position, 6);
    assert_eq!(highlighted(&left), Some(1));

    // 换回横排，同一个位置上 ← 回到上一个候选，光标不动。
    runtime.set_vertical_candidates(false);
    let horizontal = runtime
        .dispatch(Action::Command(Command::MoveLeft))
        .unwrap()
        .view;
    assert_eq!(horizontal.caret_position, 6);
    assert_eq!(highlighted(&horizontal), Some(0));
}

/// Home 键分两段：高亮不在首选时先回到首选，光标不动；已经在首选时才把光标移到输入串开头。
#[test]
fn home_key_returns_to_the_first_candidate_before_it_moves_the_caret() {
    let highlighted = |view: &View| {
        view.candidates
            .iter()
            .position(|candidate| candidate.highlighted)
    };
    let mut runtime = phrase_runtime("nihaoma", Vec::new());
    runtime.dispatch(Action::NextCandidate).unwrap();

    let first = runtime.dispatch(Action::FirstCandidateOrHome).unwrap().view;
    assert_eq!(highlighted(&first), Some(0));
    assert_eq!(first.caret_position, 7);

    let home = runtime.dispatch(Action::FirstCandidateOrHome).unwrap().view;
    assert_eq!(highlighted(&home), Some(0));
    assert_eq!(home.caret_position, 0);

    // 日文转换用的 FirstCandidate 不分段：高亮已在首选时光标也不动。
    runtime.dispatch(Action::Command(Command::MoveEnd)).unwrap();
    let plain = runtime.dispatch(Action::FirstCandidate).unwrap().view;
    assert_eq!(plain.caret_position, 7);
}

// Going back into a phrase that is half chosen.
//
// The reference has two rules for it, both in `input_key_policy.h`, and this host had neither: the
// piece the user picked could only be finished or thrown away whole. Picking the wrong word for the
// first half of a phrase is ordinary, and the way out of it was to cancel the composition and type
// the whole thing again.
#[test]
fn the_last_selection_of_a_phrase_can_be_taken_back() {
    // Backspace on the last character of the reading: the selection comes back instead of the
    // composition ending. The reading it consumed is what is on screen afterwards, so the user can
    // pick a different word for it.
    let mut runtime = phrase_runtime("haitanp", vec![6]);
    let id = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(held.view.editing_text, "p");

    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.commit, None);
    assert!(back.view.phrase_prefix.is_empty());
    assert_eq!(back.view.editing_text, "haitan");
    assert!(!back.view.candidates.is_empty());

    // And it is a stack: only the newest selection comes back, the ones before it stay.
    let mut runtime = phrase_runtime("haitanpaobux", vec![6, 5]);
    let first = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(first)).unwrap();
    let second = runtime.view().candidates[1].id;
    let held = runtime.dispatch(Action::Select(second)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩跑步");
    assert_eq!(held.view.editing_text, "x");
    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.view.phrase_prefix, "海滩");
    assert_eq!(back.view.editing_text, "paobu");

    // With more than one character left the key is an ordinary Backspace: the user is editing the
    // reading, not leaving it.
    let mut runtime = phrase_runtime("haitanpa", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    let edited = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(edited.view.phrase_prefix, "海滩");
    assert_eq!(edited.view.editing_text, "p");

    // Nothing was ever selected, so there is nothing to go back to and Backspace stays Backspace.
    let mut runtime = phrase_runtime("p", Vec::new());
    let plain = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(plain.view.editing_text.is_empty());
    assert!(plain.view.phrase_prefix.is_empty());
}

// Ctrl+Backspace with nothing before the caret deletes the selection itself, and unlike Backspace
// it does not hand the reading back: the user asked to remove that piece of the phrase, not to
// spell it again (the reference's PRD R3).
#[test]
fn a_segment_backspace_with_nothing_before_the_caret_drops_the_selection() {
    let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
    let id = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(held.view.editing_text, "paobu");

    runtime
        .dispatch(Action::Command(Command::MoveHome))
        .unwrap();
    let dropped = runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert_eq!(dropped.commit, None);
    assert!(dropped.view.phrase_prefix.is_empty());
    // The reading it consumed is gone for good; what the user typed after it is untouched.
    assert_eq!(dropped.view.editing_text, "paobu");

    // With the caret anywhere else the key is the ordinary segment Backspace and reaches the
    // Engine, which owns the unit boundaries.
    let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    let edited = runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert_eq!(edited.view.phrase_prefix, "海滩");
}

#[test]
fn enabling_phrase_preedit_again_preserves_selection_retreat() {
    let mut runtime = phrase_runtime("haitanp", vec![6]);
    let id = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(held.view.editing_text, "p");

    assert_eq!(runtime.set_phrase_preedit(true), None);
    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.commit, None);
    assert!(back.view.phrase_prefix.is_empty());
    assert_eq!(back.view.editing_text, "haitan");
}

#[test]
fn toggling_phrase_preedit_flushes_each_selection_only_once() {
    let mut runtime = phrase_runtime("haitanp", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();

    assert_eq!(runtime.set_phrase_preedit(false).as_deref(), Some("海滩"));
    assert_eq!(runtime.set_phrase_preedit(false), None);
    assert_eq!(runtime.set_phrase_preedit(true), None);
    let back = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(back.commit, None);
    assert!(back.view.phrase_prefix.is_empty());
    assert!(back.view.editing_text.is_empty());
}

#[test]
fn backspace_can_keep_every_selected_piece_until_spelling_is_deleted() {
    let mut runtime = phrase_runtime("woshi", vec![2]);
    runtime.engine.words = vec!["我".into()];
    runtime.refresh().unwrap();
    runtime.set_backspace_reverts_selection(false);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    for expected in ["sh", "s"] {
        let edited = runtime
            .dispatch(Action::Command(Command::Backspace))
            .unwrap();
        assert_eq!(edited.view.phrase_prefix, "我");
        assert_eq!(edited.view.editing_text, expected);
        assert_eq!(edited.commit, None);
        assert_eq!(runtime.facts.retracted, None);
    }
    let ended = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(ended.commit.as_deref(), Some("我"));
    assert!(ended.handled);
    assert!(ended.view.phrase_prefix.is_empty());
    assert!(ended.view.editing_text.is_empty());
    let next = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(next.commit, None);
    assert!(runtime.phrase_selections.is_empty());

    let mut runtime = phrase_runtime("haitanpaobux", vec![6, 5]);
    runtime.set_backspace_reverts_selection(false);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    let id = runtime.view().candidates[1].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    let ended = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(ended.commit.as_deref(), Some("海滩跑步"));
    assert!(ended.view.phrase_prefix.is_empty());
}

#[test]
fn backspace_selection_preference_changes_live_without_losing_history() {
    let mut runtime = phrase_runtime("haitanpa", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    runtime.set_backspace_reverts_selection(false);
    let edited = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert_eq!(edited.view.phrase_prefix, "海滩");
    assert_eq!(edited.view.editing_text, "p");
    runtime.set_backspace_reverts_selection(true);
    let restored = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(restored.view.phrase_prefix.is_empty());
    assert_eq!(restored.view.editing_text, "haitan");
    assert_eq!(restored.commit, None);
}

#[test]
fn disabling_selection_retreat_keeps_cancel_and_segment_delete_rules() {
    for cancel in [false, true] {
        let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
        runtime.set_backspace_reverts_selection(false);
        let id = runtime.view().candidates[0].id;
        runtime.dispatch(Action::Select(id)).unwrap();
        let ended = if cancel {
            runtime.dispatch(Action::Command(Command::Cancel)).unwrap()
        } else {
            runtime.dispatch(Action::SegmentBackspace).unwrap();
            runtime.dispatch(Action::SegmentBackspace).unwrap()
        };
        assert!(ended.handled);
        assert_eq!(ended.commit, None);
        assert!(ended.view.phrase_prefix.is_empty());
        assert!(ended.view.editing_text.is_empty());
    }
}

#[test]
fn complete_candidate_snapshot_is_on_demand_and_preserves_global_identity() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view;
    assert_eq!(page.candidates.len(), 5);
    assert!(runtime.apply_translations(
        page.generation,
        [("candidate-10".into(), "translated".into())]
    ));

    let snapshot = runtime.all_candidates();
    assert_eq!(snapshot.session, page.session);
    assert_eq!(snapshot.generation, page.generation);
    assert_eq!(snapshot.preedit, "a");
    assert_eq!(snapshot.candidates.len(), 12);
    assert_eq!(snapshot.candidates[10].id.index, 10);
    assert_eq!(snapshot.candidates[10].annotation, "(10)");
    assert_eq!(snapshot.candidates[10].source, 0);
    assert_eq!(snapshot.candidates[10].fixed_position, 0);
    assert_eq!(
        snapshot.candidates[10].translation.as_deref(),
        Some("translated")
    );
    assert!(snapshot.candidates[0].highlighted);
}

#[test]
fn expanded_panel_selection_accepts_only_any_candidate_from_current_generation() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view;
    let outside_page = runtime.all_candidates().candidates[10].id;
    let generation = page.generation;

    assert!(matches!(
        runtime.dispatch(Action::Select(outside_page)),
        Err(RuntimeError::StaleCandidate)
    ));
    for invalid in [
        CandidateId {
            session: outside_page.session + 1,
            ..outside_page
        },
        CandidateId {
            generation: outside_page.generation + 1,
            ..outside_page
        },
        CandidateId {
            index: 12,
            ..outside_page
        },
    ] {
        assert!(matches!(
            runtime.dispatch(Action::SelectAnyCandidate(invalid)),
            Err(RuntimeError::StaleCandidate)
        ));
        assert_eq!(runtime.view().generation, generation);
    }

    let selected = runtime
        .dispatch(Action::SelectAnyCandidate(outside_page))
        .unwrap();
    assert_eq!(selected.commit.as_deref(), Some("candidate-10"));
    assert!(selected.view.candidates.is_empty());
}

#[test]
fn candidate_list_edges_reach_the_ends_of_the_whole_list() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let highlighted = |view: &View| {
        view.candidates
            .iter()
            .find(|candidate| candidate.highlighted)
            .unwrap()
            .text
            .clone()
    };

    // From the second page, Home goes back to the very first candidate and takes the page with it -
    // the reference answers its Home with SetSelection(0), which readjusts the page. Stopping at the
    // top of the page the user is already looking at is a keystroke that changes almost nothing.
    runtime.dispatch(Action::NextPage).unwrap();
    let first = runtime.dispatch(Action::FirstCandidate).unwrap().view;
    assert_eq!(highlighted(&first), "candidate-0");
    assert_eq!(first.page, 0);

    // End reaches the last candidate there is, page and all. The fixture holds twelve at a page of
    // five, so that is the third page rather than the end of the first.
    let last = runtime.dispatch(Action::LastCandidate).unwrap().view;
    assert_eq!(highlighted(&last), "candidate-11");
    assert_eq!(last.page, 2);
    assert_eq!(last.page_count, 3);

    // Pressing it again stays put rather than walking further.
    let again = runtime.dispatch(Action::LastCandidate).unwrap().view;
    assert_eq!(highlighted(&again), "candidate-11");
}

// The Engine caps what it returns to a short query and hands the rest over when asked. End has to
// ask, or it lands on the last candidate that happened to be cached - and a second press would then
// move further, which is not what an End key does.
#[test]
fn the_last_candidate_is_the_last_one_the_engine_has() {
    let mut runtime = withholding_runtime(5, 4, 5);
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view;
    assert_eq!(page.page_count, 1);

    let last = runtime.dispatch(Action::LastCandidate).unwrap().view;
    assert_eq!(last.page_count, 2);
    assert_eq!(
        last.candidates
            .iter()
            .find(|candidate| candidate.highlighted)
            .unwrap()
            .text,
        "candidate-8"
    );
}

#[test]
fn edge_selection_checks_identity_and_routes_global_index() {
    for edge in [CandidateEdge::FirstHan, CandidateEdge::LastHan] {
        let mut active = runtime();
        active.focus(true).unwrap();
        let first = type_key(&mut active).view.candidates[0].id;
        let page = active.dispatch(Action::NextPage).unwrap().view;
        let id = page.candidates[1].id;
        assert_eq!(id.index, 6);
        let generation = active.view().generation;
        for invalid in [
            first,
            CandidateId {
                session: id.session + 1,
                ..id
            },
            CandidateId { index: 0, ..id },
            CandidateId { index: 10, ..id },
        ] {
            assert!(matches!(
                active.dispatch(Action::SelectEdge(invalid, edge)),
                Err(RuntimeError::StaleCandidate)
            ));
            assert_eq!(active.view().generation, generation);
        }
        let selected = active.dispatch(Action::SelectEdge(id, edge)).unwrap();
        assert_eq!(
            selected.commit.as_deref(),
            Some(match edge {
                CandidateEdge::FirstHan => "candidate-6-first",
                CandidateEdge::LastHan => "candidate-6-last",
            })
        );
        assert!(selected.view.editing_text.is_empty());
    }
}

/// 14 键的字母从 `grid_key` 进来，到上限时同样先选首选再接着打。
#[test]
fn fourteen_key_at_the_limit_picks_the_first_candidate_and_keeps_the_key() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
    runtime.engine.grid_limit = 2;
    runtime.dispatch(Action::GridKey(b'q')).unwrap();
    runtime.dispatch(Action::GridKey(b'w')).unwrap();
    let topped = runtime.dispatch(Action::GridKey(b'e')).unwrap();
    assert!(topped.handled);
    assert_eq!(topped.commit.as_deref(), Some("candidate-0"));
    assert_eq!(topped.view.editing_text, "e");
    assert_eq!(
        runtime.facts().selection.unwrap().how,
        SelectionHow::GridLimit
    );
}

/// 14 键与九键共用拼写条和分词键：选拼写不会被当成过期请求，`'` 不变成中文引号；但数字不是 14 键的输入，照常是选词键。`View::key_grid` 说出网格，`nine_key` 只表示九键。
#[test]
fn fourteen_key_shares_the_spelling_strip_and_separator_while_digits_still_pick() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    assert_eq!(runtime.view().key_grid, "none");
    runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
    let view = runtime.view();
    assert_eq!(view.key_grid, "fourteen_key");
    assert!(!view.nine_key);

    let typed = runtime.dispatch(Action::GridKey(b'b')).unwrap();
    assert!(typed.handled && typed.commit.is_none());
    assert_eq!(typed.view.nine_key_spellings, ["ni", "bi"]);
    let separator = runtime
        .dispatch(Action::Character {
            value: b'\'',
            shift: false,
        })
        .unwrap();
    assert!(!separator.handled && separator.commit.is_none());
    let selected = runtime
        .dispatch(Action::ChooseNineKeySpelling(NineKeySpellingId {
            session: separator.view.session,
            generation: separator.view.generation,
            index: 0,
        }))
        .unwrap();
    assert!(selected.handled && selected.view.editing_text == "ni");
    let picked = runtime
        .dispatch(Action::Character {
            value: b'2',
            shift: false,
        })
        .unwrap();
    assert_eq!(picked.commit.as_deref(), Some("candidate-1"));

    // 九键下 `GridKey` 不处理；关掉网格后 `View::key_grid` 回到 none。
    runtime.set_key_grid(Some(KeyGrid::NineKey)).unwrap();
    assert_eq!(runtime.view().key_grid, "nine_key");
    assert!(runtime.view().nine_key);
    assert!(!runtime.dispatch(Action::GridKey(b'b')).unwrap().handled);
    // 14 键开着时关九键，网格也要真的关掉。
    runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
    runtime.set_nine_key_enabled(false).unwrap();
    assert_eq!(runtime.view().key_grid, "none");
}

#[test]
fn dedicated_english_caret_does_not_turn_rejected_keys_into_candidate_picks() {
    for value in *b"1! " {
        let directory = tempfile::tempdir().unwrap();
        let session =
            msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        runtime.set_dedicated_english(true).unwrap();
        type_characters(&mut runtime, "synthetic");
        runtime
            .dispatch(Action::Command(Command::MoveLeft))
            .unwrap();
        let before = runtime.view();
        assert_eq!(before.caret_position, "synthetic".len() - 1);

        let result = character(&mut runtime, value);

        assert!(
            result.handled && result.commit.is_none(),
            "{value:?}: {result:?}"
        );
        assert_eq!(result.view.editing_text, before.editing_text);
        assert_eq!(result.view.caret_position, before.caret_position);
        assert_eq!(texts(&result.view), texts(&before));
        assert_eq!(
            runtime
                .dispatch(Action::SelectHighlighted)
                .unwrap()
                .commit
                .as_deref(),
            Some("synthetic")
        );
    }
}

#[test]
fn commit_context_precedes_mode_reset_for_every_selection_route() {
    for route in 0..6 {
        let mut runtime = runtime();
        runtime.focus(true).unwrap();
        runtime.engine.local_mode = "unicode".into();
        let view = type_key(&mut runtime).view;
        let id = view.candidates[0].id;
        let action = match route {
            0 => Action::Select(id),
            1 => Action::SelectEdge(id, CandidateEdge::FirstHan),
            2 => Action::SelectHighlighted,
            3 => Action::Finish,
            // 高亮的不是插件行时，失焦结束组字和 `Finish` 一样。
            4 => Action::FinishOnFocusLoss,
            _ => Action::Character {
                value: b'1',
                shift: false,
            },
        };
        let committed = runtime.dispatch(action).unwrap();
        assert!(committed.commit.is_some());
        assert_eq!(committed.commit_context.unwrap().local_mode, "unicode");
        assert_eq!(committed.view.local_mode, "none");
    }
}

#[test]
fn stale_views_and_other_sessions_cannot_select() {
    let mut a = runtime();
    let mut b = runtime();
    a.focus(true).unwrap();
    b.focus(true).unwrap();
    let id = type_key(&mut a).view.candidates[0].id;
    type_key(&mut b);
    assert!(matches!(
        b.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
    a.dispatch(Action::NextCandidate).unwrap();
    assert!(matches!(
        a.dispatch(Action::Select(id)),
        Err(RuntimeError::StaleCandidate)
    ));
}

#[test]
fn invalid_fixed_position_keeps_the_current_candidate_selectable() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let id = type_key(&mut runtime).view.candidates[0].id;

    for position in [0, 6] {
        assert!(matches!(
            runtime.dispatch(Action::FixCandidatePosition(id, position)),
            Err(RuntimeError::Engine(_))
        ));
        assert_eq!(runtime.generation(), id.generation);
    }

    let selected = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(selected.commit.as_deref(), Some("candidate-0"));
}

#[test]
fn next_word_prediction_is_idle_and_only_explicit_selection_commits_it() {
    let (_directory, mut runtime) = prediction_runtime();
    assert!(runtime.is_idle());
    assert!(!runtime.has_composition());
    assert!(runtime.view().prediction);
    let id = runtime
        .view()
        .candidates
        .iter()
        .find(|row| row.text == "饭")
        .unwrap()
        .id;
    assert_eq!(
        runtime
            .dispatch(Action::Select(id))
            .unwrap()
            .commit
            .as_deref(),
        Some("饭")
    );
}

#[test]
fn next_word_prediction_space_and_digits_pick_like_ordinary_candidates() {
    let space = |value| Action::Character {
        value,
        shift: false,
    };
    for (action, expected) in [
        (Action::SelectHighlighted, "饭"),
        (space(b' '), "饭"),
        (space(b'1'), "饭"),
        (space(b'2'), "好"),
    ] {
        let (_directory, mut runtime) = prediction_runtime();
        assert_eq!(runtime.view().candidates[0].text, "饭");
        let transition = runtime.dispatch(action).unwrap();
        assert!(transition.handled);
        assert_eq!(transition.commit.as_deref(), Some(expected));
    }
}

#[test]
fn next_word_prediction_leaves_navigation_and_shortcuts_to_the_editor() {
    for (index, action) in [
        Action::NextCandidate,
        Action::PreviousCandidate,
        Action::NextPage,
        Action::PreviousPage,
        Action::FirstCandidateOrHome,
        Action::LastCandidate,
        Action::Command(Command::MoveRight),
        Action::Command(Command::ConversionLeft),
        Action::SegmentMoveLeft,
        Action::SegmentMoveRight,
    ]
    .into_iter()
    .enumerate()
    {
        let (_directory, mut runtime) = prediction_runtime();
        runtime.set_left_right_navigation(true);
        let transition = runtime.dispatch(action).unwrap();
        assert!(
            !transition.handled && transition.commit.is_none(),
            "action {index}"
        );
        assert!(transition.view.candidates.is_empty(), "action {index}");
    }
}

#[test]
fn super_jianpin_capital_word_uses_literal_candidates_and_space_commit() {
    for scheme in [0, 1] {
        let directory = tempfile::tempdir().unwrap();
        let mut options = real_engine_options(directory.path());
        options.scheme = scheme;
        let session = msime_engine::host::Session::new(&options).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        for text in ["JIT", "JSON"] {
            for byte in text.bytes() {
                let transition = runtime
                    .dispatch(Action::Character {
                        value: byte,
                        shift: true,
                    })
                    .unwrap();
                assert!(transition.handled && transition.commit.is_none());
            }
            assert_eq!(runtime.view().local_mode, "none");
            assert_eq!(runtime.view().editing_text, text);
            assert_eq!(texts(&runtime.view()), [text]);
            let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
            assert_eq!(committed.commit.as_deref(), Some(text));
            assert!(committed.view.editing_text.is_empty());
        }
        for byte in b"JIT" {
            runtime
                .dispatch(Action::Character {
                    value: *byte,
                    shift: true,
                })
                .unwrap();
        }
        let erased = runtime
            .dispatch(Action::Command(Command::Backspace))
            .unwrap();
        assert_eq!(erased.view.editing_text, "JI");
        assert_eq!(erased.view.local_mode, "none");
        let committed = runtime
            .dispatch(Action::Command(Command::CommitRaw))
            .unwrap();
        assert_eq!(committed.commit.as_deref(), Some("JI"));
    }
}

#[test]
fn bare_shortcut_rejected_capitals_stay_in_the_runtime_composition() {
    for (entry, continuation) in [(b'U', b'V'), (b'U', b'I'), (b'K', b'A'), (b'T', b'A')] {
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
        let transition = runtime
            .dispatch(Action::Character {
                value: continuation,
                shift: true,
            })
            .unwrap();
        let expected = String::from_utf8(vec![entry, continuation]).unwrap();
        assert!(transition.handled);
        assert!(transition.commit.is_none());
        assert_eq!(transition.view.local_mode, "none");
        assert_eq!(transition.view.editing_text, expected);
        let erased = runtime
            .dispatch(Action::Command(Command::Backspace))
            .unwrap();
        assert!(erased.commit.is_none());
        assert_eq!(erased.view.editing_text, (entry as char).to_string());
        assert_eq!(erased.view.local_mode, "none");
        let committed = runtime
            .dispatch(Action::Command(Command::CommitRaw))
            .unwrap();
        assert_eq!(
            committed.commit.as_deref(),
            Some((entry as char).to_string().as_str())
        );
    }
}

/// #10123：Shift 字母入口后只打了字母，模式不收的字母让整串留在 runtime 的组字里，驼峰英文不会中途上屏。
#[test]
fn camel_case_after_a_shortcut_entry_stays_in_the_runtime_composition() {
    for text in ["TextBlock", "TxB", "UbU", "Ui", "Uq", "KaA"] {
        let directory = tempfile::tempdir().unwrap();
        let session =
            msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        type_characters(&mut runtime, text);
        let view = runtime.view();
        assert_eq!(view.local_mode, "none", "{text}");
        assert_eq!(view.editing_text, text);
        let committed = runtime
            .dispatch(Action::Command(Command::CommitRaw))
            .unwrap();
        assert_eq!(committed.commit.as_deref(), Some(text));
    }
}

#[test]
fn unicode_mode_digits_compose_a_code_point_rather_than_picking_a_candidate() {
    let directory = tempfile::tempdir().unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(directory.path())).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();

    let shift_u = runtime
        .dispatch(Action::Character {
            value: b'U',
            shift: true,
        })
        .unwrap();
    assert_eq!(shift_u.view.local_mode, "unicode");

    for value in *b"4e2d" {
        let transition = runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
        // A digit read as a candidate index would commit here and leave the mode.
        assert!(
            transition.commit.is_none(),
            "{} committed instead of extending the code point",
            value as char
        );
        assert_eq!(transition.view.local_mode, "unicode");
    }
    assert_eq!(runtime.view().editing_text, "U4e2d");
    assert!(runtime
        .view()
        .candidates
        .iter()
        .any(|candidate| candidate.text == "中"));
}

/// Korean syllables commit themselves as the next one starts, and every way out of a syllable - Space, Enter, a digit, punctuation, leaving the client - commits it rather than dropping it. With no candidates, the navigation keys have nothing to do and go back to the host.
#[test]
fn korean_syllables_commit_through_the_runtime_without_candidates() {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.scheme = KOREAN_SCHEME;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    let character = |runtime: &mut Runtime, value: u8| {
        runtime
            .dispatch(Action::Character {
                value,
                shift: value.is_ascii_uppercase(),
            })
            .unwrap()
    };

    let mut committed = String::new();
    for value in *b"dkssud" {
        let transition = character(&mut runtime, value);
        assert!(transition.handled);
        committed.push_str(transition.commit.as_deref().unwrap_or_default());
    }
    assert_eq!(committed, "안");
    let view = runtime.view();
    assert_eq!(view.scheme, KOREAN_SCHEME);
    assert_eq!(runtime.scheme(), KOREAN_SCHEME);
    assert_eq!(view.preedit, "녕");
    assert_eq!(view.reading, "녕");
    assert_eq!(view.editing_text, "sud");
    assert!(view.candidates.is_empty());
    assert_eq!(view.page_count, 0);
    assert!(runtime.online_query().unwrap().is_none());
    assert!(!runtime.punctuation_host_context_available(false));

    // Candidate navigation has no list to move through and does not eat the key.
    for action in [
        Action::NextPage,
        Action::PreviousPage,
        Action::NextCandidate,
        Action::PreviousCandidate,
        Action::FirstCandidate,
        Action::LastCandidate,
    ] {
        let transition = runtime.dispatch(action).unwrap();
        assert!(!transition.handled);
        assert!(transition.commit.is_none());
        assert_eq!(transition.view.preedit, "녕");
    }

    // Space picks the highlighted candidate elsewhere; here it commits the syllable and passes through.
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(!space.handled);
    assert_eq!(space.commit.as_deref(), Some("녕"));
    assert_eq!(
        space.commit_context.as_ref().map(|context| context.scheme),
        Some(KOREAN_SCHEME)
    );
    assert_eq!(space.view.editing_text, "");

    // A digit is not a candidate key: it commits the syllable and the host inserts it.
    character(&mut runtime, b'r');
    character(&mut runtime, b'k');
    let digit = character(&mut runtime, b'1');
    assert!(!digit.handled);
    assert_eq!(digit.commit.as_deref(), Some("가"));

    // Punctuation typed as a character goes the punctuation route and stays ASCII.
    character(&mut runtime, b'r');
    character(&mut runtime, b'k');
    let period = character(&mut runtime, b'.');
    assert!(period.handled);
    assert_eq!(period.commit.as_deref(), Some("가."));
    character(&mut runtime, b'r');
    character(&mut runtime, b'k');
    let comma = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert_eq!(comma.commit.as_deref(), Some("가,"));
    let idle = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert!(!idle.handled && idle.commit.is_none());

    // Enter commits and passes through; Escape discards.
    character(&mut runtime, b'R');
    character(&mut runtime, b'k');
    let enter = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(!enter.handled);
    assert_eq!(enter.commit.as_deref(), Some("까"));
    character(&mut runtime, b'r');
    let escape = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(escape.handled && escape.commit.is_none());

    // Leaving the client commits the open syllable.
    character(&mut runtime, b'g');
    character(&mut runtime, b'k');
    let left = runtime.focus(false).unwrap();
    assert_eq!(left.commit.as_deref(), Some("하"));
    assert_eq!(left.view.editing_text, "");
    // Nothing composing: leaving commits nothing.
    runtime.focus(true).unwrap();
    assert!(runtime.focus(false).unwrap().commit.is_none());
    // Attaching a new client discards a syllable left open in the previous one instead of writing it into the new client.
    runtime.focus(true).unwrap();
    character(&mut runtime, b'g');
    character(&mut runtime, b'k');
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");
}

/// A digit the Engine already answered with a commit is not also a page selection: selecting would replace the commit, and the text it carried - a Korean syllable - would be lost.
#[test]
fn a_digit_that_already_committed_is_not_also_a_selection() {
    let mut runtime = Runtime::new(
        DigitCommitsEngine {
            reading: String::new(),
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime
        .dispatch(Action::Character {
            value: b'x',
            shift: false,
        })
        .unwrap();
    assert_eq!(runtime.view().candidates.len(), 2);
    let digit = runtime
        .dispatch(Action::Character {
            value: b'1',
            shift: false,
        })
        .unwrap();
    assert!(!digit.handled);
    assert_eq!(digit.commit.as_deref(), Some("x"));
    assert!(digit.view.candidates.is_empty());
}

/// A digit the scheme spells with is never a page selection, even when the Engine lets it go with candidates showing; outside a local mode the spelling symbols are the scheme's own keys (a Zhuyin tone or phonetic key, a VNI mark).
#[test]
fn a_spelling_digit_the_engine_let_go_is_not_a_selection() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    runtime.engine.spelling_symbols = "0123456789".into();
    for value in *b"ab" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    assert!(!runtime.view().candidates.is_empty());
    let digit = runtime
        .dispatch(Action::Character {
            value: b'2',
            shift: false,
        })
        .unwrap();
    assert!(!digit.handled);
    assert!(digit.commit.is_none());
    assert_eq!(digit.view.editing_text, "ab");

    // The same digit picks the row once the scheme no longer spells with it; the next key's snapshot is where the runtime learns that.
    runtime.engine.spelling_symbols.clear();
    runtime
        .dispatch(Action::Character {
            value: b'c',
            shift: false,
        })
        .unwrap();
    let picked = runtime
        .dispatch(Action::Character {
            value: b'2',
            shift: false,
        })
        .unwrap();
    assert_eq!(picked.commit.as_deref(), Some("candidate-1"));
}

#[test]
fn literal_capitals_survive_runtime_space_selection_with_lowercase_chinese() {
    for (scheme, input, expected) in [
        (0, "Fnihao", "F你好"),
        (1, "Fnihc", "F你好"),
        (0, "NIHAO", "NIHAO"),
        (1, "NIHC", "NIHC"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let mut options = real_engine_options(directory.path());
        options.scheme = scheme;
        rusqlite::Connection::open(std::path::Path::new(&options.dictionaries).join(msime_engine::assets::MAIN_DICTIONARY))
            .unwrap()
            .execute_batch("CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER); INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100);")
            .unwrap();
        let session = msime_engine::host::Session::new(&options).unwrap();
        let mut runtime = Runtime::new(session, 5).unwrap();
        runtime.focus(true).unwrap();
        for value in input.bytes() {
            let transition = character(&mut runtime, value);
            assert!(transition.handled && transition.commit.is_none());
        }
        assert_eq!(runtime.view().candidates[0].text, expected);
        let selected = runtime.dispatch(Action::SelectHighlighted).unwrap();
        assert_eq!(selected.commit.as_deref(), Some(expected));
        assert!(selected.view.editing_text.is_empty());
    }
}

#[test]
fn candidate_range_copies_one_batch_without_releasing_the_held_tail() {
    // 候选条每键只取一批：放出来的 12 行之内不向引擎要暂扣的 8 行，也不换代，首字母不必把整张声母表查出来。
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let view = runtime.view();
    let first = runtime.candidate_range(0, 48);
    assert_eq!(first.generation, view.generation);
    assert_eq!(first.total, 12);
    assert_eq!(first.candidates.len(), 12);
    let middle = runtime.candidate_range(3, 4);
    assert_eq!(middle.generation, view.generation);
    assert_eq!(
        middle
            .candidates
            .iter()
            .map(|candidate| candidate.id.index)
            .collect::<Vec<_>>(),
        vec![3, 4, 5, 6]
    );
    assert_eq!(runtime.view().generation, view.generation);
    assert!(runtime.candidate_range(5, 0).candidates.is_empty());
    assert_eq!(runtime.view().generation, view.generation);

    // 和视图里同一座位的那一行是同一个身份、同一个候选。
    assert_eq!(view.candidates.len(), 5);
    for (ranged, shown) in first.candidates.iter().zip(&view.candidates) {
        assert_eq!(ranged.id, shown.id);
        assert_eq!(ranged.text, shown.text);
    }
}

#[test]
fn candidate_range_past_the_released_rows_releases_the_tail_in_a_new_generation() {
    // 宿主把放出来的都建完了还要更多，才放出暂扣的尾部；座位可能重排，所以换一代，宿主据此从头取。
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let before = runtime.view().generation;
    let more = runtime.candidate_range(12, 48);
    assert!(more.generation > before);
    assert_eq!(more.total, 20);
    assert_eq!(more.candidates.len(), 8);
    assert_eq!(more.candidates[0].id.index, 12);
    assert_eq!(runtime.view().generation, more.generation);
    // 没有可放的了：同一代、一行不给，宿主据此停止追加。
    let exhausted = runtime.candidate_range(20, 48);
    assert_eq!(exhausted.generation, more.generation);
    assert_eq!(exhausted.total, 20);
    assert!(exhausted.candidates.is_empty());
    assert_eq!(
        runtime.candidate_range(0, 48).candidates.len(),
        runtime.all_candidates().candidates.len()
    );
}

// The runtime seats online candidates and reranks the Engine's list, so the page a host renders is not in the Engine's order. A selection names a seat on that page; the Engine has to be asked for the candidate sitting there, not for whatever it holds at the same number. fcitx5-native-ai caught this as an AI candidate shown in slot 1 committing the Engine's own second candidate.
#[test]
fn selecting_a_reseated_candidate_commits_that_candidate() {
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: vec!["本地一".into(), "本地二".into(), "AI".into()],
            codes: (0..3).map(|n| format!("code-{n}")).collect(),
            sources: vec![0, 0, 3],
            ..Fixture::default()
        },
        // 每页两个：AI 候选坐第一页最后一格，也就是引擎的第三个候选坐到第二格。
        2,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view.candidates;
    assert_eq!(
        page.iter()
            .map(|candidate| candidate.text.as_str())
            .collect::<Vec<_>>(),
        vec!["本地一", "AI"]
    );

    let done = runtime.dispatch(Action::Select(page[1].id)).unwrap();
    assert_eq!(done.commit.as_deref(), Some("AI"));
}

/// While a VNI word composes, a digit is a tone or vowel key and composes rather than picking a candidate; with nothing composing, a digit is the host's to type.
#[test]
fn vni_digits_compose_while_a_word_is_open() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = vietnamese_runtime(directory.path(), 1);

    let idle = character(&mut runtime, b'1');
    assert!(!idle.handled && idle.commit.is_none());
    assert_eq!(idle.view.editing_text, "");

    compose_vietnamese(&mut runtime, "a");
    assert_eq!(runtime.view().spelling_symbols, "0123456789");
    let digit = character(&mut runtime, b'1');
    assert!(digit.handled && digit.commit.is_none());
    assert_eq!(digit.view.editing_text, "á");

    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(!space.handled);
    assert_eq!(space.commit.as_deref(), Some("á"));

    let word = compose_vietnamese(&mut runtime, "vie65t");
    assert_eq!(word.view.editing_text, "việt");
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(space.commit.as_deref(), Some("việt"));
    assert_eq!(runtime.view().spelling_symbols, "");
}

/// Digits 1–9 pick from the visible page, and `'` is a syllable boundary the Engine takes while a word composes, on the character route and on both punctuation routes. The scheme is Chinese but its text is Traditional as stored, so nothing is script-converted.
#[test]
fn cantonese_digits_select_and_the_apostrophe_reaches_the_engine() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = cantonese_runtime(directory.path(), true);

    let typed = compose_cantonese(&mut runtime, "neihou");
    assert_eq!(typed.view.scheme, CANTONESE_SCHEME);
    assert_eq!(typed.view.editing_text, "nei hou");
    assert_eq!(texts(&typed.view), ["你好", "妳好", "你", "妳"]);
    assert!(typed.view.chinese_text);
    assert!(!typed.view.script_conversion);
    assert!(!typed.view.candidate_list_open);
    assert_eq!(typed.view.spelling_symbols, "'");

    let picked = character(&mut runtime, b'2');
    assert!(picked.handled);
    assert_eq!(picked.commit.as_deref(), Some("妳好"));
    let context = picked.commit_context.unwrap();
    assert_eq!(context.scheme, CANTONESE_SCHEME);
    assert!(!context.script_conversion);
    assert_eq!(picked.view.editing_text, "");
    assert!(picked.view.chinese_text);
    assert!(!picked.view.script_conversion);

    // A digit past the end of the page is swallowed rather than typed into the document.
    compose_cantonese(&mut runtime, "ngo");
    let beyond = character(&mut runtime, b'9');
    assert!(beyond.handled && beyond.commit.is_none());
    assert_eq!(beyond.view.editing_text, "ngo");
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();

    // `ngo'oi` keeps two syllables where the letters alone would read `ngoi` (外) first.
    for (route, action) in [
        (
            "character",
            Action::Character {
                value: b'\'',
                shift: false,
            },
        ),
        ("punctuation", Action::Punctuation(b'\'')),
        ("ascii punctuation", Action::PunctuationAscii(b'\'')),
    ] {
        compose_cantonese(&mut runtime, "ngo");
        let boundary = runtime.dispatch(action).unwrap();
        assert!(boundary.handled && boundary.commit.is_none(), "{route}");
        let typed = compose_cantonese(&mut runtime, "oi");
        assert_eq!(typed.view.editing_text, "ngo oi", "{route}");
        // 首位是两个音节组出的整句（#10557），第二位才是只覆盖 `ngo` 的「我」。
        assert_eq!(texts(&typed.view)[..2], ["我愛", "我"], "{route}");
        let picked = character(&mut runtime, b'2');
        assert_eq!(picked.commit.as_deref(), Some("我"), "{route}");
        let rest = character(&mut runtime, b'1');
        assert_eq!(rest.commit.as_deref(), Some("愛"), "{route}");
        assert_eq!(rest.view.editing_text, "", "{route}");
    }
}

/// A row covering only the leading syllables goes to the document at once, even for a host that draws held phrase pieces, and the rest keeps composing. With the learning switch off nothing the user picks is learned: the journal and the main dictionary keep their rows, and the same reading comes back in the same order. With the switch on Cantonese learns like Pinyin (#10758), which the Engine's own tests cover; here it only serves as the control.
#[test]
fn a_cantonese_partial_selection_commits_at_once_and_learns_nothing_with_learning_off() {
    // The control: the same two pieces picked with learning on make a word, so the comparison below would see a write. It runs in a directory of its own, because the learned rows are read back whatever the switch says and would reorder the candidates below. The baseline is taken after composing, because reading candidates can already create the journal with empty tables, so only the picks themselves can change the counts.
    let control = tempfile::tempdir().unwrap();
    let mut learning = cantonese_runtime(control.path(), true);
    learning.set_phrase_preedit(true);
    compose_cantonese(&mut learning, "neihou");
    let initial = database_rows(control.path());
    let piece = character(&mut learning, b'3');
    assert_eq!(piece.commit.as_deref(), Some("你"));
    let id = piece.view.candidates[1].id;
    let rest = learning.dispatch(Action::Select(id)).unwrap();
    assert_eq!(rest.commit.as_deref(), Some("號"));
    drop(learning);
    msime_engine::flush_personal_learning();
    // Some table must gain rows; a journal created with empty tables does not count as a write.
    let learned = database_rows(control.path());
    assert!(
        learned.iter().any(|(file, table, count)| {
            let previous = initial
                .iter()
                .find(|(before_file, before_table, _)| before_file == file && before_table == table)
                .map_or(0, |(_, _, before)| *before);
            *count > previous
        }),
        "the picks with learning on wrote no rows: {initial:?} -> {learned:?}"
    );

    let directory = tempfile::tempdir().unwrap();
    let mut runtime = cantonese_runtime(directory.path(), false);
    runtime.set_phrase_preedit(true);
    compose_cantonese(&mut runtime, "neihou");
    let before = database_rows(directory.path());
    let first = character(&mut runtime, b'3');
    assert!(first.handled);
    assert_eq!(first.commit.as_deref(), Some("你"));
    assert_eq!(first.view.phrase_prefix, "");
    assert_eq!(first.view.editing_text, "hou");
    assert_eq!(texts(&first.view), ["好", "號"]);
    let id = first.view.candidates[1].id;
    let second = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(second.commit.as_deref(), Some("號"));
    assert_eq!(second.view.phrase_prefix, "");
    assert_eq!(second.view.editing_text, "");

    // Picking the second row again and again does not lift it.
    for _ in 0..3 {
        compose_cantonese(&mut runtime, "neihou");
        assert_eq!(
            character(&mut runtime, b'2').commit.as_deref(),
            Some("妳好")
        );
    }
    let again = compose_cantonese(&mut runtime, "neihou");
    assert_eq!(texts(&again.view), ["你好", "妳好", "你", "妳"]);
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();

    drop(runtime);
    msime_engine::flush_personal_learning();
    assert_eq!(database_rows(directory.path()), before);
}

/// The Down key's command opens the list over the conversion. A digit picks a row on the visible page without committing, `0` is the bopomofo ㄢ and closes the list rather than picking, and Escape closes the list before a second one clears the composition.
#[test]
fn zhuyin_list_digits_select_without_commit_and_escape_steps_back() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = zhuyin_runtime(directory.path());

    compose_zhuyin(&mut runtime, "w96");
    let opened = runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    assert!(opened.handled && opened.commit.is_none());
    assert!(opened.view.candidate_list_open);
    assert_eq!(texts(&opened.view), ["台", "臺"]);

    let picked = character(&mut runtime, b'2');
    assert!(picked.handled && picked.commit.is_none());
    assert!(!picked.view.candidate_list_open);
    assert_eq!(picked.view.preedit, "臺");
    assert_eq!(picked.view.editing_text, "w96");

    // `0` with the list open spells ㄢ after the conversion instead of choosing a row.
    runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    let zero = character(&mut runtime, b'0');
    assert!(zero.handled && zero.commit.is_none());
    assert!(!zero.view.candidate_list_open);
    assert!(zero.view.candidates.is_empty());
    assert_eq!(zero.view.preedit, "臺ㄢ");

    // Space on a lone ㄢ is not a syllable: it is consumed and changes nothing.
    let toned = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert!(toned.handled && toned.commit.is_none());
    assert_eq!(toned.view.preedit, "臺ㄢ");

    // A digit past the end of the open page is swallowed and leaves the list as it was.
    let reopened = runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    assert!(reopened.view.candidate_list_open);
    let beyond = character(&mut runtime, b'9');
    assert!(beyond.handled && beyond.commit.is_none());
    assert!(beyond.view.candidate_list_open);
    assert_eq!(texts(&beyond.view), texts(&reopened.view));
    assert_eq!(beyond.view.preedit, reopened.view.preedit);

    let closed = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(closed.handled && closed.commit.is_none());
    assert!(!closed.view.candidate_list_open);
    assert!(!closed.view.editing_text.is_empty());
    let cleared = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert!(cleared.handled && cleared.commit.is_none());
    assert_eq!(cleared.view.editing_text, "");
    assert_eq!(runtime.view().preedit, "");
}

/// The stroke letters compose on the character route and the preedit draws their glyphs while editing_text keeps the letters; exact matches lead and completions follow, each character once. Digits 1-9 pick from the visible page, since the scheme spells with no digit or symbol. The text is written as stored, so nothing is script-converted.
#[test]
fn stroke_letters_compose_and_digits_select() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = stroke_runtime(directory.path());
    let idle = runtime.view();
    assert_eq!(idle.scheme, STROKE_SCHEME);
    assert_eq!(idle.spelling_symbols, "");
    assert!(idle.chinese_text);
    assert!(!idle.script_conversion);

    let typed = compose_stroke(&mut runtime, "hs");
    assert_eq!(typed.view.scheme, STROKE_SCHEME);
    assert_eq!(typed.view.editing_text, "hs");
    assert_eq!(typed.view.caret_position, 2);
    assert_eq!(typed.view.preedit, "一丨");
    assert_eq!(typed.view.reading, "一丨");
    assert_eq!(texts(&typed.view), ["十", "土"]);
    assert_eq!(typed.view.spelling_symbols, "");
    assert!(!typed.view.candidate_list_open);
    assert!(typed.view.chinese_text);
    assert!(!typed.view.script_conversion);

    let picked = character(&mut runtime, b'2');
    assert!(picked.handled);
    assert_eq!(picked.commit.as_deref(), Some("土"));
    let context = picked.commit_context.unwrap();
    assert_eq!(context.scheme, STROKE_SCHEME);
    assert!(!context.script_conversion);
    assert_eq!(picked.view.editing_text, "");
    assert_eq!(picked.view.preedit, "");

    // A digit past the end of the page is swallowed rather than typed into the document.
    compose_stroke(&mut runtime, "szh");
    let beyond = character(&mut runtime, b'9');
    assert!(beyond.handled && beyond.commit.is_none());
    assert_eq!(beyond.view.editing_text, "szh");
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
}

/// Picking a lower row again and again does not lift it, and nothing the user picks is written to any database.
#[test]
fn stroke_selections_learn_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = stroke_runtime(directory.path());
    let first = compose_stroke(&mut runtime, "hh");
    assert_eq!(texts(&first.view), ["二", "三", "王"]);
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    let before = database_rows(directory.path());

    for _ in 0..3 {
        compose_stroke(&mut runtime, "hh");
        assert_eq!(character(&mut runtime, b'3').commit.as_deref(), Some("王"));
    }
    let again = compose_stroke(&mut runtime, "hh");
    assert_eq!(texts(&again.view), ["二", "三", "王"]);
    runtime.dispatch(Action::Command(Command::Cancel)).unwrap();

    drop(runtime);
    msime_engine::flush_personal_learning();
    assert_eq!(database_rows(directory.path()), before);
}

#[test]
fn url_digit_is_input_not_a_pick() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "www");
    runtime.dispatch(Action::Punctuation(b'.')).unwrap();
    for value in *b"1234567890" {
        let transition = character(&mut runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{value} picked a candidate: {transition:?}"
        );
    }
    assert_eq!(runtime.view().editing_text, "www.1234567890");
    assert_eq!(runtime.view().local_mode, "url");
}

// 邮箱后缀显示着时，数字仍是网址的一部分而不是选候选；空格上屏的是打的网址，点选后缀才上屏整个邮箱。
#[test]
fn url_email_suffixes_leave_digits_and_space_to_the_address() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "abc");
    assert_eq!(runtime.view().spelling_symbols, "@#$%&");
    let at = runtime.dispatch(Action::Punctuation(b'@')).unwrap();
    assert!(at.handled && at.commit.is_none(), "{at:?}");
    assert_eq!(at.view.local_mode, "url");
    assert_eq!(texts(&at.view)[..3], ["abc@", "abc@qq.com", "abc@163.com"]);
    let digit = character(&mut runtime, b'1');
    assert!(digit.handled && digit.commit.is_none(), "{digit:?}");
    assert_eq!(
        texts(&digit.view),
        [
            "abc@1",
            "abc@163.com",
            "abc@126.com",
            "abc@139.com",
            "abc@189.cn"
        ]
    );
    let space = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(space.commit.as_deref(), Some("abc@1"));

    type_characters(&mut runtime, "abc");
    runtime.dispatch(Action::Punctuation(b'@')).unwrap();
    let id = runtime.view().candidates[1].id;
    let picked = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(picked.commit.as_deref(), Some("abc@qq.com"));
    assert_eq!(picked.view.local_mode, "none");
}

#[test]
fn moving_the_caret_invalidates_candidates_from_the_previous_prefix() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = ai_answer_runtime(directory.path(), 5);
    rusqlite::Connection::open(
        directory
            .path()
            .join("dictionaries")
            .join(msime_engine::assets::MAIN_DICTIONARY),
    )
    .unwrap()
    .execute_batch(
        "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_h VALUES('hao','h','好',100);\
         CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',1000);",
    )
    .unwrap();

    for caret in [Some(2), None] {
        type_characters(&mut runtime, "nihao");
        if caret.is_none() {
            runtime.set_caret(Some(2)).unwrap();
        }
        let before = runtime.view();
        assert_eq!(
            before.candidates[0].text,
            if caret.is_some() { "你好" } else { "你" }
        );
        let old = before.candidates[0].id;

        runtime.set_caret(caret).unwrap();

        let after = runtime.view();
        assert_ne!(before.candidates[0].text, after.candidates[0].text);
        let stale = runtime.dispatch(Action::Select(old));
        assert!(
            matches!(stale, Err(RuntimeError::StaleCandidate)),
            "{stale:?}"
        );
        assert_eq!(runtime.view().editing_text, "nihao");
        let selected = runtime
            .dispatch(Action::Select(after.candidates[0].id))
            .unwrap();
        assert_eq!(
            selected.commit.as_deref(),
            Some(after.candidates[0].text.as_str())
        );
        assert_eq!(
            selected.view.editing_text,
            if caret.is_some() { "hao" } else { "" }
        );
        runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    }
}
