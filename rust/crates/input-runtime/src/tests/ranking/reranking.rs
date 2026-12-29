use super::*;

#[test]
fn wubi_candidate_shortcuts_follow_the_presented_order_and_visible_page_size() {
    let mut runtime = wubi_shortcut_runtime(3);
    runtime.cached.candidates.rotate_right(1);
    runtime.engine_order = vec![2, 0, 1];
    let result = runtime.dispatch(Action::Punctuation(b';')).unwrap();
    assert_eq!(result.commit.as_deref(), Some("合成候选0"));
    let mut runtime = wubi_shortcut_runtime(3);
    runtime.page_size = 1;
    let result = runtime.dispatch(Action::PunctuationAscii(b';')).unwrap();
    assert!(result.commit.as_deref().unwrap().ends_with(';'));
}

/// The model reorders Chinese candidates; a Hanja list is a table in frequency order for one syllable and keeps that order, as does the runner-up demotion that only lattice readings are for.
#[test]
fn korean_lists_are_never_reranked_or_demoted() {
    let reordered = |scheme: u8, words: &[&str], sources: Vec<u8>, model: Option<SentenceModel>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme,
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).to_owned()).collect(),
                codes: vec!["gks".into(); words.len()],
                sources,
                ..Fixture::default()
            },
            5,
        )
        .unwrap();
        if let Some(model) = model {
            runtime.set_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
        }
        runtime.focus(true).unwrap();
        runtime
            .dispatch(Action::Character {
                value: b'g',
                shift: false,
            })
            .unwrap();
        texts(&runtime.view())
    };
    let hanja = ["韓", "漢", "寒"];
    let favours_cold = || Some(favouring_model(&['韓', '漢', '寒'], &['寒']));
    // The same rows under a pinyin scheme are reranked, so the model would move 寒 up if Korean let it.
    assert_eq!(
        reordered(0, &hanja, vec![LATTICE_SOURCE; 3], favours_cold()),
        ["寒", "韓", "漢"]
    );
    assert_eq!(
        reordered(
            KOREAN_SCHEME,
            &hanja,
            vec![LATTICE_SOURCE; 3],
            favours_cold()
        ),
        hanja
    );
    // Lattice-sourced sentence rows are demoted behind the first under a pinyin scheme and left alone under Korean.
    // The runtime pages five rows, so the view is the first page.
    let sentences = ["韓國語", "漢國語", "寒國語", "閑國語", "限國語", "國", "語"];
    let sources = || {
        let mut sources = vec![LATTICE_SOURCE; 5];
        sources.extend([0, 0]);
        sources
    };
    assert_eq!(
        reordered(0, &sentences, sources(), None),
        ["韓國語", "漢國語", "寒國語", "國", "語"]
    );
    assert_eq!(
        reordered(KOREAN_SCHEME, &sentences, sources(), None),
        sentences[..5]
    );
}

/// Without a settled model attached, the settle call is inert.
///
/// This is the shape every installation that ships one model is in, and the one where a mistake
/// would be invisible: a settle pass that quietly reordered candidates using the fast model would
/// look like the candidate window moving on its own after the user stopped typing.
#[test]
fn settling_without_a_second_model_changes_nothing() {
    let mut runtime = runtime();
    runtime.focus(true).expect("focus");
    for byte in b"nihao" {
        runtime
            .dispatch(Action::Character {
                value: *byte,
                shift: false,
            })
            .expect("type");
    }
    let before: Vec<String> = runtime
        .view()
        .candidates
        .iter()
        .map(|candidate| candidate.text.clone())
        .collect();
    assert!(!runtime.rerank_settled(), "no settled model, nothing to do");
    let after: Vec<String> = runtime
        .view()
        .candidates
        .iter()
        .map(|candidate| candidate.text.clone())
        .collect();
    assert_eq!(after, before);
}

/// The desktop sentence model switch gates the settled rerank without detaching the model: off, a settle leaves the list and its generation alone; back on, the same attached model reorders. Needs a shipped sentence model in `MSIME_NEURAL_MODEL_DIR` or `MSIME_EVAL_RESOURCES` (the desktop one, else the keyboard one standing in).
#[test]
fn the_desktop_switch_gates_the_settled_rerank() {
    let directories: Vec<std::path::PathBuf> = ["MSIME_NEURAL_MODEL_DIR", "MSIME_EVAL_RESOURCES"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(Into::into)
        .collect();
    let Some(model) = [
        "sentence-model-desktop.safetensors",
        "sentence-model.safetensors",
    ]
    .into_iter()
    .flat_map(|name| {
        directories
            .iter()
            .map(move |directory| directory.join(name))
    })
    .find(|path| path.is_file()) else {
        eprintln!("skipping the_desktop_switch_gates_the_settled_rerank: no sentence model in MSIME_NEURAL_MODEL_DIR or MSIME_EVAL_RESOURCES");
        return;
    };
    let model = SentenceModel::load(&std::fs::read(&model).unwrap()).unwrap();
    // Two lattice readings the model tells apart: the lattice put the misspelt one first.
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: vec!["输入发".into(), "输入法".into()],
            codes: vec!["shu'ru'fa".into(), "shu'ru'fa".into()],
            sources: vec![LATTICE_SOURCE, LATTICE_SOURCE],
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.set_settled_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
    runtime.focus(true).unwrap();
    runtime
        .dispatch(Action::Character {
            value: b's',
            shift: false,
        })
        .unwrap();
    let texts = |runtime: &Runtime<Fixture>| -> Vec<String> {
        runtime
            .view()
            .candidates
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect()
    };
    let before = texts(&runtime);
    assert_eq!(before, ["输入发", "输入法"]);
    let generation = runtime.view().generation;

    runtime.set_settled_rerank_enabled(false);
    assert!(!runtime.settled_rerank_enabled());
    assert!(!runtime.rerank_settled(), "switched off, nothing runs");
    assert_eq!(texts(&runtime), before);
    assert_eq!(runtime.view().generation, generation);

    runtime.set_settled_rerank_enabled(true);
    assert!(runtime.rerank_settled(), "switched back on, the model runs");
    assert_eq!(texts(&runtime), ["输入法", "输入发"]);
    assert!(runtime.view().generation > generation);
}

/// Typing `kiss` in kaomoji mode showed the catalog's 646th entry first: the reranker took the catalog rows for readings of the key and promoted the one it scored higher. Quick phrases, emoji and kaomoji keep their catalog's order, and are not promoted over the readings they are mixed into.
#[test]
fn the_reranker_leaves_catalog_rows_in_catalog_order() {
    let typed = |sources: Vec<u8>| -> Vec<String> {
        let mut runtime = Runtime::new(
            Fixture {
                local_mode: "none".into(),
                words: vec!["甲".into(), "乙".into()],
                codes: vec!["k".into(), "k".into()],
                sources,
                ..Fixture::default()
            },
            5,
        )
        .unwrap();
        let model = favouring_model(&['甲', '乙'], &['乙']);
        runtime.set_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
        runtime.focus(true).unwrap();
        runtime
            .dispatch(Action::Character {
                value: b'k',
                shift: false,
            })
            .unwrap();
        runtime
            .view()
            .candidates
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect()
    };
    // Two lattice readings are reranked, so the model would promote 乙 wherever it is allowed to.
    assert_eq!(typed(vec![LATTICE_SOURCE, LATTICE_SOURCE]), ["乙", "甲"]);
    for source in [5, 6, 7] {
        assert_eq!(typed(vec![source, source]), ["甲", "乙"], "source {source}");
        assert_eq!(
            typed(vec![LATTICE_SOURCE, source]),
            ["甲", "乙"],
            "source {source} mixed in"
        );
    }
}

/// Typing `dyn` under Wubi with mixed pinyin showed 太快 above 态: the corrected pinyin row took the dictionary exemption away from the whole list and the model promoted the longer code's row. A list the Wubi table answered keeps the Engine's order.
#[test]
fn a_wubi_list_keeps_the_exact_code_hit_first_under_the_reranker() {
    assert_eq!(typed_dyn_with_reranker(2, false), ["态", "太快", "顿"]);
    // The same list under a pinyin scheme is reranked, so the model would promote 太快 if Wubi let it.
    assert_eq!(typed_dyn_with_reranker(0, false), ["太快", "态", "顿"]);
    // A Wubi code only the pinyin fallback answered is pinyin, and is reranked like pinyin.
    assert_eq!(typed_dyn_with_reranker(2, true), ["太快", "态", "顿"]);
}

/// 静止重排把高亮那一条提到更前的页时，已翻开的页留在原地。
/// `rerank_settled` 若在挪动后把高亮置 0，这一页会回到第一页。
#[test]
fn a_settled_rerank_does_not_pull_an_open_page_back() {
    let words = [
        "甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸", "子", "丑",
    ];
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            codes: (0..words.len()).map(|n| format!("c{n}")).collect(),
            sources: vec![msime_engine::ordering::LATTICE_SOURCE; words.len()],
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let model = favouring_model(
        &[
            '甲', '乙', '丙', '丁', '戊', '己', '庚', '辛', '壬', '癸', '子', '丑',
        ],
        &['己'],
    );
    runtime.set_settled_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
    let second = runtime.dispatch(Action::NextPage).unwrap().view;
    assert_eq!(second.page, 1);
    assert_eq!(second.candidates[0].text, "己");

    assert!(runtime.rerank_settled());
    assert_eq!(runtime.cached.candidates[0], "己");
    let kept = runtime.view();
    assert_eq!(kept.page, 1);
    assert_eq!(kept.candidates[0].text, "戊");
    assert!(kept.candidates[0].highlighted);
    assert!(kept
        .candidates
        .iter()
        .all(|candidate| candidate.text != "己"));
}

#[test]
fn full_list_does_not_reorder_after_generation_identity_is_exhausted() {
    let mut runtime = withholding_runtime(12, 8, 5);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.generation = u64::MAX;
    let before = runtime.view();

    // Releasing the withheld tail would reorder seats but cannot allocate a new
    // generation. Keep the published IDs and their seat mapping stable instead.
    let full = runtime.all_candidates();
    assert_eq!(full.generation, u64::MAX);
    assert_eq!(full.candidates.len(), 12);
    assert_eq!(
        full.candidates
            .iter()
            .take(before.candidates.len())
            .map(|candidate| candidate.text.as_str())
            .collect::<Vec<_>>(),
        before
            .candidates
            .iter()
            .map(|candidate| candidate.text.as_str())
            .collect::<Vec<_>>()
    );
}

/// The sentence model and the runner-up demotion reorder Chinese lattice readings; a Cantonese or Stroke list comes from its own dictionary in its own order, so neither touches it.
#[test]
fn cantonese_lists_are_never_reranked_or_demoted() {
    let reordered = |scheme: u8, words: &[&str], sources: Vec<u8>, model: Option<SentenceModel>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme,
                local_mode: "none".into(),
                words: words.iter().map(|word| (*word).to_owned()).collect(),
                codes: vec!["neihou".into(); words.len()],
                sources,
                ..Fixture::default()
            },
            5,
        )
        .unwrap();
        if let Some(model) = model {
            runtime.set_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
        }
        runtime.focus(true).unwrap();
        runtime
            .dispatch(Action::Character {
                value: b'n',
                shift: false,
            })
            .unwrap();
        texts(&runtime.view())
    };
    let rows = ["你", "妳", "尼"];
    let favours = || Some(favouring_model(&['你', '妳', '尼'], &['尼']));
    // The same rows under a pinyin scheme are reranked, so the model would move 尼 up if Cantonese let it.
    assert_eq!(
        reordered(0, &rows, vec![LATTICE_SOURCE; 3], favours()),
        ["尼", "你", "妳"]
    );
    assert_eq!(
        reordered(CANTONESE_SCHEME, &rows, vec![LATTICE_SOURCE; 3], favours()),
        rows
    );
    // Stroke lists come from msime-stroke.db in its own order as well.
    assert_eq!(
        reordered(STROKE_SCHEME, &rows, vec![LATTICE_SOURCE; 3], favours()),
        rows
    );
    let sentences = ["你好嗎", "妳好嗎", "尼好嗎", "你號嗎", "妳號嗎", "你", "好"];
    let sources = || {
        let mut sources = vec![LATTICE_SOURCE; 5];
        sources.extend([0, 0]);
        sources
    };
    assert_eq!(
        reordered(0, &sentences, sources(), None),
        ["你好嗎", "妳好嗎", "尼好嗎", "你", "好"]
    );
    assert_eq!(
        reordered(CANTONESE_SCHEME, &sentences, sources(), None),
        sentences[..5]
    );
}

/// #6888：重排模型不拿 AI 候选和已退役的占位行比较。在线座位总会把 AI 行放回第一页最后一格和列表末尾，若让它们参与，回答一到就可能抢走本来要提到首位的本地候选，本地候选的次序随之改变。
#[test]
fn the_reranker_never_weighs_ai_rows_or_their_placeholder() {
    use msime_engine::ordering::{rerank_pick, ParallelOrderRows};
    let mut reranker = Reranker::new(std::sync::Arc::new(favouring_model(
        &['寒', '韓', '漢'],
        &['漢'],
    )));
    let texts: Vec<String> = ["寒", "韓", "漢"].map(str::to_owned).to_vec();
    let answers = vec![true; 3];
    let corrected = vec![false; 3];
    for (source, expected) in [(LATTICE_SOURCE, Some(2)), (3, None), (12, None)] {
        let sources = vec![LATTICE_SOURCE, LATTICE_SOURCE, source];
        let rows = ParallelOrderRows::new(&texts, &sources, &answers, &corrected);
        assert_eq!(
            rerank_pick(&mut reranker, "", 0, true, &rows),
            expected,
            "source {source}"
        );
    }
}

/// 拼音拆不开、英文完全匹配时引擎把英文放在首位（如 `hello`），句子模型不把它偏爱的中文行转到英文前面。英文行不算词典命中，若不挡住，开了句子模型的用户就看不到引擎的这个安排。首行换成整句时模型照常提它偏爱的行。
#[test]
fn the_reranker_leaves_a_leading_english_word_in_place() {
    use msime_engine::ordering::{rerank_pick, ParallelOrderRows};
    let mut reranker = Reranker::new(std::sync::Arc::new(favouring_model(
        &['何', '咯', '和'],
        &['和'],
    )));
    let texts: Vec<String> = ["hello", "何咯", "和"].map(str::to_owned).to_vec();
    let answers = vec![true; 3];
    let corrected = vec![false; 3];
    for (leader, expected) in [(LATTICE_SOURCE, Some(2)), (4, None)] {
        let sources = vec![leader, LATTICE_SOURCE, 0];
        let rows = ParallelOrderRows::new(&texts, &sources, &answers, &corrected);
        assert_eq!(
            rerank_pick(&mut reranker, "", 0, true, &rows),
            expected,
            "leader source {leader}"
        );
    }
}

/// 日文混输行领先时句子模型不重排；它在别的位置时模型也不拿它比较、不把它提到首位。
#[test]
fn the_reranker_leaves_mixed_japanese_rows_alone() {
    use msime_engine::ordering::{rerank_pick, ParallelOrderRows};
    let mut reranker = Reranker::new(std::sync::Arc::new(favouring_model(
        &['何', '咯', '和'],
        &['和'],
    )));
    let texts: Vec<String> = ["へっぉ", "何咯", "和"].map(str::to_owned).to_vec();
    let answers = vec![true; 3];
    let corrected = vec![false; 3];
    for (leader, expected) in [(LATTICE_SOURCE, Some(2)), (13, None)] {
        let sources = vec![leader, LATTICE_SOURCE, 0];
        let rows = ParallelOrderRows::new(&texts, &sources, &answers, &corrected);
        assert_eq!(
            rerank_pick(&mut reranker, "", 0, true, &rows),
            expected,
            "leader source {leader}"
        );
    }
    let texts: Vec<String> = ["何咯", "和"].map(str::to_owned).to_vec();
    for (second, expected) in [(0, Some(1)), (13, None)] {
        let sources = vec![LATTICE_SOURCE, second];
        let rows = ParallelOrderRows::new(&texts, &sources, &answers[..2], &corrected[..2]);
        assert_eq!(
            rerank_pick(&mut reranker, "", 0, true, &rows),
            expected,
            "second source {second}"
        );
    }
}
