use super::*;

#[test]
fn invalid_shuangpin_fuzzy_initial_selection_keeps_raw_coverage_and_learning() {
    for (input, rest, caret) in [
        ("slrf", "", None),
        ("slrfni", "ni", None),
        ("slrfni", "ni", Some(4)),
    ] {
        let fixture = Fixture::new(
            "CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shuang''ren','sr','双刃',11000),('shuang''ren','sr','双人',10000);\
CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('ni','n','你',8000);",
        );
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.helpcode = false;
            options.fuzzy_pinyin.rules = crate::types::fuzzy_rule::S_SH;
            options.frequency.mode = FrequencyAdjustmentMode::Promote;
        });
        type_text(&mut session, input);
        if let Some(caret) = caret {
            session.set_caret(Some(caret));
        }
        let index = index_of(&session, "双人");
        assert!(index > 0, "调频夹具明确选择非首选词");
        let row = &session.snapshot().candidates[index];
        assert_eq!(row.pinyin.replace('\'', ""), "slrf");
        assert_eq!(row.canonical_pinyin, "shuang'ren");
        assert!(row.fuzzy);
        assert_eq!(session.select(index).commit.as_deref(), Some("双人"));
        assert_eq!(session.snapshot().editing_text, rest);
        let journal = Connection::open(fixture.journal()).unwrap();
        let learned: i64 = journal.query_row(
            "SELECT count(*) FROM user_dictionary_operations WHERE key='shuang''ren' AND value='双人' AND operation<>'delete'",
            [], |row| row.get(0),
        ).unwrap();
        assert!(learned > 0, "模糊两键选择必须按标准读音学习");
    }
}

#[test]
fn shuangpin_sentence_lattice_uses_enabled_fuzzy_readings() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wo','w','我',12000);\
CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_c VALUES('ci','c','次',2000),('chi','ch','吃',15000);\
CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_f VALUES('fan','f','饭',9000);\
CREATE TABLE tbl_2_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_c VALUES('chi''fan','chf','吃饭',38000);",
    );
    // 小鹤双拼的字面读音是 wo'ci'fan，合成词库只收了「吃饭」，没有整句。
    for (rules, expected) in [(0, "我次饭"), (crate::types::fuzzy_rule::C_CH, "我吃饭")] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.helpcode = false;
            options.personal_context = false;
            options.fuzzy_pinyin.rules = rules;
        });
        type_text(&mut session, "wocifj");
        let snapshot = session.snapshot();
        let row = &snapshot.candidates[0];
        assert_eq!(row.word, expected);
        assert!(row.sentence_association);
        assert_eq!(row.fuzzy, rules != 0);
        if rules != 0 {
            assert_eq!(row.canonical_pinyin, "wo'chi'fan");
        }
        assert_eq!(session.select(0).commit.as_deref(), Some(expected));
        assert!(session.snapshot().editing_text.is_empty());
    }
}

#[test]
fn xiaohe_initial_frequency_learning_survives_a_different_previous_word() {
    for extra_reading in ["", "INSERT INTO tbl_1_l VALUES('liao','l','乙',80);"] {
        for mode in [
            FrequencyAdjustmentMode::Disabled,
            FrequencyAdjustmentMode::Promote,
        ] {
            let fixture = Fixture::new(&format!(
                "CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_l VALUES('lai','l','甲',100),('le','l','乙',90);\
{extra_reading}\
CREATE TABLE tbl_2_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wan','w','丙',100);",
            ));
            let configure = |options: &mut SessionOptions| {
                options.scheme = SchemeType::Shuangpin;
                options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
                options.helpcode = false;
                options.frequency = FrequencyAdjustmentOptions {
                    mode,
                    trigger_count: 1,
                    linear_step: 1,
                };
            };
            let mut session = fixture.session_with(configure);
            type_text(&mut session, "l");
            assert_eq!(words(&session)[0], "甲");
            for _ in 0..5 {
                if session.snapshot().editing_text.is_empty() {
                    type_text(&mut session, "l");
                }
                let index = index_of(&session, "乙");
                assert_eq!(session.snapshot().candidates[index].canonical_pinyin, "le");
                let result = session.select(index);
                assert_eq!(result.commit.as_deref(), Some("乙"));
                assert_eq!(result.diagnostic, None);
            }
            type_text(&mut session, "l");
            assert_eq!(words(&session)[0], "乙", "连续选择时上下文也能提升候选");
            session.command(Command::Cancel);
            type_text(&mut session, "wj");
            assert_eq!(
                select_word(&mut session, "丙").commit.as_deref(),
                Some("丙")
            );
            let expected = if mode == FrequencyAdjustmentMode::Disabled {
                "甲"
            } else {
                "乙"
            };
            type_text(&mut session, "l");
            assert_eq!(
                words(&session)[0],
                expected,
                "改变上文后的排序，mode={mode:?}"
            );
            drop(session);
            let mut reopened = fixture.session_with(configure);
            type_text(&mut reopened, "l");
            assert_eq!(
                words(&reopened)[0],
                expected,
                "新会话的持久排序，mode={mode:?}"
            );
        }
    }
}

#[test]
fn xiaohe_initial_promote_reaches_first_from_beyond_the_first_five_rows() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_l VALUES('lai','l','甲',100),('lai','l','丁',95),\
('lai','l','戊',94),('lai','l','己',93),('lai','l','庚',92),\
('lai','l','辛',91),('le','l','乙',90);\
CREATE TABLE tbl_2_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
CREATE TABLE tbl_1_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_w VALUES('wan','w','丙',100);",
    );
    let configure = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.helpcode = false;
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    };
    let mut session = fixture.session_with(configure);
    type_text(&mut session, "l");
    assert_eq!(index_of(&session, "乙"), 6);
    for _ in 0..5 {
        if session.snapshot().editing_text.is_empty() {
            type_text(&mut session, "l");
        }
        let result = select_word(&mut session, "乙");
        assert_eq!(result.commit.as_deref(), Some("乙"));
        assert_eq!(result.diagnostic, None);
    }
    type_text(&mut session, "l");
    assert_eq!(words(&session)[0], "乙");
    session.command(Command::Cancel);
    type_text(&mut session, "wj");
    assert_eq!(
        select_word(&mut session, "丙").commit.as_deref(),
        Some("丙")
    );
    type_text(&mut session, "l");
    assert_eq!(words(&session)[0], "乙", "换上文后仍使用已调高的全局词频");
    drop(session);
    let mut reopened = fixture.session_with(configure);
    type_text(&mut reopened, "l");
    assert_eq!(words(&reopened)[0], "乙", "重建会话后保持已持久化的顺序");
}

#[test]
fn caret_prefix_floors_to_a_shuangpin_unit() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let microsoft = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
    };
    let mut session = fixture.session_with(microsoft);
    type_text(&mut session, "nihkb;");
    assert_eq!(session.prefix_end(), 6);
    session.set_caret(Some(3));
    assert_eq!(session.prefix_end(), 2);
    assert_eq!(session.pending_suffix(), "hkb;");
    let mut prefix = fixture.session_with(microsoft);
    type_text(&mut prefix, "ni");
    assert_eq!(words(&session), words(&prefix));
}

/// 待用触点只交给紧接着的那一个 26 键双拼字母：命令、选词这些入口一开头就丢掉它，改道到别处的按键不会把它留给后面的字母；全拼和没有几何时不带触点。
#[test]
fn a_pending_touch_reaches_only_the_next_shuangpin_letter() {
    let touch = Some(crate::touch::KeyTouch {
        dx: 1,
        dy: 0,
        copy: 0,
    });
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    // 没有几何：触点进不了请求。
    session.set_key_touch(touch);
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    session.command(Command::Cancel);

    session.set_key_geometry(Some(touch_geometry()));
    session.set_key_touch(touch);
    session.character(b'n', false);
    session.character(b'i', false);
    assert_eq!(request_touches(&session), [touch, None]);
    // 退格删掉带触点的那个键之后，剩下的一个触点都没有。
    session.command(Command::Backspace);
    session.command(Command::Backspace);
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    session.command(Command::Cancel);

    // 设了触点、这一键却改道成命令：触点作废，下一个字母不带。
    session.set_key_touch(touch);
    session.command(Command::Cancel);
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    // 选词、标点同理。
    session.set_key_touch(touch);
    session.select(0);
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    session.set_key_touch(touch);
    session.punctuation(b',');
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    session.command(Command::Cancel);

    // 清掉几何之后不再带触点。
    session.set_key_geometry(None);
    session.set_key_touch(touch);
    session.character(b'n', false);
    assert!(request_touches(&session).is_empty());
    session.command(Command::Cancel);

    // 全拼不收触点。
    let mut quanpin = fixture.session_with(|_| {});
    quanpin.set_key_geometry(Some(touch_geometry()));
    quanpin.set_key_touch(touch);
    quanpin.character(b'n', false);
    assert!(quanpin.input.engine.request().key_touches.is_empty());
}

/// 日志里有双拼的接受、拒绝和抑制记录，不带触点的会话（桌面、实体键盘）逐字节和没有这些记录时一样。
#[test]
fn shuangpin_typo_learning_never_reaches_a_session_without_touches() {
    let learned = touch_learning_fixture();
    let profile =
        crate::user_dictionary::typo_profile::PersonalTypoProfile::shared(&learned.journal());
    for outcome in [
        crate::user_dictionary::typo_profile::ShuangpinTypoOutcome::Accepted,
        crate::user_dictionary::typo_profile::ShuangpinTypoOutcome::Accepted,
        crate::user_dictionary::typo_profile::ShuangpinTypoOutcome::Accepted,
        crate::user_dictionary::typo_profile::ShuangpinTypoOutcome::Rejected,
    ] {
        profile
            .record_shuangpin(
                crate::types::ShuangpinProfileKind::Xiaohe,
                &[(*b"gf", *b"gr")],
                outcome,
            )
            .unwrap();
    }
    profile
        .record_shuangpin_suppression(crate::types::ShuangpinProfileKind::Xiaohe, "mwgfxi")
        .unwrap();
    let fresh = touch_learning_fixture();
    let typed = |fixture: &Fixture| {
        let mut session = fixture.session_with(touch_shuangpin);
        type_text(&mut session, "mwgfxi");
        session.snapshot()
    };
    let snapshot = typed(&learned);
    assert!(snapshot
        .candidates
        .iter()
        .any(|item| !item.corrected_from.is_empty()));
    assert_eq!(snapshot, typed(&fresh));
}

#[test]
fn shuangpin_trailing_initial_prediction_consumes_keys_and_learns_full_reading() {
    for kind in [
        ShuangpinProfileKind::Xiaohe,
        ShuangpinProfileKind::Ziranma,
        ShuangpinProfileKind::Shoudao,
        ShuangpinProfileKind::Microsoft,
    ] {
        let profile = crate::shuangpin::profile::profile(kind).unwrap();
        let mut encoded = crate::shuangpin::utils::encode_pinyin("ni'hao'te'le", profile).unwrap();
        encoded.pop();
        for manual in [false, true] {
            let fixture = Fixture::new(&format!(
                "{QUANPIN_FIXTURE} CREATE TABLE tbl_4_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);"
            ));
            let typed = if manual {
                encoded.clone()
            } else {
                encoded.replace('\'', "")
            };
            let mut session = fixture.session_with(|options| {
                options.scheme = SchemeType::Shuangpin;
                options.shuangpin_profile = kind;
                options.helpcode = false;
                options.autocorrect_types = 0;
            });
            type_text(&mut session, &typed);
            assert_eq!(words(&session)[0], "你好特乐", "{kind:?}, {manual}");
            let snapshot = session.snapshot();
            assert_eq!(snapshot.candidates[0].canonical_pinyin, "ni'hao'te'le");
            assert_eq!(snapshot.candidates[0].pinyin, typed.replace('\'', ""));
            let selected = session.select(0);
            assert_eq!(selected.diagnostic, None);
            assert_eq!(selected.commit.as_deref(), Some("你好特乐"));
            assert!(session.snapshot().editing_text.is_empty());
            let journal = Connection::open(fixture.journal()).unwrap();
            let learned: i64 = journal
                .query_row(
                    "SELECT count(*) FROM user_dictionary_operations \
                     WHERE key='ni''hao''te''le' AND value='你好特乐' AND operation<>'delete'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(learned > 0, "{kind:?}, {manual}");
        }
    }
}

#[test]
fn shuangpin_incomplete_tail_selection_preserves_the_unfinished_syllable() {
    for kind in [
        ShuangpinProfileKind::Xiaohe,
        ShuangpinProfileKind::Ziranma,
        ShuangpinProfileKind::Shoudao,
        ShuangpinProfileKind::Microsoft,
    ] {
        let profile = crate::shuangpin::profile::profile(kind).unwrap();
        let encoded = crate::shuangpin::utils::encode_pinyin("ni'hao'te'le", profile).unwrap();
        for manual in [false, true] {
            let fixture = Fixture::new(&format!(
                "{QUANPIN_FIXTURE} CREATE TABLE tbl_4_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);"
            ));
            let prefix = if manual {
                encoded.clone()
            } else {
                encoded.replace('\'', "")
            };
            let typed = format!("{prefix}{}q", if manual { "'" } else { "" });
            let mut session = fixture.session_with(|options| {
                options.scheme = SchemeType::Shuangpin;
                options.shuangpin_profile = kind;
                options.helpcode = false;
                options.autocorrect_types = 0;
            });
            type_text(&mut session, &typed);
            assert_eq!(words(&session)[0], "你好特乐", "{kind:?}, {manual}");
            assert_eq!(
                session.snapshot().candidates[0].source,
                CandidateSource::Generated
            );
            let selected = session.select(0);
            assert_eq!(selected.diagnostic, None);
            assert_eq!(selected.commit.as_deref(), Some("你好特乐"));
            assert_eq!(session.snapshot().editing_text, "q", "{kind:?}, {manual}");
        }
    }
}

/// Microsoft `ni'nni` (golden ri_microsoft_semicolon_editing step 18): every shorter prefix group answers 你 and 拟, and the trailing `i` is also a single helpcode whose answer appends the whole-input series again, so the reference listed each word four times. A word keeps its first seat (decision 2026-09-30).
#[test]
fn shuangpin_lists_a_word_once() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);INSERT INTO tbl_1_n VALUES('ni','n','你',10000),('ni','n','拟',9000);",
    );
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
    });
    type_text(&mut session, "ni'nni");
    assert_eq!(words(&session), ["你", "拟"]);
}

#[test]
fn shuangpin_manual_tab_filters_only_after_tab() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.shuangpin_helpcode_modes.manual_tab = true;
        options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [
                ("你".to_owned(), "na".to_owned()),
                ("拟".to_owned(), "xq".to_owned()),
            ]
            .into_iter()
            .collect(),
        )));
    });
    assert!(!session.character(b'\t', false).handled);
    type_text(&mut session, "nihc");
    assert_eq!(words(&session)[0], "你好");
    assert!(session.character(b'\t', false).handled);
    assert_eq!(session.snapshot().editing_text, "nihc|");
    type_text(&mut session, "x");
    assert_eq!(words(&session)[0], "拟好");
    assert_eq!(session.command(Command::Backspace).commit, None);
    assert!(session.input.engine.request().end_helpcodes.is_empty());
    session.command(Command::Backspace);
    assert_eq!(session.snapshot().editing_text, "nihc");
    type_text(&mut session, "x");
    assert!(session.input.engine.request().end_helpcodes.is_empty());
    assert!(!session.input.has_active_helpcode());
    session.command(Command::Cancel);
    session
        .input
        .engine
        .set_shuangpin_helpcode_modes(crate::types::ShuangpinHelpcodeModes::default());
    type_text(&mut session, "nihcx");
    assert!(session.input.has_active_helpcode());
}

#[test]
fn shuangpin_manual_tab_preserves_microsoft_pairs() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (typed, segmentation) in [
        ("veyige", "zhe'yi'ge"),
        ("uurufa", "shu'ru'fa"),
        ("vijxuuru", "zhi'jie'shu'ru"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
            options.shuangpin_helpcode_modes.manual_tab = true;
        });
        type_text(&mut session, typed);
        assert_eq!(
            session.snapshot().normalized_segmentation,
            segmentation,
            "{typed}"
        );
        assert!(!session.input.has_active_helpcode(), "{typed}");
        assert!(session.character(b'\t', false).handled, "{typed}");
    }
}

#[test]
fn shuangpin_manual_tab_owns_only_complete_normal_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (scheme, enabled, manual, typed, accepts) in [
        (SchemeType::Shuangpin, true, true, "", false),
        (SchemeType::Shuangpin, true, true, "n", false),
        (SchemeType::Shuangpin, true, true, "nihc", true),
        (SchemeType::Shuangpin, false, true, "nihc", false),
        (SchemeType::Shuangpin, true, false, "nihc", false),
        (SchemeType::Quanpin, true, true, "nihao", false),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode = enabled;
            options.shuangpin_helpcode_modes.manual_tab = manual;
        });
        type_text(&mut session, typed);
        assert_eq!(session.snapshot().spelling_symbols.contains('\t'), accepts);
        assert_eq!(session.character(b'\t', false).handled, accepts);
    }
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode_trigger_key = Some(b'=');
        options.shuangpin_helpcode_modes.manual_tab = true;
    });
    type_text(&mut session, "nihc");
    assert!(!session.snapshot().spelling_symbols.contains('='));
    assert!(!session.character(b'=', false).handled);
    session.command(Command::MoveLeft);
    assert!(!session.snapshot().spelling_symbols.contains('\t'));
    session.command(Command::MoveEnd);
    assert!(session.character(b'\t', false).handled);
    assert!(!session.snapshot().spelling_symbols.contains('\t'));
    type_text(&mut session, "na");
    let result = session.finish(0);
    let commit = result.commit.unwrap();
    assert!(!commit.contains(['\t', '|']));
    session.set_dedicated_english(true);
    type_text(&mut session, "nihc");
    assert!(!session.snapshot().spelling_symbols.contains('\t'));
    session.character(b'\t', false);
    assert_eq!(session.snapshot().editing_text, "nihc");
}

#[test]
fn shuangpin_indirect_triggers_are_published_only_while_they_mark() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    // 末尾直接开着时 `;` 不开末尾间接段，不能发布，否则宿主会把它当输入而不是标点。
    for (direct, marks) in [(false, true), (true, false)] {
        // 这里只看辅助码触发键发不发布；组字末尾的 `/` 出厂归后置超级简拼（#10860），它的发布在 `tests/super_jianpin_slash.rs` 里测，这里关掉它才看得到 `/` 不当辅码触发键发布。
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.helpcode = true;
            options.shuangpin_helpcode_modes.direct = direct;
            options.local_modes.super_jianpin_slash = false;
        });
        assert!(!session.snapshot().spelling_symbols.contains(';'));
        type_text(&mut session, "nihc");
        let symbols = session.snapshot().spelling_symbols;
        assert_eq!(symbols.contains(';'), marks, "direct={direct}");
        assert!(!symbols.contains(['`', '/']), "direct={direct}");
        assert_eq!(
            session.character(b';', false).handled,
            marks,
            "direct={direct}"
        );
        if marks {
            assert_eq!(session.snapshot().editing_text, "nihc|");
            // 一段只认一枚触发键。
            assert!(!session.snapshot().spelling_symbols.contains(';'));
        }
    }
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = true;
        options.shuangpin_helpcode_modes.mid_sentence = true;
    });
    type_text(&mut session, "ni");
    assert!(session.snapshot().spelling_symbols.contains('`'));
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = true;
        options.shuangpin_helpcode_modes.direct_helpcode = true;
    });
    type_text(&mut session, "nihc");
    assert!(session.snapshot().spelling_symbols.contains('/'));
    // 全拼没有这几种触发方式。
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Quanpin;
        options.helpcode = true;
        options.shuangpin_helpcode_modes.direct = false;
        options.shuangpin_helpcode_modes.mid_sentence = true;
    });
    type_text(&mut session, "nihao");
    assert!(!session
        .snapshot()
        .spelling_symbols
        .contains([';', '`', '/']));
}

#[test]
fn shuangpin_manual_tab_raw_commits_omit_internal_codes() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for finish in [false, true] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_helpcode_modes.manual_tab = true;
        });
        type_text(&mut session, "nihc");
        assert!(session.character(b'\t', false).handled);
        type_text(&mut session, "na");
        let result = if finish {
            session.finish(usize::MAX)
        } else {
            session.command(Command::CommitRaw)
        };
        assert_eq!(result.commit.as_deref(), Some("nihc"));
    }
}

/// 末尾间接触发（`trigger_semicolon`）：开关开着时 `;` 在输入串里记成末尾段 `|`，一码重排、
/// 两码筛选；关着时 `;` 走原路径（小鹤双拼不用这个键，直接还给宿主）。
#[test]
fn shuangpin_end_trigger_semicolon() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100),('ni''hao','nh','泥嚎',90),('ni''hao','nh','鸟蛤',80);",
    );
    let codes = Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
        [
            ("你", "na"),
            ("好", "ha"),
            ("泥", "xq"),
            ("嚎", "yg"),
            ("鸟", "na"),
            ("蛤", "ga"),
        ]
        .map(|(word, code)| (word.to_owned(), code.to_owned()))
        .into_iter()
        .collect(),
    ));
    let session_with_modes = |trigger| {
        let codes = codes.clone();
        fixture.session_with(move |options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
            options.helpcode_table = Some(codes);
            options.shuangpin_helpcode_modes = end_trigger_modes(trigger, false, false);
        })
    };
    // 关着：`;` 不是双拼的键，不进组字。
    let mut off = session_with_modes(false);
    type_text(&mut off, "nihc");
    assert!(!off.character(b';', false).handled);
    assert_eq!(off.snapshot().editing_text, "nihc");
    // 开着：`;` 记成末尾段。
    let mut on = session_with_modes(true);
    type_text(&mut on, "nihc");
    assert_eq!(words(&on)[0], "你好");
    assert!(on.character(b';', false).handled);
    assert_eq!(on.snapshot().editing_text, "nihc|");
    type_text(&mut on, "x");
    assert_eq!(on.snapshot().editing_text, "nihc|x");
    assert_eq!(on.input.engine.request().end_helpcodes, "x");
    // 一码只重排不筛：`泥` 的首码 x 提到最前，其它行还在。
    assert_eq!(words(&on)[0], "泥嚎");
    assert!(words(&on).contains(&"你好".to_owned()));
    type_text(&mut on, "y");
    // 两码筛选：只剩「泥」x +「嚎」y。
    assert_eq!(on.input.engine.request().end_helpcodes, "xy");
    assert_eq!(words(&on), ["泥嚎"]);
    // 段不再位于末尾时只当分隔符，不再筛选。
    type_text(&mut on, "'");
    assert!(on.input.engine.request().end_helpcodes.is_empty());
    assert!(words(&on).contains(&"你好".to_owned()));
}

/// 微软双拼的 `;` 是 `ing` 韵母：片段是奇数键时它仍是韵母，完整音节后才是触发键
/// （`accepts_semicolon_final_at`）。
#[test]
fn shuangpin_end_trigger_semicolon_stays_ing_final() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_b VALUES('bing''jing','bj','冰晶',100),('bing''jing','bj','病晶',90);",
    );
    let codes = Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
        [("冰", "bp"), ("晶", "jb"), ("病", "xp")]
            .map(|(word, code)| (word.to_owned(), code.to_owned()))
            .into_iter()
            .collect(),
    ));
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = Some(codes);
        options.shuangpin_helpcode_modes = end_trigger_modes(true, false, false);
    });
    type_text(&mut session, "b;j");
    // 片段 `b;j` 是三个键：`;` 补成 `jing`，仍是韵母不是触发键。
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "b;j;");
    assert_eq!(words(&session)[0], "冰晶");
    // 完整音节后才是触发键。
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "b;j;|");
    type_text(&mut session, "x");
    assert_eq!(session.input.engine.request().end_helpcodes, "x");
    assert_eq!(words(&session)[0], "病晶");
}

/// 句中间接的另外两枚触发键：`mid_sentence_semicolon` 把 `;` 记成 `` ` ``（仍然先让 ing），
/// `mid_sentence_uppercase` 让大写字母在完整音节后开段；第二码大写收窄到两码都要对。
#[test]
fn shuangpin_mid_sentence_semicolon_and_uppercase() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_b VALUES('bing''jing','bj','冰晶',100),('bing''jing','bj','病经',90),('bing''jing','bj','丙京',80);",
    );
    let codes = || {
        Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [
                ("冰", "bp"),
                ("晶", "jb"),
                ("经", "xj"),
                ("京", "xy"),
                ("病", "bp"),
                ("丙", "bp"),
            ]
            .map(|(word, code)| (word.to_owned(), code.to_owned()))
            .into_iter()
            .collect(),
        )))
    };
    let modes = |semicolon, uppercase| crate::types::ShuangpinHelpcodeModes {
        mid_sentence: true,
        mid_sentence_backtick: false,
        mid_sentence_semicolon: semicolon,
        mid_sentence_uppercase: uppercase,
        ..crate::types::ShuangpinHelpcodeModes::default()
    };
    // `;` 记段。
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = modes(true, false);
    });
    type_text(&mut session, "b;j;");
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "b;j;`");
    type_text(&mut session, "x");
    assert_eq!(words(&session), ["病经", "丙京"]);
    // 大写开段 + 第二码大写：`XY` 约束 `j;` 位置的字要 x、y 两码都对（经 xj 出列，京 xy 留下）。
    let mut upper = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = modes(false, true);
    });
    type_text(&mut upper, "b;j;X");
    assert_eq!(upper.snapshot().editing_text, "b;j;X");
    assert_eq!(words(&upper), ["病经", "丙京"]);
    type_text(&mut upper, "Y");
    assert_eq!(words(&upper), ["丙京"]);
    // 退格删码删段，候选回到未筛。
    upper.command(Command::Backspace);
    upper.command(Command::Backspace);
    assert_eq!(upper.snapshot().editing_text, "b;j;");
    assert_eq!(words(&upper)[0], "冰晶");
}

#[test]
fn shuangpin_direct_mixed_endings_keep_chinese_candidates() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_s VALUES('shi''shi','ss','实实',100);",
    );
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Ziranma;
        options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [("实".to_owned(), "bj".to_owned())].into_iter().collect(),
        )));
        options.shuangpin_helpcode_modes = direct_modes(true, true);
    });
    type_text(&mut session, "uibJuib/");
    assert_eq!(session.snapshot().editing_text, "uibJuib/");
    let index = index_of(&session, "实实");
    assert_eq!(session.select(index).commit.as_deref(), Some("实实"));
}

/// 纠错整句排在字面整句之后，选中它按全部按键上屏；开关关着时不出。
#[test]
fn shuangpin_offers_the_typo_sentence_under_the_autocorrect_switch() {
    let fixture = Fixture::new(SHUANGPIN_TYPO_FIXTURE);
    let shuangpin = |types: u32| {
        move |options: &mut SessionOptions| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
            options.autocorrect_types = types;
        }
    };
    let mut session = fixture.session_with(shuangpin(
        crate::types::autocorrect_type::TRANSPOSITION | crate::types::autocorrect_type::NEIGHBOR,
    ));
    type_text(&mut session, "mwgfxi");
    let snapshot = session.snapshot();
    let corrected = snapshot
        .candidates
        .iter()
        .position(|item| item.word == "没关系")
        .unwrap_or_else(|| panic!("{:?}", words(&session)));
    assert!(corrected > 0, "{:?}", words(&session));
    assert_eq!(snapshot.candidates[corrected].corrected_from, "mwgfxi");
    assert_eq!(
        select_word(&mut session, "没关系").commit.as_deref(),
        Some("没关系")
    );

    let mut plain = fixture.session_with(shuangpin(0));
    type_text(&mut plain, "mwgfxi");
    assert!(
        !words(&plain).contains(&"没关系".to_owned()),
        "{:?}",
        words(&plain)
    );
}

#[test]
fn shuangpin_offers_a_nonleading_typo_sentence_from_a_full_dictionary() {
    let fixture = Fixture::new(SHUANGPIN_NONLEADING_TYPO_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.autocorrect_types = crate::types::autocorrect_type::TRANSPOSITION
            | crate::types::autocorrect_type::NEIGHBOR;
    });
    type_text(&mut session, "mwgfxi");
    let snapshot = session.snapshot();
    let corrected = snapshot
        .candidates
        .iter()
        .position(|item| item.word == "没关系")
        .unwrap_or_else(|| panic!("{:?}", words(&session)));
    assert!(corrected > 0, "{:?}", words(&session));
    assert_eq!(snapshot.candidates[corrected].corrected_from, "mwgfxi");
}

#[test]
fn selecting_a_shuangpin_candidate_does_not_clone_the_full_request() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.learning = false;
        options.personal_context = false;
    });
    type_text(&mut session, "ni'hc");
    let index = index_of(&session, "你好");

    let (result, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.select(index));

    assert_eq!(result.commit.as_deref(), Some("你好"));
    // 候选行字段是 `SharedString`：克隆行只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(allocations, 14, "双拼候选选择分配次数：{allocations}");
}

/// 无候选时仍上屏小写字母，不能泄漏内部精确标记。
#[test]
fn letter_shuangpin_exact_markers_do_not_escape_raw_fallback() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (grid, layout, _, _) in xiaohe_letter_grids() {
        for finish in [false, true] {
            let mut session = fixture.session_with(|options| {
                options.scheme = SchemeType::Shuangpin;
                options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
                options.english.mixed_candidates = false;
            });
            session.set_key_grid(Some(grid));
            assert!(session.grid_key(b'I').handled, "{layout}");
            assert!(session.snapshot().candidates.is_empty(), "{layout}");
            let result = if finish {
                session.finish(0)
            } else {
                session.command(Command::CommitRaw)
            };
            assert_eq!(result.commit.as_deref(), Some("i"), "{layout}");
            assert!(session.snapshot().editing_text.is_empty(), "{layout}");
        }
    }
}

/// 逐段结束中文后，无候选的余码也不能泄漏内部精确标记。
#[test]
fn letter_shuangpin_exact_markers_do_not_escape_finish_tail() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for (grid, layout, i_group, _) in xiaohe_letter_grids() {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
            options.english.mixed_candidates = false;
        });
        session.set_key_grid(Some(grid));
        for key in [b'N', i_group, b'I'] {
            assert!(session.grid_key(key).handled, "{layout}");
        }
        assert_eq!(session.snapshot().candidates[0].word, "你", "{layout}");
        assert_eq!(session.finish(0).commit.as_deref(), Some("你i"), "{layout}");
        assert!(session.snapshot().editing_text.is_empty(), "{layout}");
    }
}

#[test]
fn shuangpin_snapshot_does_not_build_unused_raw_preedit() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_preedit_uses_raw = false;
    });
    type_text(&mut session, "nihc");

    let (snapshot, allocations) =
        crate::ime::personal_rerank::allocations::count(|| session.snapshot());

    assert_eq!(snapshot.preedit, "ni'hao");
    // 邮箱入口 `@` 及追加的字面符号各占一次分配。快照克隆候选行时 `SharedString` 字段只加引用计数，新建行的每个非空字段多一个 `Arc`。
    assert_eq!(
        allocations, 32,
        "shuangpin snapshot allocations: {allocations}"
    );
}

#[test]
fn chaizi_queries_the_quanpin_reading_of_shuangpin_input() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |options| options.scheme = SchemeType::Shuangpin);
    session.character(b'C', true);
    // 小鹤双拼的 huo 是 `ho`。
    type_text(&mut session, "hohoho");
    assert_eq!(words(&session)[0], "焱");
}

#[test]
fn chaizi_takes_the_microsoft_shuangpin_ing_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let microsoft = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
    };
    let mut session = chaizi_session(&fixture, microsoft);
    session.character(b'C', true);
    type_text(&mut session, "sj");
    // 片段 `sj` 已是一个完整音节，`;` 补不了它：先提交原文，再交还分号。
    assert_eq!(session.snapshot().spelling_symbols, "'");
    let rejected = session.character(b';', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("Csj"));
    assert!(session.snapshot().editing_text.is_empty());
    session.character(b'C', true);
    type_text(&mut session, "sjq");
    // `q` 之后 `;` 是韵母 ing。组字原文 `Csjq` 是偶数长度，按原文数奇偶的宿主会把它当标点，所以要列进 `spelling_symbols`。
    assert_eq!(session.snapshot().spelling_symbols, "';");
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "Csjq;");
    assert_eq!(words(&session)[0], "清");
    assert_eq!(session.snapshot().spelling_symbols, "'");
    // 宿主当标点送来也一样，不会先以首行结束组字。
    session.command(Command::Cancel);
    session.character(b'C', true);
    type_text(&mut session, "sjq");
    assert!(session.punctuation(b';').handled);
    assert_eq!(session.snapshot().editing_text, "Csjq;");
    assert_eq!(session.input.local_mode, LocalInputMode::Chaizi);
    assert_eq!(words(&session)[0], "清");
    // 分隔符之后重新数奇偶，光标处插入用同一条规则。
    session.command(Command::Cancel);
    session.character(b'C', true);
    type_text(&mut session, "sj'q");
    session.command(Command::MoveLeft);
    let rejected = session.character(b';', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("Csj'q"));
    assert!(session.snapshot().editing_text.is_empty());
    session.character(b'C', true);
    type_text(&mut session, "sj'q");
    session.command(Command::MoveEnd);
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "Csj'q;");
    assert_eq!(words(&session)[0], "清");

    // 小鹤双拼和全拼用不到 `;`，拆字里它照旧是标点。
    for scheme in [SchemeType::Shuangpin, SchemeType::Quanpin] {
        let mut session = chaizi_session(&fixture, |options| options.scheme = scheme);
        session.character(b'C', true);
        type_text(&mut session, "sjq");
        assert!(!session.snapshot().spelling_symbols.contains(';'));
        assert!(!session.input.chaizi_takes_symbol(b';', 4));
    }
}

#[test]
fn shuangpin_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Shuangpin);
    type_text(&mut session, "nihc");
    let request = session.input.engine.request();
    let pointers = [
        request.raw_input.as_ptr(),
        request.raw_input_with_cases.as_ptr(),
        request.normalized_input.as_ptr(),
        request.raw_segmentation.as_ptr(),
        request.normalized_segmentation.as_ptr(),
        request.segmentation.as_ptr(),
    ];
    session.input.engine.handle_key(SchemeKey::Requery);
    let request = session.input.engine.request();
    assert_eq!(
        [
            request.raw_input.as_ptr(),
            request.raw_input_with_cases.as_ptr(),
            request.normalized_input.as_ptr(),
            request.raw_segmentation.as_ptr(),
            request.normalized_segmentation.as_ptr(),
            request.segmentation.as_ptr(),
        ],
        pointers
    );
}

#[test]
fn url_scheme_colon_in_quanpin_and_shuangpin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| options.scheme = scheme);
        type_text(&mut session, "https");
        // 双拼组字末尾的 `/` 还要发布给后置超级简拼（#10860）。
        let expected = if scheme == SchemeType::Shuangpin {
            ":@#$%&/"
        } else {
            ":@#$%&"
        };
        assert_eq!(session.snapshot().spelling_symbols, expected, "{scheme:?}");
        type_url(&mut session, "://github.com/a?b=1");
        assert_eq!(session.snapshot().local_mode, LocalInputMode::Url);
        let committed = session.command(Command::CommitRaw);
        assert_eq!(
            committed.commit.as_deref(),
            Some("https://github.com/a?b=1"),
            "{scheme:?}"
        );
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

        // `ftp` 用 `.` 和 `:` 都能进入。
        for key in *b".:" {
            type_text(&mut session, "ftp");
            assert!(session.punctuation(key).handled);
            assert_eq!(session.snapshot().preedit, format!("ftp{}", key as char));
            session.command(Command::Cancel);
        }
    }
}

#[test]
fn microsoft_semicolon_spelling_offers_the_symbol_after_its_name() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut session = symbol_session(&fixture, |options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
    });
    type_text(&mut session, "p;mi");
    let name = words(&session)
        .iter()
        .position(|word| *word == "平米")
        .unwrap();
    assert_eq!(symbol_index(&session, "㎡"), Some(name + 1));
}

#[test]
fn shuangpin_enters_the_same_sentence() {
    let fixture = Fixture::new(CONVERSION_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.personal_context = false;
    });
    // 小鹤双拼：wo qu bw(bei) jk(jing)
    type_text(&mut session, "woqubwjk");
    assert_eq!(words(&session)[0], "我去背景");
    session.command(Command::ConversionLeft);
    session.command(Command::ConversionLeft);
    session.select(index_of(&session, "北京"));
    assert_eq!(
        session.command(Command::CommitCandidate).commit.as_deref(),
        Some("我去北京")
    );
}
