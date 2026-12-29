use super::*;

#[cfg(unix)]
#[test]
fn dangling_segment_delimiter_cleanup_matches_windows_policy() {
    assert!(needs_dangling_segment_delimiter_backspace("ni'", 3));
    assert!(needs_dangling_segment_delimiter_backspace("ni''ma", 3));
    assert!(!needs_dangling_segment_delimiter_backspace("ni", 2));
    assert!(!needs_dangling_segment_delimiter_backspace("'ma", 0));
    assert!(!needs_dangling_segment_delimiter_backspace("ni'", 2));
    assert!(!needs_dangling_segment_delimiter_backspace("ni'", 9));
}

#[test]
fn auto_close_balance_accepts_only_the_book_title_opening() {
    let mut runtime = runtime();
    for invalid in [b'(', b'>', b'a', b' ', 0, 128, 255] {
        assert!(matches!(
            runtime.balance_paired_punctuation_after_auto_close(invalid),
            Err(RuntimeError::InvalidPunctuation)
        ));
    }
    assert!(runtime.engine.balanced_openings.is_empty());
    runtime
        .balance_paired_punctuation_after_auto_close(b'<')
        .unwrap();
    assert_eq!(runtime.engine.balanced_openings, vec![b'<']);
}

// Half a phrase belongs in the composition, not in the document. Picking a candidate that covers
// only part of the input leaves the Engine composing the rest and hands back the piece that was
// picked; sending that piece straight out puts half a phrase into the application - a search box
// searches for it, an editor records an undo step for it - while the user is still typing.
#[test]
fn a_chosen_phrase_piece_waits_for_the_rest_of_the_phrase() {
    let start = |remaining: Option<&str>| {
        let mut runtime = Runtime::new(
            Fixture {
                scheme: 0,
                dedicated_english: false,
                key_grid: None,
                nine_key_spellings: Vec::new(),
                local_mode: "none".into(),
                words: vec!["海滩".into(), "跑步".into()],
                codes: Vec::new(),
                text: String::new(),
                snapshot_fails: false,
                balanced_openings: Vec::new(),
                cache_resets: 0,
                context_resets: 0,
                withheld: Vec::new(),
                sources: Vec::new(),
                remaining_after_select: remaining.map(str::to_owned),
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
            5,
        )
        .unwrap();
        runtime.focus(true).unwrap();
        runtime
    };
    let pick = |runtime: &mut Runtime<Fixture>| {
        let id = runtime.view().candidates[0].id;
        runtime.dispatch(Action::Select(id)).unwrap()
    };

    // Off, which is what a host that cannot draw the piece gets: unchanged behaviour.
    let mut runtime = start(Some("paobu"));
    type_key(&mut runtime);
    let held = pick(&mut runtime);
    assert_eq!(held.commit.as_deref(), Some("海滩"));
    assert!(held.view.phrase_prefix.is_empty());

    // On: the piece is held, shown to the host separately from the editing text, and the whole
    // phrase goes out as one commit when the composition ends.
    let mut runtime = start(Some("paobu"));
    runtime.set_phrase_preedit(true);
    type_key(&mut runtime);
    let held = pick(&mut runtime);
    assert_eq!(held.commit, None);
    assert_eq!(held.view.phrase_prefix, "海滩");
    assert_eq!(held.view.editing_text, "paobu");
    let rest = runtime.view().candidates[1].id;
    let done = runtime.dispatch(Action::Select(rest)).unwrap();
    assert_eq!(done.commit.as_deref(), Some("海滩跑步"));
    assert!(done.view.phrase_prefix.is_empty());
    assert!(done.view.editing_text.is_empty());

    // Escape throws away what was chosen along with what was typed, as the reference's _HandleCancel
    // does - it clears word_for_creating_word in the same breath as terminating the composition.
    let mut runtime = start(Some("paobu"));
    runtime.set_phrase_preedit(true);
    type_key(&mut runtime);
    pick(&mut runtime);
    let cancelled = runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    assert_eq!(cancelled.commit, None);
    assert!(cancelled.view.phrase_prefix.is_empty());

    // Leaving the client cancels the composition too, but there the piece goes to the document:
    // before it was ever held back it would already be there, and a click into another window is
    // not the user throwing the phrase away.
    let mut runtime = start(Some("paobu"));
    runtime.set_phrase_preedit(true);
    type_key(&mut runtime);
    pick(&mut runtime);
    let blurred = runtime.focus(false).unwrap();
    assert_eq!(blurred.commit.as_deref(), Some("海滩"));
    assert!(blurred.view.phrase_prefix.is_empty());

    // A commit that no candidate was picked for is not part of a phrase. Punctuation finishes the
    // composition and sends the mark out with it; that commit has to read the same either way.
    let mut plain = start(None);
    type_key(&mut plain);
    let expected = plain.dispatch(Action::Punctuation(b',')).unwrap().commit;
    assert!(expected.is_some());
    let mut runtime = start(None);
    runtime.set_phrase_preedit(true);
    type_key(&mut runtime);
    let punctuated = runtime.dispatch(Action::Punctuation(b',')).unwrap();
    assert_eq!(punctuated.commit, expected);
    assert!(punctuated.view.phrase_prefix.is_empty());

    // Turning it off with a piece in hand hands the piece back rather than dropping it.
    let mut runtime = start(Some("paobu"));
    runtime.set_phrase_preedit(true);
    type_key(&mut runtime);
    pick(&mut runtime);
    assert_eq!(runtime.set_phrase_preedit(false).as_deref(), Some("海滩"));
    assert!(runtime.view().phrase_prefix.is_empty());
}

// The one place this leaves the reference: there, backspacing the remaining reading away keeps the
// chosen piece on screen with nothing after it. Holding text with no composition under it would
// make every host's "is there a composition" test lie, so the piece is committed instead.
#[test]
fn a_phrase_piece_survives_the_reading_being_deleted() {
    let mut runtime = Runtime::new(
        Fixture {
            scheme: 0,
            dedicated_english: false,
            key_grid: None,
            nine_key_spellings: Vec::new(),
            local_mode: "none".into(),
            words: vec!["海滩".into(), "跑步".into()],
            codes: Vec::new(),
            text: String::new(),
            snapshot_fails: false,
            balanced_openings: Vec::new(),
            cache_resets: 0,
            context_resets: 0,
            withheld: Vec::new(),
            sources: Vec::new(),
            remaining_after_select: Some("p".into()),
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
        5,
    )
    .unwrap();
    runtime.set_phrase_preedit(true);
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    let id = runtime.view().candidates[0].id;
    let held = runtime.dispatch(Action::Select(id)).unwrap();
    assert_eq!(held.view.phrase_prefix, "海滩");

    let emptied = runtime
        .dispatch(Action::Command(Command::Backspace))
        .unwrap();
    assert!(emptied.view.editing_text.is_empty());
    assert_eq!(emptied.commit.as_deref(), Some("海滩"));
    assert!(emptied.view.phrase_prefix.is_empty());
}

/// 14 键的原样上屏是结束组字，从宿主高亮的那一行开始，与 `Finish` 相同：重排后用户看到的首位不一定是引擎的首位。九键的原样上屏照旧交给引擎上屏数字。
#[test]
fn fourteen_key_commit_raw_finishes_from_the_highlighted_row() {
    let mut runtime = runtime();
    runtime.focus(true).unwrap();
    runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
    for &letter in b"bu" {
        runtime.dispatch(Action::GridKey(letter)).unwrap();
    }
    runtime.dispatch(Action::NextCandidate).unwrap();
    let committed = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(
        committed.commit.as_deref(),
        Some("candidate-1-remaining-segments")
    );
    assert!(committed.view.editing_text.is_empty());

    runtime.set_key_grid(Some(KeyGrid::NineKey)).unwrap();
    for &digit in b"64" {
        runtime
            .dispatch(Action::Character {
                value: digit,
                shift: false,
            })
            .unwrap();
    }
    let raw = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert!(raw.commit.is_none(), "{:?}", raw.commit);
}

#[test]
fn the_kept_readings_follow_the_first_one_wherever_it_sits() {
    let mut runtime = lattice_runtime(&[
        ("根据", 0),
        ("通过虚开发票", 8),
        ("跟", 0),
        ("通过需开发票", 8),
        ("通过虚开发飘", 8),
        ("通过需开发飘", 8),
    ]);
    assert_eq!(
        candidate_texts(&mut runtime),
        [
            "根据",
            "通过虚开发票",
            "通过需开发票",
            "通过虚开发飘",
            "跟",
            "通过需开发飘",
        ]
    );
}

#[test]
fn only_readings_as_wide_as_the_first_are_counted() {
    // A shorter lattice row is a reading of part of the key, not a runner-up for the whole of it.
    let mut runtime = lattice_runtime(&[
        ("根据官方新闻稿", 8),
        ("根据官方", 8),
        ("根据", 0),
        ("根据官房新闻稿", 8),
        ("根据关防新闻稿", 8),
        ("根据官方新闻高", 8),
    ]);
    assert_eq!(
        candidate_texts(&mut runtime),
        [
            "根据官方新闻稿",
            "根据官房新闻稿",
            "根据关防新闻稿",
            "根据官方",
            "根据",
            "根据官方新闻高",
        ]
    );
}

/// Attaching a client discards what was composing in the previous one. A Cancel with the Hanja list open only closes the list, so the discard must not stop there and carry the syllable into the new client.
#[test]
fn attaching_a_client_discards_a_syllable_whose_hanja_list_is_open() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = korean_runtime(directory.path());
    open_korean_hanja(&mut runtime, "gks");
    let attached = runtime.focus(true).unwrap();
    assert!(attached.commit.is_none());
    assert_eq!(attached.view.editing_text, "");
    assert_eq!(attached.view.preedit, "");
    assert!(attached.view.candidates.is_empty());
    // The next key starts from nothing rather than finishing 한 into the new client.
    let typed = runtime
        .dispatch(Action::Character {
            value: b'r',
            shift: false,
        })
        .unwrap();
    assert!(typed.commit.is_none());
    assert_eq!(typed.view.preedit, "ㄱ");
}

// The apostrophe is no spelling symbol, so a host may send it as punctuation; after a unit it separates the target instead of finishing the expression.
#[test]
fn an_apostrophe_after_a_unit_separates_the_target_on_every_route() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    for action in [
        Action::Punctuation(b'\''),
        Action::PunctuationAscii(b'\''),
        Action::Character {
            value: b'\'',
            shift: false,
        },
    ] {
        character(&mut runtime, b'V');
        for value in *b"3jin" {
            character(&mut runtime, value);
        }
        let separated = runtime.dispatch(action).unwrap();
        assert!(separated.handled && separated.commit.is_none());
        character(&mut runtime, b'g');
        assert_eq!(runtime.view().editing_text, "V3jin'g");
        assert_eq!(runtime.view().candidates[0].text, "1500克");
        assert!(runtime.online_query().unwrap().is_none());
        assert!(runtime.command_translation().is_none());
        runtime.dispatch(Action::Command(Command::Cancel)).unwrap();
    }
    // Before any unit the apostrophe is still the mark that ends the expression.
    character(&mut runtime, b'V');
    character(&mut runtime, b'3');
    let highlighted = runtime.view().candidates[0].text.clone();
    let committed = runtime.dispatch(Action::PunctuationAscii(b'\'')).unwrap();
    assert_eq!(committed.commit, Some(format!("{highlighted}'")));
    assert_eq!(committed.view.local_mode, "none");
}

// A mark on a bare `/` or `@` is punctuation on every route: the mode ends and nothing from its list is committed.
#[test]
fn a_mark_on_a_bare_slash_or_at_is_not_a_pick() {
    let directory = tempfile::tempdir().unwrap();
    let mut runtime = generated_mode_runtime(directory.path());
    for (open, action, expected) in [
        (b'/', Action::Punctuation(b'/'), "//"),
        (b'/', Action::Punctuation(b','), "/，"),
        (b'/', Action::PunctuationAscii(b','), "/,"),
        (
            b'/',
            Action::Character {
                value: b'/',
                shift: false,
            },
            "//",
        ),
        (b'@', Action::Punctuation(b'@'), "@@"),
    ] {
        assert_eq!(character(&mut runtime, open).view.editing_text.len(), 1);
        let ended = runtime.dispatch(action).unwrap();
        assert!(ended.handled);
        assert_eq!(ended.commit.as_deref(), Some(expected));
        assert_eq!(ended.view.local_mode, "none");
    }
    // Space still takes the first row, and Enter the literal prefix.
    character(&mut runtime, b'/');
    let first = runtime.view().candidates[0].text.clone();
    let picked = runtime.dispatch(Action::SelectHighlighted).unwrap();
    assert_eq!(picked.commit, Some(first));
    character(&mut runtime, b'/');
    let raw = runtime
        .dispatch(Action::Command(Command::CommitRaw))
        .unwrap();
    assert_eq!(raw.commit.as_deref(), Some("/"));
    // A host flush (focus moving, the host inserting text) keeps the literal prefix too.
    for open in *b"/@" {
        character(&mut runtime, open);
        let flushed = runtime.dispatch(Action::Finish).unwrap();
        assert_eq!(
            flushed.commit.as_deref(),
            Some(&*char::from(open).to_string())
        );
        assert_eq!(flushed.view.local_mode, "none");
    }
}

// A phrase held over an emptied reading is still a composition: swapping the engine under it would
// retype the old scheme's reading into the new one on the next Backspace.
#[test]
fn a_held_phrase_over_an_emptied_reading_is_not_idle() {
    let mut runtime = phrase_runtime("haitanpaobu", vec![6]);
    let id = runtime.view().candidates[0].id;
    runtime.dispatch(Action::Select(id)).unwrap();
    let kept = runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert_eq!(kept.view.phrase_prefix, "海滩");
    assert!(kept.view.editing_text.is_empty());
    assert!(!runtime.is_idle());
    let generation = runtime.view().generation;
    assert!(matches!(
        runtime.replace_engine(PhraseEngine::new(vec![6]), 5),
        Err(RuntimeError::CompositionActive)
    ));
    assert!(matches!(
        runtime.set_page_size(7),
        Err(RuntimeError::CompositionActive)
    ));
    assert!(matches!(
        runtime.set_nine_key_enabled(false),
        Err(RuntimeError::CompositionActive)
    ));
    assert_eq!(runtime.view().generation, generation);
    // Dropping the held piece ends the composition.
    runtime.dispatch(Action::SegmentBackspace).unwrap();
    assert!(runtime.is_idle());
}
