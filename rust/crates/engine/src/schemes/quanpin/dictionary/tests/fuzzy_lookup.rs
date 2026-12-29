use super::*;

#[test]
fn fuzzy_segmentation_borrows_explicit_input() {
    let borrowed = fuzzy_segmentation("ni'hao", &[]);
    assert!(matches!(borrowed, Cow::Borrowed("ni'hao")));

    let segments = vec!["ni".to_owned(), "hao".to_owned()];
    let owned = fuzzy_segmentation("", &segments);
    assert!(matches!(owned, Cow::Owned(_)));
    assert_eq!(owned, "ni'hao");
}

#[test]
fn fuzzy_cache_key_hash_checks_rules_and_segmentation() {
    let cached = CachedFuzzyCandidates {
        rules: 0x7ff,
        segmentation: "ni'hao".to_owned(),
        candidates: Vec::new(),
    };
    assert!(fuzzy_cache_key_matches(&cached, 0x7ff, "ni'hao"));
    assert!(!fuzzy_cache_key_matches(&cached, 0x3ff, "ni'hao"));
    assert!(!fuzzy_cache_key_matches(&cached, 0x7ff, "niha"));
}

#[test]
fn fuzzy_row_cache_hit_checks_the_full_key_without_allocating() {
    let mut cache = FifoCache::new(2);
    let typed = "zan'hao";
    cache.insert(
        fuzzy_row_cache_hash(fuzzy_rule::Z_ZH, 32, typed),
        CachedFuzzyRows {
            rules: fuzzy_rule::Z_ZH,
            limit: 32,
            typed: typed.into(),
            path_count: 3,
            rows: Vec::new(),
        },
    );

    assert!(fuzzy_row_cache_key_matches(
        cache
            .get_ref(&fuzzy_row_cache_hash(fuzzy_rule::Z_ZH, 32, typed))
            .unwrap(),
        fuzzy_rule::Z_ZH,
        32,
        typed,
    ));
    assert!(!fuzzy_row_cache_key_matches(
        cache
            .get_ref(&fuzzy_row_cache_hash(fuzzy_rule::Z_ZH, 32, typed))
            .unwrap(),
        fuzzy_rule::Z_ZH,
        64,
        typed,
    ));

    let mut rows = Vec::new();
    let (path_count, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        append_cached_fuzzy_rows(&mut cache, fuzzy_rule::Z_ZH, 32, typed, &mut rows).ok()
    });
    assert!(rows.is_empty());
    assert_eq!(allocations, 0, "模糊行缓存热命中仍重建了查询键");
    // 命中时按记下的路径条数扣预算，不再展开路径（#10457）。
    assert_eq!(path_count, Some(3));
    assert_eq!(
        append_cached_fuzzy_rows(&mut cache, fuzzy_rule::Z_ZH, 64, typed, &mut rows).ok(),
        None
    );
}

#[test]
fn fuzzy_row_cache_hash_collision_requeries_instead_of_returning_wrong_rows() {
    let fixture = Fixture::new();
    fixture.insert("zhan'hao", "战好", 10);
    let database = PinyinDatabase::open(&fixture.database());
    let typed = "zan'hao";
    let paths = vec![vec!["zhan".to_owned(), "hao".to_owned()]];
    let mut cache = FifoCache::new(2);
    cache.insert(
        fuzzy_row_cache_hash(fuzzy_rule::Z_ZH, 32, typed),
        CachedFuzzyRows {
            rules: fuzzy_rule::Z_ZH,
            limit: 32,
            typed: "zan'he".into(),
            path_count: 1,
            rows: vec![DictRow {
                key: "wrong".to_owned(),
                value: "错误哨兵".to_owned(),
                weight: 999,
            }
            .into()],
        },
    );

    let mut rows = Vec::new();
    assert!(
        append_cached_fuzzy_rows(&mut cache, fuzzy_rule::Z_ZH, 32, typed, &mut rows).is_err(),
        "哈希相同、读音不同的项不算命中"
    );
    append_queried_fuzzy_rows(
        &database,
        &mut cache,
        &paths,
        fuzzy_rule::Z_ZH,
        32,
        typed,
        &mut rows,
    );
    assert_eq!(
        rows.iter().map(|row| row.word.as_str()).collect::<Vec<_>>(),
        ["战好"]
    );
}

/// `wiaini` 想打 `woaini`：`i` 不能开始音节，整串一个读法都没有，纠错前本地候选为空。两字母键 `wi` 把它读成 wo'ai'ni，同成本的 ai/ei/qi/si/wu 开头的读法按词频和它比。
#[test]
fn a_two_letter_typo_without_a_reading_is_corrected() {
    let fixture = Fixture::new();
    fixture
        .insert("wo", "我", 100_000)
        .insert("wu", "无", 60_000)
        .insert("si", "四", 50_000)
        .insert("qi", "七", 50_000)
        .insert("ai", "爱", 80_000)
        .insert("ni", "你", 90_000)
        .insert("ni", "逆", 20_000)
        .insert("wo'ai'ni", "我爱你", 50_000)
        .insert("ai'ni", "爱你", 40_000);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);

    let corrected = query(&mut dictionary, "wiaini", "wiaini", BOTH);
    assert!(
        position(&corrected, "我爱你") < 3,
        "{:?}",
        words(&corrected)
    );
    assert_eq!(
        corrected[position(&corrected, "我爱你")].corrected_from,
        "wiaini"
    );

    let off = query(&mut dictionary, "wiaini", "wiaini", NONE);
    assert!(!contains(&off, "我爱你"), "{:?}", words(&off));
    let transposition_only = query(&mut dictionary, "wiaini", "wiaini", TRANSPOSITION);
    assert!(!contains(&transposition_only, "我爱你"));

    // 单独的两字母键没有打对的音节作旁证，不纠。
    let alone = query(&mut dictionary, "wi", "wi", BOTH);
    assert!(!contains(&alone, "我"), "{:?}", words(&alone));
}

/// 简拼表很密时（真实词库里 zh'r 的两字词上百条），打头的纠错候选退到首页最后一个座位，不会被挤出首页，也不会抢首位。
#[test]
fn the_leading_correction_keeps_a_first_page_seat_behind_many_phrases() {
    let fixture = Fixture::new();
    fixture
        .insert("zhe", "这", 900_000)
        .insert("zhe", "着", 800_000);
    for (key, word, weight) in [
        ("zhuan'rang", "转让", 500_380),
        ("zhu'ren", "主人", 500_256),
        ("zhong'ren", "众人", 424_210),
        ("zheng'ru", "正如", 310_925),
        ("zheng'rong", "整容", 200_000),
        ("zhao'ren", "招人", 100_000),
        ("zhen'rong", "阵容", 90_000),
    ] {
        fixture.insert(key, word, weight);
    }
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let product = crate::types::request_autocorrect_mask(true, true);

    let zhr = query(&mut dictionary, "zhr", "", product);
    let seat = DEFAULT_FIRST_PAGE_ROWS - 1;
    assert_eq!(zhr[seat].word, "这", "{:?}", words(&zhr));
    assert_eq!(zhr[seat].corrected_from, "zhr");
    assert!(zhr[..seat]
        .iter()
        .all(|item| item.corrected_from.is_empty() && item.word.chars().count() == 2));
}

/// #9903 想要的「请教你」不在随包词库里。用户打一次 qingjiaoni 上屏，`store_user_phrase_from_canonical_pinyin` 经 `create_word_from_canonical_pinyin` 存下的词条带 jp `qjn`，两个纠错开关都开着时 `qjn` 照样查得到它，并排在 qun/qin 的纠错读法前面。
#[test]
fn a_learned_phrase_leads_the_corrections_of_its_abbreviation() {
    let fixture = Fixture::new();
    fixture
        .insert("qun", "群", 500_000)
        .insert("qin", "亲", 400_000);
    fixture.table("qing'jiao'ni");
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let product = crate::types::request_autocorrect_mask(true, true);
    assert!(!contains(
        &query(&mut dictionary, "qjn", "", product),
        "请教你"
    ));

    dictionary
        .create_word_from_canonical_pinyin("qing'jiao'ni", "请教你")
        .unwrap();
    let qjn = query(&mut dictionary, "qjn", "", product);
    assert_eq!(qjn[0].word, "请教你", "{:?}", words(&qjn));
    assert!(qjn[0].corrected_from.is_empty());
    let corrected = position(&qjn, "群");
    assert!(corrected > 0, "{:?}", words(&qjn));
    assert_eq!(qjn[corrected].corrected_from, "qjn");
}

/// 开着模糊音时 `query` 还要按匹配字母数重排一次（`merge_series_by_coverage`），即使模糊音一行也没查到。删字纠错的匹配码比原文多一个字母（`shng` → shang），不能借这一步重新排到字面简拼整词前面，保座也照旧（#9903）。
#[test]
fn literal_abbreviation_phrases_still_lead_after_the_fuzzy_merge() {
    let fixture = Fixture::new();
    fixture
        .insert("shang", "上", 900_000)
        .insert("shang", "商", 800_000);
    for (key, word, weight) in [
        ("shi'na'ge", "是那个", 50_000),
        ("shao'nian'gong", "少年宫", 40_000),
        ("sa'huang'na'ge", "撒谎那个", 1_000),
        ("shi'nian'gong", "十年功", 900),
        ("shen'nong'gu", "神农谷", 800),
        ("shi'neng'gou", "使能够", 700),
    ] {
        fixture.insert(key, word, weight);
    }
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let product = crate::types::request_autocorrect_mask(true, true);
    let fuzzy = FuzzyPinyinOptions {
        rules: fuzzy_rule::AN_ANG,
    };

    let plain = query(&mut dictionary, "shng", "", product);
    let with_fuzzy = dictionary.query("shng", "", product, fuzzy);
    let seat = DEFAULT_FIRST_PAGE_ROWS - 1;
    assert_eq!(
        words(&with_fuzzy[..=seat]),
        words(&plain[..=seat]),
        "{:?}",
        words(&with_fuzzy)
    );
    assert_eq!(with_fuzzy[0].word, "是那个", "{:?}", words(&with_fuzzy));
    assert!(with_fuzzy[0].corrected_from.is_empty());
    assert_eq!(with_fuzzy[seat].word, "上", "{:?}", words(&with_fuzzy));
    assert_eq!(with_fuzzy[seat].corrected_from, "shng");
}

/// 字面简拼一个吃满全部按键的多字词条都没有时，全辅音误触照旧由纠错读法打头（`shng` → 上）；带元音的输入不受这条规则影响，`sahng` 的「上」仍排在字面的「撒谎那个」前面。
#[test]
fn corrections_still_lead_without_a_literal_abbreviation_phrase() {
    let fixture = Fixture::new();
    fixture
        .insert("shang", "上", 100)
        .insert("sa'huang", "撒谎", 1000);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let shng = query(&mut dictionary, "shng", "", WITH_DELETION);
    assert_eq!(shng[0].word, "上", "{:?}", words(&shng));
    assert_eq!(shng[0].corrected_from, "shng");

    let fixture = Fixture::new();
    fixture
        .insert("shang", "上", 100)
        .insert("sa'huang'na'ge", "撒谎那个", 1000);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let sahng = query(&mut dictionary, "sahng", "sa'h'n'g", BOTH);
    assert_eq!(sahng[0].word, "上", "{:?}", words(&sahng));
    assert!(contains(&sahng, "撒谎那个"));
}

#[test]
fn fuzzy_rules_expand_both_ways_without_polluting_the_exact_cache() {
    let pairs = [
        ("zan", "zhan"),
        ("can", "chan"),
        ("san", "shan"),
        ("na", "la"),
        ("fa", "ha"),
        ("ran", "lan"),
        ("ban", "bang"),
        ("ben", "beng"),
        ("bin", "bing"),
        ("lian", "liang"),
        ("guan", "guang"),
    ];
    let fixture = Fixture::new();
    for (i, (plain, partner)) in pairs.iter().enumerate() {
        fixture
            .insert(plain, &format!("原{i}"), 100)
            .insert(partner, &format!("糊{i}"), 100);
    }
    fixture
        .insert("xian", "先", 1_662_684)
        .insert("xi'an", "西安", 55_003)
        .insert("xie", "些", 3_752_167)
        .insert("xie", "写", 605_147)
        .insert("xi'e", "西鄂", 6)
        .insert("jiang", "将", 2_629_219)
        .insert("jiang", "僵", 94_955)
        .insert("ji'ang", "激昂", 23_740)
        .insert("you'dian", "邮电", 999)
        .insert("you'di'an", "尤迪安", 7);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    for (i, (plain, partner)) in pairs.iter().enumerate() {
        let rule = FuzzyPinyinOptions { rules: 1 << i };
        let forward = dictionary.query(plain, plain, NONE, rule);
        assert!(contains(&forward, &format!("糊{i}")), "forward rule {i}");
        let fuzzy_row = &forward[position(&forward, &format!("糊{i}"))];
        assert!(fuzzy_row.fuzzy);
        assert_eq!(fuzzy_row.canonical_pinyin, *partner);
        let reverse = dictionary.query(partner, partner, NONE, rule);
        assert!(contains(&reverse, &format!("原{i}")), "reverse rule {i}");
        let exact = query(&mut dictionary, plain, plain, NONE);
        assert!(exact.iter().all(|row| !row.fuzzy));
        assert!(
            !exact
                .iter()
                .any(|row| row.word == format!("糊{i}")
                    && matched_letters(&row.pinyin) >= plain.len()),
            "fuzzy polluted exact cache {i}"
        );
        let other_rule = FuzzyPinyinOptions {
            rules: 1 << ((i + 1) % pairs.len()),
        };
        let other = dictionary.query(plain, plain, NONE, other_rule);
        assert!(
            !other
                .iter()
                .any(|row| row.word == format!("糊{i}")
                    && matched_letters(&row.pinyin) >= plain.len()),
            "unselected rule expanded {i}"
        );
    }

    let fuzzy_on = FuzzyPinyinOptions {
        rules: fuzzy_rule::Z_ZH,
    };
    let xian = dictionary.query("xian", "xian", NONE, fuzzy_on);
    assert_eq!(
        words(&xian[..2]),
        ["先", "西安"],
        "real ambiguity lost its protected slot"
    );
    let xie = dictionary.query("xie", "xie", NONE, fuzzy_on);
    assert_eq!(words(&xie[..2]), ["些", "写"]);
    assert!(
        position(&xie, "西鄂") > 1,
        "a rare re-segmentation outranked the exact reading"
    );
    let jiang = dictionary.query("jiang", "jiang", NONE, fuzzy_on);
    assert_eq!(words(&jiang[..2]), ["将", "僵"]);
    assert!(position(&jiang, "激昂") > 1);
    let youdian = dictionary.query("youdian", "you'dian", NONE, fuzzy_on);
    assert_eq!(youdian[0].word, "邮电");
    assert!(
        position(&youdian, "尤迪安") > 0,
        "a longer alternative key outranked the exact reading"
    );
}

#[test]
fn typo_sentence_follows_the_literal_sentence() {
    let fixture = typo_fixture(false);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    dictionary.set_sentence_alternatives(true);

    let off = query(&mut dictionary, "meiganxi", "mei'gan'xi", NONE);
    assert_eq!(
        typo_row(&off),
        None,
        "a typo sentence appeared with correction off"
    );

    // Either legacy switch carries the missing-letter edges (`request_autocorrect_mask`).
    let legacy = crate::types::request_autocorrect_mask(true, true);
    let table_only = query(&mut dictionary, "meiganxi", "mei'gan'xi", legacy);
    let row = typo_row(&table_only).expect("the typo sentence appears");
    let item = &table_only[row];
    assert_eq!(item.word, "没关系");
    assert_eq!(item.corrected_from, "meiganxi");
    assert_eq!(item.canonical_pinyin, "mei'guan'xi");
    assert_eq!(item.source, CandidateSource::Generated);
    assert!(
        position(&table_only, "没干系") < row,
        "the literal sentence leads"
    );

    let correct = query(&mut dictionary, "meiguanxi", "mei'guan'xi", legacy);
    assert_eq!(typo_row(&correct), None);
    assert_eq!(
        count_marked(&correct),
        0,
        "a correctly typed input was corrected"
    );
    assert_eq!(correct[0].word, "没关系");
}

#[test]
fn a_typo_that_splits_one_syllable_into_legal_ones_gets_a_typo_sentence() {
    let fixture = resegmented_typo_fixture();
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    dictionary.set_sentence_alternatives(true);

    let off = query(&mut dictionary, "xianziawo", "xian'zi'a'wo", NONE);
    assert_eq!(typo_row(&off), None);

    let listed = query(&mut dictionary, "xianziawo", "xian'zi'a'wo", BOTH);
    let row = typo_row(&listed).expect("the re-segmented typo sentence appears");
    let item = &listed[row];
    assert_eq!(item.word, "现在我");
    assert_eq!(item.corrected_from, "xianziawo");
    assert_eq!(item.canonical_pinyin, "xian'zai'wo");
    // 纠错句远胜字面整句（现在 100000 对 仙子 800），坐第一条整句后面，不排到整句块之后。
    assert_eq!(
        row,
        position(&listed, "仙子啊我") + 1,
        "{:?}",
        words(&listed)
    );

    let correct = query(&mut dictionary, "xianzaiwo", "xian'zai'wo", BOTH);
    assert_eq!(typo_row(&correct), None);
    assert_eq!(correct[0].word, "现在我");
}

#[test]
fn typo_sentence_never_leads_a_strong_literal_phrase() {
    let fixture = typo_fixture(true);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    dictionary.set_sentence_alternatives(true);
    let listed = query(&mut dictionary, "meiganxi", "mei'gan'xi", ALL_FOUR);
    assert_eq!(listed[0].word, "没干系");
    assert_ne!(typo_row(&listed), Some(0));
}

/// 错键后整串仍是合法拼音、字面最优路径又全是多字词时（`juntiantianqi` 读成「均田」「天气」），纠错整句也要生成：非弱位置照样规划一换一替换（u/i 邻键给出 jin'tian）。最后一个多字母音节单独成字时（`juntianxi` 读成「均田」「系」），前面那个词同样要规划。
#[test]
fn legal_pinyin_typo_gets_a_typo_sentence_when_the_literal_path_is_all_phrases() {
    let fixture = Fixture::new();
    fixture
        .insert("jun", "均", 1000)
        .insert("jin", "今", 1000)
        .insert("tian", "田", 1000)
        .insert("xi", "系", 1000)
        .insert("qi", "气", 1000)
        .insert("jun'tian", "均田", 100)
        .insert("jin'tian", "今天", 100_000)
        .insert("tian'qi", "天气", 100_000);
    fixture.table("jin'tian'xi");
    fixture.table("jin'tian'tian'qi");
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    dictionary.set_sentence_alternatives(true);

    let off = query(&mut dictionary, "juntiantianqi", "jun'tian'tian'qi", NONE);
    assert_eq!(typo_row(&off), None, "{:?}", words(&off));

    for (raw, segmentation, expected) in [
        ("juntiantianqi", "jun'tian'tian'qi", "今天天气"),
        ("juntianxi", "jun'tian'xi", "今天系"),
    ] {
        let listed = query(&mut dictionary, raw, segmentation, ALL_FOUR);
        let row =
            typo_row(&listed).unwrap_or_else(|| panic!("{raw} 缺纠错整句：{:?}", words(&listed)));
        assert_eq!(listed[row].word, expected, "{:?}", words(&listed));
        assert_eq!(listed[row].corrected_from, raw);
    }
}

/// A warm fuzzy query reads its cached hash slot instead of expanding the fuzzy paths again: a marker row planted there comes back.
#[test]
fn warm_fuzzy_queries_reuse_the_fuzzy_slot() {
    let fixture = fuzzy_fixture();
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let all = FuzzyPinyinOptions {
        rules: fuzzy_rule::ALL,
    };
    let cold = dictionary.query("zongguo", "zong'guo", NONE, all);
    assert!(contains(&cold, "中国"), "{:?}", words(&cold));
    let slot = fuzzy_cache_hash(fuzzy_rule::ALL, "zong'guo");
    let mut cached = dictionary.fuzzy_cache.get(&slot).expect("fuzzy slot");
    let mut marker = cached.candidates[0].clone();
    marker.word = "哨兵".into();
    cached.candidates.push(marker);
    dictionary.fuzzy_cache.insert(slot, cached);
    let warm = dictionary.query("zongguo", "zong'guo", NONE, all);
    assert!(contains(&warm, "哨兵"), "{:?}", words(&warm));
}

/// 原拼音 zong'guo 没有覆盖整个输入的词库行，整句「总国」只是替补；开了 z=zh 以后「中国」按模糊读法覆盖了整个输入，替补要让给它。不开模糊音时整句照旧排第一，原拼音自己有整词时也照旧精确在前。
#[test]
fn whole_key_fuzzy_rows_lead_a_sentence_that_stood_in_for_a_missing_word() {
    let fixture = Fixture::new();
    fixture
        .insert("zong", "总", 3_000)
        .insert("zhong", "中", 2_000)
        .insert("guo", "国", 2_000)
        .insert("zhong'guo", "中国", 1_000_000)
        .insert("zhong'guo", "种过", 50);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let z_zh = FuzzyPinyinOptions {
        rules: fuzzy_rule::Z_ZH,
    };

    let plain = dictionary.query("zongguo", "zong'guo", NONE, NO_FUZZY);
    assert_eq!(plain[0].word, "总国", "{:?}", words(&plain));
    assert_eq!(plain[0].source, CandidateSource::Generated);
    assert!(!contains(&plain, "中国"), "{:?}", words(&plain));

    let fuzzy = dictionary.query("zongguo", "zong'guo", NONE, z_zh);
    assert_eq!(
        words(&fuzzy[..3]),
        ["中国", "种过", "总国"],
        "{:?}",
        words(&fuzzy)
    );
    assert!(fuzzy[0].fuzzy && fuzzy[1].fuzzy);
    assert_eq!(fuzzy[0].canonical_pinyin, "zhong'guo");
    assert_eq!(fuzzy[2].source, CandidateSource::Generated);

    let exact = dictionary.query("zhongguo", "zhong'guo", NONE, z_zh);
    assert_eq!(exact[0].word, "中国", "{:?}", words(&exact));
    assert!(!exact[0].fuzzy);

    // 原拼音自己有整词时，哪怕权重低得多也仍是精确先于模糊。
    fixture.insert("zong'guo", "宗国", 10);
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let typed_word = dictionary.query("zongguo", "zong'guo", NONE, z_zh);
    assert_eq!(
        words(&typed_word[..2]),
        ["宗国", "中国"],
        "{:?}",
        words(&typed_word)
    );
    assert!(!typed_word[0].fuzzy && typed_word[1].fuzzy);
}

/// 让位只在整句是替补时发生：首行不是整句、或原拼音有覆盖整个输入的精确词库行（另一种切分的整词也算）时一行不动；补全出的更长词条不算覆盖。
#[test]
fn stand_in_sentence_yields_only_to_whole_input_fuzzy_rows() {
    let sentence = |word: &str| {
        let mut item = WordItem::new(
            "zong'guo",
            word,
            -9000,
            CandidateSource::Generated,
            "zong'guo",
        );
        item.sentence_association = true;
        item
    };
    let row = |pinyin: &str, word: &str, canonical: &str, fuzzy: bool| {
        let mut item = WordItem::new(pinyin, word, 100, CandidateSource::Database, canonical);
        item.fuzzy = fuzzy;
        item
    };

    let mut rows = vec![
        sentence("总国"),
        row("zong'guo", "总国务", "zong'guo'wu", false),
        row("zong'guo", "中国", "zhong'guo", true),
        row("zong'guo", "种过", "zhong'guo", true),
        row("zong", "总", "zong", false),
        row("zong", "中", "zhong", true),
    ];
    yield_stand_in_sentence_to_fuzzy_rows(&mut rows);
    assert_eq!(words(&rows), ["中国", "种过", "总国", "总国务", "总", "中"]);

    let mut answered = vec![
        sentence("总国"),
        row("zong'gu'o", "总古哦", "zong'gu'o", false),
        row("zong'guo", "中国", "zhong'guo", true),
    ];
    yield_stand_in_sentence_to_fuzzy_rows(&mut answered);
    assert_eq!(words(&answered), ["总国", "总古哦", "中国"]);

    let mut dictionary_first = vec![
        row("zong'guo", "宗国", "zong'guo", false),
        sentence("总国"),
        row("zong'guo", "中国", "zhong'guo", true),
    ];
    yield_stand_in_sentence_to_fuzzy_rows(&mut dictionary_first);
    assert_eq!(words(&dictionary_first), ["宗国", "总国", "中国"]);

    yield_stand_in_sentence_to_fuzzy_rows(&mut []);
}

#[test]
fn fuzzy_candidates_do_not_allocate_the_full_path_budget_up_front() {
    let fixture = fuzzy_fixture();
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let candidates = dictionary.fuzzy_candidates(
        "zong'guo",
        FuzzyPinyinOptions {
            rules: fuzzy_rule::ALL,
        },
    );

    assert_eq!(candidates.len(), 1);
    assert!(candidates.capacity() < FUZZY_PATH_BUDGET * FUZZY_ROW_LIMIT);
}

#[test]
fn fuzzy_candidate_rows_reuse_the_first_typed_reading_string() {
    let fixture = fuzzy_fixture();
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let options = FuzzyPinyinOptions {
        rules: fuzzy_rule::ALL,
    };
    let _ = dictionary.fuzzy_candidates("zong'guo", options);
    dictionary.fuzzy_cache.clear();
    // 两个前缀页都在行缓存里，命中时不再展开路径，投影的行与缓存页共用读音、完整拼音和词面（#10457），剩下的申请都不随行数增加。
    let skipped = super::super::fuzzy_row_projection_tests::skipped_path_allocations(
        &dictionary,
        "zong'guo",
        options,
    );
    let (_, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let _ = dictionary.fuzzy_candidates("zong'guo", options);
    });
    // un-ong 让 zong 多出 zun 一条展开路径，路径数随之翻倍。
    assert_eq!(skipped, 24, "两个前缀展开路径要申请的次数");
    assert_eq!(
        allocations, 7,
        "模糊候选重复复制了读音、文字字段或查询键: {allocations}"
    );
}

/// test_fuzzy_pinyin.cpp:265-270: two hundred warm fuzzy queries stay well inside the reference's five-second budget.
#[test]
fn two_hundred_warm_fuzzy_queries_stay_under_budget() {
    let fixture = fuzzy_fixture();
    let mut dictionary = QuanpinDictionary::new(&fixture.paths);
    let all = FuzzyPinyinOptions {
        rules: fuzzy_rule::ALL,
    };
    assert!(contains(
        &dictionary.query("zongguo", "zong'guo", NONE, all),
        "中国"
    ));
    let started = std::time::Instant::now();
    for _ in 0..200 {
        assert!(contains(
            &dictionary.query("zongguo", "zong'guo", NONE, all),
            "中国"
        ));
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}
