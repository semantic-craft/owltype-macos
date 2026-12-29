use super::*;

#[test]
fn capital_literal_english_case_does_not_mistake_the_word_for_helpcode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE)
        .with_english("INSERT INTO english_words VALUES('hao','hao',100);");
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.english.mixed_candidates = true;
    });
    assert!(session.character(b'H', true).handled);
    type_text(&mut session, "AO");
    assert_eq!(words(&session)[0], "HAO");
    assert_eq!(session.select(0).commit.as_deref(), Some("HAO"));
}

/// 辅助码激活时大写的辅助码被转成小写拼进查英文的输入（`niC` 查的是 `nic`），光标前缀解码时选英文会扔掉光标后的输入：两种情况英文都不领先。
#[test]
fn helpcode_and_caret_prefix_keep_an_exact_english_word_behind_the_first_seat() {
    let fixture = Fixture::new(CARET_PREFIX_FIXTURE)
        .with_english("INSERT INTO english_words VALUES('nic','nic',100);");
    let mut session = fixture.session_with(|options| options.english.mixed_candidates = true);
    // 对照：`nic` 拆不开，英文领先。
    type_text(&mut session, "nic");
    assert_eq!(words(&session)[0], "nic", "{:?}", words(&session));
    session.command(Command::Cancel);

    type_text(&mut session, "ni");
    assert!(session.character(b'C', false).handled);
    assert!(session.input.has_active_helpcode());
    assert_ne!(words(&session)[0], "nic", "{:?}", words(&session));
    assert!(
        words(&session).contains(&"nic".to_owned()),
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);

    type_text(&mut session, "nicnihao");
    session.set_caret(Some(3));
    assert_eq!(session.prefix_end(), 3);
    assert!(session.input.prefix_active);
    assert_ne!(words(&session)[0], "nic", "{:?}", words(&session));
    assert!(
        words(&session).contains(&"nic".to_owned()),
        "{:?}",
        words(&session)
    );
}

#[test]
fn complete_shuangpin_and_ambiguous_direct_helpcodes_both_commit_the_whole_input() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_s VALUES('shu','s','书',100),('shu','s','叔',90),\
         ('shang','s','商',100),('su','s','苏',100);\
         CREATE TABLE tbl_3_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_s VALUES('shu''ru''he','srh','书如和',100);\
         CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_s VALUES('shu''shang','ss','叔商',10000),\
         ('su''shang','ss','苏商',10000);",
    );
    for (typed, fuzzy, direct) in [
        ("uuruhe", 0, "叔商"),
        ("suruhe", crate::types::fuzzy_rule::S_SH, "苏商"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
            options.fuzzy_pinyin.rules = fuzzy;
            options.shuangpin_helpcode_modes.direct_helpcode = true;
            options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
                [("叔", "ra"), ("苏", "ra"), ("商", "ea")]
                    .map(|(word, code)| (word.to_owned(), code.to_owned()))
                    .into_iter()
                    .collect(),
            )));
        });
        for expected in ["书如和", direct, "书如和"] {
            type_text(&mut session, typed);
            assert!(index_of(&session, "书如和") < index_of(&session, direct));
            let selected = index_of(&session, expected);
            assert_eq!(session.select(selected).commit.as_deref(), Some(expected));
            assert!(session.snapshot().preedit.is_empty(), "{typed}: {expected}");
        }
    }
}

#[test]
fn direct_shuangpin_helpcodes_commit_without_leaving_auxiliary_letters() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_s VALUES('shi','s','实',100);\
         CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_s VALUES('shi''jian','sj','实践',100);\
         CREATE TABLE tbl_1_j(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_j VALUES('jian','j','践',100);\
         CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_t VALUES('ta','t','他',100),('ta','t','她',90),('ta','t','它',80);\
         CREATE TABLE tbl_3_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_t VALUES('ta''ta''ta','ttt','他她它',100);",
    );
    for (typed, expected) in [
        ("uibjm", "实践"),
        ("uibTjm", "实践"),
        ("tartantab", "他她它"),
        ("tartantabA", "他她它"),
    ] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Ziranma;
            options.shuangpin_helpcode_modes.direct_helpcode = true;
            options.shuangpin_helpcode_modes.direct_helpcode_uppercase = true;
            options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
                [("实", "bt"), ("他", "ra"), ("她", "na"), ("它", "ba")]
                    .map(|(word, code)| (word.to_owned(), code.to_owned()))
                    .into_iter()
                    .collect(),
            )));
        });
        type_text(&mut session, typed);
        let index = index_of(&session, expected);
        assert_eq!(
            session.select(index).commit.as_deref(),
            Some(expected),
            "{typed}"
        );
        assert!(session.snapshot().preedit.is_empty(), "{typed}");
        if typed == "uibjm" {
            type_text(&mut session, typed);
            let prefix = index_of(&session, "实");
            assert_eq!(session.select(prefix).commit.as_deref(), Some("实"));
            assert_eq!(session.input.engine.request().raw_input, "jm");
            let tail = index_of(&session, "践");
            assert_eq!(session.select(tail).commit.as_deref(), Some("践"));
            assert!(session.snapshot().preedit.is_empty());
        }
    }
}

/// 末尾间接触发的另外两枚触发键：反引号（`trigger_backtick`）记成 `|`；大写触发
/// （`trigger_uppercase`）时大写字母自己开一段，第二码大小写都算。
#[test]
fn shuangpin_end_trigger_backtick_and_uppercase() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100),('ni''hao','nh','泥嚎',90),('ni''hao','nh','鸟蛤',80);",
    );
    let codes = || {
        Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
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
        )))
    };
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = end_trigger_modes(false, true, true);
    });
    // 反引号记成末尾段 `|`。
    type_text(&mut session, "nihc");
    assert!(session.character(b'`', false).handled);
    assert_eq!(session.snapshot().editing_text, "nihc|");
    type_text(&mut session, "xy");
    assert_eq!(session.input.engine.request().end_helpcodes, "xy");
    assert_eq!(words(&session), ["泥嚎"]);
    assert_eq!(
        session.select(0).commit.as_deref(),
        Some("泥嚎"),
        "选中即上屏，末尾段随整个词一起消耗"
    );
    assert!(session.snapshot().preedit.is_empty());
    // 大写触发：大写字母开段，第二码小写也算。
    type_text(&mut session, "nihcXy");
    assert_eq!(session.snapshot().editing_text, "nihcXy");
    assert_eq!(session.input.engine.request().end_helpcodes, "xy");
    assert_eq!(words(&session), ["泥嚎"]);
    // 大写触发关着时，大写字母走原路径，不产生末尾段。
    let mut off = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = end_trigger_modes(false, false, false);
    });
    type_text(&mut off, "nihcXy");
    assert!(off.input.engine.request().end_helpcodes.is_empty());
}

/// 句中间接（`mid_sentence` + 反引号键）：`` ` `` 把触发键记成 `` ` ``，段绑定它前面的音节，
/// 该位置的字按首码过滤，约束后面还能接着打。开关关着时 `` ` `` 不进组字。
#[test]
fn shuangpin_mid_sentence_backtick_constrains_its_syllable() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_3_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_l VALUES('lao''po''ma','lpm','老婆妈',100),('lao''po''ma','lpm','老破妈',90),('lao''po''ma','lpm','老排妈',80);\
         CREATE TABLE tbl_1_l(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_l VALUES('lao','l','老',100);\
         CREATE TABLE tbl_2_p(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_p VALUES('po''ma','pm','破妈',100),('po''ma','pm','婆妈',90);",
    );
    let codes = || {
        Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [
                ("老", "la"),
                ("婆", "pa"),
                ("破", "xq"),
                ("排", "pa"),
                ("妈", "ma"),
            ]
            .map(|(word, code)| (word.to_owned(), code.to_owned()))
            .into_iter()
            .collect(),
        )))
    };
    // 关着：`` ` `` 不进组字。
    let mut off = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = mid_modes(false);
    });
    type_text(&mut off, "lkpo");
    assert!(!off.character(b'`', false).handled);
    // 开着：`` ` `` 记段，`x` 约束 `po` 那个音节。
    let mut on = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = codes();
        options.shuangpin_helpcode_modes = mid_modes(true);
    });
    type_text(&mut on, "lkpo");
    assert!(on.character(b'`', false).handled);
    assert_eq!(on.snapshot().editing_text, "lkpo`");
    type_text(&mut on, "x");
    assert_eq!(
        on.input.engine.request().syllable_helpcodes,
        [crate::types::SyllableHelpcode {
            syllable: 1,
            first: b'x',
            second: 0,
        }]
    );
    type_text(&mut on, "ma");
    assert_eq!(on.snapshot().editing_text, "lkpo`xma");
    // `po` 位置的字按 x 过滤：`老破妈` 留下，`老婆妈`、`老排妈` 出列；
    // `老` 是单字前缀行，约束音节越出它的词长就不拦它。
    assert_eq!(words(&on), ["老破妈", "老"]);
    // 只选第一个音节，剩余的串连同段一起留下，约束重挂到新的第 0 音节上。
    let index = index_of(&on, "老");
    assert_eq!(on.select(index).commit.as_deref(), Some("老"));
    assert_eq!(on.snapshot().editing_text, "po`xma");
    assert_eq!(words(&on), ["破妈"]);
}

#[test]
fn shuangpin_backtick_two_code_block_preserves_semicolon_final() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_b(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_b VALUES('bing''bing','bb','冰冰',100);",
    );
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [("冰".to_owned(), "xx".to_owned())].into_iter().collect(),
        )));
        options.shuangpin_helpcode_modes = crate::types::ShuangpinHelpcodeModes {
            mid_sentence: true,
            mid_sentence_backtick: true,
            mid_sentence_uppercase: false,
            ..crate::types::ShuangpinHelpcodeModes::default()
        };
    });
    type_text(&mut session, "b;`xXb");
    assert!(session.character(b';', false).handled);
    assert_eq!(session.snapshot().editing_text, "b;`xXb;");
    assert_eq!(words(&session), ["冰冰"]);
}

/// 万象式直接的主开关（`direct_helpcode`）：出厂关。关着时 `uibj/` 的 `/` 与逐音节切分都
/// 不生效；开着 `/` 落进输入串结束一位或两位辅码，`uiaB` 要 `direct_helpcode_uppercase`。
#[test]
fn shuangpin_direct_helpcode_slash_and_uppercase_endings() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_s VALUES('shi','s','实',100),('shi','s','事',90),('shi','s','时',80);",
    );
    let codes = || {
        Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [("实", "bj"), ("事", "bp"), ("时", "sg")]
                .map(|(word, code)| (word.to_owned(), code.to_owned()))
                .into_iter()
                .collect(),
        )))
    };
    let session_with = |modes, jianpin_slash| {
        let codes = codes();
        fixture.session_with(move |options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Ziranma;
            options.helpcode_table = codes.clone();
            options.shuangpin_helpcode_modes = modes;
            options.local_modes.super_jianpin_slash = jianpin_slash;
        })
    };
    let session_with_modes = |modes| session_with(modes, true);
    // slash 关着：`/` 不是辅码结束键，不落进输入串。后置超级简拼也关着时它还是标点键。
    let mut off = session_with(direct_modes(false, true), false);
    type_text(&mut off, "uibj");
    assert!(!off.character(b'/', false).handled);
    // 出厂设置下组字末尾的 `/` 归后置超级简拼（#10860）：整段原文转成 J 模式，同样不当辅码结束键。
    let mut off = session_with_modes(direct_modes(false, true));
    type_text(&mut off, "uibj");
    assert!(off.character(b'/', false).handled);
    assert_eq!(off.snapshot().local_mode, LocalInputMode::SuperJianpin);
    assert_eq!(off.snapshot().editing_text, "Juibj");
    // slash 开着：`ui` + `bj` 两码 + `/` 定字。
    let mut on = session_with_modes(direct_modes(true, false));
    type_text(&mut on, "uibj");
    assert!(on.character(b'/', false).handled);
    assert_eq!(on.snapshot().editing_text, "uibj/");
    assert_eq!(words(&on), ["实"]);
    // 一位辅码 + `/` 结束：留下首码 b 的全部 shi 字。
    let mut one = session_with_modes(direct_modes(true, false));
    type_text(&mut one, "uib/");
    assert_eq!(words(&one), ["实", "事"]);
    // `uiaB`：第二码大写结束，要 `direct_helpcode_uppercase` 开。
    let mut upper = session_with_modes(direct_modes(false, true));
    type_text(&mut upper, "uibJ");
    assert_eq!(words(&upper), ["实"]);
    let mut upper_off = session_with_modes(direct_modes(false, false));
    type_text(&mut upper_off, "uibJ");
    // `J` 不再当第二码：`uibJ` 落到字面输入，不会只剩「实」一个。
    assert_ne!(words(&upper_off), ["实"]);
}

#[test]
fn standalone_direct_helpcode_works_without_end_direct_mode() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_h VALUES('hao','h','耗',100),('hao','h','好',90);\
         CREATE TABLE tbl_2_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_2_h VALUES('hao''ne','hn','好呢',10000);",
    );
    for enabled in [false, true] {
        let mut session = fixture.session_with(|options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Xiaohe;
            options.helpcode = true;
            options.shuangpin_helpcode_modes = direct_modes(false, false);
            options.shuangpin_helpcode_modes.direct_helpcode = enabled;
            options.helpcode_table = Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
                [
                    ("耗".to_owned(), "xj".to_owned()),
                    ("好".to_owned(), "nz".to_owned()),
                ]
                .into_iter()
                .collect(),
            )));
        });
        type_text(&mut session, "hcn");
        if enabled {
            assert_eq!(words(&session)[0], "好");
            assert_eq!(session.select(0).commit.as_deref(), Some("好"));
            assert!(session.snapshot().editing_text.is_empty());
        } else {
            assert_eq!(words(&session)[0], "好呢");
        }
    }
}

/// `direct_helpcode` 出厂关：万象式逐音节切分不生效，`tartantab` 不再解出三个
/// 各带一码的音节；开着时才回到万象式行为。
#[test]
fn shuangpin_direct_helpcode_master_switch_gates_path_parsing() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_t VALUES('ta','t','他',100),('ta','t','她',90),('ta','t','它',80);\
         CREATE TABLE tbl_3_t(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_3_t VALUES('ta''ta''ta','ttt','他她它',100);",
    );
    let codes = || {
        Some(Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            [("他", "ra"), ("她", "na"), ("它", "ba")]
                .map(|(word, code)| (word.to_owned(), code.to_owned()))
                .into_iter()
                .collect(),
        )))
    };
    let session_with_modes = |modes| {
        let codes = codes();
        fixture.session_with(move |options| {
            options.scheme = SchemeType::Shuangpin;
            options.shuangpin_profile = ShuangpinProfileKind::Ziranma;
            options.helpcode_table = codes.clone();
            options.shuangpin_helpcode_modes = modes;
        })
    };
    let mut off = session_with_modes(crate::types::ShuangpinHelpcodeModes {
        direct: false,
        ..crate::types::ShuangpinHelpcodeModes::default()
    });
    type_text(&mut off, "tartantab");
    assert!(!words(&off).iter().any(|word| word == "他她它"));
    let mut on = session_with_modes(direct_modes(false, false));
    type_text(&mut on, "tartantab");
    let index = index_of(&on, "他她它");
    assert_eq!(on.select(index).commit.as_deref(), Some("他她它"));
    assert!(on.snapshot().preedit.is_empty());
}

#[test]
fn shifted_letter_keeps_unfinished_quanpin_when_helpcode_is_off() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_m(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_m VALUES('ma','m','马',100);\
INSERT INTO tbl_1_m VALUES('mao','m','猫',100);",
    );
    let mut session = fixture.session_with(|options| options.helpcode = false);
    type_text(&mut session, "ma");
    assert!(words(&session).contains(&"马".to_owned()));

    let shifted = session.character(b'O', true);
    assert!(shifted.handled);
    assert!(shifted.commit.is_none());
    assert_eq!(session.snapshot().preedit, "maO");
    assert!(words(&session).contains(&"马O".to_owned()));
    assert!(!words(&session).contains(&"猫".to_owned()));
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("maO")
    );
}

#[test]
fn shifted_letter_keeps_unfinished_shuangpin_when_helpcode_is_off() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = false;
    });
    type_text(&mut session, "ma");

    let shifted = session.character(b'O', true);
    assert!(shifted.handled);
    assert!(shifted.commit.is_none());
    assert_eq!(session.snapshot().preedit, "maO");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("maO")
    );
}

#[test]
fn shifted_literal_closes_the_shuangpin_online_query_without_helpcode() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = false;
    });
    type_text(&mut session, "ni'h");

    assert!(session.character(b'C', true).handled);
    assert!(session.online_query().is_none());
}

#[test]
fn uppercase_helpcode_and_duplicate_apostrophe_gates() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni'");
    assert!(!session.character(b'\'', false).handled);
    session.command(Command::Cancel);
    type_text(&mut session, "ni");
    assert!(session.character(b'H', false).handled);
    session.command(Command::Cancel);

    let mut disabled = fixture.session_with(|options| options.helpcode = false);
    type_text(&mut disabled, "ni");
    assert!(disabled.character(b'H', false).handled);
    assert_eq!(disabled.snapshot().preedit, "niH");
}

/// Loading a helpcode table drops the cached pinyin answers, online rows included, as the reference's keymap setters did (quanpin/engine.h:37-41); the golden ri_session_a_resources records the same sequence.
#[test]
fn a_new_helpcode_table_drops_the_online_rows_of_an_earlier_composition() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session();
    type_text(&mut session, "ni");
    let query = session.online_query().expect("a quanpin query");
    assert!(session.apply_online_candidates(
        &query,
        &["本会话建议".to_owned()],
        CandidateSource::CloudSuggestion
    ));
    session.command(Command::Cancel);
    // Without a table change the series cache keeps the row for the same key.
    type_text(&mut session, "ni");
    assert!(words(&session).contains(&"本会话建议".to_owned()));
    session.command(Command::Cancel);
    assert!(session.set_helpcode_schema("lantian"));
    type_text(&mut session, "ni");
    let snapshot = session.snapshot();
    assert!(!snapshot.candidates.is_empty());
    assert!(
        snapshot
            .candidates
            .iter()
            .all(|item| !item.source.is_online()),
        "{:?}",
        words(&session)
    );
}

#[test]
fn chaizi_finds_a_character_by_its_components_and_annotates_its_reading() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |options| {
        options.frequency = FrequencyAdjustmentOptions {
            mode: FrequencyAdjustmentMode::Promote,
            trigger_count: 1,
            linear_step: 1,
        };
    });
    assert!(session.character(b'C', true).handled);
    type_text(&mut session, "huohuohuo");
    let snapshot = session.snapshot();
    assert_eq!(snapshot.preedit, "Chuohuohuo");
    assert_eq!(snapshot.candidates[0].word, "焱");
    assert_eq!(snapshot.candidates[0].source, CandidateSource::Generated);
    assert_eq!(snapshot.candidate_annotations[0], "yàn");
    // 选中后上屏这个字、退出模式，不写任何词库。
    let result = session.select(0);
    assert_eq!(result.commit.as_deref(), Some("焱"));
    assert_eq!(session.input.local_mode, LocalInputMode::None);
    assert_eq!(
        count(
            &fixture.journal(),
            "SELECT COUNT(*) FROM user_dictionary_operations"
        ),
        0
    );

    // 回车上屏原文，入口字母一起。
    session.character(b'C', true);
    type_text(&mut session, "nvzi");
    assert_eq!(words(&session)[0], "好");
    assert_eq!(
        session.command(Command::CommitRaw).commit.as_deref(),
        Some("Cnvzi")
    );
}

#[test]
fn chaizi_takes_an_apostrophe_only_between_components() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = chaizi_session(&fixture, |_| {});
    session.character(b'C', true);
    // 紧跟 `C` 的 `'` 不收，也不当分隔符。
    assert!(!session.input.takes_local_separator());
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("C"));
    assert!(session.snapshot().preedit.is_empty());
    session.character(b'C', true);
    // 宿主当字符送来。
    type_text(&mut session, "huo'");
    // 连续的 `'` 不收，提交现有原文并退出；重新进入后继续验证合法分隔符。
    let rejected = session.character(b'\'', false);
    assert!(!rejected.handled);
    assert_eq!(rejected.commit.as_deref(), Some("Chuo'"));
    assert!(session.snapshot().preedit.is_empty());
    session.character(b'C', true);
    type_text(&mut session, "huo'huo");
    // 宿主当标点送来：先问 `takes_local_separator`，同样当分隔符。
    assert!(session.input.takes_local_separator());
    assert!(session.punctuation(b'\'').handled);
    type_text(&mut session, "huo");
    assert_eq!(session.snapshot().preedit, "Chuo'huo'huo");
    assert_eq!(words(&session)[0], "焱");
    // `'` 切在部件中间时没有命中，只剩原样行。
    session.command(Command::Cancel);
    session.character(b'C', true);
    type_text(&mut session, "hu'ohuohuo");
    assert_eq!(
        chaizi_rows(&session),
        [("Chu'ohuohuo".to_owned(), CandidateSource::Fallback)]
    );
}

#[test]
fn shuangpin_double_helpcode_refresh_reuses_request_strings() {
    let fixture = Fixture::new(QUANPIN_FIXTURE);
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.helpcode = true;
    });
    type_text(&mut session, "nihcAB");
    let request = session.input.engine.request();
    assert_eq!(request.raw_segmentation, "ni'hc'AB");
    assert_eq!(request.normalized_segmentation, "ni'hao'AB");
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
    assert_eq!(request.raw_segmentation, "ni'hc'AB");
    assert_eq!(request.normalized_segmentation, "ni'hao'AB");
    assert_eq!(request.segmentation, "ni'hao'AB");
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

/// 宿主给的辅助码表替换 schema 对应的表，也可以在会话中途换掉。
#[test]
fn a_host_helpcode_table_replaces_the_schema_table() {
    let fixture = isolation_root("你", "甲");
    let table = |pairs: &[(&str, &str)]| {
        std::sync::Arc::new(crate::helpcode::HelpcodeKeymap::from_codes(
            pairs
                .iter()
                .map(|(character, code)| ((*character).to_owned(), (*code).to_owned()))
                .collect(),
        ))
    };
    // schema 的表里 你=aa、拟=cc，所以 niC 把「拟」排到前面。
    let mut plain = fixture.session();
    type_text(&mut plain, "niC");
    assert_eq!(words(&plain), ["拟", "你"]);

    let mut session = fixture.session_with(|options| {
        options.helpcode_table = Some(table(&[("你", "cc"), ("拟", "aa")]));
    });
    type_text(&mut session, "niC");
    assert_eq!(words(&session), ["你", "拟"]);
    session.command(Command::Cancel);

    session.set_helpcode_table(table(&[("你", "aa"), ("拟", "cc")]));
    type_text(&mut session, "niC");
    assert_eq!(words(&session), ["拟", "你"]);
}

#[test]
fn symbols_stay_out_of_helpcode_caret_prefix_and_dedicated_english() {
    let fixture = Fixture::new(SYMBOL_FIXTURE);
    let mut session = symbol_session(&fixture, |_| {});
    // 对照：pai 出 π。
    type_text(&mut session, "pai");
    assert!(
        symbol_index(&session, "π").is_some(),
        "{:?}",
        words(&session)
    );
    session.command(Command::Cancel);
    // 大写的 I 是辅助码，转成小写正好是 pai，但输入里混着辅助码字母。
    type_text(&mut session, "pa");
    assert!(session.character(b'I', false).handled);
    assert!(session.input.has_active_helpcode());
    assert_eq!(symbol_index(&session, "π"), None, "{:?}", words(&session));
    session.command(Command::Cancel);

    type_text(&mut session, "zhengfudayu");
    session.set_caret(Some(7));
    assert!(session.input.prefix_active);
    assert_eq!(symbol_index(&session, "±"), None, "{:?}", words(&session));
    session.command(Command::Cancel);

    session.set_dedicated_english(true);
    type_text(&mut session, "zhengfu");
    assert_eq!(symbol_index(&session, "±"), None, "{:?}", words(&session));
}

#[test]
fn custom_helpcode_trigger_filters_both_pinyin_schemes_like_shift() {
    let fixture = isolation_root("你", "甲");
    std::fs::write(
        fixture.path().join("helpcodes/helpcode.txt"),
        "你=rx\n拟=fr\n",
    )
    .unwrap();
    for (scheme, profile) in [
        (SchemeType::Quanpin, ShuangpinProfileKind::Xiaohe),
        (SchemeType::Shuangpin, ShuangpinProfileKind::Xiaohe),
        (SchemeType::Shuangpin, ShuangpinProfileKind::Ziranma),
        (SchemeType::Shuangpin, ShuangpinProfileKind::Shoudao),
        (SchemeType::Shuangpin, ShuangpinProfileKind::Microsoft),
        (SchemeType::Shuangpin, ShuangpinProfileKind::SmartAbc),
    ] {
        for trigger in b";/\\`=" {
            let mut custom = fixture.session_with(|options| {
                options.scheme = scheme;
                options.shuangpin_profile = profile;
                options.helpcode_trigger_key = Some(*trigger);
            });
            let mut shifted = fixture.session_with(|options| {
                options.scheme = scheme;
                options.shuangpin_profile = profile;
            });
            type_text(&mut custom, "ni");
            type_text(&mut shifted, "ni");
            assert!(custom
                .snapshot()
                .spelling_symbols
                .contains(*trigger as char));
            assert!(custom.character(*trigger, false).handled);
            assert_eq!(custom.snapshot().editing_text, "ni");
            for (lower, upper) in [(b'f', b'F'), (b'r', b'R')] {
                assert!(custom.character(lower, false).handled);
                if scheme == SchemeType::Shuangpin && lower == b'r' {
                    // 双拼的顺序双码是小写首码加大写次码。
                    shifted.command(Command::Backspace);
                    shifted.character(b'f', false);
                }
                assert!(shifted.character(upper, true).handled);
                assert_eq!(
                    custom.snapshot().editing_text,
                    shifted.snapshot().editing_text
                );
                assert_eq!(words(&custom), words(&shifted));
                assert_eq!(words(&custom)[0], "拟");
            }
            assert!(!words(&custom).contains(&"你".to_owned()));
            assert_eq!(custom.select(0).commit.as_deref(), Some("拟"));
            type_text(&mut custom, "ni");
            assert_eq!(custom.snapshot().editing_text, "ni");
            // 尚未输入码时选词也必须结束前导状态。
            assert!(custom.character(*trigger, false).handled);
            assert_eq!(
                custom.select(index_of(&custom, "你")).commit.as_deref(),
                Some("你")
            );
        }
    }
}

#[test]
fn custom_helpcode_trigger_backspace_and_exit_boundaries() {
    let fixture = isolation_root("你", "甲");
    std::fs::write(
        fixture.path().join("helpcodes/helpcode.txt"),
        "你=rx\n拟=fr\n",
    )
    .unwrap();
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.helpcode_trigger_key = Some(b';');
        });
        type_text(&mut session, "ni;");
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "ni");
        assert!(session.input.helpcode_entry.is_none());
        type_text(&mut session, ";fr");
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "niF");
        assert_eq!(words(&session)[0], "拟");
        session.character(b'r', false);
        assert_eq!(words(&session)[0], "拟");
        assert_eq!(
            session.snapshot().editing_text,
            if scheme == SchemeType::Shuangpin {
                "nifR"
            } else {
                "niFR"
            }
        );
        session.command(Command::Backspace);
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "ni");
        assert!(session.input.helpcode_entry.is_some());
        session.command(Command::Backspace);
        session.command(Command::Backspace);
        assert_eq!(session.snapshot().editing_text, "n");
        session.command(Command::Cancel);
        for command in [
            Command::MoveLeft,
            Command::MoveHome,
            Command::CommitRaw,
            Command::Cancel,
        ] {
            type_text(&mut session, "ni;");
            session.command(command);
            assert!(session.input.helpcode_entry.is_none(), "{command:?}");
            session.command(Command::Cancel);
        }
        type_text(&mut session, "ni;");
        session.set_caret(None);
        session.character(b'c', false);
        assert_eq!(session.snapshot().editing_text, "nic");
        session.command(Command::Cancel);
        type_text(&mut session, "ni;");
        session.reset_context();
        session.character(b'c', false);
        assert_eq!(session.snapshot().editing_text, "nic");
        session.command(Command::Cancel);
        type_text(&mut session, "ni;");
        session.set_helpcode_enabled(false);
        assert!(session.input.helpcode_entry.is_none());
        assert!(!session.snapshot().spelling_symbols.contains(';'));
        session.character(b'c', false);
        assert_eq!(session.snapshot().editing_text, "nic");
    }
}

#[test]
fn custom_helpcode_trigger_preserves_microsoft_final_and_other_input_modes() {
    let fixture = isolation_root("你", "甲");
    let mut session = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.local_modes.command = true;
        options.helpcode_trigger_key = Some(b';');
    });
    type_text(&mut session, "n;");
    assert_eq!(session.snapshot().editing_text, "n;");
    assert!(session.input.helpcode_entry.is_none());
    session.character(b';', false);
    assert!(session.input.helpcode_entry.is_some());
    session.command(Command::Cancel);
    type_text(&mut session, "ni'n;");
    assert!(session.input.helpcode_entry.is_none());
    session.command(Command::Cancel);
    session.switch_scheme(SchemeType::Quanpin).unwrap();
    assert!(!session.character(b';', false).handled);
    type_text(&mut session, "ni");
    assert!(session.snapshot().spelling_symbols.contains('@'));
    session.command(Command::MoveLeft);
    assert!(!session.snapshot().spelling_symbols.contains(';'));
    session.command(Command::Cancel);
    type_text(&mut session, "ni;");
    session.switch_scheme(SchemeType::Shuangpin).unwrap();
    type_text(&mut session, "ni");
    assert_eq!(session.snapshot().editing_text, "ni");
    session.command(Command::Cancel);
    session.set_dedicated_english(true);
    type_text(&mut session, "ni;");
    assert_eq!(session.snapshot().editing_text, "ni");
    assert!(session.input.helpcode_entry.is_none());
    session.set_dedicated_english(false);
    type_text(&mut session, "/");
    session.character(b';', false);
    assert!(session.input.helpcode_entry.is_none());
}

// #10731：前导键按下后组字区要看得见它。只改显示：`editing_text`、回放用的 `snapshot().preedit` 和辅助码语义都不变；前导键在还能接收辅助码时（0 或 1 位）显示，两位码齐了就不再插入。
#[test]
fn custom_helpcode_trigger_is_visible_while_it_waits_for_codes() {
    let fixture = isolation_root("你", "甲");
    std::fs::write(
        fixture.path().join("helpcodes/helpcode.txt"),
        "你=rx\n拟=fr\n",
    )
    .unwrap();
    let at = |key: char, position: usize| Some(HelpcodeTrigger { key, position });
    // (方案, 双拼方案, 显示原始按键, 原始按键分隔, 一位码时的显示, 两位码时的显示)
    for (scheme, profile, uses_raw, separated, one_code, two_codes) in [
        (
            SchemeType::Quanpin,
            ShuangpinProfileKind::Xiaohe,
            true,
            false,
            "ni';F",
            "ni'FR",
        ),
        (
            SchemeType::Shuangpin,
            ShuangpinProfileKind::Xiaohe,
            true,
            false,
            "ni;F",
            "nifR",
        ),
        (
            SchemeType::Shuangpin,
            ShuangpinProfileKind::Xiaohe,
            true,
            true,
            "ni';F",
            "ni'fR",
        ),
        (
            SchemeType::Shuangpin,
            ShuangpinProfileKind::Xiaohe,
            false,
            false,
            "ni';f",
            "ni'fR",
        ),
        (
            SchemeType::Shuangpin,
            ShuangpinProfileKind::Microsoft,
            true,
            false,
            "ni;F",
            "nifR",
        ),
        (
            SchemeType::Shuangpin,
            ShuangpinProfileKind::Microsoft,
            false,
            false,
            "ni';f",
            "ni'fR",
        ),
    ] {
        let label = format!("{scheme:?} {profile:?} raw={uses_raw} separated={separated}");
        let mut session = fixture.session_with(|options| {
            options.scheme = scheme;
            options.shuangpin_profile = profile;
            options.shuangpin_preedit_uses_raw = uses_raw;
            options.shuangpin_preedit_separated = separated;
            options.helpcode_trigger_key = Some(b';');
        });
        type_text(&mut session, "ni");
        assert_eq!(session.display_snapshot().helpcode_trigger, None, "{label}");
        assert!(session.character(b';', false).handled);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, "ni;", "{label}");
        assert_eq!(shown.editing_text, "ni", "{label}");
        assert_eq!(shown.caret_position, 2, "{label}");
        assert_eq!(shown.helpcode_trigger, at(';', 2), "{label}");
        // 回放比对的快照仍是原文。
        assert!(!session.snapshot().preedit.contains(';'), "{label}");

        session.character(b'f', false);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, one_code, "{label}");
        assert_eq!(shown.editing_text, "niF", "{label}");
        assert_eq!(shown.helpcode_trigger, at(';', 2), "{label}");
        assert_eq!(words(&session)[0], "拟", "{label}");

        session.character(b'r', false);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, two_codes, "{label}");
        assert_eq!(shown.helpcode_trigger, None, "{label}");
        assert_eq!(words(&session)[0], "拟", "{label}");

        // 退回一位码时前导键重新出现，再退到前导键本身，最后一次退格把它删掉。
        session.command(Command::Backspace);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, one_code, "{label}");
        assert_eq!(shown.helpcode_trigger, at(';', 2), "{label}");
        session.command(Command::Backspace);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, "ni;", "{label}");
        assert_eq!(shown.helpcode_trigger, at(';', 2), "{label}");
        session.command(Command::Backspace);
        let shown = session.display_snapshot();
        assert_eq!(shown.preedit, "ni", "{label}");
        assert_eq!(shown.editing_text, "ni", "{label}");
        assert_eq!(shown.helpcode_trigger, None, "{label}");

        // 两位码之后的下一个字母开始新的拼音，前导状态结束。
        type_text(&mut session, ";frh");
        assert_eq!(session.display_snapshot().helpcode_trigger, None, "{label}");
        assert!(!session.display_snapshot().preedit.contains(';'), "{label}");
        session.command(Command::Cancel);
    }

    // 微软双拼半音节后的分号仍是韵母，不当前导键显示。
    let mut microsoft = fixture.session_with(|options| {
        options.scheme = SchemeType::Shuangpin;
        options.shuangpin_profile = ShuangpinProfileKind::Microsoft;
        options.helpcode_trigger_key = Some(b';');
    });
    type_text(&mut microsoft, "n;");
    let shown = microsoft.display_snapshot();
    assert_eq!(shown.editing_text, "n;");
    assert_eq!(shown.helpcode_trigger, None);

    // 用户自己打的隔音符留着，前导键接在它后面；别的前导键原样显示。
    let mut quanpin = fixture.session_with(|options| {
        options.helpcode_trigger_key = Some(b'/');
    });
    type_text(&mut quanpin, "ni'/");
    let shown = quanpin.display_snapshot();
    assert_eq!(shown.editing_text, "ni'");
    assert_eq!(shown.preedit, "ni'/");
    assert_eq!(shown.helpcode_trigger, at('/', 3));
    quanpin.character(b'f', false);
    let shown = quanpin.display_snapshot();
    assert_eq!(shown.preedit, "ni'/F");
    assert_eq!(shown.helpcode_trigger, at('/', 3));
}
