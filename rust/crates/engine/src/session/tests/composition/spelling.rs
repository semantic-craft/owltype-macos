use super::*;

/// 以词定字、结束组字、移光标这些不派发字符的入口同样一开头丢掉待用触点：设了触点之后先调它们，下一个字母不带触点。
#[test]
fn non_character_entries_discard_the_pending_touch() {
    let touch = Some(crate::touch::KeyTouch {
        dx: 1,
        dy: 0,
        copy: 0,
    });
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    session.set_key_geometry(Some(touch_geometry()));
    type Entry = (&'static str, fn(&mut Session));
    let entries: [Entry; 17] = [
        ("select_edge", |session| {
            session.select_edge(0, CandidateEdge::FirstHan);
        }),
        ("finish", |session| {
            session.finish(0);
        }),
        ("set_caret", |session| session.set_caret(None)),
        ("candidate_key", |session| {
            session.candidate_key(b'1');
        }),
        ("conversion_left_from", |session| {
            session.conversion_left_from(0);
        }),
        ("pin", |session| {
            session.pin(0);
        }),
        ("remove", |session| {
            session.remove(5);
        }),
        ("fix_position", |session| {
            session.fix_position(0, 1);
        }),
        ("clear_position", |session| {
            session.clear_position(0);
        }),
        ("choose_nine_key_spelling", |session| {
            session.choose_nine_key_spelling(0);
        }),
        ("set_nine_key_filter", |session| {
            session.set_nine_key_filter(false, "");
        }),
        ("expand_initial_candidates", |session| {
            session.expand_initial_candidates();
        }),
        ("reset_context", Session::reset_context),
        ("set_key_grid", |session| session.set_key_grid(None)),
        ("set_dedicated_english", |session| {
            session.set_dedicated_english(false)
        }),
        ("switch_scheme", |session| {
            session.switch_scheme(SchemeType::Shuangpin).unwrap();
        }),
        ("set_key_geometry", |session| {
            session.set_key_geometry(Some(touch_geometry()))
        }),
    ];
    for (name, entry) in entries {
        session.command(Command::Cancel);
        // 先打一段不带触点的组字，选词、结束、移光标才有东西可动。
        session.character(b'n', false);
        session.character(b'i', false);
        session.set_key_touch(touch);
        entry(&mut session);
        session.character(b'h', false);
        assert!(
            request_touches(&session).iter().all(Option::is_none),
            "{name}: {:?}",
            request_touches(&session)
        );
    }
    // 对照：中间不调别的入口时，触点交给下一个字母。
    session.command(Command::Cancel);
    session.character(b'n', false);
    session.character(b'i', false);
    session.set_key_touch(touch);
    session.character(b'h', false);
    assert_eq!(request_touches(&session), [None, None, touch]);
}

/// 落点支持的纠错整句在快照里标上 `touch_supported`，runtime 才不把这一行挪到表尾；同一串键不带触点（平面表）时一行都没有。
#[test]
fn a_supported_touch_correction_is_reported_in_the_snapshot() {
    let fixture = Fixture::new(TOUCH_TYPO_FIXTURE);
    let shuangpin = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Shuangpin;
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
            | crate::types::autocorrect_type::NEIGHBOR;
    };
    let typed = |session: &mut Session, touched: bool| {
        for (index, byte) in b"mwgfxi".iter().enumerate() {
            if touched {
                // f 那一键落在 f 和左上方的 r 之间。
                let (dx, dy) = if index == 3 { (-5, -10) } else { (0, 0) };
                session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
            }
            session.character(*byte, false);
        }
    };
    let mut flat = fixture.session_with(shuangpin);
    typed(&mut flat, false);
    let snapshot = flat.snapshot();
    assert!(snapshot.candidates.iter().any(|item| item.word == "没关系"));
    assert!(snapshot.candidates.iter().all(|item| !item.touch_supported));

    let mut touched = fixture.session_with(shuangpin);
    touched.set_key_geometry(Some(qwerty_geometry()));
    typed(&mut touched, true);
    let snapshot = touched.snapshot();
    let row = snapshot
        .candidates
        .iter()
        .find(|item| item.word == "没关系")
        .unwrap();
    assert!(row.touch_supported);
    // 只有这一条纠错整句被标上，别的行（包括别的纠错行）不受影响。
    assert!(snapshot
        .candidates
        .iter()
        .filter(|item| item.word != "没关系")
        .all(|item| !item.touch_supported));
    assert!(snapshot.candidates[0].corrected_from.is_empty());
}

/// 宿主用同一个代次下发挪过键的几何：同样的量化触点在新布局下计价不同，词典缓存不能把旧布局算出的行交出来。r 挪到键盘最右边之后不再是 f 的邻键，f 改成 r 的那条纠错整句就不该再出现、更不该带着落点支持的标记。
#[test]
fn a_same_id_geometry_with_moved_keys_does_not_reuse_cached_touch_rows() {
    let fixture = Fixture::new(TOUCH_TYPO_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
            | crate::types::autocorrect_type::NEIGHBOR;
    });
    let typed = |session: &mut Session| {
        for (index, byte) in b"mwgfxi".iter().enumerate() {
            // f 那一键落在 f 和左上方的 r 之间。
            let (dx, dy) = if index == 3 { (-5, -10) } else { (0, 0) };
            session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
            session.character(*byte, false);
        }
    };
    let supported = |session: &Session| {
        session
            .snapshot()
            .candidates
            .iter()
            .any(|item| item.word == "没关系" && item.touch_supported)
    };
    session.set_key_geometry(Some(qwerty_geometry()));
    typed(&mut session);
    assert!(supported(&session));
    session.command(Command::Cancel);

    let moved = qwerty_geometry_moving(&[(b'r', 205.0, 7.0)]);
    assert_eq!(moved.id(), qwerty_geometry().id());
    assert_ne!(moved.fingerprint(), qwerty_geometry().fingerprint());
    session.set_key_geometry(Some(moved));
    typed(&mut session);
    assert!(!supported(&session));
    session.command(Command::Cancel);

    // 换回原来的布局，答案照旧。
    session.set_key_geometry(Some(qwerty_geometry()));
    typed(&mut session);
    assert!(supported(&session));
}

/// 带触点选中纠错整句记一次接受：键码对是按到的 gf 和变体集里解到 guan 的 gr，记在小鹤名下。关着学习、不带触点（平面表、桌面）时选同一行什么也不记。
#[test]
fn selecting_a_touch_correction_records_its_two_key_pair() {
    let fixture = touch_learning_fixture();
    let mut quiet = fixture.session_with(|options| {
        touch_shuangpin(options);
        options.learning = false;
    });
    quiet.set_key_geometry(Some(qwerty_geometry()));
    type_touched(&mut quiet, true);
    assert_eq!(select_word(&mut quiet, "没关系").diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "accepted"), None);

    let mut flat = fixture.session_with(touch_shuangpin);
    type_text(&mut flat, "mwgfxi");
    assert_eq!(select_word(&mut flat, "没关系").diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "accepted"), None);

    let mut touched = fixture.session_with(touch_shuangpin);
    touched.set_key_geometry(Some(qwerty_geometry()));
    for round in 1..=2 {
        type_touched(&mut touched, true);
        assert_eq!(select_word(&mut touched, "没关系").diagnostic, None);
        assert_eq!(shuangpin_typo_count(&fixture, "accepted"), Some(round));
        assert_eq!(shuangpin_typo_count(&fixture, "rejected"), Some(0));
    }
    // 全拼的纠错表一行不多。
    assert_eq!(
        Connection::open(fixture.journal())
            .unwrap()
            .query_row("SELECT count(*) FROM pinyin_typo_counts", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

/// 带触点的输入有落点支持的纠错可选、用户却按 Enter 原样上屏：记一次抑制，之后同一串输入带触点时按字面回答，一行纠错都没有、请求也不再带触点。不带触点（平面表）的会话不受这条记录影响，照旧给纠错整句。落点不支持（沉到表尾）的纠错行不算可选，上屏不记。
#[test]
fn committing_raw_over_a_touch_correction_suppresses_it() {
    let fixture = touch_learning_fixture();
    let mut session = fixture.session_with(touch_shuangpin);
    session.set_key_geometry(Some(qwerty_geometry()));
    // 每键都按在键心：纠错整句还在，但落点不支持它。
    type_touched(&mut session, false);
    assert!(session
        .snapshot()
        .candidates
        .iter()
        .all(|item| !item.touch_supported));
    let raw = session.command(Command::CommitRaw);
    assert_eq!(raw.commit.as_deref(), Some("mwgfxi"));
    assert_eq!(shuangpin_suppressions(&fixture), 0);

    type_touched(&mut session, true);
    assert!(session
        .snapshot()
        .candidates
        .iter()
        .any(|item| item.touch_supported));
    let raw = session.command(Command::CommitRaw);
    assert_eq!(raw.commit.as_deref(), Some("mwgfxi"));
    assert_eq!(raw.diagnostic, None);
    assert_eq!(shuangpin_suppressions(&fixture), 1);

    type_touched(&mut session, true);
    assert!(
        session
            .snapshot()
            .candidates
            .iter()
            .all(|item| item.corrected_from.is_empty()),
        "{:?}",
        words(&session)
    );
    assert!(request_touches(&session).is_empty());
    // 已经按字面回答了，再按 Enter 也没有可拒绝的。
    session.command(Command::CommitRaw);
    assert_eq!(shuangpin_suppressions(&fixture), 1);
    // 改一个键就是另一串输入，不受抑制。
    type_touched(&mut session, true);
    session.command(Command::Backspace);
    session.set_key_touch(Some(crate::touch::KeyTouch {
        dx: 0,
        dy: 0,
        copy: 0,
    }));
    session.character(b'u', false);
    assert_eq!(request_touches(&session).len(), 6);
    session.command(Command::Cancel);

    let mut flat = fixture.session_with(touch_shuangpin);
    type_text(&mut flat, "mwgfxi");
    assert!(flat
        .snapshot()
        .candidates
        .iter()
        .any(|item| item.word == "没关系" && !item.corrected_from.is_empty()));
    flat.command(Command::CommitRaw);
    assert_eq!(shuangpin_suppressions(&fixture), 1);
}

/// 首选是纠错行、用户却选了别的行：选中的行覆盖到的、读音不是纠正后音节的位置记一次拒绝。只覆盖前一个音节的词没对改动表态，不记；选中纠错行本身是接受。这一期纠错行还坐不上首选（首选规则在后面一期），这里把它挪到第一行来测记账本身。
#[test]
fn picking_another_row_over_a_leading_correction_counts_a_rejection() {
    let fixture = touch_learning_fixture();
    let mut session = fixture.session_with(touch_shuangpin);
    session.set_key_geometry(Some(qwerty_geometry()));
    let lead_with_correction = |session: &mut Session| {
        type_touched(session, true);
        let rows = &mut session.input.mixed_candidates;
        let at = rows
            .iter()
            .position(|item| item.word == "没关系" && !item.corrected_from.is_empty())
            .unwrap();
        let row = rows.remove(at);
        rows.insert(0, row);
        session.input.ranking_candidates = None;
    };

    lead_with_correction(&mut session);
    assert_eq!(select_word(&mut session, "没").diagnostic, None);
    session.command(Command::Cancel);
    assert_eq!(shuangpin_typo_count(&fixture, "rejected"), None);

    lead_with_correction(&mut session);
    let literal = words(&session)
        .into_iter()
        .find(|word| word == "没跟系")
        .unwrap();
    assert_eq!(select_word(&mut session, &literal).diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "rejected"), Some(1));
    assert_eq!(shuangpin_typo_count(&fixture, "accepted"), Some(0));

    lead_with_correction(&mut session);
    assert_eq!(select_word(&mut session, "没关系").diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "rejected"), Some(1));
    assert_eq!(shuangpin_typo_count(&fixture, "accepted"), Some(1));
}

/// 拒绝一票否决首选（#10018 PR3）：首选是按首选规则坐上去的纠错整句，用户选了字面整句，记一次拒绝；之后同一串输入带同样的触点，纠错整句不再坐首选，但仍在表里，选中它照样是接受。
#[test]
fn rejecting_a_confident_correction_vetoes_its_first_seat() {
    let fixture = touch_learning_fixture();
    let mut session = fixture.session_with(touch_shuangpin);
    session.set_key_geometry(Some(qwerty_geometry()));
    session.set_touch_tuning(lead_tuning());
    type_touched(&mut session, true);
    let snapshot = session.snapshot();
    assert_eq!(
        snapshot.candidates[0].word,
        "没关系",
        "{:?}",
        words(&session)
    );
    assert!(snapshot.candidates[0].confident_correction);
    assert!(snapshot.candidates[1..]
        .iter()
        .all(|row| !row.confident_correction));
    assert_eq!(select_word(&mut session, "没跟系").diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "rejected"), Some(1));

    type_touched(&mut session, true);
    let snapshot = session.snapshot();
    assert_ne!(
        snapshot.candidates[0].word,
        "没关系",
        "{:?}",
        words(&session)
    );
    assert!(snapshot
        .candidates
        .iter()
        .all(|row| !row.confident_correction));
    assert!(snapshot
        .candidates
        .iter()
        .any(|row| row.word == "没关系" && !row.corrected_from.is_empty()));
    assert_eq!(select_word(&mut session, "没关系").diagnostic, None);
    assert_eq!(shuangpin_typo_count(&fixture, "accepted"), Some(1));
    assert_eq!(shuangpin_typo_count(&fixture, "rejected"), Some(1));
}

/// 首选规则 (a)、(f) 落在会话上：撤回选词后重打的那一段没有触点、按键全在键心、或者不带触点（平面表），纠错整句都不坐首选；被抑制的输入（用户按原样上屏过）不再带触点，也不坐首选。
#[test]
fn the_session_puts_a_correction_first_only_with_every_key_touched() {
    let fixture = touch_learning_fixture();
    let first_is_confident = |session: &Session| {
        let snapshot = session.snapshot();
        assert!(snapshot.candidates[1..]
            .iter()
            .all(|row| !row.confident_correction));
        snapshot.candidates[0].confident_correction
    };
    let mut session = fixture.session_with(touch_shuangpin);
    session.set_key_geometry(Some(qwerty_geometry()));
    session.set_touch_tuning(lead_tuning());
    type_touched(&mut session, false);
    assert!(!first_is_confident(&session));
    session.command(Command::Cancel);
    // 最后一键没有触点（宿主没送、无障碍点击）。
    for (index, byte) in b"mwgfxi".iter().enumerate() {
        let (dx, dy) = if index == 3 { (-5, -10) } else { (0, 0) };
        if index < 5 {
            session.set_key_touch(Some(crate::touch::KeyTouch { dx, dy, copy: 0 }));
        }
        session.character(*byte, false);
    }
    assert!(!first_is_confident(&session));
    session.command(Command::Cancel);
    type_touched(&mut session, true);
    assert!(first_is_confident(&session));
    // 用户按原样上屏：记抑制，之后同一串输入按字面回答、请求不带触点。
    session.command(Command::CommitRaw);
    type_touched(&mut session, true);
    assert!(request_touches(&session).is_empty());
    assert!(session
        .snapshot()
        .candidates
        .iter()
        .all(|row| !row.confident_correction && row.corrected_from.is_empty()));
    session.command(Command::Cancel);

    // 本地模式（超级简拼）里同样的按键带同样的触点：触点不进方案，没有一行坐首选。
    let mut local = fixture.session_with(touch_shuangpin);
    local.set_key_geometry(Some(qwerty_geometry()));
    local.set_touch_tuning(lead_tuning());
    local.character(b'J', true);
    type_touched(&mut local, true);
    let snapshot = local.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::SuperJianpin);
    assert!(snapshot
        .candidates
        .iter()
        .all(|row| !row.confident_correction));

    let mut flat = fixture.session_with(touch_shuangpin);
    flat.set_touch_tuning(lead_tuning());
    type_text(&mut flat, "mwgfxi");
    assert!(flat
        .snapshot()
        .candidates
        .iter()
        .all(|row| !row.confident_correction));
}

/// 拼音拆不开、英文完全匹配整段输入时英文占首位，空格上屏英文；结束组字的标点也整段上屏这个英文词。能切成完整音节的 `he` 照旧是中文首选。
#[test]
fn an_exact_english_word_leads_input_pinyin_cannot_spell() {
    // 权重取自 dict-v2.0.41 的 Google 计数，见上一条。
    let fixture = Fixture::new(HELLO_FIXTURE).with_english(
        "INSERT INTO english_words VALUES('hello','hello',32960381);\
INSERT INTO english_words VALUES('he','he',842847219);",
    );
    let mut session = fixture.session_with(|options| options.english.mixed_candidates = true);
    type_text(&mut session, "hello");
    assert_eq!(words(&session)[0], "hello", "{:?}", words(&session));
    assert_eq!(
        candidate_sources(&session)[0],
        CandidateSource::EnglishDictionary
    );
    assert!(
        candidate_sources(&session)[1..]
            .iter()
            .any(|source| *source != CandidateSource::EnglishDictionary),
        "{:?}",
        words(&session)
    );
    // 空格选的是首行。
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("hello"), "{result:?}");

    type_text(&mut session, "hello");
    assert_eq!(words(&session)[0], "hello", "{:?}", words(&session));
    let result = session.punctuation(b',');
    assert_eq!(result.commit.as_deref(), Some("hello，"), "{result:?}");

    type_text(&mut session, "he");
    assert_eq!(words(&session)[0], "和", "{:?}", words(&session));
    assert_eq!(words(&session)[1], "he", "{:?}", words(&session));
}

#[test]
fn capital_pinyin_spelling_keeps_the_typed_latin_word() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
        });
        let text = if scheme == SchemeType::Quanpin {
            "NIHAO"
        } else {
            "NIHC"
        };
        for byte in text.bytes() {
            assert!(session.character(byte, true).handled);
        }
        assert_eq!(words(&session).first().map(String::as_str), Some(text));
        assert!(!words(&session).iter().any(|word| word.contains("你好")));
        assert_eq!(session.select(0).commit.as_deref(), Some(text));
    }
}

#[test]
fn capital_literal_segment_boundaries_keep_lowercase_syllables() {
    for (scheme, input, expected) in [
        (SchemeType::Quanpin, "FnihaoX", vec![0, 1, 3, 6, 7]),
        (SchemeType::Shuangpin, "FnihcX", vec![0, 1, 3, 5, 6]),
    ] {
        let fixture = Fixture::new(QUANPIN_FIXTURE);
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = false;
        });
        assert!(session.character(b'F', true).handled);
        type_text(&mut session, &input[1..]);
        assert_eq!(session.segment_raw_boundaries(), expected);
    }
}

#[test]
fn shifted_uppercase_starts_pinyin_and_mixes_the_cased_english_word() {
    let fixture = Fixture::new(HELLO_FIXTURE)
        .with_english("INSERT INTO english_words VALUES('observable','observable',100);");
    let mut session = fixture.session_with(|options| {
        options.english.mixed_candidates = true;
        options.english.minimum_prefix = 1;
    });

    assert!(session.character(b'O', true).handled);
    assert_eq!(session.snapshot().preedit, "O");
    type_text(&mut session, "bservable");
    assert!(words(&session).contains(&"Observable".to_owned()));
    assert_eq!(session.snapshot().preedit, "Observable");
}

#[test]
fn disabled_shift_shortcuts_leave_every_capital_available_for_pinyin() {
    let fixture = Fixture::new(HELLO_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for letter in b'A'..=b'Z' {
            let mut session = fixture.session_with(|options| {
                options.scheme = scheme;
                options.local_modes = crate::types::LocalModeOptions {
                    unicode: false,
                    date_time: false,
                    date_time_inline: false,
                    quick_phrase: false,
                    emoji: false,
                    kaomoji: false,
                    symbol: false,
                    super_jianpin: false,
                    temporary_english: false,
                    temporary_japanese: false,
                    ..Default::default()
                };
            });
            assert!(
                session.character(letter, true).handled,
                "{scheme:?}: {}",
                letter as char
            );
            let snapshot = session.snapshot();
            assert_eq!(snapshot.local_mode, LocalInputMode::None);
            assert_eq!(snapshot.preedit, (letter as char).to_string());
            assert_eq!(
                session.command(Command::CommitRaw).commit.as_deref(),
                Some((letter as char).to_string().as_str())
            );
        }
    }
}

#[test]
fn punctuation_after_unspellable_shifted_word_commits_typed_text() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.english.mixed_candidates = true;
        options.english.minimum_prefix = 1;
    });

    assert!(session.character(b'N', true).handled);
    type_text(&mut session, "ih");

    let result = session.punctuation(b'<');
    assert_eq!(result.commit.as_deref(), Some("Nih《"), "{result:?}");
}

#[test]
fn punctuation_after_capitalized_spelling_keeps_literal_capital() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();

    assert!(session.character(b'N', true).handled);
    type_text(&mut session, "i");

    let result = session.punctuation(b'<');
    assert_eq!(result.commit.as_deref(), Some("Ni《"), "{result:?}");
}

#[test]
fn pinyin_segmentation_borrows_explicit_segmentation_when_normalized_input_is_empty() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "n'");

    assert!(matches!(
        session.input.pinyin_segmentation(),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn complete_pinyin_check_reuses_segmentation_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");

    let (complete, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.is_all_complete_pure_pinyin()
    });
    assert!(complete);
    assert_eq!(allocations, 0, "完整拼音判定不应复制已有切分");
}

/// Product decision 2026-09-30 (test_wubi_mixed_input_session.cpp:194-212): once a pinyin word is picked, the rest of the composition is the rest of a spelling and stays quanpin, even where the wubi table has a code for its letters.
#[test]
fn the_rest_after_a_pinyin_pick_stays_pinyin() {
    let fixture = Fixture::new(WUBI_TAIL_FIXTURE);
    let mut fresh = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut fresh, "wo");
    assert_eq!(
        schemes(&fresh).first(),
        Some(&("人".to_owned(), SchemeType::Wubi)),
        "outside a tail the table answers wo"
    );

    let mut session = wubi_pinyin_tail(&fixture);
    assert_eq!(schemes(&session), [("我".to_owned(), SchemeType::Quanpin)]);
    assert!(session.snapshot().answered_by_pinyin_fallback);
    assert!(!session.snapshot().wubi_unique_four_code);
    // Letters typed into the tail stay pinyin too.
    type_text(&mut session, "ni");
    assert_eq!(session.snapshot().preedit, "woni");
    assert!(schemes(&session)
        .iter()
        .all(|(_, scheme)| *scheme == SchemeType::Quanpin));
    // Committing the tail ends the composition, and the next code is the table's again.
    session.command(Command::Cancel);
    let mut session = wubi_pinyin_tail(&fixture);
    let result = session.select(index_of(&session, "我"));
    assert_eq!(result.commit.as_deref(), Some("我"));
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "wo");
    assert_eq!(
        schemes(&session).first(),
        Some(&("人".to_owned(), SchemeType::Wubi))
    );
}

#[test]
fn cancel_and_backspace_close_the_hanja_list_and_keep_the_syllable() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    for command in [Command::Cancel, Command::Backspace] {
        open_hanja(&mut session, "gks");
        let closed = session.command(command);
        assert!(closed.handled && closed.commit.is_none(), "{command:?}");
        let snapshot = session.snapshot();
        assert_eq!(snapshot.preedit, "한", "{command:?}");
        assert!(snapshot.candidates.is_empty(), "{command:?}");
        assert!(snapshot.candidate_annotations.is_empty(), "{command:?}");
        // With the list closed the key does its usual work.
        session.command(command);
        let expected = if command == Command::Cancel {
            ""
        } else {
            "하"
        };
        assert_eq!(session.snapshot().preedit, expected, "{command:?}");
        session.command(Command::Cancel);
    }
    // The trigger closes the list it opened.
    open_hanja(&mut session, "gks");
    let toggled = session.command(Command::ConvertHanja);
    assert!(toggled.handled && toggled.commit.is_none());
    assert!(session.snapshot().candidates.is_empty());
    assert_eq!(session.snapshot().preedit, "한");
}

#[test]
fn convert_hanja_is_unhandled_without_a_syllable_that_has_hanja() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = korean_session(&fixture);
    // Nothing composed.
    assert!(!session.command(Command::ConvertHanja).handled);
    // A lone jamo has no Hanja: the key goes back to the host and the jamo keeps composing.
    type_korean(&mut session, "r");
    let jamo = session.command(Command::ConvertHanja);
    assert!(!jamo.handled && jamo.commit.is_none());
    assert_eq!(session.snapshot().preedit, "ㄱ");
    assert!(session.snapshot().candidates.is_empty());
    // A letter after the refused trigger composes as usual.
    type_korean(&mut session, "k");
    assert_eq!(session.snapshot().preedit, "가");
    session.command(Command::Cancel);

    // Dedicated English keeps its own rules inside the Korean scheme.
    session.set_dedicated_english(true);
    type_text(&mut session, "gks");
    let english = session.command(Command::ConvertHanja);
    assert!(!english.handled && english.commit.is_none());
    assert_eq!(session.snapshot().preedit, "gks");
    session.set_dedicated_english(false);

    // Another scheme has no Hanja at all.
    let mut quanpin = fixture.session();
    type_text(&mut quanpin, "ni");
    let before = words(&quanpin);
    let result = quanpin.command(Command::ConvertHanja);
    assert!(!result.handled && result.commit.is_none());
    assert_eq!(words(&quanpin), before);
    assert_eq!(quanpin.snapshot().preedit, "ni");
}

#[test]
fn pinyin_candidate_refresh_reuses_preedit_storage() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    let preedit_pointer = session.input.engine.preedit().as_ptr();

    session.input.engine.handle_key(SchemeKey::Requery);

    assert_eq!(session.input.engine.preedit().as_ptr(), preedit_pointer);
}

#[test]
fn plain_pinyin_period_is_still_chinese() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "nihao");
    assert_eq!(session.punctuation(b'.').commit.as_deref(), Some("你好。"));
    // 触发词后面的其他标点照旧结束组字。
    type_text(&mut session, "www");
    let comma = session.punctuation(b',');
    assert!(comma.handled);
    assert!(comma
        .commit
        .as_deref()
        .is_some_and(|text| text.ends_with('，')));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
}

#[test]
fn a_glide_types_the_letters_the_dictionary_prefers() {
    let fixture = Fixture::new(GLIDE_FIXTURE);
    let mut session = fixture.session();
    // `h` 在 `z` 到 `o` 的连线上，单看笔画，`zong` 和 `zhong` 一样像。
    assert!(glide(&mut session, "zhong").handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "zhong");
    assert_eq!(words(&session).first().map(String::as_str), Some("中"));
}

#[test]
fn a_glide_into_a_composition_starts_a_new_syllable() {
    let fixture = Fixture::new(GLIDE_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "xi");
    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| glide(&mut session, "an"));
    assert!(result.handled);
    assert!(
        allocations <= 7160,
        "glide insertion allocations: {allocations}"
    );
    assert_eq!(session.snapshot().editing_text, "xi'an");
    assert_eq!(words(&session).first().map(String::as_str), Some("西安"));
}
