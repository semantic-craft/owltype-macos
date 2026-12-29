use super::*;

/// `move_to_back` is the whole of the demotion rule that can be tested without an engine, and
/// the version this replaced shipped with no test at all — which is how it reached `develop`
/// dropping Japanese katakana and, separately, the model's own runner-up choices.
#[test]
fn demotion_moves_flagged_items_to_the_end_and_keeps_both_orders() {
    let mut items = vec!["a", "b", "c", "d", "e"];
    crate::move_to_back(&mut items, &[false, true, false, true, false]);
    assert_eq!(items, vec!["a", "c", "e", "b", "d"]);
}

#[test]
fn demotion_loses_nothing() {
    // The point of moving rather than removing: every candidate is still reachable by paging.
    let mut items: Vec<u32> = (0..9).collect();
    crate::move_to_back(
        &mut items,
        &[false, true, true, false, true, false, false, true, true],
    );
    let mut sorted = items.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..9).collect::<Vec<u32>>());
    assert_eq!(items.len(), 9);
}

#[test]
fn demotion_with_no_flags_is_identity() {
    let mut items = vec![1, 2, 3];
    crate::move_to_back(&mut items, &[false, false, false]);
    assert_eq!(items, vec![1, 2, 3]);
}

#[test]
fn a_short_flag_list_leaves_the_tail_in_place() {
    // Defensive: the parallel arrays are length-checked before this runs, but a mismatch must
    // not reorder anything it was not told about.
    let mut items = vec![1, 2, 3, 4];
    crate::move_to_back(&mut items, &[true]);
    assert_eq!(items, vec![2, 3, 4, 1]);
}

/// Tab and Shift+Tab page the candidate list, so with no candidates on screen the paging actions must not eat the key: the host has to insert the Tab or move focus as it would without the input method.
#[test]
fn idle_paging_passes_through_on_pinyin() {
    let assert_passes_through = |runtime: &mut Runtime<Fixture>| {
        for action in [Action::NextPage, Action::PreviousPage] {
            let transition = runtime.dispatch(action).unwrap();
            assert!(!transition.handled);
            assert!(transition.commit.is_none());
            assert!(transition.view.candidates.is_empty());
            assert_eq!(transition.view.preedit, "");
            assert_eq!(transition.view.reading, "");
            assert_eq!(transition.view.editing_text, "");
        }
    };

    // Focused with nothing typed.
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    assert_eq!(runtime.view().scheme, 0);
    assert_passes_through(&mut runtime);

    // Right after a commit the list is gone again, and paging must not reach back into it.
    let typed = type_key(&mut runtime);
    assert!(typed.handled);
    assert!(!typed.view.candidates.is_empty());
    let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("candidate-0"));
    assert!(committed.view.candidates.is_empty());
    assert_eq!(committed.view.reading, "");
    assert_passes_through(&mut runtime);
}

/// An idle session has no candidates to settle on, and asking is not an error.
#[test]
fn settling_while_idle_is_inert() {
    let mut runtime = runtime();
    runtime.focus(true).expect("focus");
    assert!(!runtime.rerank_settled());
}

#[test]
fn the_full_list_holds_what_paging_would_have_reached() {
    // Twelve offered and eight held back. Paging to the last page releases the eight; a host that
    // opens the whole list instead never paged, so it used to see only the first twelve and the
    // panel that promises everything was short by the tail of the answer.
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    assert_eq!(runtime.all_candidates().candidates.len(), 20);
    // Asking again is stable: there is nothing left to release and the list does not shift.
    let repeated = runtime.all_candidates();
    assert_eq!(repeated.candidates.len(), 20);
    assert_eq!(
        repeated.candidates.last().map(|c| c.text.as_str()),
        Some("candidate-19")
    );
    // And it agrees with what paging reaches, which is the behaviour it is standing in for.
    let mut paged = withholding_runtime(12, 8, 5);
    paged.focus(true).unwrap();
    type_key(&mut paged);
    for _ in 0..3 {
        paged.dispatch(Action::NextPage).unwrap();
    }
    assert_eq!(paged.all_candidates().candidates.len(), 20);
}

#[test]
fn releasing_the_held_tail_publishes_a_new_generation() {
    // 放出的尾部会重排座位，旧代次的 ID 若仍有效就会按新座位选中别的候选。release 构建不执行 `debug_assert!` 里的表达式，所以要在 `--release` 下也跑这条。
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let before = runtime.view().generation;
    let full = runtime.all_candidates();
    assert_eq!(full.candidates.len(), 20);
    assert!(full.generation > before);
    assert_eq!(runtime.view().generation, full.generation);
}

/// Settling that moves nothing keeps the generation, so a host that redraws on a new generation
/// does not flicker on every pause.
#[test]
fn settling_that_moves_nothing_keeps_the_generation() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    let page = type_key(&mut runtime).view;
    assert!(!runtime.rerank_settled());
    assert_eq!(runtime.view().generation, page.generation);
}
