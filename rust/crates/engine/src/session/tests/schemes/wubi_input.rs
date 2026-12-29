use super::*;

#[test]
fn canceling_a_fixed_wubi_row_still_works_when_its_code_changes_after_the_move() {
    let fixture = Fixture::new(WUBI_DUPLICATE_FIXTURE).with_wubi_bundle(WUBI_DUPLICATE_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Wubi);
    type_text(&mut session, "aa");
    assert_eq!(words(&session), vec!["式".to_owned(), "式".to_owned()]);

    assert!(session.fix_position(index_of(&session, "式"), 2).handled);
    let fixed = session
        .snapshot()
        .candidates
        .iter()
        .position(|item| item.fixed_position == 2)
        .expect("被固定的那一行仍在候选里");
    assert_eq!(session.snapshot().candidates[fixed].word.as_str(), "式");

    assert!(session.clear_position(fixed).handled);
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM fixed_candidate_positions"
        ),
        0,
        "重排后显示的编码可能从简码变成全码，取消仍须作用于同一词面"
    );
}

#[test]
fn a_mixed_list_holds_both_producers_wubi_first() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let session = wubi_mixed(&fixture);
    let snapshot = session.snapshot();
    let schemes: Vec<(String, SchemeType)> = snapshot
        .candidates
        .iter()
        .map(|item| (item.word.to_string(), item.scheme))
        .collect();
    assert_eq!(schemes.first(), Some(&("工".to_owned(), SchemeType::Wubi)));
    assert!(schemes.contains(&("哥哥".to_owned(), SchemeType::Quanpin)));
    assert!(schemes.contains(&("个".to_owned(), SchemeType::Quanpin)));
    assert!(!snapshot.answered_by_pinyin_fallback);
    // The quanpin rows beside the one wubi row keep the code open: the fourth key must not commit 工 over 哥哥 for someone typing pinyin.
    assert!(!snapshot.wubi_unique_four_code);
}

#[test]
fn mixed_wubi_puts_exact_pinyin_before_unmatched_wubi_prefixes() {
    let fixture = Fixture::new(WUBI_EDU_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "edu");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.candidates[0].word, "额度");
    assert_eq!(snapshot.candidates[0].scheme, SchemeType::Quanpin);
    assert!(snapshot.candidates.iter().any(|item| item.word == "膫"));
    assert!(snapshot.candidates.iter().any(|item| item.word == "须将"));
}

#[test]
fn wubi_mixed_refresh_reuses_pinyin_request_buffer() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let mut session = wubi_mixed(&fixture);
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        session.input.engine.handle_key(SchemeKey::Requery);
    });
    assert!(
        allocations <= 53,
        "mixed Wubi refresh should reuse the pinyin request buffer: {allocations} allocations"
    );
}

/// The reported case: in mixed Wubi `jixu` is the wubi code of 曳光弹 and the pinyin of 继续. The fourth key must leave both on offer; without pinyin rows the same code still commits its one wubi row.
#[test]
fn a_four_letter_code_that_is_also_pinyin_stays_open_in_mixed_wubi() {
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('jixu','曳光弹',100);\
CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_j VALUES('ji''xu','jx','继续',1000);",
    );
    let mut mixed = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut mixed, "jixu");
    assert!(words(&mixed).contains(&"曳光弹".to_owned()));
    assert!(words(&mixed).contains(&"继续".to_owned()));
    assert!(!mixed.snapshot().wubi_unique_four_code);

    let mut plain = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = false;
    });
    type_text(&mut plain, "jixu");
    assert_eq!(words(&plain), vec!["曳光弹".to_owned()]);
    assert!(plain.snapshot().wubi_unique_four_code);
}

#[test]
fn removing_a_quanpin_row_in_mixed_wubi_deletes_the_pinyin_row() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let mut session = wubi_mixed(&fixture);
    let index = index_of(&session, "哥哥");
    let result = session.remove(index);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    let main = fixture.main_db();
    assert_eq!(
        count(&main, "SELECT count(*) FROM tbl_2_g WHERE value='哥哥'"),
        0
    );
    assert_eq!(count(&main, "SELECT count(*) FROM wubi86"), 1);
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='pinyin' AND value='哥哥' AND operation='delete'"
        ),
        1
    );
    assert!(!words(&session).contains(&"哥哥".to_owned()));
}

#[test]
fn pinning_a_quanpin_row_in_mixed_wubi_writes_the_pinyin_table() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let mut session = wubi_mixed(&fixture);
    let before = count(
        &fixture.main_db(),
        "SELECT weight FROM tbl_1_g WHERE value='个'",
    );
    let index = index_of(&session, "个");
    let result = session.pin(index);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    let main = fixture.main_db();
    assert!(count(&main, "SELECT weight FROM tbl_1_g WHERE value='个'") > before);
    assert_eq!(
        count(&main, "SELECT weight FROM wubi86 WHERE value='工'"),
        100
    );
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='wubi'"
        ),
        0
    );
}

/// 904bd0976: learning ranks against the list before any personal reorder, filtered to the selected row's producer, so a wubi row heavier than every quanpin row does not take part in a quanpin row's rank.
#[test]
fn a_quanpin_row_in_mixed_wubi_ranks_among_the_quanpin_rows_only() {
    let fixture =
        Fixture::new(&WUBI_ROUTING_FIXTURE.replace("'gege','工',100", "'gege','工',5000"));
    let mut session = wubi_mixed(&fixture);
    assert_eq!(words(&session).first().map(String::as_str), Some("工"));
    let result = session.pin(index_of(&session, "个"));
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    let main = fixture.main_db();
    let pinned = count(&main, "SELECT weight FROM tbl_1_g WHERE value='个'");
    // Above 哥哥, the heaviest quanpin row, but ranked without 工: counting it would have lifted 个 past 5000.
    assert!(pinned > 1000 && pinned < 5000, "个 weighs {pinned}");
    assert_eq!(
        count(&main, "SELECT weight FROM wubi86 WHERE value='工'"),
        5000
    );
    assert_eq!(
        count(&main, "SELECT weight FROM tbl_2_g WHERE value='哥哥'"),
        1000
    );
}

#[test]
fn selecting_a_quanpin_row_in_mixed_wubi_advances_like_quanpin() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let mut session = wubi_mixed(&fixture);
    let result = select_word(&mut session, "个");
    assert_eq!(result.commit.as_deref(), Some("个"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "ge");
    assert_eq!(snapshot.scheme, SchemeType::Wubi);

    let mut session = wubi_mixed(&fixture);
    let answers: Vec<(String, bool)> = {
        let snapshot = session.snapshot();
        snapshot
            .candidates
            .iter()
            .map(|item| item.word.to_string())
            .zip(snapshot.candidate_answers_key)
            .collect()
    };
    assert!(answers.contains(&("工".to_owned(), true)));
    assert!(answers.contains(&("个".to_owned(), false)));
    let result = select_word(&mut session, "工");
    assert_eq!(result.commit.as_deref(), Some("工"));
    assert!(session.snapshot().editing_text.is_empty());
}

/// Phrase progress follows the selected row (`transition.wubi_native`), not the list: two quanpin picks out of a list that still holds 工 compose a storable pinyin phrase.
#[test]
fn quanpin_picks_beside_a_wubi_row_learn_a_pinyin_phrase() {
    let fixture = Fixture::new(
        &WUBI_ROUTING_FIXTURE.replace("INSERT INTO tbl_2_g VALUES('ge''ge','gg','哥哥',1000);", ""),
    );
    let mut session = wubi_mixed(&fixture);
    assert!(words(&session).contains(&"工".to_owned()));
    assert_eq!(
        select_word(&mut session, "个").commit.as_deref(),
        Some("个")
    );
    assert_eq!(
        select_word(&mut session, "各").commit.as_deref(),
        Some("各")
    );
    assert!(session.snapshot().preedit.is_empty());
    assert_eq!(
        count(
            &fixture.main_db(),
            "SELECT count(*) FROM tbl_2_g WHERE key='ge''ge' AND value='个各'"
        ),
        1
    );
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='pinyin' AND operation<>'delete' AND value='个各'"
        ),
        1
    );
}

#[test]
fn composed_words_become_both_wubi_profiles_only_when_learning_is_enabled() {
    for learning in [false, true] {
        for scheme in [SchemeType::Quanpin, SchemeType::Wubi] {
            let fixture = Fixture::new(
                "CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                INSERT INTO tbl_1_j VALUES('jia','j','甲',100);
                CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                INSERT INTO tbl_1_y VALUES('yi','y','乙',100);
                CREATE TABLE tbl_2_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                INSERT INTO wubi86 VALUES('abcd','甲',100),('efgh','乙',100);
                CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
                INSERT INTO wubi98 VALUES('ijkl','甲',100),('mnop','乙',100);",
            );
            let mut session = fixture.session_with(|options| {
                options.scheme = scheme;
                options.wubi.mixed_pinyin = true;
                options.learning = learning;
            });
            type_text(&mut session, "jiayi");
            assert_eq!(
                select_word(&mut session, "甲").commit.as_deref(),
                Some("甲")
            );
            assert_eq!(
                select_word(&mut session, "乙").commit.as_deref(),
                Some("乙")
            );
            drop(session);
            for (profile, code, table) in [
                (crate::WubiProfileKind::Wubi86, "abef", "wubi86"),
                (crate::WubiProfileKind::Wubi98, "ijmn", "wubi98"),
            ] {
                assert_eq!(
                    count(
                        &fixture.main_db(),
                        &format!("SELECT count(*) FROM {table} WHERE value='甲乙'")
                    ),
                    i64::from(learning)
                );
                if learning {
                    let mut next = fixture.session_with(|options| {
                        options.scheme = SchemeType::Wubi;
                        options.wubi.profile = profile;
                        options.learning = false;
                    });
                    type_text(&mut next, code);
                    assert_eq!(
                        select_word(&mut next, "甲乙").commit.as_deref(),
                        Some("甲乙")
                    );
                }
            }
        }
    }
}

/// A generated quanpin sentence selected beside a native wubi row is learned as a pinyin phrase (the per-row guards of `learn_sentence_candidate` and `follows_pinyin`); the wubi row itself writes nothing to the pinyin side.
#[test]
fn a_quanpin_sentence_beside_a_wubi_row_is_learned_and_the_wubi_row_is_not() {
    let fixture = Fixture::new(
        &WUBI_ROUTING_FIXTURE.replace("INSERT INTO tbl_2_g VALUES('ge''ge','gg','哥哥',1000);", ""),
    );
    let pinyin_rows = "SELECT count(*) FROM tbl_2_g";
    let pinyin_journal =
        "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='pinyin'";

    let mut session = wubi_mixed(&fixture);
    assert_eq!(
        select_word(&mut session, "工").commit.as_deref(),
        Some("工")
    );
    assert_eq!(count(&fixture.main_db(), pinyin_rows), 0);
    assert_eq!(count(&fixture.journal(), pinyin_journal), 0);

    let mut session = wubi_mixed(&fixture);
    let snapshot = session.snapshot();
    assert!(snapshot
        .candidates
        .iter()
        .any(|item| item.scheme == SchemeType::Wubi));
    let index = snapshot
        .candidates
        .iter()
        .position(|item| {
            item.scheme == SchemeType::Quanpin
                && item.source.is_generated_or_fallback()
                && item.word.chars().count() == 2
        })
        .unwrap_or_else(|| panic!("no generated sentence in {:?}", words(&session)));
    let sentence = snapshot.candidates[index].word.to_string();
    assert_eq!(
        session.select(index).commit.as_deref(),
        Some(sentence.as_str())
    );
    assert_eq!(
        count(
            &fixture.main_db(),
            &format!("SELECT count(*) FROM tbl_2_g WHERE key='ge''ge' AND value='{sentence}'")
        ),
        1
    );
    assert!(count(&fixture.journal(), pinyin_journal) > 0);
}

/// A native wubi row's fixed slot is stored under the wubi raw code and applied within the wubi group only.
#[test]
fn a_native_wubi_row_is_fixed_under_the_wubi_context_in_a_mixed_list() {
    let fixture = Fixture::new(&format!(
        "{WUBI_ROUTING_FIXTURE}INSERT INTO wubi86 VALUES('gege','或',50);"
    ));
    let mut session = wubi_mixed(&fixture);
    assert_eq!(words(&session)[..2], ["工", "或"]);
    let result = session.fix_position(index_of(&session, "或"), 1);
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    let listed = words(&session);
    assert_eq!(listed[..2], ["或", "工"]);
    assert!(listed[2..].contains(&"哥哥".to_owned()));
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM fixed_candidate_positions WHERE value='或' AND context_key='gege'"
        ),
        1
    );
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT count(*) FROM fixed_candidate_positions WHERE value='或' AND context_key='ge''ge'"
        ),
        0
    );
    let result = session.clear_position(index_of(&session, "或"));
    assert!(result.handled && result.diagnostic.is_none(), "{result:?}");
    assert_eq!(words(&session)[..2], ["工", "或"]);
}

#[test]
fn bianyi_continues_after_the_bian_wubi_code() {
    let fixture = Fixture::new(WUBI_BIANYI_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "bianyi");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "bianyi");
    assert!(
        snapshot.candidates.iter().any(|item| item.word == "编译"),
        "{snapshot:?}"
    );
}

/// 通配打开时的端到端行为：`z` 进码、查询走模式匹配、四码唯一与顶字都不会对带 `z` 的猜码动手。
#[test]
fn the_wubi_wildcard_matches_any_letter_and_keeps_guessing_codes_open() {
    let fixture = Fixture::new(WUBI_WILDCARD_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.z_wildcard = true;
    });
    type_text(&mut session, "wqzy");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "wqzy");
    assert_eq!(
        snapshot
            .candidates
            .iter()
            .map(|item| item.word.as_str())
            .collect::<Vec<_>>(),
        ["你", "伱"]
    );
    // 此快照只验证带 `z` 的猜码不算四码唯一；第五键的顶字边界由真实 runtime 用例验证。
    assert!(!snapshot.wubi_unique_four_code);
    assert!(!snapshot.answered_by_pinyin_fallback);
}

/// 带 `z` 的码即使是码表唯一命中也不算「四码唯一」：它是猜码，后台那个唯一候选与好几个码只差一个字母。
#[test]
fn a_wildcard_code_never_counts_as_a_unique_four_code() {
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('wqzy','唯一',100);\
INSERT INTO wubi86 VALUES('abcd','合成',200);",
    );
    let mut wildcard = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.z_wildcard = true;
    });
    type_text(&mut wildcard, "wqzy");
    assert_eq!(words(&wildcard), ["唯一"]);
    assert!(!wildcard.snapshot().wubi_unique_four_code);

    // 同一个码表里不含 `z` 的四码仍然是四码唯一：守卫只针对 `z`。
    let mut plain = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
    });
    type_text(&mut plain, "abcd");
    assert_eq!(words(&plain), ["合成"]);
    assert!(plain.snapshot().wubi_unique_four_code);
}

/// 通配打开时 `z` 是未知码位，临时拼音反查让位：组字开头的 `z` 进码，反查不打开。
#[test]
fn the_wubi_wildcard_takes_z_from_the_pinyin_lookup() {
    let fixture = Fixture::new(WUBI_WILDCARD_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.z_wildcard = true;
    });
    type_text(&mut session, "zqiy");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "zqiy");
    // 反查不打开：候选来自五笔码表的通配匹配，不是全拼。
    assert!(!snapshot.answered_by_pinyin_fallback);
    assert_eq!(
        snapshot
            .candidates
            .iter()
            .map(|item| item.word.as_str())
            .collect::<Vec<_>>(),
        ["你", "伱"]
    );
}

/// 通配关闭时 `z` 照旧不进码，组字开头的 `z` 照旧打开临时拼音反查——升级用户零变化。
#[test]
fn turning_the_wubi_wildcard_off_keeps_z_out_of_the_code() {
    let fixture = Fixture::new(WUBI_WILDCARD_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.z_wildcard = false;
    });
    type_text(&mut session, "zni");
    let snapshot = session.snapshot();
    // 反查打开：组字是 `zni`，候选来自全拼。
    assert_eq!(snapshot.preedit, "zni");
    assert!(snapshot.answered_by_pinyin_fallback);
    assert!(snapshot.candidates.iter().any(|item| item.word == "你"));
}

#[test]
fn xuqiu_continues_after_a_four_letter_wubi_code() {
    let fixture = Fixture::new(WUBI_XUQIU_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "xuqi");
    assert!(session.input.engine.wubi_pinyin_continues(b'u'));
    type_text(&mut session, "u");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "xuqiu");
    assert!(
        snapshot.candidates.iter().any(|item| item.word == "需求"),
        "{snapshot:?}"
    );
}

#[test]
fn mixed_wubi_keeps_a_pinyin_prefix_when_the_fourth_code_is_a_complete_syllable() {
    let fixture = Fixture::new(WUBI_HANGUO_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "hang");
    assert!(session.input.engine.wubi_pinyin_continues(b'u'));
    type_text(&mut session, "uo");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "hanguo");
    assert!(
        snapshot.candidates.iter().any(|item| item.word == "韩国"),
        "{snapshot:?}"
    );
}

/// 五笔整码也可能正好是两个完整音节；混拼续输下一个音节时，拼音候选的规范读音带有 `'` 分隔符，仍应允许继续输入。
#[test]
fn mixed_wubi_starts_a_new_pinyin_syllable_after_a_four_letter_code() {
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('qigu','乐平',100);\
CREATE TABLE tbl_2_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_q VALUES('qi''gu','qg','其故',100);\
INSERT INTO tbl_2_q VALUES('qi''guai','qg','奇怪',1000);",
    );
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "qiguai");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "qiguai");
    assert!(
        snapshot.candidates.iter().any(|item| item.word == "奇怪"),
        "{snapshot:?}"
    );
}

/// 四码时的续写判断只认真实读音前缀：前三码的简拼行让延长状态被继承，但 `wqiy` 之后的 `a` 续不上任何读音，不能挡住顶字。
#[test]
fn wubi_pinyin_continues_only_for_a_real_reading_after_a_four_code() {
    let mixed = |fixture: &Fixture| {
        fixture.session_with(|options| {
            options.scheme = SchemeType::Wubi;
            options.wubi.mixed_pinyin = true;
        })
    };
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('wqiy','你',100);\
CREATE TABLE tbl_2_w(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_w VALUES('wan''qi','wq','晚期',1000);",
    );
    let mut session = mixed(&fixture);
    type_text(&mut session, "wqi");
    let rows = schemes(&session);
    assert!(
        rows.iter()
            .any(|(_, scheme)| *scheme == SchemeType::Quanpin),
        "{rows:?}"
    );
    type_text(&mut session, "y");
    assert!(session.input.engine.wubi_has_complete_code());
    assert!(!session.input.engine.wubi_pinyin_continues(b'a'));

    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('guiy','诡',100);\
CREATE TABLE tbl_2_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_g VALUES('gui''yi','gy','诡异',1000);",
    );
    let mut session = mixed(&fixture);
    type_text(&mut session, "guiy");
    assert!(session.input.engine.wubi_pinyin_continues(b'i'));

    let fixture = Fixture::new(WUBI_BIANYI_FIXTURE);
    let mut session = mixed(&fixture);
    type_text(&mut session, "bian");
    assert!(session.input.engine.wubi_pinyin_continues(b'y'));

    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('qigu','乐平',100);\
CREATE TABLE tbl_2_q(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_q VALUES('qi''gu','qg','其故',100);",
    );
    let mut session = mixed(&fixture);
    type_text(&mut session, "qigu");
    assert!(session.input.engine.wubi_pinyin_continues(b'a'));

    // 整段四码加下一字母仍在同一个音节里。
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('chan','合成',100);",
    );
    let mut session = mixed(&fixture);
    type_text(&mut session, "chan");
    assert!(session.input.engine.wubi_pinyin_continues(b'g'));
}

/// Backspace never goes through a reset, so the emptied composition itself has to end the tail; Cancel ends it too.
#[test]
fn an_emptied_or_cancelled_tail_gives_codes_back_to_the_wubi_table() {
    let fixture = Fixture::new(WUBI_TAIL_FIXTURE);
    let mut session = wubi_pinyin_tail(&fixture);
    session.command(Command::Backspace);
    session.command(Command::Backspace);
    assert!(session.snapshot().preedit.is_empty());
    type_text(&mut session, "wo");
    assert_eq!(
        schemes(&session).first(),
        Some(&("人".to_owned(), SchemeType::Wubi))
    );

    let mut session = wubi_pinyin_tail(&fixture);
    session.command(Command::Cancel);
    type_text(&mut session, "wo");
    assert_eq!(
        schemes(&session).first(),
        Some(&("人".to_owned(), SchemeType::Wubi))
    );
}

/// 五笔不走拼音的大写字面组字，入口后的拒绝字母沿用提交并透传。
#[test]
fn wubi_rejected_letter_after_shortcut_still_commits_and_returns_the_key() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| options.scheme = SchemeType::Wubi);
    assert!(session.character(b'U', true).handled);
    assert_eq!(session.snapshot().local_mode, LocalInputMode::Unicode);
    let result = session.character(b'i', false);
    assert!(!result.handled);
    assert_eq!(result.commit.as_deref(), Some("U"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    assert!(session.snapshot().editing_text.is_empty());
}

/// #9696：五笔编码只用小写字母，没有组字时的 Shift+字母不会和编码冲突。输入不经过拼音拼写的 U、T、Y、S 和 K、C 一样在五笔下进入；E、M、J 按拼音查，V 的数字和运算符要宿主按方案路由，这几个仍只在全拼、双拼下进入，大写字母交还宿主。
#[test]
fn wubi_opens_the_shift_letter_modes_that_spell_no_pinyin() {
    let fixture = Fixture::new(QUANPIN_FIXTURE).with_english(ENGLISH_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.local_modes.expression = true;
    });
    TestClock::install(&mut session);
    for (letter, mode) in [
        (b'U', LocalInputMode::Unicode),
        (b'T', LocalInputMode::DateTime),
        (b'Y', LocalInputMode::TemporaryEnglish),
        (b'S', LocalInputMode::Symbol),
    ] {
        assert!(
            session.character(letter, true).handled,
            "{}",
            letter as char
        );
        assert_eq!(session.snapshot().local_mode, mode, "{}", letter as char);
        assert!(session.command(Command::Cancel).handled);
        assert_eq!(session.snapshot().local_mode, LocalInputMode::None);
    }

    // 报告里的两个例子：Shift+Y 后打 superuser 上屏原文，Shift+T 后打 date 上屏日期，都不进五笔组字。
    assert!(session.character(b'Y', true).handled);
    type_text(&mut session, "superuser");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.scheme, SchemeType::Wubi);
    assert_eq!(snapshot.preedit, "Ysuperuser");
    assert_eq!(session.select(0).commit.as_deref(), Some("superuser"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    assert!(session.character(b'T', true).handled);
    type_text(&mut session, "date");
    assert_eq!(session.snapshot().preedit, "Tdate");
    assert!(
        words(&session).contains(&"2026-08-09".to_owned()),
        "{:?}",
        words(&session)
    );
    assert_eq!(session.select(0).commit.as_deref(), Some("2026年8月9日"));
    assert_eq!(session.snapshot().local_mode, LocalInputMode::None);

    for letter in *b"EMJV" {
        assert!(
            !session.character(letter, true).handled,
            "{}",
            letter as char
        );
        assert_eq!(session.input.local_mode, LocalInputMode::None);
        assert!(!session.input.has_composition());
    }
}

#[test]
fn chaizi_opens_on_shift_c_in_pinyin_and_wubi_only() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    // 拆字默认关：Shift+C 留在普通拼音组字中，不进入拆字模式。
    let mut session = fixture.session();
    assert!(session.character(b'C', true).handled);
    assert_eq!(session.snapshot().preedit, "C");
    assert_eq!(session.input.local_mode, LocalInputMode::None);
    assert!(!crate::types::LocalModeOptions::default().chaizi);

    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin, SchemeType::Wubi] {
        let mut session = chaizi_session(&fixture, |options| options.scheme = scheme);
        assert!(session.character(b'C', true).handled, "{scheme:?}");
        assert_eq!(
            session.input.local_mode,
            LocalInputMode::Chaizi,
            "{scheme:?}"
        );
        let snapshot = session.snapshot();
        assert_eq!(snapshot.preedit, "C");
        // 只有原样兜底行。
        assert_eq!(
            chaizi_rows(&session),
            [("C".to_owned(), CandidateSource::Fallback)]
        );
        // 只剩 `C` 时退格退出模式。
        assert!(session.command(Command::Backspace).handled);
        assert_eq!(session.input.local_mode, LocalInputMode::None);
    }
    for scheme in [SchemeType::JapaneseRomaji, SchemeType::Korean] {
        let mut session = chaizi_session(&fixture, |options| options.scheme = scheme);
        session.character(b'C', true);
        assert_ne!(
            session.input.local_mode,
            LocalInputMode::Chaizi,
            "{scheme:?}"
        );
    }
    // 没有 Shift 的 `C`（大写锁定、宿主当字符送来）不进模式。
    let mut session = chaizi_session(&fixture, |_| {});
    session.character(b'C', false);
    assert_ne!(session.input.local_mode, LocalInputMode::Chaizi);
}

/// 五笔四码唯一时，同编码的快捷短语追加在后面也不妨碍自动上屏，提交的仍是五笔那一行。
#[test]
fn a_quick_phrase_with_the_same_key_keeps_the_wubi_unique_four_code() {
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('addr','莽原',100);\
CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('addr','示例路1号',10);",
    );
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = false;
        options.quick_phrase_candidates = true;
    });
    type_text(&mut session, "addr");
    assert_eq!(
        words(&session),
        vec!["莽原".to_owned(), "示例路1号".to_owned()]
    );
    assert!(session.snapshot().wubi_unique_four_code);
}

/// 只允许五笔的会话（五笔版）：混拼照样从全拼 provider 拿到拼音行，和全部方案都允许时的列表一模一样。
#[test]
fn a_wubi_only_session_still_mixes_quanpin_rows() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let wubi_only = |options: &mut SessionOptions| {
        options.scheme = SchemeType::Wubi;
        options.enabled_schemes = SchemeSet::of(&[SchemeType::Wubi]);
        options.wubi.mixed_pinyin = true;
    };
    let mut narrowed = fixture.session_with(wubi_only);
    let mut full = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut narrowed, "gege");
    type_text(&mut full, "gege");
    let schemes = |session: &Session| -> Vec<(String, SchemeType)> {
        session
            .snapshot()
            .candidates
            .into_iter()
            .map(|item| (item.word.into_string(), item.scheme))
            .collect()
    };
    let narrowed_rows = schemes(&narrowed);
    assert_eq!(
        narrowed_rows.first(),
        Some(&("工".to_owned(), SchemeType::Wubi))
    );
    assert!(narrowed_rows.contains(&("哥哥".to_owned(), SchemeType::Quanpin)));
    assert_eq!(narrowed_rows, schemes(&full));

    // 只有拼音行的编码走拼音回退。
    narrowed.command(Command::Cancel);
    type_text(&mut narrowed, "gg");
    let snapshot = narrowed.snapshot();
    assert!(snapshot.answered_by_pinyin_fallback, "{snapshot:?}");
    assert_eq!(snapshot.candidates[0].word, "哥哥");
}

/// 集合外的方案切不过去，会话留在原方案，组合原样保留；也不能以集合外的方案建会话。
#[test]
fn a_wubi_only_session_refuses_schemes_outside_its_set() {
    let fixture = Fixture::new(WUBI_ROUTING_FIXTURE);
    let enabled = SchemeSet::of(&[SchemeType::Wubi]);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.enabled_schemes = enabled;
    });
    type_text(&mut session, "ge");
    let before = session.snapshot();
    for scheme in [
        SchemeType::Quanpin,
        SchemeType::Shuangpin,
        SchemeType::JapaneseRomaji,
        SchemeType::Korean,
        SchemeType::Cantonese,
        SchemeType::Zhuyin,
        SchemeType::Vietnamese,
    ] {
        let error = session.switch_scheme(scheme).unwrap_err();
        assert_eq!(
            error.to_string(),
            crate::diagnostics::INPUT_SCHEME_NOT_ENABLED,
            "{scheme:?}"
        );
        assert_eq!(session.snapshot(), before, "{scheme:?}");
    }
    session.switch_scheme(SchemeType::Wubi).unwrap();
    assert_eq!(session.snapshot().scheme, SchemeType::Wubi);

    let mut options = fixture.options();
    options.scheme = SchemeType::Quanpin;
    options.enabled_schemes = enabled;
    let error = Session::new(options).err().expect("quanpin is not enabled");
    assert_eq!(
        error.to_string(),
        crate::diagnostics::INPUT_SCHEME_NOT_ENABLED
    );
}

#[test]
fn wubi_refresh_reuses_request_strings() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "aaaa");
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
fn url_www_dot_opens_url_mode_in_wubi() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "www");
    assert_eq!(words(&session), ["众", "www."]);
    assert_eq!(session.snapshot().spelling_symbols, ".@");

    let dot = session.punctuation(b'.');
    assert!(dot.handled && dot.commit.is_none(), "{dot:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "www.");
    assert_eq!(snapshot.editing_text, "www.");
    assert_eq!(
        snapshot.spelling_symbols,
        crate::local::url::SPELLING_SYMBOLS
    );
    assert_eq!(snapshot.candidate_sources, [CandidateSource::Fallback]);

    type_url(&mut session, "google.com");
    assert_eq!(words(&session), ["www.google.com"]);
    let committed = session.select(0);
    assert_eq!(committed.commit.as_deref(), Some("www.google.com"));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert!(snapshot.preedit.is_empty());
}

#[test]
fn url_wubi_https_opens_on_the_fifth_letter() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "http");
    assert_eq!(session.snapshot().spelling_symbols, ":@");
    // 五笔码长上限是 4，别的第 5 个字母照旧被拒。
    assert!(!session.character(b't', false).handled);
    assert_eq!(session.snapshot().preedit, "http");

    let s = session.character(b's', false);
    assert!(s.handled && s.commit.is_none(), "{s:?}");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "https");
    type_url(&mut session, "://x.com");
    assert_eq!(session.snapshot().preedit, "https://x.com");
}

#[test]
fn url_wubi_backspace_never_clips_the_letters_and_undoes_the_s() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "http");
    assert!(session.character(b's', false).handled);
    type_url(&mut session, ":");
    // 删掉 `:` 剩 5 个字母，五笔码长装不下，留在网址模式，`s` 不能丢。
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "https");
    assert_eq!(words(&session), ["https"]);
    type_url(&mut session, ":");
    assert_eq!(session.snapshot().preedit, "https:");
    assert!(session.command(Command::Backspace).handled);

    // 删掉进入网址模式的那个 `s`，退回五笔组字 `http`。
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "http");
    assert_eq!(snapshot.spelling_symbols, ":@");
}

/// 五笔开混拼时码长不再限 4，`http` 加 `s` 仍直接进入网址模式；`https:` 删掉 `:` 能退回组字 `https`。
#[test]
fn url_wubi_mixed_pinyin_reverts_https_colon_to_the_composition() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = true;
    });
    type_text(&mut session, "http");
    assert!(session.character(b's', false).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::Url);
    assert_eq!(snapshot.preedit, "https");
    type_url(&mut session, ":");
    assert!(session.command(Command::Backspace).handled);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.local_mode, LocalInputMode::None);
    assert_eq!(snapshot.preedit, "https");
    assert_eq!(snapshot.spelling_symbols, ":@");
}

#[test]
fn url_wubi_keeps_its_word_ahead_of_the_scheme_completion() {
    let fixture = Fixture::new(URL_WUBI_FIXTURE);
    let mut session = wubi_session(&fixture);
    type_text(&mut session, "www");
    assert_eq!(words(&session), ["众", "www."]);
    assert_eq!(session.select(0).commit.as_deref(), Some("众"));

    type_text(&mut session, "www");
    let picked = session.select(1);
    assert!(picked.handled && picked.commit.is_none(), "{picked:?}");
    assert_eq!(session.snapshot().preedit, "www.");
    type_url(&mut session, "baidu");
    assert_eq!(url_completions(&session)[0], "www.baidu.com");
    session.command(Command::Cancel);

    // 五笔四码 `http` 不给补全：runtime 的顶字会在下一个字母上选第一行。
    type_text(&mut session, "http");
    assert!(words(&session).is_empty());
}

/// 五笔不混排，符号开关开着时四码唯一候选照样自动上屏。
#[test]
fn the_wubi_unique_four_code_ignores_the_symbol_switch() {
    let fixture = Fixture::new(
        "CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO wubi86 VALUES('dayu','大鱼',100);",
    );
    let mut session = symbol_session(&fixture, |options| {
        options.scheme = SchemeType::Wubi;
        options.wubi.mixed_pinyin = false;
    });
    type_text(&mut session, "dayu");
    assert_eq!(words(&session), vec!["大鱼".to_owned()]);
    assert!(session.snapshot().wubi_unique_four_code);
}

#[test]
fn wubi_fourteen_key_expands_each_key_into_its_letters() {
    let fixture = Fixture::new(WUBI_GRID_FIXTURE);
    let mut session = wubi_grid_session(&fixture, |_| {});
    // 宿主送这一组的首字母；W 也归 QW 组。
    grid_type(&mut session, b"qw");
    assert!(session.grid_composing());
    let snapshot = session.snapshot();
    assert_eq!(
        words(&session)[..4],
        [
            "你".to_owned(),
            "多".to_owned(),
            "从".to_owned(),
            "欠".to_owned()
        ]
    );
    // 组码是每组的代表字母；预编辑和读音行显示首选的编码。
    assert_eq!(snapshot.editing_text, "qq");
    assert_eq!(snapshot.preedit, "wq");
    assert_eq!(snapshot.nine_key_reading, "wq");
    assert!(snapshot.nine_key_spellings.is_empty());
    assert_eq!(snapshot.scheme, SchemeType::Wubi);
    // 选词照常是五笔的选词。
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("你"));
    assert!(!session.grid_composing());
    assert!(session.snapshot().editing_text.is_empty());
}

#[test]
fn wubi_fourteen_key_keeps_hardware_letters_apart() {
    let fixture = Fixture::new(WUBI_GRID_FIXTURE);
    let mut session = wubi_grid_session(&fixture, |_| {});
    grid_type(&mut session, b"q");
    // 14 键组字中硬件键盘的字母不处理，组字不变。
    assert!(!session.character(b'w', false).handled);
    assert_eq!(session.snapshot().editing_text, "q");
    // 退格到空，硬件字母照常打 26 键的码，这时 14 键的键不处理。
    assert!(session.command(Command::Backspace).handled);
    assert!(!session.grid_composing());
    type_text(&mut session, "w");
    assert_eq!(words(&session).first().map(String::as_str), Some("人"));
    assert!(!session.grid_composing());
    assert!(!session.grid_key(b'q').handled);
    assert_eq!(session.snapshot().editing_text, "w");
    // 14 键组码没有可落脚的光标。
    session.command(Command::Cancel);
    grid_type(&mut session, b"qq");
    session.set_caret(Some(0));
    assert_eq!(session.snapshot().caret_position, 2);
}

#[test]
fn wubi_fourteen_key_stops_at_four_codes_and_ignores_mixed_pinyin() {
    let fixture = Fixture::new(WUBI_GRID_FIXTURE);
    let mut session = wubi_grid_session(&fixture, |options| {
        options.wubi.mixed_pinyin = true;
        options.wubi.z_wildcard = true;
    });
    // W Q I Y：QW QW UI TY，四码只有「你」「铄」两个字。
    grid_type(&mut session, b"wqiy");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "qqut");
    assert!(snapshot
        .candidates
        .iter()
        .all(|item| item.scheme == SchemeType::Wubi));
    assert!(!snapshot.answered_by_pinyin_fallback);
    assert!(!snapshot.wubi_unique_four_code);
    // 第五键由 runtime 顶字；引擎自己不收。
    assert!(!session.grid_key(b'q').handled);
    assert_eq!(session.snapshot().editing_text, "qqut");

    // ZX 键代表 x，四码唯一时报告给 runtime 自动上屏。
    session.command(Command::Cancel);
    grid_type(&mut session, b"zxzx");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.editing_text, "xxxx");
    assert_eq!(words(&session), ["纟"]);
    assert!(snapshot.wubi_unique_four_code);
}

#[test]
fn wubi_fourteen_key_needs_the_wubi_scheme_and_plain_input() {
    let fixture = Fixture::new(WUBI_GRID_FIXTURE);
    let mut session = wubi_grid_session(&fixture, |_| {});
    session.set_dedicated_english(true);
    assert!(!session.grid_key(b'q').handled);
    session.set_dedicated_english(false);
    // 没有 14 键网格时不处理。
    session.set_key_grid(None);
    assert!(!session.grid_key(b'q').handled);
    // 全拼 14 键照旧走九宫格会话。
    let mut quanpin = fixture.session();
    quanpin.set_key_grid(Some(KeyGrid::FourteenKey));
    assert!(quanpin.grid_key(b'n').handled);
    assert!(!quanpin.input.wubi_grid_composing());
}

/// 快捷短语按用户打出的字母对码；五笔 14 键的组码（`qq`）不是这样的字母，不拿它去对。26 键照旧。
#[test]
fn wubi_fourteen_key_codes_do_not_match_quick_phrases() {
    let fixture = Fixture::new(&format!(
        "{WUBI_GRID_FIXTURE}CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);\
INSERT INTO quick_parases VALUES('qq','腾讯',20);"
    ));
    let mut session = wubi_grid_session(&fixture, |options| {
        options.quick_phrase_candidates = true;
    });
    grid_type(&mut session, b"qq");
    assert!(!words(&session).contains(&"腾讯".to_owned()));
    session.command(Command::Cancel);
    type_text(&mut session, "qq");
    assert!(words(&session).contains(&"腾讯".to_owned()));
}
