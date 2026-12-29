use super::*;

#[test]
fn strict_single_helpcode_filters_direct_triggered_and_fuzzy_rows() {
    let fixture = Fixture::new(HELPCODE_FILTER);
    let codes = helpcode_filter_keymap();
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for (input, expected) in [
        ("nihcc", vec!["拟好"]),
        ("nihca", vec!["你好"]),
        ("nihcE", vec!["拟好", "你好"]),
        ("nihcA", vec!["你好"]),
    ] {
        let mut typed = request(input, true);
        let loose = engine.query(&typed, Some(&codes));
        assert!(words(&loose).contains(&"GitHub"));
        typed.strict_quanpin_helpcode = true;
        assert_eq!(words(&engine.query(&typed, Some(&codes))), expected);
        typed.strict_quanpin_helpcode = false;
        assert_eq!(words(&engine.query(&typed, Some(&codes))), words(&loose));
    }
    let mut triggered = request("nihc", true);
    triggered.end_helpcodes = "c".into();
    triggered.strict_quanpin_helpcode = true;
    assert_eq!(words(&engine.query(&triggered, Some(&codes))), ["拟好"]);
    triggered.shuangpin_helpcode_modes.mid_sentence = true;
    triggered.syllable_helpcodes = vec![crate::types::SyllableHelpcode {
        syllable: 0,
        first: b'a',
        second: 0,
    }];
    assert!(engine.query(&triggered, Some(&codes)).is_empty());

    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_n VALUES('nen','n','嫩',100);\
         CREATE TABLE tbl_1_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
         INSERT INTO tbl_1_r VALUES('ren','r','人',10000);",
    );
    let codes = keymap(&[("嫩", "ab"), ("人", "cd")]);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut fuzzy = request("lfa", true);
    fuzzy.fuzzy_pinyin.rules = fuzzy_rule::N_L | fuzzy_rule::R_L;
    fuzzy.strict_quanpin_helpcode = true;
    assert_eq!(words(&engine.query(&fuzzy, Some(&codes))), ["嫩"]);
}

#[test]
fn invalid_flat_initial_pairs_still_accept_enabled_fuzzy_partners() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_s VALUES('shuang','s','双',1000);\
CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shuang''ren','sr','双人',10000),('shuang''shuang','ss','双双',9000);",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for input in ["slrf", "slsl", "sl'rf"] {
        let mut typed = request(input, false);
        let expected = if input == "slsl" { "双双" } else { "双人" };
        assert!(!words(&engine.query(&typed, None)).contains(&expected));
        typed.fuzzy_pinyin.rules = fuzzy_rule::S_SH;
        let rows = engine.query(&typed, None);
        let row = &rows[index_of(&rows, expected)];
        assert_eq!(row.pinyin.replace('\'', ""), input.replace('\'', ""));
        assert_eq!(
            row.canonical_pinyin,
            if input == "slsl" {
                "shuang'shuang"
            } else {
                "shuang'ren"
            }
        );
        assert!(row.fuzzy);
        typed.fuzzy_pinyin.rules = fuzzy_rule::Z_ZH;
        assert!(!words(&engine.query(&typed, None)).contains(&expected));
    }
    let mut separated = request("s'lrf", false);
    separated.fuzzy_pinyin.rules = fuzzy_rule::S_SH;
    assert!(!words(&engine.query(&separated, None)).contains(&"双人"));
}

#[test]
fn invalid_fuzzy_initials_use_each_profiles_keys_and_preserve_helpcodes() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_s(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_s VALUES('shuang''ren','sr','双人',10000),('shuang''ren','sr','双刃',9000);",
    );
    for kind in [
        ShuangpinProfileKind::Xiaohe,
        ShuangpinProfileKind::Ziranma,
        ShuangpinProfileKind::Shoudao,
        ShuangpinProfileKind::Microsoft,
        ShuangpinProfileKind::SmartAbc,
    ] {
        let mut input =
            super::super::utils::encode_pinyin("shuang'ren", profile(kind).unwrap()).unwrap();
        input.replace_range(..1, "s");
        let mut typed = request(&input, false);
        typed.fuzzy_pinyin.rules = fuzzy_rule::S_SH;
        let mut engine = fixture.engine(kind);
        let rows = engine.query(&typed, None);
        let row = &rows[index_of(&rows, "双人")];
        assert_eq!(row.pinyin.replace('\'', ""), input.replace('\'', ""));
        assert_eq!(row.canonical_pinyin, "shuang'ren");
        assert!(row.fuzzy);
    }

    let codes = keymap(&[("双", "ab"), ("人", "cd"), ("刃", "ef")]);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for (input, expected) in [("slrfc", "双人"), ("slrfe", "双刃")] {
        let mut typed = request(input, true);
        typed.fuzzy_pinyin.rules = fuzzy_rule::S_SH;
        let rows = engine.query(&typed, Some(&codes));
        let row = &rows[index_of(&rows, expected)];
        assert_eq!(row.pinyin.replace('\'', ""), input);
        assert_eq!(row.canonical_pinyin, "shuang'ren");
    }
}

#[test]
fn invalid_fuzzy_initial_paths_share_dictionary_weights_and_helpcode_priority() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_n VALUES('nen','n','嫩',100);\
CREATE TABLE tbl_1_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_1_r VALUES('ren','r','人',10000);",
    );
    let codes = keymap(&[("嫩", "ab"), ("人", "cd")]);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for (input, expected) in [
        ("lf", ["人", "嫩"]),
        ("lfa", ["嫩", "人"]),
        ("lfc", ["人", "嫩"]),
    ] {
        let mut typed = request(input, true);
        typed.fuzzy_pinyin.rules = fuzzy_rule::N_L | fuzzy_rule::R_L;
        for _ in 0..2 {
            let rows = engine.query(&typed, Some(&codes));
            assert_eq!(words(&rows), expected, "input={input}");
            assert!(rows.iter().all(|row| row.fuzzy));
            assert!(rows
                .iter()
                .all(|row| input.starts_with(&row.pinyin.replace('\'', ""))));
        }
    }

    let fixture = Fixture::new(
        "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_n VALUES('nen''hao','nh','嫩好',100);\
CREATE TABLE tbl_2_r(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
INSERT INTO tbl_2_r VALUES('ren''hao','rh','人好',10000);",
    );
    let codes = keymap(&[("嫩", "ab"), ("人", "cd"), ("好", "ae")]);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for (input, expected) in [("lfhc", ["人好", "嫩好"]), ("lfhca", ["嫩好", "人好"])] {
        let mut typed = request(input, true);
        typed.fuzzy_pinyin.rules = fuzzy_rule::N_L | fuzzy_rule::R_L;
        for _ in 0..2 {
            let rows = engine.query(&typed, Some(&codes));
            assert_eq!(words(&rows), expected, "input={input}");
            assert!(rows.iter().all(|row| row.pinyin.replace('\'', "") == input));
        }
    }
}

#[test]
fn fuzzy_rows_take_the_typed_keys() {
    let fixture = Fixture::new(
        "BEGIN;CREATE TABLE tbl_1_z(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_z VALUES('zi', 'z', '字', 50);INSERT INTO tbl_1_z VALUES('zhi', 'z', '之', 100);COMMIT;",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut typed = request("zi", false);
    assert_eq!(words(&engine.query(&typed, None)), ["字"]);
    typed.fuzzy_pinyin = FuzzyPinyinOptions {
        rules: fuzzy_rule::Z_ZH,
    };
    let fuzzy = engine.query(&typed, None);
    assert_eq!(words(&fuzzy), ["之", "字"]);
    assert_eq!(fuzzy[0].pinyin, "zi");
    assert!(fuzzy[0].fuzzy);
}

#[test]
fn fuzzy_rows_reserve_unique_results_before_appending() {
    let mut sql = String::from(
        "CREATE TABLE tbl_1_z(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_z VALUES('zi','z','精确',100);",
    );
    for index in 0..20 {
        sql.push_str(&format!(
            "INSERT INTO tbl_1_z VALUES('zhi','z','模糊{index:02}',{});",
            99 - index
        ));
    }
    let fixture = Fixture::new(&sql);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut typed = request("zi", false);
    typed.fuzzy_pinyin = FuzzyPinyinOptions {
        rules: fuzzy_rule::Z_ZH,
    };

    let fuzzy = engine.query(&typed, None);

    assert_eq!(fuzzy.len(), 21);
    assert_eq!(fuzzy.capacity(), fuzzy.len());
}

#[test]
fn empty_fuzzy_rows_keep_exact_order() {
    let fixture = Fixture::new(
        "BEGIN;CREATE TABLE tbl_1_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_n VALUES('ni', 'n', '你', 100);CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_2_n VALUES('ni''hao', 'nh', '你好', 200);COMMIT;",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut typed = request("nihc", false);
    let exact = engine.query(&typed, None);
    typed.fuzzy_pinyin = FuzzyPinyinOptions {
        rules: fuzzy_rule::Z_ZH,
    };

    let with_empty_fuzzy = engine.query(&typed, None);

    assert_eq!(words(&exact), ["你好", "你"]);
    assert_eq!(words(&with_empty_fuzzy), words(&exact));
    assert!(with_empty_fuzzy.iter().all(|item| !item.fuzzy));
}

/// 小鹤 guan 是 gr，r 按成邻键 f 就成了 gen（gf）。
#[test]
fn xiaohe_neighbour_key_typo_is_corrected() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let corrected = engine.query(&autocorrect_request("mwgfxi", true), None);
    assert_corrected(&corrected, "mwgfxi");
    assert_eq!(corrected[0].word, "没跟系");
}

/// 自然码 xi 的声母按成邻键 c 就成了 ci。
#[test]
fn ziranma_neighbour_key_typo_is_corrected() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Ziranma);
    let corrected = engine.query(&autocorrect_request("mzgrci", true), None);
    assert_corrected(&corrected, "mzgrci");
}

/// 手打的 `'` 在辅助码路径上同样关掉纠错：辅助码的基础部分按带 `'` 的原始输入准入和缓存，和不带 `'` 的同一串按键各有各的答案。
#[test]
fn a_manual_delimiter_disables_correction_with_a_helpcode() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let codes = keymap(&[("没", "mb"), ("美", "mc"), ("系", "xa")]);
    let with_helpcode = |typed: &str| QueryRequest {
        enable_shuangpin_helpcode: true,
        ..autocorrect_request(typed, true)
    };
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    // 同一个引擎来回查，任何一种答案都不能从缓存里顶替另一种。
    for _ in 0..2 {
        let undelimited = engine.query(&with_helpcode("mwgfxim"), Some(&codes));
        assert!(
            typo_row(&undelimited).is_some(),
            "{:?}",
            words(&undelimited)
        );
        let delimited = engine.query(&with_helpcode("mw'gfxim"), Some(&codes));
        assert!(typo_row(&delimited).is_none(), "{:?}", words(&delimited));
        assert!(typo_row(&engine.query(&autocorrect_request("mwgfxi", true), None)).is_some());
        assert!(typo_row(&engine.query(&autocorrect_request("mw'gfxi", true), None)).is_none());
    }
}

/// 模糊音关着时 `append_fuzzy` 不排序，辅助码的重排就是最后一道排序。自然码 `mzgrci` 的字面整句是没关词，纠错整句是没关系：大写单辅助码 `X` 按末字取系，只有纠错行匹配，会被排到最前；双辅助码 `mX`（首字取没、末字取系）滤掉了别的行，只剩纠错行。前者纠错行让到第二位，后者没有可让的位置，不给纠错行。
#[test]
fn a_helpcode_never_moves_the_typo_sentence_to_the_first_seat() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let codes = keymap(&[("没", "mb"), ("美", "mc"), ("关", "gd"), ("系", "xa")]);
    let with_helpcode = |typed: &str| QueryRequest {
        enable_shuangpin_helpcode: true,
        ..autocorrect_request(typed, true)
    };
    let mut engine = fixture.engine(ShuangpinProfileKind::Ziranma);
    // 同一个引擎来回查：命中辅助码缓存的答案同样要守住。
    for _ in 0..2 {
        let single = engine.query(&with_helpcode("mzgrciX"), Some(&codes));
        assert_eq!(index_of(&single, "没关系"), 1, "{:?}", words(&single));
        assert!(single[0].corrected_from.is_empty(), "{:?}", words(&single));

        let double = engine.query(&with_helpcode("mzgrcimX"), Some(&codes));
        assert!(double.is_empty(), "{:?}", words(&double));
    }
}

#[test]
fn short_touch_words_correct_one_and_two_syllables_without_changing_the_leader() {
    let fixture = Fixture::new(SHORT_TOUCH_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for (typed, position, target, reading) in
        [("gf", 1, "关", "guan"), ("mwgf", 3, "美观", "mei'guan")]
    {
        let flat = engine.query(&autocorrect_request(typed, true), None);
        assert!(!flat.is_empty());
        let leaning = short_touch_request(typed, &[(position, -5, -10)]);
        for _ in 0..2 {
            let rows = engine.query(&leaning, None);
            assert_eq!(rows[0], flat[0]);
            let at = rows
                .iter()
                .position(|row| row.word == target && !row.corrected_from.is_empty())
                .expect("短词纠错");
            assert!(at > 0 && at < 6, "{:?}", words(&rows));
            assert_eq!(rows[at].pinyin, typed);
            assert_eq!(rows[at].canonical_pinyin, reading);
            assert!(rows[at].touch_supported);
            assert!(!rows[at].confident_correction);
            assert_eq!(engine.query(&autocorrect_request(typed, true), None), flat);
        }
        let centered = engine.query(&short_touch_request(typed, &[]), None);
        assert!(centered.iter().all(|row| row.corrected_from.is_empty()));
    }
}

/// 断言多个短词纠错候选按罚分后的词频排列：这个顺序来自降序排序加逐个按序插入，本用例守住这条不变量。
#[test]
fn short_touch_words_keep_multiple_corrections_in_rank_order() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_g VALUES('gen','g','跟',1000),('guan','g','关',2000000),('gai','g','改',2000000000);",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let rows = engine.query(&short_touch_request("gf", &[(1, -5, -10)]), None);
    let corrected: Vec<&str> = rows
        .iter()
        .filter(|row| !row.corrected_from.is_empty())
        .map(|row| row.word.as_str())
        .collect();
    assert_eq!(corrected, ["改", "关"]);
}

#[test]
fn short_touch_words_require_the_switch_geometry_and_complete_touches() {
    let fixture = Fixture::new(SHORT_TOUCH_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let enabled = short_touch_request("gf", &[(1, -5, -10)]);
    let mut requests = Vec::new();
    let mut off = enabled.clone();
    off.enable_quanpin_autocorrect_neighbor = false;
    off.enable_quanpin_autocorrect_transposition = false;
    requests.push(off);
    let mut physical = enabled.clone();
    physical.key_touches.clear();
    requests.push(physical);
    let mut no_geometry = enabled.clone();
    no_geometry.key_geometry = None;
    requests.push(no_geometry);
    let mut partial = enabled.clone();
    partial.key_touches[0] = None;
    requests.push(partial);
    let mut helpcode = enabled.clone();
    helpcode.end_helpcodes = "a".into();
    requests.push(helpcode);
    let mut marked = enabled.clone();
    marked.raw_input_with_helpcode_marks = "g^f".into();
    requests.push(marked);
    for request in requests {
        let rows = engine.query(&request, None);
        assert!(
            rows.iter().all(|row| row.corrected_from.is_empty()),
            "{:?}",
            words(&rows)
        );
    }
    assert!(engine
        .query(&enabled, None)
        .iter()
        .any(|row| row.word == "关" && !row.corrected_from.is_empty()));
    let helpers_enabled = QueryRequest {
        enable_shuangpin_helpcode: true,
        ..enabled
    };
    assert!(
        engine
            .query(&helpers_enabled, None)
            .iter()
            .any(|row| row.word == "关" && !row.corrected_from.is_empty()),
        "启用辅助码本身不应关闭普通两键纠错"
    );
}

#[test]
fn invalid_short_touch_codes_can_replace_a_prefix_with_a_complete_correction() {
    let fixture = Fixture::new(SHORT_TOUCH_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    assert!(super::super::utils::cvt_single_sp_to_pinyin(
        "gq",
        profile(ShuangpinProfileKind::Xiaohe).unwrap()
    )
    .is_empty());
    let request = short_touch_request("gq", &[(1, 14, 0)]);
    let flat = engine.query(&autocorrect_request("gq", true), None);
    let rows = engine.query(&request, None);
    assert_eq!(rows[0], flat[0]);
    let correction = rows
        .iter()
        .find(|row| row.word == "给" && !row.corrected_from.is_empty())
        .expect("非法两键的邻键纠错");
    assert_eq!(correction.pinyin, "gq");
    assert_eq!(correction.canonical_pinyin, "gei");
    assert_eq!(rows.iter().filter(|row| row.word == "给").count(), 1);
    let pairs = super::super::typo_edges::touch_correction_pairs(
        profile(ShuangpinProfileKind::Xiaohe).unwrap(),
        "gq",
        &request.key_touches,
        request.key_geometry.as_deref().unwrap(),
        &request.touch_tuning,
        super::super::typo_edges::LearnedTypos::default(),
        "gei",
        crate::types::autocorrect_type::NEIGHBOR,
    )
    .unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].typed, *b"gq");
    assert_eq!(pairs[0].intended, *b"gw");
}

#[test]
fn short_touch_words_use_the_microsoft_semicolon_geometry() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_y VALUES('ya','y','丫',2000000),('ying','y','营',1000000);",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Microsoft);
    let touched = QueryRequest {
        key_geometry: Some(qwerty_geometry_with_semicolon(Some([
            100.0, 21.0, 10.0, 14.0,
        ]))),
        ..short_touch_request("yl", &[(1, 14, 0)])
    };
    assert_eq!(
        super::super::utils::encode_pinyin(
            "ying",
            profile(ShuangpinProfileKind::Microsoft).unwrap()
        )
        .as_deref(),
        Some("y;")
    );
    let rows = engine.query(&touched, None);
    let row = rows
        .iter()
        .find(|row| row.word == "营" && !row.corrected_from.is_empty())
        .expect("分号邻键纠错");
    assert_eq!(row.pinyin, "yl");
    assert_eq!(row.canonical_pinyin, "ying");
    assert_eq!(rows[0].word, "丫");
}

#[test]
fn short_touch_words_refresh_learned_prices_without_changing_physical_keys() {
    let fixture = Fixture::new(SHORT_TOUCH_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let touched = short_touch_request("gf", &[(1, -2, -4)]);
    let flat = autocorrect_request("gf", true);
    let before = engine.query(&touched, None);
    let physical = engine.query(&flat, None);
    assert!(before.iter().all(|row| row.corrected_from.is_empty()));
    let profile = PersonalTypoProfile::shared(&fixture.paths.user(assets::USER_JOURNAL));
    for _ in 0..3 {
        profile
            .record_shuangpin(
                ShuangpinProfileKind::Xiaohe,
                &[(*b"gf", *b"gr")],
                ShuangpinTypoOutcome::Accepted,
            )
            .unwrap();
    }
    let after = engine.query(&touched, None);
    assert!(after
        .iter()
        .any(|row| row.word == "关" && !row.corrected_from.is_empty()));
    assert_eq!(after[0], before[0]);
    assert_eq!(engine.query(&flat, None), physical);
}

#[test]
fn short_touch_transpositions_keep_the_existing_threshold_and_type_switch() {
    let fixture = Fixture::new(
        "CREATE TABLE tbl_1_f(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_f VALUES('feng','f','风',1000);
        CREATE TABLE tbl_1_g(key TEXT,jp TEXT,value TEXT,weight INTEGER);
        INSERT INTO tbl_1_g VALUES('gen','g','跟',2000000);",
    );
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut touched = short_touch_request("fg", &[]);
    touched.enable_quanpin_autocorrect_neighbor = false;
    let before = engine.query(&touched, None);
    // 未学习的对调罚分高于默认展示阈值，不能借短词路径放宽它。
    assert!(before.iter().all(|row| row.corrected_from.is_empty()));
    let profile = PersonalTypoProfile::shared(&fixture.paths.user(assets::USER_JOURNAL));
    for _ in 0..8 {
        profile
            .record_shuangpin(
                ShuangpinProfileKind::Xiaohe,
                &[(*b"fg", *b"gf")],
                ShuangpinTypoOutcome::Accepted,
            )
            .unwrap();
    }
    let learned = engine.query(&touched, None);
    assert_eq!(learned[0], before[0]);
    assert!(learned
        .iter()
        .any(|row| row.word == "跟" && row.corrected_from == "fg"));
    touched.enable_quanpin_autocorrect_transposition = false;
    touched.enable_quanpin_autocorrect_neighbor = true;
    assert!(engine
        .query(&touched, None)
        .iter()
        .all(|row| row.corrected_from.is_empty()));
}

/// 小鹤 `mwgfxi`：想打 gr（关）却按到了 f。f 的落点偏向 r 时这次改正最便宜，按在 f 键心时比平面表的 20 还贵。同一串字母带不同触点各有各的缓存答案，来回查不串。
#[test]
fn touches_price_the_correction_and_never_share_a_cached_answer() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let toward_r = touched_request("mwgfxi", &[(3, -5, -10)]);
    let centered = touched_request("mwgfxi", &[]);
    let flat = autocorrect_request("mwgfxi", true);
    let weight = |candidates: &[WordItem]| {
        assert_corrected(candidates, "mwgfxi");
        typo_row(candidates).unwrap().weight
    };
    let mut seen = None;
    for _ in 0..2 {
        let leaning = engine.query(&toward_r, None);
        let plain = engine.query(&flat, None);
        let center = engine.query(&centered, None);
        let weights = (weight(&leaning), weight(&plain), weight(&center));
        assert!(
            weights.0 > weights.1 && weights.1 > weights.2,
            "{weights:?}"
        );
        assert_eq!(literal_words(&leaning), literal_words(&plain));
        assert_eq!(literal_words(&center), literal_words(&plain));
        // 第二轮全部命中缓存，答案与第一轮相同。
        assert_eq!(*seen.get_or_insert(weights), weights);
    }
    // 换一份几何（代次不同）也不读旧答案：键距放大到 1.5 倍后同一个偏移离 r 更远，价更高。
    let mut keys = [[0.0f32; 4]; 26];
    for (letters, left, y) in [
        ("qwertyuiop", 7.5, 10.5),
        ("asdfghjkl", 15.0, 31.5),
        ("zxcvbnm", 30.0, 52.5),
    ] {
        for (column, letter) in letters.bytes().enumerate() {
            keys[usize::from(letter - b'a')] = [left + 15.0 * column as f32, y, 10.0, 14.0];
        }
    }
    let spread = QueryRequest {
        key_geometry: Some(Arc::new(KeyGeometry::new(12, &keys, None, &[]).unwrap())),
        ..toward_r.clone()
    };
    assert!(weight(&engine.query(&spread, None)) < seen.unwrap().0);
    assert_eq!(weight(&engine.query(&toward_r, None)), seen.unwrap().0);
}

/// 纠错整句只有在落点支持时才标上 `touch_supported`（runtime 据此不把它挪到表尾）：分数不比字面整句低出 `show_margin`，而且改动的那一键改过去的价不超过 `show_penalty`。没有触点时永远不标。
#[test]
fn the_correction_keeps_its_seat_only_when_the_touch_supports_it() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let mut supported = |request: &QueryRequest| {
        let candidates = engine.query(request, None);
        typo_row(&candidates)
            .unwrap_or_else(|| panic!("no typo sentence in {:?}", words(&candidates)))
            .touch_supported
    };
    let with = |leaning: &[(usize, i8, i8)], tuning: TouchTuning| QueryRequest {
        touch_tuning: tuning,
        ..touched_request("mwgfxi", leaning)
    };
    let strict = TouchTuning {
        show_penalty: 10.0,
        ..test_tuning()
    };
    // f 那一键落在 r 的键心上，改过去的价是下限 4；落在 f 和 r 正中，价是 B = 12。
    assert!(supported(&with(&[(3, -10, -20)], strict)));
    assert!(!supported(&with(&[(3, -5, -10)], strict)));
    assert!(supported(&with(&[(3, -5, -10)], test_tuning())));
    // 分数差的线压到字面整句之上很远时，同一个落点也不算支持。
    let demanding = TouchTuning {
        show_margin: -100.0,
        ..test_tuning()
    };
    assert!(!supported(&with(&[(3, -10, -20)], demanding)));
    assert!(!supported(&autocorrect_request("mwgfxi", true)));
}

/// 按错的那一键几乎落在想按的键心上时，这次改正的价降到下限，纠错整句仍然只排在字面整句之后，不抢首选（首选规则是后面一期的事）。
#[test]
fn a_touched_correction_never_takes_the_first_seat() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    for (kind, typed, position) in [
        (ShuangpinProfileKind::Xiaohe, "mwgfxi", 3),
        (ShuangpinProfileKind::Ziranma, "mzgrci", 4),
    ] {
        let mut engine = fixture.engine(kind);
        // 小鹤按到 f、想按左上方的 r；自然码按到 c、想按左边的 x。
        let mut request = touched_request(typed, &[]);
        let toward = match kind {
            ShuangpinProfileKind::Xiaohe => (-10, -20),
            _ => (-20, 0),
        };
        request.key_touches[position] = Some(KeyTouch {
            dx: toward.0,
            dy: toward.1,
            copy: 0,
        });
        let candidates = engine.query(&request, None);
        assert_corrected(&candidates, typed);
        assert!(candidates[0].corrected_from.is_empty(), "{kind:?}");
    }
}

/// 首选规则全部满足时纠错整句坐第一位，命中缓存时也一样；默认的无穷大 m_sp 下照旧不抢首选，同一串按键带同样的触点在两种参数下各有各的答案。
#[test]
fn a_clearly_better_supported_correction_takes_the_first_seat() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for _ in 0..2 {
        assert_confident(&engine.query(&leaning_request(lead_tuning()), None));
        assert_not_confident(&engine.query(&leaning_request(test_tuning()), None));
    }
    assert_eq!(TouchTuning::default().lead_margin, f64::INFINITY);
    // 自然码同理：按到 c、落点在 x 的键心。
    let mut ziranma = fixture.engine(ShuangpinProfileKind::Ziranma);
    let mut request = touched_request("mzgrci", &[(4, -20, 0)]);
    request.touch_tuning = lead_tuning();
    let candidates = ziranma.query(&request, None);
    assert_eq!(candidates[0].word, "没关系");
    assert!(candidates[0].confident_correction);
}

/// (c) 按在键心的字母永远不会被首选改掉：分数差的线放得再低，键心落点改到邻键的原价（B + s = 20）也过不了 `lead_penalty`；落在两键正中（价是 B = 12）时要 `lead_penalty` 放到 12 才行。
#[test]
fn a_key_centre_touch_never_puts_a_correction_first() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let eager = TouchTuning {
        lead_margin: -1000.0,
        lead_penalty: 19.0,
        ..test_tuning()
    };
    let centred = QueryRequest {
        touch_tuning: eager,
        ..touched_request("mwgfxi", &[])
    };
    assert_not_confident(&engine.query(&centred, None));
    let between = |lead_penalty| QueryRequest {
        touch_tuning: TouchTuning {
            lead_penalty,
            ..lead_tuning()
        },
        ..touched_request("mwgfxi", &[(3, -5, -10)])
    };
    assert_not_confident(&engine.query(&between(11.0), None));
    assert_confident(&engine.query(&between(12.0), None));
}

/// (b) 分数要比字面整句高出每条纠错边 `lead_margin`：线抬到高过这次的分数差就不坐首选。
#[test]
fn a_correction_leads_only_by_the_margin() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let candidates = engine.query(&leaning_request(lead_tuning()), None);
    let literal = candidates[1].weight as f64 / 1000.0;
    let lead = candidates[0].weight as f64 / 1000.0 - literal;
    assert!(lead > 1.0, "{lead}");
    let with_margin = |lead_margin| TouchTuning {
        lead_margin,
        ..lead_tuning()
    };
    assert_confident(&engine.query(&leaning_request(with_margin(lead - 0.5)), None));
    assert_not_confident(&engine.query(&leaning_request(with_margin(lead + 0.5)), None));
}

/// (a) 每个键都要有触点：一键没有触点（宿主没送、或撤回选词重打的那一段）就不坐首选，纠错行照旧按落点计价排在后面。
#[test]
fn a_correction_leads_only_when_every_key_was_touched() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    for missing in [0, 3, 5] {
        let mut request = leaning_request(lead_tuning());
        request.key_touches[missing] = None;
        if missing == 3 {
            // 按错的那一键没有触点时照平面表付 20，落点支持不了它。
            let candidates = engine.query(&request, None);
            assert!(candidates.iter().all(|row| !row.confident_correction));
            assert!(candidates[0].corrected_from.is_empty());
        } else {
            assert_not_confident(&engine.query(&request, None));
        }
    }
    assert_confident(&engine.query(&leaning_request(lead_tuning()), None));
}

/// (f) 辅助码在起作用时不坐首选：末尾单辅助码读法下，同一串按键带同样的触点照旧把纠错行让到后面，而且不会读到允许首选时缓存下的整句答案；辅助码开着但这串输入没有辅助码时照常坐首选。
#[test]
fn an_active_helpcode_keeps_the_correction_off_the_first_seat() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let codes = keymap(&[("没", "ab"), ("关", "cd"), ("跟", "cd"), ("系", "mm")]);
    let with_helpcode = |typed: &str| {
        let mut request = touched_request(typed, &[(3, -10, -20)]);
        request.touch_tuning = lead_tuning();
        request.enable_shuangpin_helpcode = true;
        request
    };
    assert_confident(&engine.query(&with_helpcode("mwgfxi"), Some(&codes)));
    let helped = engine.query(&with_helpcode("mwgfxim"), Some(&codes));
    assert!(
        helped.iter().all(|row| !row.confident_correction),
        "{:?}",
        words(&helped)
    );
    assert!(helped
        .first()
        .is_none_or(|row| row.corrected_from.is_empty()));
    // 与没有首选规则（m_sp 无穷大）的新引擎逐行相同：没有读到上一键允许首选时缓存下的整句答案。
    let mut plain = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let unruled = QueryRequest {
        touch_tuning: test_tuning(),
        ..with_helpcode("mwgfxi")
    };
    plain.query(&unruled, Some(&codes));
    let expected = plain.query(
        &QueryRequest {
            touch_tuning: test_tuning(),
            ..with_helpcode("mwgfxim")
        },
        Some(&codes),
    );
    assert_eq!(words(&helped), words(&expected));
    assert_confident(&engine.query(&with_helpcode("mwgfxi"), Some(&codes)));
}

/// 模糊音打开、全码只有模糊词条时，`sort_by_coverage` 把模糊词条排到按首选规则坐上第一位的纠错整句前面：纠错行不再是首选，清掉标记、回到字面整句块之后，与没有首选规则（m_sp 无穷大）的新引擎逐行相同，不成为排在字面整句前面又没有标记的改正。命中缓存时也一样。
#[test]
fn a_fuzzy_word_ahead_sends_the_correction_back_behind_the_literal_sentence() {
    let fixture = Fixture::new(&TYPO_FIXTURE.replace(
        "COMMIT;",
        "CREATE TABLE tbl_1_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_n VALUES('nei','n','内',1000);CREATE TABLE tbl_1_l(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_1_l VALUES('lei','l','累',1000);CREATE TABLE tbl_2_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);CREATE TABLE tbl_3_n(key TEXT, jp TEXT, value TEXT, weight INTEGER);CREATE TABLE tbl_2_l(key TEXT, jp TEXT, value TEXT, weight INTEGER);CREATE TABLE tbl_3_l(key TEXT, jp TEXT, value TEXT, weight INTEGER);INSERT INTO tbl_3_l VALUES('lei''gen''xi','lgx','累跟系',10);COMMIT;",
    ));
    // 小鹤 `nwgfxi` 是 nei'gen'xi，f 那一键按在 r 的键心，纠错整句是内关系；n/l 模糊音下 `lwgfxi` 的全码词条是累跟系。
    let touched = |tuning: TouchTuning, fuzzy: bool| {
        let mut request = QueryRequest {
            touch_tuning: tuning,
            ..touched_request("nwgfxi", &[(3, -10, -20)])
        };
        if fuzzy {
            request.fuzzy_pinyin.rules = fuzzy_rule::N_L;
        }
        request
    };
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    // 前提：没有模糊音时这一行按首选规则坐第一位。
    let plain = engine.query(&touched(lead_tuning(), false), None);
    assert_eq!(plain[0].word, "内关系", "{:?}", words(&plain));
    assert!(plain[0].confident_correction);
    let expected = fixture
        .engine(ShuangpinProfileKind::Xiaohe)
        .query(&touched(test_tuning(), true), None);
    for _ in 0..2 {
        let candidates = engine.query(&touched(lead_tuning(), true), None);
        assert_eq!(candidates[0].word, "累跟系", "{:?}", words(&candidates));
        assert!(candidates[0].fuzzy && candidates[0].source.is_dictionary());
        assert!(candidates.iter().all(|row| !row.confident_correction));
        let literal = candidates
            .iter()
            .position(|row| row.sentence_association && row.corrected_from.is_empty())
            .unwrap_or_else(|| panic!("no literal sentence in {:?}", words(&candidates)));
        assert_eq!(candidates[literal].word, "内跟系");
        let typo = index_of(&candidates, "内关系");
        assert!(literal < typo, "{:?}", words(&candidates));
        assert_eq!(words(&candidates), words(&expected));
    }
}

/// 自定义方案不学，拒绝没有记录可查，所以不坐首选；纠错行照旧在后面。
#[test]
fn a_custom_profile_never_puts_a_correction_first() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let xiaohe = profile(ShuangpinProfileKind::Xiaohe).unwrap();
    let owned = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(unit, key)| ((*unit).to_owned(), (*key).to_owned()))
            .collect()
    };
    // 小鹤的韵母，zh、ch、sh 换了键：`mwgfxi` 仍是 mei'gen'xi。
    let custom = crate::shuangpin::custom::custom_profile(&crate::types::ShuangpinCustomTable {
        initials: owned(&[("zh", "a"), ("ch", "i"), ("sh", "u")]),
        finals: owned(xiaohe.finals),
        zero_initials: owned(&[
            ("a", "oa"),
            ("ai", "od"),
            ("an", "oj"),
            ("ang", "oh"),
            ("ao", "oc"),
            ("e", "oe"),
            ("ei", "ow"),
            ("en", "of"),
            ("eng", "og"),
            ("er", "or"),
            ("o", "oo"),
            ("ou", "oz"),
        ]),
    })
    .unwrap();
    assert_eq!(custom.kind, ShuangpinProfileKind::Custom);
    let mut engine = ShuangpinEngine::new(custom, &fixture.paths);
    let flat = engine.query(&leaning_request(test_tuning()), None);
    assert_corrected(&flat, "mwgfxi");
    let candidates = engine.query(&leaning_request(lead_tuning()), None);
    assert!(candidates.iter().all(|row| !row.confident_correction));
    assert!(
        candidates[0].corrected_from.is_empty(),
        "{:?}",
        words(&candidates)
    );
}

/// 用户接受过 3 次 gf → gr（小鹤：想打 guan 却按到了 gen）之后，同一个落点改过去的价少了 `learned_discount(3)`：纠错整句的分升高，原来过不了 `show_penalty` 的这次改正留在了座位上。按旧学习结果计价的缓存答案随档案代次作废。没有触点的同一串输入（平面表）不论新旧引擎都一行不变；别的方案没有这条记录，不打折。
#[test]
fn accepted_shuangpin_typos_discount_only_the_touch_path() {
    let fixture = Fixture::new(TYPO_FIXTURE);
    let mut engine = fixture.engine(ShuangpinProfileKind::Xiaohe);
    let strict = TouchTuning {
        show_penalty: 10.0,
        ..test_tuning()
    };
    // f 那一键落在 f 和 r 正中：改过去的价是 B = 12，超过 10。
    let touched = QueryRequest {
        touch_tuning: strict,
        ..touched_request("mwgfxi", &[(3, -5, -10)])
    };
    let flat = autocorrect_request("mwgfxi", true);
    let before = engine.query(&touched, None);
    let flat_before = engine.query(&flat, None);
    let row = typo_row(&before).unwrap().clone();
    assert!(!row.touch_supported);

    let profile = PersonalTypoProfile::shared(&fixture.paths.user(assets::USER_JOURNAL));
    for _ in 0..3 {
        profile
            .record_shuangpin(
                ShuangpinProfileKind::Xiaohe,
                &[(*b"gf", *b"gr")],
                ShuangpinTypoOutcome::Accepted,
            )
            .unwrap();
    }
    let after = engine.query(&touched, None);
    let learned = typo_row(&after).unwrap();
    assert_eq!(learned.word, row.word);
    assert!(learned.touch_supported);
    let gained = (learned.weight - row.weight) as f64 / 1000.0;
    assert!((gained - learned_discount(3)).abs() < 0.01, "{gained}");
    assert_eq!(literal_words(&after), literal_words(&before));

    assert_eq!(engine.query(&flat, None), flat_before);
    assert_eq!(
        fixture
            .engine(ShuangpinProfileKind::Xiaohe)
            .query(&flat, None),
        flat_before
    );
    // 微软双拼没有这条记录：同一串按键在它那里照旧计价（这里只比较带不带折扣，不要求有纠错行）。
    let mut microsoft = fixture.engine(ShuangpinProfileKind::Microsoft);
    let fresh = Fixture::new(TYPO_FIXTURE);
    let mut unlearned = fresh.engine(ShuangpinProfileKind::Microsoft);
    assert_eq!(
        microsoft.query(&touched, None),
        unlearned.query(&touched, None)
    );
}
