use super::*;

// ---- Pure helpers ----

#[test]
fn codes_follow_the_keypad() {
    assert_eq!(encode("ni'hao"), "64426");
    assert_eq!(encode("zhuang"), "948264");
    assert_eq!(digits_for_word("OK"), "65");
    assert_eq!(digits_for_word("ogham"), "64426");
    assert_eq!(digits_for_word("don't"), "");
    assert_eq!(digits_for_word("café"), "");
    assert!(word_matches_digits("OK", "65"));
    assert!(word_matches_digits("ogham", "64426"));
    assert!(!word_matches_digits("ogham", "64427"));
    assert!(!word_matches_digits("don't", "3668"));
    assert!(!word_matches_digits("ogham", "644260"));
}

#[test]
fn initials_codes_take_one_initial_per_digit() {
    assert_eq!(initials_codes("68", 1024).unwrap(), ["mt", "nt", "ot"]);
    // 4 上的 i、8 上的 u 和 v 不起头任何音节。
    assert_eq!(initials_codes("48", 1024).unwrap(), ["gt", "ht"]);
    assert_eq!(initials_codes("2356", 1024).unwrap().len(), 3 * 3 * 3 * 3);
    assert!(initials_codes("2356", 1024)
        .unwrap()
        .contains(&"cflm".to_string()));
    assert_eq!(initials_codes("99999", 1024).unwrap().len(), 1024);
    assert!(initials_codes("999999", 1024).is_none(), "past the limit");
    assert!(initials_codes("61", 1024).is_none(), "1 spells no letter");
}

#[test]
fn initials_apply_only_when_every_digit_can_be_a_syllable() {
    assert!(
        !initials_apply(1, &[]),
        "one digit already completes by its initial"
    );
    assert!(initials_apply(2, &[]));
    assert!(initials_apply(2, &[1]));
    assert!(initials_apply(5, &[1, 2, 3, 4]));
    assert!(
        initials_apply(3, &[1, 2, 3]),
        "a trailing split after one digit"
    );
    assert!(!initials_apply(3, &[2]), "94'2: 94 is one syllable");
    assert!(!initials_apply(2, &[2]), "68': 68 is one syllable");
    assert!(!initials_apply(3, &[1]), "6'84: 84 is one syllable");
}

#[test]
fn letter_prefixes_stop_at_the_budget() {
    assert_eq!(letter_prefixes("6", 64), ["m", "n", "o"]);
    let prefixes = letter_prefixes("64426", 64);
    assert_eq!(prefixes.len(), 27);
    assert_eq!(prefixes.first().map(String::as_str), Some("mgg"));
    assert_eq!(prefixes.last().map(String::as_str), Some("oii"));
    assert_eq!(letter_prefixes("79", 64).len(), 16);
    assert!(letter_prefixes("1", 64).is_empty());
    assert!(letter_prefixes("", 64).is_empty());
}

#[test]
fn letter_prefixes_do_not_allocate_discarded_intermediate_levels() {
    let (_, allocations) =
        crate::ime::personal_rerank::allocations::count(|| letter_prefixes("64426", 64));
    assert!(
        allocations <= 30,
        "letter prefix expansion allocated {allocations} buffers"
    );
}

#[test]
fn paths_prefer_fewer_syllables_then_a_complete_tail() {
    let table = SpellingTable::new(&["ni", "mi", "o", "ma", "hao", "gao"]);
    // Fewer syllables first; an incomplete piece (`g`, `h`) may only end the path.
    assert_eq!(
        table.paths("64"),
        [vec!["mi"], vec!["ni"], vec!["o", "g"], vec!["o", "h"]]
    );
    // `o` is a syllable, `m` and `n` are only pieces of one: a complete tail comes first at equal length.
    assert_eq!(table.paths("6"), [vec!["o"], vec!["m"], vec!["n"]]);
    let paths = table.paths("64426");
    assert_eq!(
        paths[..4],
        [
            vec!["mi", "gao"],
            vec!["mi", "hao"],
            vec!["ni", "gao"],
            vec!["ni", "hao"]
        ]
    );
    // A piece may only end the path: `ni'ha'o` would need `ha`, which is not a syllable here.
    assert_eq!(paths.len(), 4);
    assert!(table.paths("11").is_empty());
}

#[test]
fn unreadable_paths_do_not_reserve_each_offset_page() {
    let table = SpellingTable::new(&["ni", "mi", "o"]);
    let digits = "1".repeat(32);
    let (paths, allocations) =
        crate::ime::personal_rerank::allocations::count(|| table.paths(&digits));
    assert!(paths.is_empty());
    assert!(
        allocations <= 2,
        "死路偏移不应逐偏移申请路径页：{allocations}"
    );
}

#[test]
fn paths_keep_at_most_the_limit_per_offset() {
    let table = SpellingTable::new(&["m", "n", "o"]);
    let paths = table.paths("66666");
    assert_eq!(paths.len(), PATH_LIMIT);
    assert_eq!(paths[0], ["m", "m", "m", "m", "m"]);
    assert!(paths.iter().all(|path| path.len() == 5));
}

#[test]
fn the_limit_keeps_frequent_syllables_rather_than_early_letters() {
    let table = SpellingTable::new(&["xi", "yi", "dian"]);
    let weights = HashMap::from([
        ("xi".to_string(), 1_000),
        ("yi".to_string(), 1_000_000),
        ("dian".to_string(), 10_000),
    ]);
    let prior = SyllablePrior::from_weights(&table.syllables, &weights);
    // 94 3426 重复七次，每个位置都要截到 48 条：按字典序截断时第一个音节全是 xi，一点一点……不在里面。
    let digits = "943426".repeat(7);
    let paths = table.split_paths(&digits, &[], &prior);
    assert_eq!(paths.len(), PATH_LIMIT);
    assert_eq!(paths[0], ["yi", "dian"].repeat(7));
    assert!(table
        .split_paths(&digits, &[], &SyllablePrior::default())
        .iter()
        .all(|path| path[0] == "xi"));
}

#[test]
fn a_prefix_scores_as_its_best_syllable() {
    let table = SpellingTable::new(&["shi", "si", "ran"]);
    let weights = HashMap::from([("shi".to_string(), 5_000), ("si".to_string(), 50)]);
    let prior = SyllablePrior::from_weights(&table.syllables, &weights);
    // 分母是各音节权重之和，没有单字行的 ran 按 1 算：5000 + 50 + 1。
    let total = 5_051f64;
    assert_eq!(prior.score("s"), (5_000f64 / total).ln());
    assert_eq!(prior.score("sh"), (5_000f64 / total).ln());
    assert_eq!(prior.score("si"), (50f64 / total).ln());
    assert_eq!(prior.score("ran"), (1f64 / total).ln());
}

#[test]
fn sentences_from_different_paths_compare_without_the_phrase_bonus() {
    let bonus = (PHRASE_LENGTH_BONUS * 1000.0) as i64;
    // 五个音节的读法每个音节都在词组里，多拿一份奖励；扣掉之后四个音节的读法分更高就该排在前面。
    let mut longer = item(
        "洗噩梦算吗",
        "9436364782662",
        5 * bonus - 30_000,
        CandidateSource::Generated,
    );
    longer.canonical_pinyin = "xi'e'meng'suan'ma".into();
    let mut shorter = item(
        "这能算吗",
        "9436364782662",
        4 * bonus - 20_000,
        CandidateSource::Generated,
    );
    shorter.canonical_pinyin = "zhe'neng'suan'ma".into();
    assert!(longer.weight > shorter.weight);
    assert_eq!(
        ranked(vec![longer, shorter], false),
        ["这能算吗", "洗噩梦算吗"]
    );
    // 词库行不带这份奖励，按原权重比。
    let mut word = item("西安", "9426", 500, CandidateSource::Database);
    word.canonical_pinyin = "xi'an".into();
    assert_eq!(comparable_weight(&word), 500);
}

/// 每词插入代价由词网格计入，跨切分比较不能再扣一次。
#[test]
fn phrase_insertion_cost_is_not_deducted_again_across_paths() {
    let bonus = (PHRASE_LENGTH_BONUS * 1000.0) as i64;
    let sentence = |word: &str, pinyin: &str, words: &[&str], weight: i64| {
        let mut row = item(
            word,
            "64646484268966566262",
            weight,
            CandidateSource::Generated,
        );
        row.canonical_pinyin = pinyin.into();
        row.sentence_words = words.iter().map(|word| (*word).to_owned()).collect();
        row
    };
    // 两句都是六个音节；输入分已含三份和两份词组插入代价，九键只扣相同的六份音节奖励。
    let phrases = sentence(
        "匿名天佑龙马",
        "ni'ming'tian'you'long'ma",
        &["匿名", "天佑", "龙马"],
        40_000 - 3 * bonus,
    );
    let plain = sentence(
        "你明天有空吗",
        "ni'ming'tian'you'kong'ma",
        &["你", "明天", "有空", "吗"],
        30_000 - 2 * bonus,
    );
    assert_eq!(comparable_weight(&phrases), 40_000 - 9 * bonus);
    assert_eq!(comparable_weight(&plain), 30_000 - 8 * bonus);
    assert_eq!(
        ranked(vec![phrases, plain], false),
        ["你明天有空吗", "匿名天佑龙马"]
    );
}

#[test]
fn seeds_take_distinct_prefixes_then_keep_old_ones_that_still_fit() {
    let digits = encode("wo'men'yi'qi");
    let full = |word: &str, pinyin: &str| {
        let mut row = item(word, &digits, 100, CandidateSource::Generated);
        row.canonical_pinyin = pinyin.into();
        row
    };
    let mut fuzzy = full("我们一起", "wo'men'yi'qi");
    fuzzy.fuzzy = true;
    let candidates = vec![
        fuzzy,
        full("我们一起", "wo'men'yi'qi"),
        // 和上一行只差最后一个音节，前半截相同，不再当一条种子。
        full("我们一批", "wo'men'yi'pi"),
        // 只覆盖一部分数字的行不算。
        item("我们", "96636", 100, CandidateSource::Database),
        full("我们洗漆", "wo'men'xi'qi"),
    ];
    let previous = vec![
        // 和这次的第一条完全相同：直接挪过来，不复制。
        "wo'men'yi'qi".to_owned(),
        // 前半截对不上数字。
        "ni'men".to_owned(),
        "wo'men'yi'pi'a".to_owned(),
    ];
    let mut previous = previous;
    let reused = previous[0].as_ptr();
    let mut seeds = vec!["stale".to_owned()];
    next_seeds(&candidates, &digits, &mut previous, &mut seeds);
    assert_eq!(seeds, ["wo'men'yi'qi", "wo'men'xi'qi", "wo'men'yi'pi'a"]);
    assert_eq!(seeds[0].as_ptr(), reused);
    assert!(previous.is_empty());
    // 没有覆盖全部数字的行时全靠留下来的种子。
    next_seeds(&[], &digits, &mut vec!["wo'men'yi".to_owned()], &mut seeds);
    assert_eq!(seeds, ["wo'men'yi"]);
}

#[test]
fn seed_prefixes_fit_digits_syllable_by_syllable() {
    assert_eq!(seed_prefix("wo'men'yi"), "wo'men");
    assert_eq!(seed_prefix("wo"), "");
    let digits = encode("wo'men'yi'qi");
    assert_eq!(fitting_syllables("wo'men", &digits), (2, 5, true));
    // ne 的 63 也是 men 的开头，接下来的 yi 就对不上了。
    assert_eq!(fitting_syllables("wo'ne'yi", &digits), (2, 4, false));
    assert_eq!(fitting_syllables("wo'mo", &digits), (1, 2, false));
    assert_eq!(fitting_syllables("", &digits), (0, 0, true));
    assert_eq!(fitting_syllables("wo'men'yi'qi'a", &digits), (4, 9, false));
}

#[test]
fn seeded_paths_extend_the_fitting_prefix_with_tail_splits() {
    let table = SpellingTable::new(&["wo", "men", "yi", "qi", "xi", "pi"]);
    let prior = SyllablePrior::default();
    let remaining = encode("wo'men'yi'qi");
    let mut alternatives = vec![path(&["wo", "men", "xi", "pi"])];
    seeded_paths(
        &mut alternatives,
        // 第二条的前半截对不上数字，不加。
        &["wo'men'yi".to_owned(), "xi'men'yi".to_owned()],
        &remaining,
        &table,
        &prior,
    );
    // 种子去掉最后一个音节剩 wo'men，余下的 9474 按切分先后取前三条，已经在的不重复。
    assert_eq!(
        alternatives,
        [
            path(&["wo", "men", "xi", "pi"]),
            path(&["wo", "men", "xi", "qi"]),
            path(&["wo", "men", "yi", "pi"]),
        ]
    );
    // 前半截正好拼完全部数字时加它自己。
    let mut whole = Vec::new();
    seeded_paths(
        &mut whole,
        &["wo'men'yi'qi'a".to_owned()],
        &remaining,
        &table,
        &prior,
    );
    assert_eq!(whole, [path(&["wo", "men", "yi", "qi"])]);
}

/// 「吃饭」之后再按 `22`，种子 chi'fan 去掉末音节接 `32622` 的三条尾段按频度是 dao'ba、dan'ba、dao'ca，fan'ba 排第四；种子的末音节 fan 整个拼得出，再接一条以它开头的尾段，「吃饭吧」的切分就不丢。
#[test]
fn seed_tails_keep_the_seed_last_syllable_when_it_is_spelled_in_full() {
    let table = crate::nine_key::decoding::spelling_table(KeyGrid::NineKey);
    let prior = table.shipped_prior();
    let remaining = encode("chi'fan'ba");
    let seeds = ["chi'fan".to_owned()];
    let tail = &remaining[encode("chi").len()..];
    assert!(!table
        .split_paths_limited(tail, &[], &prior, SEED_TAIL_LIMIT)
        .contains(&path(&["fan", "ba"])));
    let mut alternatives = Vec::new();
    seeded_paths(&mut alternatives, &seeds, &remaining, table, &prior);
    assert!(alternatives.contains(&path(&["chi", "fan", "ba"])));
    assert_eq!(alternatives.len(), SEED_TAIL_LIMIT + 1);
}

/// 种子接尾段时只取频度最高的 `SEED_TAIL_LIMIT` 条，两个音节各有一对读法（ma/na、ji/li）时四种组合留三种。只按最常用的一个字估频度时（dict-v2.0.32 的单字权重），吗 比 那 高 1.5%，尾段取 ma'ji、na'ji、ma'li，na'li 排第四；内嵌的音节频度表里 na 远比 ma 常见，na'li 留在尾段里。
#[test]
fn seed_tails_keep_a_reading_whose_best_character_barely_loses() {
    let table = crate::nine_key::decoding::spelling_table(KeyGrid::NineKey);
    let remaining = encode("wo'men'jin'tian'qu'na'li");
    let seeds = ["wo'men'jin'tian'qu'na".to_owned()];
    let wanted = path(&["wo", "men", "jin", "tian", "qu", "na", "li"]);
    let tails = |prior: &SyllablePrior| {
        let mut alternatives = Vec::new();
        seeded_paths(&mut alternatives, &seeds, &remaining, table, prior);
        alternatives
    };
    // dict-v2.0.32 各音节最常用的那个字的权重；末尾的 ji 按前缀取以它开头的 jiu 的频度，jiu 的权重是编的。
    let best: HashMap<String, i64> = [
        ("na", 5_580_163),
        ("ma", 5_664_547),
        ("li", 7_995_093),
        ("ji", 2_726_986),
        ("jiu", 8_500_000),
    ]
    .into_iter()
    .map(|(syllable, weight)| (syllable.to_owned(), weight))
    .collect();
    assert!(!tails(&SyllablePrior::from_weights(&table.syllables, &best)).contains(&wanted));
    assert!(tails(&table.shipped_prior()).contains(&wanted));
}

#[test]
fn shipped_syllable_frequency_covers_every_spelling_and_names_its_source() {
    // 第一行是生成器写下的来源 `msime-dict-build syllable-frequency --pinyin <db>` 的 sha256，必须等于桌面词库锁固定的那份 msime-pinyin.db：换锁时没有重新生成这张表，或者表取自别的词库，这里就失败。表的内容是否真由那份词库算出，由 dict-builder 的 `shipped_table_is_rebuilt_from_the_locked_dictionary`（要 `MSIME_EVAL_RESOURCES`，CI 的 Rust engine 作业按锁下载那份词库后运行它）逐字节核对。
    let source = SYLLABLE_FREQUENCY
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("# msime-pinyin.db sha256="))
        .expect("source line");
    let lock: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../tests/fixtures/pinyin-parity/baseline.json"
    ))
    .expect("pinned reference baseline parses");
    let locked = lock["engine_lock_resources"]["msime-pinyin.db"]
        .as_str()
        .expect("the lock pins msime-pinyin.db");
    assert_eq!(
            source, locked,
            "syllable_frequency.tsv was generated from another msime-pinyin.db than resources/desktop-dictionary.lock.json pins; rerun `msime-dict-build syllable-frequency --pinyin <the locked msime-pinyin.db>`"
        );
    // 只缺 jv、lue 这类别写：词库行记在 ju、lve 这些正写下，原先现查单字时别写同样查不到、按 1 算。
    let weights = shipped_syllable_frequency();
    let mut missing: Vec<&str> = crate::nine_key::decoding::spelling_table(KeyGrid::NineKey)
        .syllables
        .iter()
        .map(|(syllable, _)| syllable.as_str())
        .filter(|syllable| weights.get(*syllable).is_none_or(|weight| *weight <= 0))
        .collect();
    missing.sort_unstable();
    assert_eq!(
        missing,
        ["jv", "jve", "lue", "nue", "qv", "qve", "xv", "xve", "yv", "yve"]
    );
}

/// dict-v2.0.39 的单字行记的是字单用的次数：wu 前三个字（无 五 伍）合计 1131635，yu（与 于 雨）18021628，「午」根本不在前三。种子 wo'men'ji'ge'ren 接 `94298` 的三条尾段只按单字估时是 xia'yu、xia'zu、zha'yu，「我们几个人下午一起去吃饭」的 xia'wu 排第五被丢掉，之后每一键都接不回来，首选成了「下雨」。音节频度表把 下午、午饭 里的 wu 也算上，xia'wu 留在前三。
#[test]
fn seed_tails_keep_a_syllable_that_mostly_occurs_inside_words() {
    // 完整音节也按前缀取以它开头的音节里最高的频度，所以 xu 沾 xue、zu 沾 zuo、yu 沾 yue 的光。
    let table = SpellingTable::new(&["xia", "zha", "wu", "yu", "yue", "xu", "xue", "zu", "zuo"]);
    let tail = encode("xia'wu");
    let wanted = path(&["xia", "wu"]);
    // dict-v2.0.39 各音节权重最高的三个单字之和，即原先的音节频度口径。
    let characters: HashMap<String, i64> = [
        ("xia", 4_490_788),
        ("zha", 175_682),
        ("wu", 1_131_635),
        ("yu", 18_021_628),
        ("yue", 6_441_425),
        ("xu", 271_070),
        ("xue", 1_673_519),
        ("zu", 685_682),
        ("zuo", 7_592_605),
    ]
    .into_iter()
    .map(|(syllable, weight)| (syllable.to_owned(), weight))
    .collect();
    let tails = |weights: &HashMap<String, i64>| {
        let prior = SyllablePrior::from_weights(&table.syllables, weights);
        table.split_paths_limited(&tail, &[], &prior, SEED_TAIL_LIMIT)
    };
    // 只按单字：xia'yu、xia'zu、xia'xu，xia'wu 排第四。
    assert!(!tails(&characters).contains(&wanted));
    assert!(tails(shipped_syllable_frequency()).contains(&wanted));
}

/// 末尾只按了一个音节开头的数字、没有覆盖全部数字的行时，种子留着；组字结束时清空。
#[test]
fn seeds_survive_a_partial_syllable_and_end_with_the_composition() {
    let fixture = fixture();
    let mut session = open(&fixture.paths, false, EnglishInputOptions::default());
    type_digits(&mut session, "64426");
    assert!(session.sentence_seeds.contains(&"ni'hao".to_owned()));
    type_digits(&mut session, "3");
    assert!(session.sentence_seeds.contains(&"ni'hao".to_owned()));
    session.command(Command::Cancel);
    assert!(session.sentence_seeds.is_empty());
}

#[test]
fn query_key_scan_uses_no_temporary_heap_state() {
    let alternatives = vec![vec!["ni".to_owned(), "hao".to_owned()]];
    let (found, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        query_key_is_new(&alternatives, 0, "ni'hao", None)
    });

    assert!(found);
    assert_eq!(allocations, 0);
}

#[test]
fn spellings_sort_by_digits_covered_within_the_limit() {
    let table = SpellingTable::new(&[
        "ga", "gan", "gang", "gao", "ha", "han", "hang", "hao", "ni", "a", "ai",
    ]);
    let prior = SyllablePrior::default();
    // 覆盖三位数字的音节里，正好三键拼完的 gan、gao、han、hao 在要补第四键的 gang、hang 前面。
    assert_eq!(
        table.spellings_for("426", 2, None, &prior),
        ["gan", "gao", "han", "hao", "gang", "hang", "ga", "ha"]
    );
    // 已经锁定了 `DIGIT_LIMIT - 1` 位时，只有一位就拼完的音节还放得下。
    assert_eq!(
        table.spellings_for("2", DIGIT_LIMIT - 1, None, &prior),
        ["a"]
    );
    assert!(table.spellings_for("", 0, None, &prior).is_empty());
    // 在两个数字之后切开，就排除了所有跨过这个位置的音节。
    assert_eq!(table.spellings_for("426", 0, Some(2), &prior), ["ga", "ha"]);
}

#[test]
fn spellings_put_exact_syllables_first_then_frequent_ones() {
    // #6654：`74` 下正好两键的 qi、si、ri、pi 先列，按单字频度排；要补键的排在后面，补一键的 shi、pie、pin、qia 在补两键的 pian、qian、ping、piao 前面，同样长的按频度排。
    let table = SpellingTable::new(&[
        "pi", "pian", "piao", "pie", "pin", "ping", "qi", "qia", "qian", "ri", "shi", "si",
    ]);
    let weights: HashMap<String, i64> = [
        ("shi", 9_000),
        ("qi", 5_000),
        ("si", 3_000),
        ("ri", 2_000),
        ("pi", 1_000),
        ("pian", 800),
        ("qian", 700),
        ("ping", 600),
    ]
    .into_iter()
    .map(|(syllable, weight)| (syllable.to_owned(), weight))
    .collect();
    let prior = SyllablePrior::from_weights(&table.syllables, &weights);
    assert_eq!(
        table.spellings_for("74", 0, None, &prior),
        ["qi", "si", "ri", "pi", "shi", "pie", "pin", "qia", "pian", "qian", "ping", "piao"]
    );
}

#[test]
fn complete_two_digit_readings_precede_longer_completions() {
    let table = SpellingTable::new(&["pi", "pian", "piao", "pie", "qi", "ri", "shi", "si"]);
    let choices = table.spellings_for("74", 0, None, &SyllablePrior::default());
    assert_eq!(&choices[..4], ["pi", "qi", "ri", "si"]);
}

#[test]
fn one_digit_keeps_predictive_readings_ahead_of_single_letter_syllables() {
    let table = SpellingTable::new(&["ma", "mi", "o"]);
    assert_eq!(
        table.spellings_for("6", 0, None, &SyllablePrior::default()),
        ["ma", "mi", "o"]
    );
}
