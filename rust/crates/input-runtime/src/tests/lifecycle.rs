use super::*;

#[test]
fn taking_focus_discards_held_phrase_even_if_refresh_fails() {
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: vec!["海滩".into()],
            remaining_after_select: Some("paobu".into()),
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.set_phrase_preedit(true);
    runtime.focus(true).unwrap();
    for value in *b"haitanpaobu" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    let selected = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(selected)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(runtime.phrase_selections.len(), 1);
    runtime.engine.snapshot_fails = true;

    assert!(runtime.focus(true).is_err());

    assert!(runtime.phrase_prefix.is_empty());
    assert!(runtime.phrase_selections.is_empty());
    runtime.engine.snapshot_fails = false;
    assert!(runtime.focus(true).unwrap().commit.is_none());
}

#[test]
fn replacement_requires_verified_idle_and_preserves_session_focus() {
    let mut active = runtime();
    active.focus(true).unwrap();
    let old = type_key(&mut active).view;
    assert!(matches!(
        active.replace_engine(runtime().engine, 2),
        Err(RuntimeError::CompositionActive)
    ));
    assert_eq!(active.view().editing_text, old.editing_text);
    active.dispatch(Action::Command(Command::Cancel)).unwrap();
    active.replace_engine(runtime().engine, 2).unwrap();
    let updated = type_key(&mut active).view;
    assert_eq!(updated.session, old.session);
    assert!(updated.focused && updated.generation > old.generation);
    assert_eq!(updated.candidates.len(), 2);
    assert!(matches!(
        active.dispatch(Action::Select(old.candidates[0].id)),
        Err(RuntimeError::StaleCandidate)
    ));
    active.engine.snapshot_fails = true;
    assert!(active.refresh().is_err());
    assert!(active.view().editing_text.is_empty());
    assert!(
        !active.is_idle(),
        "missing snapshot is not proof of idle Engine"
    );
    assert!(matches!(
        active.replace_engine(runtime().engine, 2),
        Err(RuntimeError::CompositionActive)
    ));
}

#[test]
fn replacement_snapshot_failure_keeps_the_original_engine() {
    let mut active = runtime();
    active.focus(true).unwrap();
    let generation = active.view().generation;
    let mut replacement = runtime().engine;
    replacement.snapshot_fails = true;
    assert!(active.replace_engine(replacement, 2).is_err());
    assert_eq!(active.view().generation, generation);
    assert_eq!(type_key(&mut active).view.candidates.len(), 5);
}

#[test]
fn switching_language_clears_held_phrase_even_if_refresh_fails() {
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: vec!["海滩".into()],
            remaining_after_select: Some("paobu".into()),
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.set_phrase_preedit(true);
    runtime.focus(true).unwrap();
    for value in *b"haitanpaobu" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    let selected = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(selected)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(runtime.phrase_selections.len(), 1);
    runtime.engine.snapshot_fails = true;

    assert!(runtime.set_dedicated_english(true).is_err());

    assert!(runtime.engine.dedicated_english);
    assert!(runtime.phrase_prefix.is_empty());
    assert!(runtime.phrase_selections.is_empty());
}

#[test]
fn finish_preserves_engine_completion_of_remaining_segments() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime.dispatch(Action::NextPage).unwrap();
    let result = runtime.dispatch(Action::Finish).unwrap();
    assert_eq!(
        result.commit.as_deref(),
        Some("candidate-5-remaining-segments")
    );
    assert!(result.view.preedit.is_empty());
}

#[test]
fn cache_maintenance_reaches_engine_without_acquiring_focus() {
    let mut runtime = runtime();
    let idle = runtime.dispatch(Action::ResetCache).unwrap();
    assert!(idle.handled);
    assert!(idle.commit.is_none());
    assert_eq!(runtime.engine.cache_resets, 1);
    assert!(!runtime.focused);
    assert!(!type_key(&mut runtime).handled);

    runtime.focus(true).unwrap();
    let composed = type_key(&mut runtime);
    let refreshed = runtime.dispatch(Action::ResetCache).unwrap();
    assert_eq!(runtime.engine.cache_resets, 2);
    assert_eq!(refreshed.view.preedit, composed.view.preedit);
    assert!(refreshed.commit.is_none());

    runtime.focus(false).unwrap();
    assert!(runtime.dispatch(Action::ResetCache).unwrap().handled);
    assert_eq!(runtime.engine.cache_resets, 3);
    assert!(!runtime.focused);
    assert!(!type_key(&mut runtime).handled);
}

#[test]
fn regrouping_twice_changes_nothing() {
    // The settle pass runs the same regrouping over a list that already went through it.
    let mut runtime = lattice_runtime(&[
        ("根据官方新闻稿", 8),
        ("根据", 0),
        ("根据官房新闻稿", 8),
        ("根据关防新闻稿", 8),
        ("根据官方新闻高", 8),
    ]);
    let before = candidate_texts(&mut runtime);
    assert!(!runtime.demote_runner_up_readings());
    assert_eq!(candidate_texts(&mut runtime), before);
}

#[test]
fn mention_places_switch_on_live_and_carry_their_parent() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    character(&mut runtime, b'@');
    for value in *b"shenzhen" {
        character(&mut runtime, value);
    }
    assert!(runtime
        .view()
        .candidates
        .iter()
        .all(|candidate| candidate.text != "深圳市"));
    runtime.set_mention_places(true).unwrap();
    let view = runtime.view();
    assert_eq!(view.candidates[0].text, "深圳市");
    assert_eq!(view.candidates[0].annotation, "广东省");
    assert_eq!(view.candidates[0].code, "shen'zhen'shi");
    runtime.set_mention_places(false).unwrap();
    assert!(runtime
        .view()
        .candidates
        .iter()
        .all(|candidate| candidate.text != "深圳市"));
}

/// The scheme predicates the runtime reads give, for every existing scheme, exactly what the ordinal comparisons they replaced gave.
#[test]
fn scheme_predicates_reproduce_the_ordinal_rules_they_replace() {
    use super::super::runtime::{runtime_reorders_candidates, script_conversion};
    use msime_engine::SchemeType;
    for ordinal in 0..=4u8 {
        let scheme = SchemeType::from_u8(ordinal).unwrap();
        // Smart punctuation: neither Japanese nor Korean.
        assert_eq!(
            scheme.host_smart_punctuation(),
            ordinal != 3 && ordinal != KOREAN_SCHEME,
            "{ordinal}"
        );
        // Nine-key: quanpin only.
        assert_eq!(scheme.nine_key(), ordinal == 0, "{ordinal}");
        // Phrase holding, reranking and runner-up demotion: everything but Korean.
        assert_eq!(
            scheme.holds_phrase_progress(),
            ordinal != KOREAN_SCHEME,
            "{ordinal}"
        );
        assert_eq!(
            runtime_reorders_candidates(ordinal),
            ordinal != KOREAN_SCHEME,
            "{ordinal}"
        );
        // Committing on blur and the double Cancel of an open list: Korean only.
        assert_eq!(
            scheme.commits_on_blur(),
            ordinal == KOREAN_SCHEME,
            "{ordinal}"
        );
        assert_eq!(
            scheme.has_openable_candidate_list(),
            ordinal == KOREAN_SCHEME,
            "{ordinal}"
        );
        // The cloud gate refused Korean; Wubi never had a query the Engine called eligible.
        assert_eq!(
            scheme.cloud_eligible(),
            ordinal != 2 && ordinal != KOREAN_SCHEME,
            "{ordinal}"
        );
        // Only the schemes that open local modes listed idle spelling symbols (`/`, `@`).
        assert_eq!(scheme.opens_local_modes(), ordinal <= 1, "{ordinal}");
        assert_eq!(
            script_conversion(ordinal, "none"),
            ordinal <= 2,
            "{ordinal}"
        );
    }
    // The placeholder snapshot of a failed refresh names no scheme and keeps the treatment the ordinal comparisons gave it.
    assert!(runtime_reorders_candidates(255));
    assert!(!script_conversion(255, "none"));

    // The cloud gate reads the predicate: a Wubi query claiming eligibility is refused like a Korean one, and so is a query naming no scheme.
    let query = |scheme: u8| OnlineQuery {
        mode: msime_engine::OnlineInputMode::Pinyin,
        scheme,
        generation: 1,
        identity: "x".into(),
        query_text: "ni".into(),
        cache_key: "x".into(),
        pinyin_segments: vec![],
        cloud_eligible: true,
        ai_eligible: false,
        cloud_candidates: true,
        cloud_request: None,
        session_id: 1,
        ai_context: String::new(),
        ai_assistant: None,
        ai_cache_only: false,
    };
    for scheme in [0, 1, 3] {
        assert!(cloud_request_url(&query(scheme)).is_some(), "{scheme}");
    }
    for scheme in [2, KOREAN_SCHEME, 255] {
        assert!(cloud_request_url(&query(scheme)).is_none(), "{scheme}");
    }
}

/// `chinese_text`, `script_conversion` and `candidate_list_open` for the existing schemes, and the host-facing checks that now read predicates.
#[test]
fn views_carry_the_scheme_traits_of_existing_schemes() {
    for scheme in 0..=4u8 {
        let mut runtime = scheme_runtime(scheme, "none");
        let view = runtime.view();
        assert_eq!(view.chinese_text, scheme <= 2, "{scheme}");
        assert_eq!(view.script_conversion, scheme <= 2, "{scheme}");
        assert!(!view.candidate_list_open, "{scheme}");
        assert_eq!(
            runtime.punctuation_host_context_available(false),
            scheme <= 2,
            "{scheme}"
        );
        assert!(!runtime.punctuation_host_context_available(true));
        assert_eq!(
            matches!(
                runtime.set_nine_key_enabled(true),
                Err(RuntimeError::InvalidNineKeyScheme)
            ),
            scheme != 0,
            "{scheme}"
        );
        if scheme == 0 {
            runtime.set_nine_key_enabled(false).unwrap();
        }

        type_key(&mut runtime);
        let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
        assert_eq!(committed.commit.as_deref(), Some("甲"));
        let context = committed.commit_context.unwrap();
        assert_eq!(context.scheme, scheme);
        assert_eq!(context.script_conversion, scheme <= 2, "{scheme}");
    }
}

// 选中组字里的 `https://` 不上屏，以它进入网址模式；选中补全了顶级域名的行同样不上屏。
#[test]
fn url_completions_picked_through_the_runtime_keep_composing() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = url_runtime(directory.path(), 0);
    type_characters(&mut runtime, "htt");
    let view = runtime.view();
    let at = texts(&view)
        .iter()
        .position(|text| text == "https://")
        .unwrap();
    let picked = runtime
        .dispatch(Action::Select(view.candidates[at].id))
        .unwrap();
    assert!(picked.handled && picked.commit.is_none(), "{picked:?}");
    assert_eq!(picked.view.local_mode, "url");
    assert_eq!(picked.view.editing_text, "https://");
    type_characters(&mut runtime, "example");
    let id = runtime.view().candidates[1].id;
    let tld = runtime.dispatch(Action::Select(id)).unwrap();
    assert!(tld.handled && tld.commit.is_none(), "{tld:?}");
    assert_eq!(tld.view.editing_text, "https://example.com");
    let committed = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(committed.commit.as_deref(), Some("https://example.com"));
}
