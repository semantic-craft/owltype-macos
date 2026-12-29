use super::*;

#[test]
fn english_keypad_filters_full_code_before_prefix_limit() {
    for grid in [KeyGrid::NineKey, KeyGrid::FourteenKey] {
        for english_only in [false, true] {
            let fixture = fixture();
            Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
                    .unwrap()
                    .execute_batch("INSERT INTO english_words VALUES('previewing','previewing',1),('previewsa','previewsa',100),('previewsb','previewsb',100),('previewsc','previewsc',100),('previewsd','previewsd',100),('previewse','previewse',100);")
                    .unwrap();
            let mut session = open(&fixture.paths, false, mixed());
            session.set_grid(grid);
            session.set_english_only(english_only);
            type_digits(&mut session, &grid.encode("previewing"));
            assert!(
                words(&session).iter().any(|word| word == "previewing"),
                "完整组码不能被不匹配的高权重前缀词挤掉：{grid:?}，专用英文={english_only}"
            );
            let result = session.select(index_of(&session, "previewing"));
            assert_eq!(result.commit.as_deref(), Some("previewing"));
        }
    }
}

#[test]
fn english_keypad_prefix_limit_uses_final_ranking() {
    let fixture = fixture();
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
            .unwrap()
            .execute_batch("INSERT INTO english_words VALUES('commit','COMMIT',1),('commita','commita',100),('commitb','commitb',100),('commitc','commitc',100),('commitd','commitd',100),('commite','commite',100);")
            .unwrap();
    let mut session = open(&fixture.paths, false, mixed());
    session.set_english_only(true);
    type_digits(&mut session, "266648");
    assert_eq!(words(&session).first().map(String::as_str), Some("COMMIT"));
    assert_eq!(words(&session).len(), ENGLISH_LIMIT);
}

#[test]
fn english_keypad_invalid_rows_do_not_consume_prefix_limit() {
    let fixture = fixture();
    let db = Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY)).unwrap();
    for lookup in [
        "commit!",
        "commit ",
        "commit9",
        "commit-é",
        "commit\0suffix",
        "commit",
    ] {
        let display = (lookup != "commit").then_some("合成无效词");
        db.execute(
            "INSERT INTO english_words VALUES(?1,?2,1000)",
            rusqlite::params![lookup, display],
        )
        .unwrap();
    }
    db.execute_batch("INSERT INTO english_words VALUES('commiT','don''t',1);")
        .unwrap();
    let mut session = open(&fixture.paths, false, mixed());
    session.set_english_only(true);
    type_digits(&mut session, "266648");
    assert_eq!(words(&session), ["don't"]);
}

#[test]
#[ignore = "需要通过 MSIME_TEST_ENGLISH_DICTIONARY 指定已校验的发布英文词库"]
fn english_keypad_shipped_dictionary_reported_words() {
    let database =
        std::env::var_os("MSIME_TEST_ENGLISH_DICTIONARY").expect("指定已校验的发布英文词库");
    let fixture = fixture();
    std::fs::copy(
        database,
        fixture.paths.dictionary(assets::ENGLISH_DICTIONARY),
    )
    .unwrap();
    for grid in [KeyGrid::NineKey, KeyGrid::FourteenKey] {
        for english_only in [false, true] {
            for (lookup, display) in [
                ("github", "GitHub"),
                ("preview", "preview"),
                ("commit", "commit"),
                ("clash", "clash"),
            ] {
                let mut session = open(&fixture.paths, false, mixed());
                session.set_grid(grid);
                session.set_english_only(english_only);
                type_digits(&mut session, &grid.encode(lookup));
                assert!(
                    words(&session).iter().any(|word| word == display),
                    "发布词库缺少候选：{display}，{grid:?}，专用英文={english_only}"
                );
                assert_eq!(
                    session
                        .select(index_of(&session, display))
                        .commit
                        .as_deref(),
                    Some(display)
                );
            }
        }
    }
}

#[test]
fn english_t9_empty_matches_do_not_reserve_prefix_capacity() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.set_english_only(true);
    session.digits = "999999".into();
    let words = session.english_candidates(false);
    assert!(words.is_empty());
    assert_eq!(words.capacity(), 0);
}

#[test]
fn english_t9_filtered_matches_do_not_reserve_prefix_capacity() {
    let fixture = fixture();
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
        .unwrap()
        .execute(
            "INSERT INTO english_words(word, display, weight) VALUES ('wwwa', '合成展示', 100)",
            [],
        )
        .unwrap();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.set_english_only(true);
    session.digits = "999999".into();
    assert!(!session
        .open_english()
        .unwrap()
        .query_prefix("www", ENGLISH_LIMIT)
        .is_empty());
    let words = session.english_candidates(false);
    assert!(words.is_empty());
    assert_eq!(words.capacity(), 0);
}

#[test]
fn english_t9_hits_keep_the_original_prefix_capacity() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.set_english_only(true);
    session.digits = "3668".into();
    let capacity = letter_prefixes(&session.digits, ENGLISH_PREFIX_BUDGET).len() * ENGLISH_LIMIT;
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
        .unwrap()
        .execute(
            "INSERT INTO english_words(word, display, weight) VALUES ('dont', '合成展示', 100)",
            [],
        )
        .unwrap();
    let words = session.english_candidates(false);
    assert!(words
        .iter()
        .any(|word| word.word == "合成展示" && word.pinyin == "dont"));
    assert_eq!(words.capacity(), capacity);
}

#[test]
fn english_refresh_does_not_allocate_a_copy_of_typed_digits() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    session.set_english_only(true);
    session.digits = "3668".into();
    session.english_candidates(false);

    let (_, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.english_candidates(false));
    assert!(
        allocations < 157,
        "英文候选热刷新不应复制已输入的数字：{allocations} 次分配"
    );
}

#[test]
fn english_t9_uses_the_lookup_word_when_display_has_punctuation() {
    let fixture = fixture();
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
        .unwrap()
        .execute(
            "INSERT INTO english_words(word, display, weight) VALUES ('dont', 'don''t', 100)",
            [],
        )
        .unwrap();
    let mut session = open(
        &fixture.paths,
        false,
        EnglishInputOptions {
            mixed_candidates: false,
            ..EnglishInputOptions::default()
        },
    );
    session.set_english_only(true);
    type_digits(&mut session, "3668");
    assert!(
        words(&session).contains(&"don't".to_owned()),
        "T9 should match the lookup key even when the displayed word contains punctuation"
    );
}

#[test]
fn english_digits_take_no_split() {
    let fixture = fixture();
    let mut english_only = open(&fixture.paths, false, mixed());
    english_only.set_english_only(true);
    let mut without_pinyin = NineKeySession::new(
        &fixture.paths,
        false,
        FrequencyAdjustmentOptions::default(),
        FuzzyPinyinOptions::default(),
        mixed(),
        false,
        false,
    );
    for session in [&mut english_only, &mut without_pinyin] {
        type_digits(session, "65");
        assert!(!session.character(b'\'').handled);
        assert!(session.splits.is_empty());
        assert_eq!(session.snapshot().preedit, "65");
    }
}

#[test]
fn a_fuzzy_leading_row_reads_as_the_typed_keys() {
    let mut session = detached();
    session.digits = "94".into();
    let xi = spelled("西", "94", "xi", 100, CandidateSource::Database);
    assert_eq!(session.reading_for(Some(&xi)), "xi");
    // 知 reached through zi under `94`: cutting zhi to two letters would show zh. 读音改用已按的键切出的拼写：一键一个字母，都印在各自的键上。
    let mut zhi = spelled("知", "94", "zhi", 100, CandidateSource::Database);
    zhi.fuzzy = true;
    let reading = session.reading_for(Some(&zhi));
    assert_ne!(reading, "zh");
    assert_eq!(reading.len(), 2, "{reading}");
    for (letter, key) in reading.bytes().zip(session.digits.bytes()) {
        assert!(
            KeyGrid::NineKey.letters(key).as_bytes().contains(&letter),
            "{reading}"
        );
    }
}

#[test]
fn split_keeps_both_sides_open_and_backspace_removes_it_first() {
    let table = SpellingTable::new(&["xi", "yi", "an", "xian", "yan"]);
    assert_eq!(
        table
            .split_paths("9426", &[], &SyllablePrior::default())
            .first(),
        Some(&vec!["xian".to_string()])
    );
    let split = table.split_paths("9426", &[2], &SyllablePrior::default());
    assert!(!split.is_empty());
    assert!(
        split.iter().all(|path| path.len() == 2 && path[1] == "an"),
        "{split:?}"
    );

    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    assert!(!session.character(b'\'').handled, "nothing to split");
    type_digits(&mut session, "64");
    assert!(session.character(b'\'').handled);
    assert!(
        session.character(b'\'').handled,
        "a repeated split is absorbed"
    );
    assert_eq!(session.snapshot().preedit, "64'");
    assert!(
        session
            .snapshot()
            .nine_key_spellings
            .iter()
            .all(|s| s.len() <= 2),
        "no syllable runs past the split"
    );
    type_digits(&mut session, "426");
    assert_eq!(session.snapshot().preedit, "64'426");
    assert_eq!(words(&session).first().map(String::as_str), Some("你好"));
    assert_eq!(session.snapshot().nine_key_reading, "ni'hao");
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "64'42");
    type_digits(&mut session, "6");
    let result = session.select(index_of(&session, "你"));
    assert_eq!(result.commit.as_deref(), Some("你"));
    assert_eq!(
        session.snapshot().preedit,
        "426",
        "the split went with the consumed digits"
    );

    session.command(Command::Cancel);
    type_digits(&mut session, "64");
    session.character(b'\'');
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(
        session.snapshot().preedit,
        "64",
        "Backspace takes the split before a digit"
    );
}

#[test]
fn spellings_lock_and_partial_selection_advances() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    let before = session.snapshot();
    assert!(!session.select(999).handled && !session.choose_spelling(999).handled);
    assert_eq!(session.snapshot(), before);
    assert_eq!(
        before.nine_key_spellings,
        [
            "ni", "mi", "min", "niu", "nin", "mie", "nie", "miu", "nian", "mian", "ming", "miao",
            "ning", "niao", "niang", "o", "M", "N", "O", "6"
        ],
        "the preferred spelling leads, the key's letters and digit follow"
    );
    assert!(session.choose_spelling(0).handled);
    assert_eq!(session.snapshot().preedit, "ni");
    assert_eq!(words(&session), ["你"], "the lock keeps 米 out");
    type_digits(&mut session, "426");
    let view = session.snapshot();
    assert_eq!(view.preedit, "ni'426");
    assert_eq!(
        view.nine_key_spellings,
        ["hao", "gao", "gan", "han", "hang", "gang", "ha", "ga", "G", "H"],
        "no i, which starts no syllable, and no digit behind a lock"
    );
    let result = session.select(index_of(&session, "你好"));
    assert_eq!(result.commit.as_deref(), Some("你好"));
    assert!(!session.active() && session.snapshot().preedit.is_empty());

    type_digits(&mut session, "64426");
    let ni = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|s| s == "ni")
        .expect("ni offered");
    session.choose_spelling(ni);
    let hao_choices = session.snapshot().nine_key_spellings;
    session.choose_spelling(0);
    assert_eq!(session.snapshot().preedit, "ni'hao");
    assert_eq!(
        session.snapshot().nine_key_spellings,
        hao_choices,
        "every digit locked still offers the last lock's choices"
    );
    let result = session.select(index_of(&session, "你"));
    assert_eq!(result.commit.as_deref(), Some("你"));
    let view = session.snapshot();
    assert_eq!(view.editing_text, "426");
    assert_eq!(
        view.preedit, "hao",
        "partial selection lost the locked suffix"
    );
    let result = session.finish(0);
    assert_eq!(result.commit.as_deref(), Some("好"));
    assert!(!session.active());

    // A longer spelling extends the digits to its whole code.
    type_digits(&mut session, "6");
    let ming = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|s| s == "ming")
        .expect("ming offered");
    session.choose_spelling(ming);
    assert_eq!(session.snapshot().editing_text, "6464");
    assert_eq!(session.snapshot().preedit, "ming");
}

#[test]
fn backspace_takes_back_the_last_lock_only_while_every_digit_is_locked() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "6464224");
    session.choose_spelling(spelling_index(&session, "ning"));
    assert_eq!(session.snapshot().preedit, "ning'224");
    let after_ning = session.snapshot().nine_key_spellings;
    assert!(after_ning.contains(&"bai".to_owned()) && after_ning.contains(&"cai".to_owned()));
    session.choose_spelling(spelling_index(&session, "bai"));
    assert_eq!(session.snapshot().preedit, "ning'bai");
    assert_eq!(session.snapshot().nine_key_spellings, after_ning);

    session.choose_spelling(spelling_index(&session, "cai"));
    assert_eq!(
        session.snapshot().preedit,
        "ning'cai",
        "picking again swaps the last lock"
    );
    assert_eq!(session.locked, ["ning", "cai"]);
    assert_eq!(session.snapshot().nine_key_spellings, after_ning);

    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "ning'224");
    assert_eq!(session.snapshot().nine_key_spellings, after_ning);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(
        session.locked,
        ["ning"],
        "with digits open a digit goes, not the lock"
    );
    assert_eq!(session.snapshot().preedit, "ning'22");
}

#[test]
fn taking_back_a_lock_restores_the_digits_it_extended() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "6");
    session.choose_spelling(spelling_index(&session, "ming"));
    assert_eq!(session.snapshot().editing_text, "6464");
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "6");
    assert!(session.locked.is_empty());
    assert!(session
        .snapshot()
        .nine_key_spellings
        .contains(&"ming".to_owned()));
}

#[test]
fn a_split_dropped_by_a_lock_comes_back_with_it() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    session.character(b'\'');
    session.choose_spelling(spelling_index(&session, "ni"));
    assert!(session.splits.is_empty());
    assert_eq!(session.snapshot().preedit, "ni");
    session.command(Command::Backspace);
    assert_eq!(
        session.snapshot().preedit,
        "64'",
        "the split is back with the digits"
    );
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "64");
}

#[test]
fn a_key_letter_narrows_the_next_syllable_and_backspace_takes_it_back() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    // 你好 是 `64` 的简拼行（n'h）；选了首字母后不查简拼，它和英文词一起退出。
    assert_eq!(words(&session), ["你", "米", "你好", "ogham"]);
    assert!(
        session
            .choose_spelling(spelling_index(&session, "M"))
            .handled
    );
    let view = session.snapshot();
    assert_eq!(view.preedit, "m4");
    assert_eq!(words(&session), ["米"]);
    assert!(view
        .nine_key_spellings
        .iter()
        .filter(|s| s.len() > 1)
        .all(|s| s.starts_with('m')));
    assert!(view
        .nine_key_spellings
        .ends_with(&["M".into(), "N".into(), "O".into(), "6".into()]));

    session.choose_spelling(spelling_index(&session, "mi"));
    assert_eq!(session.snapshot().preedit, "mi");
    session.command(Command::Backspace);
    assert_eq!(
        session.snapshot().preedit,
        "m4",
        "taking back the lock restores the letter"
    );
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "64");
    assert_eq!(words(&session), ["你", "米", "你好", "ogham"]);
}

#[test]
fn a_letter_survives_typing_but_not_deleting_past_it() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    session.choose_spelling(spelling_index(&session, "N"));
    type_digits(&mut session, "4");
    session.command(Command::Backspace);
    assert_eq!(
        session.snapshot().preedit,
        "n4",
        "the typed digit goes first"
    );
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "64");

    type_digits(&mut session, "426");
    session.choose_spelling(spelling_index(&session, "N"));
    session.command(Command::Cancel);
    type_digits(&mut session, "64");
    assert_eq!(
        session.snapshot().preedit,
        "64",
        "a new composition starts without it"
    );
}

#[test]
fn the_key_digit_commits_itself_and_the_rest_keeps_composing() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    let result = session.choose_spelling(spelling_index(&session, "6"));
    assert_eq!(result.commit.as_deref(), Some("6"));
    assert_eq!(session.snapshot().editing_text, "4");
}

/// 左列的数字原样上屏一位：正在拼的词里夹了这一位就不再存（否则选完时会把它前后的两段连成一个错的词）；数字上屏完时组字结束，正在拼的词随之作废。
#[test]
fn a_key_digit_inside_a_phrase_keeps_it_from_being_stored() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, true, mixed());
    type_digits(&mut session, "64426");
    session.select(index_of(&session, "你"));
    let result = session.choose_spelling(spelling_index(&session, "4"));
    assert_eq!(result.commit.as_deref(), Some("4"));
    assert!(!session.phrase_storable);
    assert_eq!(session.phrase_word, "你4");
    session.command(Command::Cancel);

    type_digits(&mut session, "644");
    session.select(index_of(&session, "你"));
    session.choose_spelling(spelling_index(&session, "4"));
    assert!(!session.active());
    assert!(session.phrase_word.is_empty() && session.phrase_storable);
}

#[test]
fn single_character_filter_keeps_single_characters_until_the_composition_ends() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    assert!(!session.set_filter(true, "").handled, "nothing composing");
    type_digits(&mut session, "64426");
    assert!(session.set_filter(true, "").handled);
    assert!(session.snapshot().nine_key_single_character);
    assert_eq!(words(&session), ["你", "米"]);
    assert!(session.set_filter(false, "").handled);
    assert!(words(&session).contains(&"你好".to_owned()));
    session.set_filter(true, "");
    session.command(Command::Cancel);
    type_digits(&mut session, "64426");
    assert!(!session.snapshot().nine_key_single_character);
    assert!(words(&session).contains(&"ogham".to_owned()));
}

#[test]
fn stroke_filter_matches_the_first_character_stroke_prefix() {
    let fixture = fixture();
    let strokes = fixture.directory.path().join("msime-stroke.db");
    crate::stroke::fixture::build(&strokes);
    Connection::open(&strokes)
            .unwrap()
            .execute_batch(
                "INSERT INTO entries VALUES ('pspzspn', '你', 100); INSERT INTO entries VALUES ('nphspn', '米', 100);",
            )
            .unwrap();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64426");
    assert_eq!(
        session.set_filter(false, "p").diagnostic.as_deref(),
        Some(diagnostics::LANGUAGE_DICTIONARY_UNAVAILABLE),
        "no stroke dictionary yet"
    );
    assert!(session.snapshot().nine_key_strokes.is_empty());

    session.set_stroke_dictionary(strokes);
    assert!(!session.set_filter(false, "q").handled, "not a stroke");
    assert!(session.set_filter(false, "ps").handled);
    assert_eq!(session.snapshot().nine_key_strokes, "ps");
    assert_eq!(words(&session), ["你好", "你"]);
    session.set_filter(true, "n");
    assert_eq!(words(&session), ["米"]);
    session.set_filter(false, "z");
    assert!(words(&session).is_empty());
    session.set_filter(false, "");
    assert!(words(&session).contains(&"米好".to_owned()));
}

/// 只出单字时拼音读法只剩单字，英文行照旧；选一个字后剩下的数字接着出单字。
#[test]
fn single_character_only_keeps_one_character_readings() {
    let fixture = fixture();
    let mut session = NineKeySession::new(
        &fixture.paths,
        false,
        FrequencyAdjustmentOptions::default(),
        FuzzyPinyinOptions::default(),
        mixed(),
        true,
        true,
    );
    type_digits(&mut session, "64426");
    assert_eq!(words(&session), ["你", "米", "ogham"]);
    let result = session.select(index_of(&session, "你"));
    assert_eq!(result.commit.as_deref(), Some("你"));
    assert_eq!(session.snapshot().editing_text, "426");
    assert_eq!(words(&session), ["好"]);
    let result = session.finish(0);
    assert_eq!(result.commit.as_deref(), Some("好"));
    assert!(!session.active());
}

#[test]
fn commands_edit_commit_and_cancel_the_digits() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    assert!(!session.command(Command::Backspace).handled && !session.finish(0).handled);
    type_digits(&mut session, "64");
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "6");
    session.command(Command::Backspace);
    assert!(
        !session.command(Command::Backspace).handled,
        "idle backspace"
    );

    type_digits(&mut session, "64");
    session.choose_spelling(0);
    session.command(Command::Backspace);
    assert!(
        session.locked.is_empty(),
        "backspace first takes back a lock that covers every digit"
    );
    assert_eq!(session.snapshot().preedit, "64");
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().preedit, "6");
    session.command(Command::Cancel);

    type_digits(&mut session, "64");
    // 光标可以移进数字中间（#5613），上屏原样数字时仍是整串。
    assert!(session.command(Command::MoveLeft).handled);
    assert_eq!(session.snapshot().caret_position, 1);
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("64")
    );
    assert_eq!(
        session.snapshot().caret_position,
        0,
        "a new composition starts at its end"
    );
    assert!(!session.active());
    type_digits(&mut session, "64");
    assert_eq!(session.finish(999).commit.as_deref(), Some("64"));
    type_digits(&mut session, "64426");
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("你好")
    );
    type_digits(&mut session, "64");
    session.command(Command::Cancel);
    let view = session.snapshot();
    assert!(
        view.preedit.is_empty() && view.nine_key_spellings.is_empty() && view.candidates.is_empty()
    );

    type_digits(&mut session, &"7".repeat(DIGIT_LIMIT));
    // 到上限但没有候选可选：运行时不能替用户选首选，这一键照旧拦下。
    assert!(!session.limit_pick_ready(b'7'));
    let result = session.character(b'7');
    assert!(result.handled);
    assert_eq!(
        result.diagnostic.as_deref(),
        Some(diagnostics::NINE_KEY_DIGIT_LIMIT)
    );
    assert_eq!(
        result.diagnostic_code(),
        Some(diagnostics::DiagnosticCode::NineKeyDigitLimit)
    );
    assert_eq!(session.snapshot().editing_text.len(), DIGIT_LIMIT);
    assert!(session.snapshot().candidates.is_empty());
    // Finishing with nothing to choose commits the digits as typed.
    assert_eq!(
        session.finish(0).commit.as_deref(),
        Some("7".repeat(DIGIT_LIMIT).as_str())
    );

    // 到上限、首选占用组码、光标在末尾时，运行时可以先选掉首选再接着打；光标移到中间时不行。不是组码的键不算。
    let long = "64426".repeat(DIGIT_LIMIT / 5 + 1);
    type_digits(&mut session, &long[..DIGIT_LIMIT]);
    assert!(!session.snapshot().candidates.is_empty());
    assert!(session.limit_pick_ready(b'6'));
    assert!(!session.limit_pick_ready(b'1'));
    session.command(Command::MoveLeft);
    assert!(!session.limit_pick_ready(b'6'));
    session.command(Command::MoveEnd);
    assert!(session.limit_pick_ready(b'6'));
    // 提示里写的上限和常量一致。
    assert!(diagnostics::NINE_KEY_DIGIT_LIMIT.contains(&DIGIT_LIMIT.to_string()));
    session.command(Command::Cancel);
}

/// #5613：光标移进数字中间后，退格、向后删除、打数字和切分都作用在光标处，用来改掉中间打错的那个数字。
#[test]
fn the_caret_edits_digits_in_the_middle() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    // 想打 64426（你好），中间的 4 错打成了 5。
    type_digits(&mut session, "64526");
    assert_eq!(session.snapshot().caret_position, 5);
    for _ in 0..2 {
        assert!(session.command(Command::MoveLeft).handled);
    }
    assert_eq!(session.snapshot().caret_position, 3);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().editing_text, "6426");
    assert_eq!(session.snapshot().caret_position, 2);
    type_digits(&mut session, "4");
    let view = session.snapshot();
    assert_eq!(view.editing_text, "64426");
    assert_eq!(view.caret_position, 3);
    assert_eq!(
        view.candidates[0].word, "你好",
        "the whole digits are decoded again"
    );

    // 到头和到尾都停住；移到末尾后光标回到「在末尾」。
    assert!(session.command(Command::MoveHome).handled);
    assert_eq!(session.snapshot().caret_position, 0);
    assert!(session.command(Command::MoveLeft).handled);
    assert_eq!(session.snapshot().caret_position, 0);
    assert!(
        session.command(Command::Backspace).handled,
        "backspace at the start does nothing"
    );
    assert_eq!(session.snapshot().editing_text, "64426");
    assert!(session.command(Command::DeleteForward).handled);
    assert_eq!(session.snapshot().editing_text, "4426");
    assert_eq!(session.snapshot().caret_position, 0);
    type_digits(&mut session, "6");
    assert!(session.command(Command::MoveEnd).handled);
    assert!(session.command(Command::MoveRight).handled);
    assert_eq!(session.snapshot().caret_position, 5);
    assert!(
        session.command(Command::DeleteForward).handled,
        "delete at the end does nothing"
    );
    assert_eq!(session.snapshot().editing_text, "64426");
    session.command(Command::Cancel);

    // 切分打在光标处；光标紧跟在切分后面时，退格先删掉切分。
    type_digits(&mut session, "6426");
    session.command(Command::MoveLeft);
    session.command(Command::MoveLeft);
    assert!(session.character(b'\'').handled);
    assert_eq!(session.snapshot().preedit, "64'26");
    type_digits(&mut session, "4");
    assert_eq!(session.snapshot().preedit, "64'426");
    assert_eq!(session.snapshot().caret_position, 3);
    session.command(Command::MoveLeft);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.snapshot().preedit, "64426");
    assert_eq!(session.snapshot().caret_position, 2);
    session.command(Command::Cancel);

    // 在锁定的拼写里改数字，从那个音节起解除锁定。
    type_digits(&mut session, "64426");
    let ni = session
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|spelling| spelling == "ni")
        .expect("ni offered");
    session.choose_spelling(ni);
    assert_eq!(session.snapshot().preedit, "ni'426");
    session.command(Command::MoveHome);
    session.command(Command::MoveRight);
    type_digits(&mut session, "4");
    assert!(
        session.locked.is_empty(),
        "an edit inside a locked spelling unlocks it"
    );
    assert_eq!(session.snapshot().editing_text, "644426");

    // 选掉前面一段后光标回到末尾，接着打的数字接在剩下的数字后面。
    session.command(Command::Cancel);
    type_digits(&mut session, "64426");
    session.command(Command::MoveLeft);
    let ni = session.select(index_of(&session, "你"));
    assert_eq!(ni.commit.as_deref(), Some("你"));
    let view = session.snapshot();
    assert_eq!(view.editing_text, "426");
    assert_eq!(view.caret_position, 3);
    type_digits(&mut session, "6");
    assert_eq!(session.snapshot().editing_text, "4266");
    session.command(Command::Cancel);

    // 切在开头或锁定拼写之间的边界上没有作用，锁定的拼写都留着；切在锁定拼写中间时从那个音节起解除锁定。
    type_digits(&mut session, "64426");
    for spelling in ["ni", "hao"] {
        let index = session
            .snapshot()
            .nine_key_spellings
            .iter()
            .position(|offered| offered == spelling)
            .unwrap_or_else(|| panic!("{spelling} offered"));
        session.choose_spelling(index);
    }
    assert_eq!(session.snapshot().preedit, "ni'hao");
    let before = session.snapshot();
    session.command(Command::MoveHome);
    assert!(session.character(b'\'').handled);
    session.command(Command::MoveRight);
    session.command(Command::MoveRight);
    assert!(session.character(b'\'').handled);
    assert_eq!(session.locked, ["ni", "hao"]);
    let after = session.snapshot();
    assert_eq!(after.preedit, before.preedit);
    assert_eq!(after.candidates, before.candidates);
    assert_eq!(after.nine_key_reading, before.nine_key_reading);
    session.command(Command::MoveRight);
    assert!(session.character(b'\'').handled);
    assert_eq!(session.locked, ["ni"]);
    assert_eq!(session.snapshot().preedit, "ni'4'26");
}

/// #5613 的光标与左列的首字母、锁定的撤销记录和换选：退格只在光标在末尾时撤销最后一步，光标在中间时是在那里改字；改到锁定的拼写时撤销记录随锁定一起丢掉；取消把光标和这些状态一起复位。
#[test]
fn the_caret_meets_key_letters_and_taking_back_locks() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());

    // 选了首字母后在中间退格，删的是光标前的数字，首字母留着。
    type_digits(&mut session, "644");
    session.choose_spelling(spelling_index(&session, "N"));
    assert_eq!(session.snapshot().preedit, "n44");
    session.command(Command::MoveLeft);
    assert!(session.command(Command::Backspace).handled);
    let view = session.snapshot();
    assert_eq!(view.preedit, "n4");
    assert_eq!(view.caret_position, 1);
    // 在选了首字母的那一位前面插数字，或者删掉那一位，首字母都不再成立。
    session.command(Command::MoveHome);
    type_digits(&mut session, "9");
    assert!(session.initial.is_none());
    assert_eq!(session.snapshot().preedit, "964");
    session.command(Command::Cancel);
    type_digits(&mut session, "644");
    session.choose_spelling(spelling_index(&session, "N"));
    session.command(Command::MoveHome);
    assert!(session.command(Command::DeleteForward).handled);
    assert!(session.initial.is_none());
    assert_eq!(session.snapshot().preedit, "44");
    session.command(Command::Cancel);

    // 数字全部锁定时在中间退格：删光标前的数字，盖住它的锁定连同撤销记录一起解除，前面的锁定留着。
    type_digits(&mut session, "6464224");
    session.choose_spelling(spelling_index(&session, "ning"));
    session.choose_spelling(spelling_index(&session, "bai"));
    assert_eq!(session.snapshot().preedit, "ning'bai");
    session.command(Command::MoveLeft);
    session.command(Command::MoveLeft);
    assert!(session.command(Command::Backspace).handled);
    assert_eq!(session.locked, ["ning"]);
    assert_eq!(session.lock_undo.len(), 1);
    let view = session.snapshot();
    assert_eq!(view.preedit, "ning'24");
    assert_eq!(view.caret_position, 4);
    session.command(Command::Cancel);

    // 在锁定的拼写里插数字后没有锁定可撤销，回到末尾退格删的是数字。
    type_digits(&mut session, "64426");
    session.choose_spelling(spelling_index(&session, "ni"));
    session.choose_spelling(spelling_index(&session, "hao"));
    session.command(Command::MoveHome);
    session.command(Command::MoveRight);
    type_digits(&mut session, "4");
    assert!(session.locked.is_empty() && session.lock_undo.is_empty());
    session.command(Command::MoveEnd);
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "64442");
    session.command(Command::Cancel);

    // 换选先撤销最后一次锁定：光标在键入的数字上时位置不变，落在拼写补齐的数字里时回到末尾。
    type_digits(&mut session, "64");
    session.choose_spelling(spelling_index(&session, "ming"));
    assert_eq!(session.snapshot().editing_text, "6464");
    session.command(Command::MoveHome);
    session.command(Command::MoveRight);
    session.choose_spelling(spelling_index(&session, "ni"));
    let view = session.snapshot();
    assert_eq!(
        (view.preedit.as_str(), view.editing_text.as_str()),
        ("ni", "64")
    );
    assert_eq!(view.caret_position, 1);
    session.choose_spelling(spelling_index(&session, "ming"));
    assert_eq!(session.snapshot().caret_position, 1);
    session.command(Command::MoveEnd);
    session.command(Command::MoveLeft);
    assert_eq!(session.snapshot().caret_position, 3);
    session.choose_spelling(spelling_index(&session, "ni"));
    let view = session.snapshot();
    assert_eq!(view.editing_text, "64");
    assert_eq!(view.caret_position, 2);
    session.command(Command::Cancel);

    // 取消把锁定、撤销记录、首字母和光标一起清掉。
    type_digits(&mut session, "64426");
    session.choose_spelling(spelling_index(&session, "ni"));
    session.choose_spelling(spelling_index(&session, "H"));
    session.command(Command::MoveHome);
    assert!(session.command(Command::Cancel).handled);
    assert!(session.locked.is_empty() && session.lock_undo.is_empty());
    assert!(session.initial.is_none() && session.caret.is_none());
    type_digits(&mut session, "64");
    let view = session.snapshot();
    assert_eq!(view.preedit, "64");
    assert_eq!(view.caret_position, 2);
    session.command(Command::Cancel);

    // 左列的数字直接上屏第一位，与选中候选一样光标回到末尾。
    type_digits(&mut session, "64426");
    session.command(Command::MoveHome);
    session.command(Command::MoveRight);
    let result = session.choose_spelling(spelling_index(&session, "6"));
    assert_eq!(result.commit.as_deref(), Some("6"));
    let view = session.snapshot();
    assert_eq!(view.editing_text, "4426");
    assert_eq!(view.caret_position, 4);
}

#[test]
fn learning_and_management_use_canonical_keys() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, mixed());
    type_digits(&mut session, "64");
    assert_eq!(
        session.select(index_of(&session, "米")).commit.as_deref(),
        Some("米")
    );
    let mut unchanged = open(&fixture.paths, false, mixed());
    type_digits(&mut unchanged, "64");
    assert_eq!(
        words(&unchanged)[0],
        "你",
        "disabled learning changed ranking"
    );

    let mut learner = open(&fixture.paths, true, mixed());
    type_digits(&mut learner, "64");
    let learned = learner.select(index_of(&learner, "米"));
    assert_eq!(learned.commit.as_deref(), Some("米"));
    assert_eq!(learned.diagnostic, None);

    let mut managed = open(&fixture.paths, false, mixed());
    type_digits(&mut managed, "64");
    assert_eq!(words(&managed)[0], "米", "learning did not persist");
    let pinned = managed.pin(index_of(&managed, "你"));
    assert_eq!(pinned, KeyResult::handled());
    assert_eq!(managed.snapshot().editing_text, "64");
    assert_eq!(words(&managed)[0], "你");
    assert!(
        !managed.remove(index_of(&managed, "你")).handled,
        "single character was removed"
    );
    let ogham = index_of(&managed, "ogham");
    assert!(
        !managed.pin(ogham).handled,
        "an English row is not a pinyin dictionary row"
    );
    assert!(!managed.pin(999).handled && !managed.remove(999).handled);
    assert!(!managed.set_position(0, 6).handled && !managed.set_position(0, -1).handled);
    assert!(!managed.set_position(999, 0).handled);
    assert_eq!(
        managed.set_position(index_of(&managed, "米"), 1),
        KeyResult::handled()
    );
    assert_eq!(words(&managed)[0], "米", "fixed position not applied");

    let mut fixed = open(&fixture.paths, false, mixed());
    type_digits(&mut fixed, "64");
    assert_eq!(words(&fixed)[0], "米", "fixed position not persisted");
    let ni = fixed
        .snapshot()
        .nine_key_spellings
        .iter()
        .position(|s| s == "ni")
        .expect("ni offered");
    fixed.choose_spelling(ni);
    assert_eq!(
        words(&fixed)[0],
        "你",
        "fixed position escaped the spelling constraint"
    );

    assert_eq!(
        managed.set_position(index_of(&managed, "米"), 0),
        KeyResult::handled()
    );
    assert_eq!(words(&managed)[0], "你", "clear fixed position failed");
    managed.command(Command::Cancel);
    type_digits(&mut managed, "64426");
    let removed = managed.remove(index_of(&managed, "你好"));
    assert_eq!(removed, KeyResult::handled());
    assert_eq!(managed.snapshot().editing_text, "64426");

    let mut after_removal = open(&fixture.paths, false, mixed());
    type_digits(&mut after_removal, "64426");
    // Only the dictionary row is gone; the two-syllable lattice may still compose 你好 from 你 and 好.
    assert!(
        !after_removal
            .snapshot()
            .candidates
            .iter()
            .any(|item| item.word == "你好" && item.source.is_dictionary()),
        "phrase removal did not persist"
    );
}

#[test]
fn failed_learning_keeps_the_commit() {
    let fixture = fixture();
    let mut paths = fixture.paths.clone();
    paths.user_data = fixture.directory.path().join("blocked");
    std::fs::create_dir_all(paths.user(assets::USER_JOURNAL)).expect("block the journal");
    let mut failing = open(&paths, true, mixed());
    type_digits(&mut failing, "64");
    let result = failing.finish(index_of(&failing, "米"));
    assert_eq!(result.commit.as_deref(), Some("米"));
    assert_eq!(
        result.diagnostic.as_deref(),
        Some(diagnostics::NINE_KEY_FREQUENCY_NOT_PERSISTED)
    );
    assert!(!failing.active() && failing.snapshot().preedit.is_empty());
}

#[test]
fn mixed_english_first_page_count_respects_the_page_budget() {
    let fixture = fixture();
    Connection::open(fixture.paths.dictionary(assets::ENGLISH_DICTIONARY))
            .unwrap()
            // 权重取自 dict-v2.0.41，都常见到能坐优先位置（`english::takes_priority_slot`）。
            .execute_batch("INSERT INTO english_words VALUES('night','night',130531484),('nights','nights',21258662),('nightly','nightly',4115392);")
            .unwrap();
    for (count, page_rows, expected) in [
        (
            1,
            5,
            vec!["你", "night", "米", "你好", "nights", "nightly", "ogham"],
        ),
        (
            2,
            5,
            vec!["你", "night", "nights", "米", "你好", "nightly", "ogham"],
        ),
        (
            3,
            5,
            vec!["你", "night", "nights", "nightly", "米", "你好", "ogham"],
        ),
        (
            3,
            2,
            vec!["你", "night", "米", "你好", "nights", "nightly", "ogham"],
        ),
    ] {
        let mut session = open(
            &fixture.paths,
            false,
            EnglishInputOptions {
                mixed_candidates: true,
                minimum_prefix: 2,
                first_page_count: count,
            },
        );
        session.set_first_page_rows(FirstPageRows::new(page_rows));
        type_digits(&mut session, "64");
        assert_eq!(
            words(&session),
            expected,
            "首页英文数={count}，首页行数={page_rows}"
        );
        assert_eq!(
            session
                .select(index_of(&session, "nights"))
                .commit
                .as_deref(),
            Some("nights")
        );
    }
}

#[test]
fn english_only_spells_words_from_the_first_digit() {
    let fixture = fixture();
    let options = EnglishInputOptions {
        mixed_candidates: false,
        minimum_prefix: 2,
        first_page_count: 1,
    };
    let mut words_only = open(&fixture.paths, false, options);
    words_only.set_english_only(true);
    type_digits(&mut words_only, "65");
    let view = words_only.snapshot();
    assert_eq!(words(&words_only), ["ok", "old", "older"]);
    assert!(
        view.nine_key_spellings.is_empty(),
        "english nine-key offered pinyin spellings"
    );
    assert!(
        view.dedicated_english,
        "the grid's snapshot dropped the English mode"
    );
    words_only.command(Command::Cancel);
    type_digits(&mut words_only, "653");
    assert_eq!(words(&words_only), ["old", "older"]);
    words_only.command(Command::Cancel);

    // One digit is enough: the prefix length that quiets a mixed list means nothing when words are the whole list.
    type_digits(&mut words_only, "6");
    let result = words_only.select(index_of(&words_only, "old"));
    assert_eq!(result.commit.as_deref(), Some("old"));
    assert!(!words_only.active());

    // Leaving English brings syllables back, and English rows stay off without mixed candidates.
    words_only.set_english_only(false);
    type_digits(&mut words_only, "64");
    // 你好 是 64 的简拼 n'h，排在音节行之后。
    assert_eq!(words(&words_only), ["你", "米", "你好"]);
    assert!(!words_only.snapshot().nine_key_spellings.is_empty());
    assert!(!words_only.snapshot().dedicated_english);
    // Switching mid-composition requeries the same digits.
    words_only.set_english_only(true);
    assert_eq!(words(&words_only), ["ogham"]);
}
