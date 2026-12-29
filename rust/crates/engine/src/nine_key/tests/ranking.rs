use super::*;

#[test]
fn refresh_tail_is_borrowed_from_digits() {
    assert_eq!(remaining_digits("64426", 2), "426");
}

#[test]
fn path_key_builder_reuses_existing_string_storage() {
    let path = vec!["hao".to_owned(), "ma".to_owned()];
    let mut key = String::with_capacity(32);
    append_path_key(&mut key, "ni", &path);
    assert_eq!(key, "ni'hao'ma");

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        append_path_key(&mut key, "ni", &path);
    });

    assert_eq!(key, "ni'hao'ma");
    assert_eq!(allocations, 0);
}

#[test]
fn candidate_word_lookup_scans_existing_rows() {
    let candidates = vec![item("old", "653", 1, CandidateSource::EnglishDictionary)];
    assert!(has_candidate_word(&candidates, "old"));
    assert!(!has_candidate_word(&candidates, "older"));
}

#[test]
fn push_ranked_defers_leading_capacity_until_a_candidate_exists() {
    let mut candidates = Vec::new();
    let mut leading = LeadingMap::default();
    assert_eq!(leading.capacity(), 0);

    push_ranked(
        &mut candidates,
        &mut leading,
        item("你", "64", 1, CandidateSource::Database),
        false,
        false,
        KeyGrid::NineKey,
    );

    assert_eq!(candidates.len(), 1);
    assert!(leading.capacity() >= CANDIDATE_LIMIT);
}

#[test]
fn push_ranked_leading_map_allocation_profile() {
    let rows: Vec<_> = (0..256)
        .map(|index| {
            item(
                &format!("合成词{index}"),
                "64426",
                index,
                CandidateSource::Database,
            )
        })
        .collect();
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let mut candidates = Vec::new();
        let mut leading = LeadingMap::default();
        for row in rows.iter().cloned() {
            push_ranked(
                &mut candidates,
                &mut leading,
                row,
                false,
                false,
                KeyGrid::NineKey,
            );
        }
    });
    eprintln!("push-ranked-leading allocations: {allocations}");
    assert!(allocations < 700, "leading map allocations: {allocations}");
}

#[test]
fn leading_slot_keeps_distinct_words_when_hashes_collide() {
    let candidates = vec![
        item("甲", "64", 1, CandidateSource::Database),
        item("乙", "64", 2, CandidateSource::Database),
    ];
    let first = LeadingEntry {
        candidate: 0,
        key: rank_key(&candidates[0], false, false, KeyGrid::NineKey),
    };
    let second = LeadingEntry {
        candidate: 1,
        key: rank_key(&candidates[1], false, false, KeyGrid::NineKey),
    };
    let mut slot = LeadingSlot::One(first);
    slot.insert(second);
    assert!(slot.find(&candidates, "甲").is_some());
    assert!(slot.find(&candidates, "乙").is_some());
    assert!(slot.find(&candidates, "丙").is_none());
}

#[test]
fn unique_word_retain_keeps_the_first_sorted_row() {
    let mut candidates = vec![
        item("你", "644", 10, CandidateSource::Database),
        item("你", "64", 1, CandidateSource::Generated),
        item("泥", "64", 2, CandidateSource::Database),
    ];
    retain_unique_words(&mut candidates);
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.word.as_str())
            .collect::<Vec<_>>(),
        ["你", "泥"]
    );
}

#[test]
fn short_unique_word_retain_avoids_temporary_heap_state() {
    let mut candidates = vec![
        item("你", "644", 10, CandidateSource::Database),
        item("你", "64", 1, CandidateSource::Generated),
        item("泥", "64", 2, CandidateSource::Database),
    ];
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        retain_unique_words(&mut candidates);
    });

    assert_eq!(allocations, 0);
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.word.as_str())
            .collect::<Vec<_>>(),
        ["你", "泥"]
    );
}

#[test]
fn query_key_lookup_deduplicates_paths_and_hashed_keys() {
    let alternatives = vec![
        vec!["ni".to_owned(), "hao".to_owned()],
        vec!["ni".to_owned(), "hao".to_owned()],
    ];
    assert!(query_key_is_new(&alternatives, 0, "ni'hao", None));
    assert!(!query_key_is_new(&alternatives, 1, "ni'hao", None));

    let mut queried = HashSet::new();
    assert!(query_key_is_new(&alternatives, 0, "ni'hao", Some(&queried)));
    queried.insert("ni'hao".to_owned());
    assert!(!query_key_is_new(
        &alternatives,
        1,
        "ni'hao",
        Some(&queried)
    ));
}

#[test]
fn query_key_dedup_switches_to_hashing_after_small_batch_boundary() {
    let alternatives = (0..=SMALL_QUERY_KEY_BATCH)
        .map(|index| vec![format!("syllable-{}", index % 32)])
        .collect::<Vec<_>>();
    let mut queried = (alternatives.len() > SMALL_QUERY_KEY_BATCH)
        .then(|| HashSet::with_capacity(alternatives.len()));
    let mut unique = 0;
    for (index, path) in alternatives.iter().enumerate() {
        let key = path[0].as_str();
        if query_key_is_new(&alternatives, index, key, queried.as_ref()) {
            unique += 1;
            if let Some(seen) = queried.as_mut() {
                seen.insert(key.to_owned());
            }
        }
    }
    assert_eq!(unique, 32);
    assert!(queried.is_some());
}

#[test]
fn candidates_rank_by_coverage_then_dictionary_rows() {
    let mut fuzzy = item("泥", "64", 900, CandidateSource::Database);
    fuzzy.fuzzy = true;
    let mut candidates = vec![
        item("你", "64", 100, CandidateSource::Database),
        item("米好", "64426", -19113, CandidateSource::Generated),
        fuzzy,
        item("米", "64", 50, CandidateSource::UserDatabase),
        item("你好", "64426", 1000, CandidateSource::Database),
        item("你", "64", 10, CandidateSource::Database),
    ];
    rank_candidates(&mut candidates, false, false, None, KeyGrid::NineKey);
    let words: Vec<_> = candidates.iter().map(|item| item.word.as_str()).collect();
    assert_eq!(words, ["你好", "米好", "你", "米", "泥"]);
    assert_eq!(candidates[2].weight, 100);
}

#[test]
fn without_a_split_a_completion_keeps_its_weight_over_an_exact_syllable() {
    // `3` alone: 的 completes d to de, 额 spells e exactly; the more common word still leads.
    let rows = vec![
        spelled("额", "3", "e", 10, CandidateSource::Database),
        spelled("的", "3", "de", 1000, CandidateSource::Database),
    ];
    assert_eq!(ranked(rows, false), ["的", "额"]);
}

#[test]
fn a_synthesised_exact_row_never_leads_a_dictionary_completion() {
    for prefer_exact in [false, true] {
        let rows = vec![
            spelled("额", "3", "e", 99_999, CandidateSource::Generated),
            spelled("的", "3", "de", 1000, CandidateSource::Database),
        ];
        assert_eq!(
            ranked(rows, prefer_exact),
            ["的", "额"],
            "prefer_exact {prefer_exact}"
        );
    }
}

#[test]
fn after_a_split_an_exact_reading_leads_a_completion() {
    // `94'26`: 西安 spells xi'an to its end, 自从 has to be completed to zi'cong.
    let rows = vec![
        spelled("自从", "9426", "zi'cong", 5000, CandidateSource::Database),
        spelled("西安", "9426", "xi'an", 100, CandidateSource::Database),
    ];
    assert_eq!(ranked(rows.clone(), true), ["西安", "自从"]);
    assert_eq!(ranked(rows, false), ["自从", "西安"]);
}

/// `rank_candidates` 之后再按首页调序，与 `refresh` 的顺序相同（打了切分时不折算），首页按默认的行数。
fn ranked_on_page(mut candidates: Vec<WordItem>, prefer_exact: bool) -> Vec<String> {
    rank_candidates(&mut candidates, prefer_exact, false, None, KeyGrid::NineKey);
    if !prefer_exact {
        discount_completions_on_first_page(
            &mut candidates,
            DEFAULT_FIRST_PAGE_ROWS,
            0,
            KeyGrid::NineKey,
        );
    }
    candidates
        .into_iter()
        .map(|item| item.word.into_string())
        .collect()
}

#[test]
fn without_a_split_a_completion_competes_with_a_spelled_phrase_at_a_fraction_of_its_weight() {
    // `2443`：挨个 拼满 ai'ge，吃饭 要把 f 补成 fan。没打切分时，首页里 吃饭 按权重的 `COMPLETION_WEIGHT_RATIO` 分之一和 挨个 比；打了切分时 `rank_key` 已经把它整个排在后面。
    let ratio = COMPLETION_WEIGHT_RATIO;
    let rows = |chifan: i64| {
        vec![
            spelled("吃饭", "2443", "chi'fan", chifan, CandidateSource::Database),
            spelled("挨个", "2443", "ai'ge", 1000, CandidateSource::Database),
        ]
    };
    assert_eq!(
        ranked_on_page(rows(1000 * ratio - 1), false),
        ["挨个", "吃饭"]
    );
    assert_eq!(ranked_on_page(rows(1000 * ratio), false), ["挨个", "吃饭"]);
    assert_eq!(
        ranked_on_page(rows(1000 * ratio + 1), false),
        ["吃饭", "挨个"]
    );
    assert_eq!(
        ranked_on_page(rows(1000 * ratio * 1000), true),
        ["挨个", "吃饭"]
    );
}

#[test]
fn without_a_spelled_phrase_on_the_first_page_nothing_is_discounted() {
    // `3`：的 de 是补全，额 e 拼满了，但数字拼不出多音节词，照旧按权重。`536`：可能 ke'neng 和 冷（len 补成 leng）都是补全，拼满的只有单字 肯，也照旧按权重。
    let rows = vec![
        spelled("额", "3", "e", 99, CandidateSource::Database),
        spelled("的", "3", "de", 100, CandidateSource::Database),
    ];
    assert_eq!(ranked_on_page(rows, false), ["的", "额"]);
    let rows = vec![
        spelled("肯", "536", "ken", 40_000, CandidateSource::Database),
        spelled("冷", "536", "leng", 113_000, CandidateSource::Database),
        spelled(
            "可能",
            "536",
            "ke'neng",
            5_500_000,
            CandidateSource::Database,
        ),
    ];
    assert_eq!(ranked_on_page(rows, false), ["可能", "冷", "肯"]);
}

#[test]
fn completions_compare_with_each_other_at_their_own_weights() {
    // `9482`：猪啊 zhu'a 拼满了，折算生效。主编 zhu'bian 和 装（zhua 补成 zhuang）都是补全，彼此仍按原权重比，单音节的 装 不会越过更常用的 主编；拼满的单字 抓 按倍数排到前面。
    let rows = vec![
        spelled(
            "主编",
            "9482",
            "zhu'bian",
            10_000_000,
            CandidateSource::Database,
        ),
        spelled("装", "9482", "zhuang", 3_000_000, CandidateSource::Database),
        spelled(
            "抓",
            "9482",
            "zhua",
            10_000_000 / COMPLETION_WEIGHT_RATIO + 1,
            CandidateSource::Database,
        ),
        spelled("猪啊", "9482", "zhu'a", 500, CandidateSource::Database),
    ];
    assert_eq!(ranked_on_page(rows, false), ["抓", "主编", "装", "猪啊"]);
}

#[test]
fn the_discount_keeps_the_first_page_and_the_rest_of_the_list() {
    // `266`：覆盖三个数字的单字有几百个，大半权重为 0。从、聪（con 补成 cong）和 按钮、澳门 都是补全，彼此按原权重比；阿莫 a'mo 拼满了，乘倍数之后排到 从 之后、按钮 之前。折算只在首页里调序，首页以外一行不动。
    let mut rows = vec![
        spelled("从", "266", "cong", 30_000_000, CandidateSource::Database),
        spelled("聪", "266", "cong", 130_000, CandidateSource::Database),
        spelled(
            "阿莫",
            "266",
            "a'mo",
            30_000_000 / COMPLETION_WEIGHT_RATIO - 1,
            CandidateSource::Database,
        ),
        spelled("匆", "266", "cong", 60_000, CandidateSource::Database),
        spelled("丛", "266", "cong", 40_000, CandidateSource::Database),
        spelled("按钮", "266", "an'niu", 500_000, CandidateSource::Database),
        spelled("澳门", "266", "ao'men", 300_000, CandidateSource::Database),
        spelled(
            "不那么",
            "266",
            "bu'na'me",
            20_000,
            CandidateSource::Database,
        ),
    ];
    for offset in 0..200 {
        let word = char::from_u32(0x3400 + offset).unwrap().to_string();
        rows.push(spelled(&word, "266", "cong", 0, CandidateSource::Database));
    }
    let before = ranked(rows.clone(), false);
    let shown = ranked_on_page(rows, false);
    let page = DEFAULT_FIRST_PAGE_ROWS;
    assert_eq!(shown[..page], ["从", "阿莫", "按钮", "澳门", "聪", "匆"]);
    let mut sorted_shown = shown[..page].to_vec();
    let mut sorted_before = before[..page].to_vec();
    sorted_shown.sort();
    sorted_before.sort();
    assert_eq!(sorted_shown, sorted_before);
    assert_eq!(shown[page..], before[page..]);
}

#[test]
fn initials_rows_keep_their_seats_and_no_row_passes_them() {
    // 吃饭 按原权重领先；首页调序把它挪到完整读法之后，但只在简拼行之前的那几行里挪，简拼行 不会过的 留在原位，也就不会越到折算前比它重的 吃饭 前面。
    let rows = vec![
        spelled(
            "吃饭",
            "2443",
            "chi'fan",
            1_100_000,
            CandidateSource::Database,
        ),
        spelled(
            "挨个",
            "2443",
            "ai'ge",
            1_000_000,
            CandidateSource::Database,
        ),
        spelled("爱", "2443", "ai", 800_000, CandidateSource::Database),
        spelled("碧荷", "2443", "bi'he", 700_000, CandidateSource::Database),
        spelled(
            "不会过的",
            "2443",
            "bu'hui'guo'de",
            500_000,
            CandidateSource::Database,
        ),
        spelled(
            "吃过",
            "2443",
            "chi'guo",
            400_000,
            CandidateSource::Database,
        ),
    ];
    assert_eq!(
        ranked(rows.clone(), false),
        ["吃饭", "挨个", "爱", "碧荷", "不会过的", "吃过"]
    );
    assert_eq!(
        ranked_on_page(rows, false),
        ["挨个", "爱", "碧荷", "吃饭", "不会过的", "吃过"]
    );
}

#[test]
fn rows_mixed_in_after_ranking_keep_their_seats() {
    // 英文、固定位置的行坐在原位，折算只在它们周围的拼音行之间调序；emoji 接在它的词后面，折算到它就停。
    let mut rows = vec![
        spelled("吃饭", "2443", "chi'fan", 1100, CandidateSource::Database),
        spelled(
            "chief",
            "2443",
            "",
            1000,
            CandidateSource::EnglishDictionary,
        ),
        spelled("挨个", "2443", "ai'ge", 1000, CandidateSource::Database),
        spelled("爱河", "2443", "ai'he", 900, CandidateSource::Database),
        spelled("碧荷", "2443", "bi'he", 800, CandidateSource::Database),
        spelled("次格", "2443", "ci'ge", 700, CandidateSource::Database),
        spelled("笔格", "2443", "bi'ge", 600, CandidateSource::Database),
    ];
    let mut shown = rows.clone();
    assert!(discount_completions_on_first_page(
        &mut shown,
        6,
        0,
        KeyGrid::NineKey
    ));
    let words = |rows: &[WordItem]| {
        rows.iter()
            .map(|row| row.word.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        words(&shown),
        ["挨个", "chief", "爱河", "碧荷", "次格", "吃饭", "笔格"]
    );
    rows[3].fixed_position = 4;
    rows.insert(1, spelled("🍚", "2443", "", 0, CandidateSource::Emoji));
    let mut shown = rows.clone();
    discount_completions_on_first_page(&mut shown, 6, 0, KeyGrid::NineKey);
    assert_eq!(shown, rows);
    rows.remove(1);
    let mut shown = rows.clone();
    discount_completions_on_first_page(&mut shown, 6, 0, KeyGrid::NineKey);
    assert_eq!(
        words(&shown),
        ["挨个", "chief", "碧荷", "爱河", "次格", "吃饭", "笔格"]
    );
}

#[test]
fn locked_syllables_do_not_count_toward_a_spelled_phrase() {
    // 锁定 wo 之后再打 `3`：我饿 wo'e 剩下的只有一个音节，与单独打 `3` 一样不折算，我的 照旧凭权重领先。
    let rows = || {
        vec![
            spelled("我的", "963", "wo'de", 150, CandidateSource::Database),
            spelled("我饿", "963", "wo'e", 100, CandidateSource::Database),
        ]
    };
    let mut shown = rows();
    assert!(!discount_completions_on_first_page(
        &mut shown,
        6,
        1,
        KeyGrid::NineKey
    ));
    assert_eq!(shown, rows());
    let mut shown = rows();
    assert!(discount_completions_on_first_page(
        &mut shown,
        6,
        0,
        KeyGrid::NineKey
    ));
    assert_eq!(shown[0].word, "我饿");
}

#[test]
fn the_discount_only_permutes_pinyin_rows_inside_the_first_page() {
    let readings = [
        "ai'ge",
        "bi'he",
        "chi'fan",
        "ai'hao",
        "bu'hui'guo'de",
        "chang",
        "ci",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    for round in 0..300 {
        let mut rows = Vec::new();
        for index in 0..(1 + next(40)) {
            let reading = readings[next(readings.len() as u64) as usize];
            let weight = [0, 1, 7, 100, 999, 1000, 64_000, 1_000_000][next(8) as usize];
            let mut row = spelled(
                &format!("w{round}-{index}"),
                "2443",
                reading,
                weight,
                CandidateSource::Database,
            );
            row.fuzzy = next(6) == 0;
            rows.push(row);
        }
        let page = 1 + next(9) as usize;
        let mut before = rows;
        rank_candidates(&mut before, false, false, None, KeyGrid::NineKey);
        // 混入行在排好之后插进来：英文、固定位置的行留在原位，整句行之后不再调序。
        for extra in 0..next(3) {
            let seat = next(before.len() as u64 + 1) as usize;
            let source = [
                CandidateSource::EnglishDictionary,
                CandidateSource::Generated,
                CandidateSource::Database,
            ][next(3) as usize];
            let mut row = spelled(&format!("x{round}-{extra}"), "2443", "ai'ge", 5, source);
            row.fixed_position = i32::from(source == CandidateSource::Database);
            before.insert(seat, row);
        }
        let mut after = before.clone();
        discount_completions_on_first_page(&mut after, page, 0, KeyGrid::NineKey);
        let cut = page.min(before.len());
        assert_eq!(after[cut..], before[cut..], "round {round}");
        let stop = before[..cut]
            .iter()
            .position(|row| row.source == CandidateSource::Generated)
            .unwrap_or(cut);
        assert_eq!(after[stop..], before[stop..], "round {round}");
        for index in 0..stop {
            let fixed = !before[index].source.is_dictionary()
                || before[index].fixed_position != 0
                || is_initials_row(&before[index]);
            if fixed {
                assert_eq!(after[index], before[index], "round {round}");
            } else {
                assert!(after[index].source.is_dictionary(), "round {round}");
                assert_eq!(after[index].fixed_position, 0, "round {round}");
                assert!(!is_initials_row(&after[index]), "round {round}");
            }
        }
        let mut words_before: Vec<_> = before[..cut].iter().map(|row| &row.word).collect();
        let mut words_after: Vec<_> = after[..cut].iter().map(|row| &row.word).collect();
        words_before.sort();
        words_after.sort();
        assert_eq!(words_after, words_before, "round {round}");
    }
}

#[test]
fn skipping_outranked_rows_ranks_like_pushing_everything() {
    let sources = [
        CandidateSource::Database,
        CandidateSource::UserDatabase,
        CandidateSource::Generated,
        CandidateSource::Fallback,
    ];
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    for round in 0..200 {
        let mut rows = Vec::new();
        for _ in 0..(1 + next(300)) {
            let digits = &"64426646"[..1 + next(8) as usize];
            let mut row = item(
                &format!("w{}", next(40)),
                digits,
                next(5) as i64 * 10,
                sources[next(4) as usize],
            );
            row.fuzzy = next(3) == 0;
            row.canonical_pinyin =
                ["e", "de", "xi'an", "zi'cong", "ni'hao'ma"][next(5) as usize].into();
            rows.push(row);
        }
        let prefer_exact = round % 2 == 0;
        let mut everything = rows.clone();
        rank_candidates(&mut everything, prefer_exact, false, None, KeyGrid::NineKey);
        let mut skipped = Vec::new();
        let mut leading = LeadingMap::default();
        for row in rows {
            push_ranked(
                &mut skipped,
                &mut leading,
                row,
                prefer_exact,
                false,
                KeyGrid::NineKey,
            );
        }
        rank_candidates(&mut skipped, prefer_exact, false, None, KeyGrid::NineKey);
        assert_eq!(skipped, everything, "round {round}");
    }
}

#[test]
fn english_exact_code_leads_only_with_a_weight() {
    let english = |word: &str, weight| item(word, word, weight, CandidateSource::EnglishDictionary);
    let mut words = vec![
        english("old", 1000),
        english("ok", 900),
        english("older", 800),
    ];
    rank_english(&mut words, 2);
    let order: Vec<_> = words.iter().map(|item| item.word.as_str()).collect();
    assert_eq!(order, ["ok", "old", "older"]);
    let mut words = vec![english("ogham", 0), english("oh", 5), english("ogre", 5)];
    rank_english(&mut words, 5);
    let order: Vec<_> = words.iter().map(|item| item.word.as_str()).collect();
    assert_eq!(order, ["oh", "ogre", "ogham"]);
    let mut many: Vec<_> = (0..8).map(|n| english(&format!("w{n}"), n)).collect();
    rank_english(&mut many, 2);
    assert_eq!(many.len(), ENGLISH_LIMIT);
}

#[test]
fn english_dedup_keeps_the_first_row_for_each_display_word() {
    let mut words = vec![
        item("one", "one", 100, CandidateSource::EnglishDictionary),
        item("two", "two", 90, CandidateSource::EnglishDictionary),
        item("one", "one", 80, CandidateSource::EnglishDictionary),
    ];

    deduplicate_english_words(&mut words);

    assert_eq!(
        words
            .iter()
            .map(|word| (word.word.as_str(), word.weight))
            .collect::<Vec<_>>(),
        [("one", 100), ("two", 90)]
    );
}

#[test]
fn locked_syllables_constrain_readings() {
    assert!(agrees_with_locked("mi", ""));
    assert!(agrees_with_locked("ni", "ni"));
    assert!(agrees_with_locked("ni'hao", "ni"));
    assert!(agrees_with_locked("ni", "ni'hao"));
    assert!(!agrees_with_locked("mi", "ni"));
    assert!(!agrees_with_locked("nian", "ni"));
    assert!(!agrees_with_locked("ni", "nian"));
}
