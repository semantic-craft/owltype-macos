use crate::local::emoji::{ExpressiveRow, MIXED_FETCH_LIMIT};
use crate::local::symbol_candidates::{query_mixed_symbols, SymbolRow};
use crate::types::{EnglishInputOptions, MixedExpressiveOptions};
use rusqlite::Connection;

use super::*;
use crate::shuangpin::profile::default_profile;

#[test]
fn lowercase_prefix_is_borrowed_without_allocating() {
    let (prefix, allocations) =
        crate::ime::personal_rerank::allocations::count(|| lowercase_prefix("hello"));
    assert_eq!(prefix, "hello");
    assert_eq!(allocations, 0);
}

#[test]
fn mixed_skips_unused_expressive_database_path_allocations() {
    let paths = RuntimePaths {
        resources: "/synthetic/msime-unused-mixed-resources".into(),
        ..RuntimePaths::default()
    };
    let english = EnglishInputOptions {
        mixed_candidates: true,
        minimum_prefix: usize::MAX,
        first_page_count: 1,
    };
    for (prefix, english, expressive, with_japanese) in [
        ("ni", english, MixedExpressiveOptions::default(), false),
        (
            "n",
            EnglishInputOptions::default(),
            MixedExpressiveOptions {
                emoji_candidates: true,
                kaomoji_candidates: true,
                symbol_candidates: true,
            },
            false,
        ),
        (
            "ni",
            EnglishInputOptions::default(),
            MixedExpressiveOptions::default(),
            true,
        ),
    ] {
        let mut queries = CandidateQueries::new(&paths, default_profile());
        // 短完整词也会查询英文；先初始化词库，只计混排阶段的无用表情路径分配。
        if english.mixed_candidates {
            queries.english_dictionary();
        }
        let mut candidates = Vec::with_capacity(3);
        candidates.extend(chinese());
        let expected = candidates.clone();
        let japanese = with_japanese.then(|| japanese("合成日文", false).unwrap());
        let (mixed, allocations) = crate::ime::personal_rerank::allocations::count(|| {
            queries.mixed(
                candidates,
                prefix,
                SchemeType::Quanpin,
                english,
                expressive,
                false,
                LocalInputMode::None,
                true,
                true,
                japanese,
                6,
                true,
            )
        });

        assert_eq!(mixed.capacity(), 3);
        if with_japanese {
            assert_eq!(mixed[0], expected[0]);
            assert_eq!(mixed[1].word, "合成日文");
            assert_eq!(mixed[1].source, CandidateSource::MixedJapanese);
            assert_eq!(mixed[2], expected[1]);
        } else {
            assert_eq!(mixed, expected);
        }
        assert_eq!(allocations, 0, "无需表情词库时仍分配了路径：{allocations}");
    }
}

fn row(word: &str, source: CandidateSource) -> WordItem {
    WordItem::new("ni", word, 1, source, "")
}

fn words(list: &[WordItem]) -> Vec<&str> {
    list.iter().map(|item| item.word.as_str()).collect()
}

/// 一行 emoji 或颜文字，`keywords` 是它在目录里的关键词。
fn depicting(word: &str, source: CandidateSource, keywords: &str) -> ExpressiveRow {
    ExpressiveRow {
        item: row(word, source),
        keywords: keywords.to_owned(),
    }
}

/// 接不上任何候选词的一行。
fn plain(word: &str, source: CandidateSource) -> ExpressiveRow {
    depicting(word, source, "")
}

fn chinese() -> Vec<WordItem> {
    vec![
        row("你", CandidateSource::Database),
        row("倪", CandidateSource::Database),
    ]
}

#[test]
fn english_rows_follow_the_leading_chinese_row() {
    // test_english_input_session.cpp:143-148: the English 倪 row duplicates the Chinese one and is dropped.
    let english = vec![
        row("Ni", CandidateSource::EnglishDictionary),
        row("Ninja", CandidateSource::EnglishDictionary),
        row("Nimbus", CandidateSource::EnglishDictionary),
        row("倪", CandidateSource::EnglishDictionary),
    ];
    let list = insert_mixed_rows(chinese(), english, Vec::new(), Vec::new(), None);
    assert_eq!(words(&list), vec!["你", "Ni", "倪", "Ninja", "Nimbus"]);
    assert_eq!(list[2].source, CandidateSource::Database);
}

#[test]
fn extra_rows_are_deduplicated_in_place_in_first_seen_order() {
    let mut rows = vec![
        row("Ni", CandidateSource::EnglishDictionary),
        row("倪", CandidateSource::EnglishDictionary),
        row("Ni", CandidateSource::EnglishDictionary),
    ];
    let mut seen = [None; MIXED_DEDUP_CAPACITY];
    let mut seen_length = 0;

    let mask = unique_mask(
        rows.iter().map(|item| item.word.as_str()),
        &[],
        &mut seen,
        &mut seen_length,
    );
    retain_masked_rows(&mut rows, mask);

    assert_eq!(words(&rows), vec!["Ni", "倪"]);
    assert_eq!(rows.capacity(), 3);
}

#[test]
fn unanchored_emoji_and_kaomoji_go_to_the_end() {
    // test_mixed_expressive_input_session.cpp:159-176 的输入。参考实现把 emoji、颜文字的第一行放进优先位置；现在接不上候选词的行排在末尾，英文仍占优先位置（#5667、#5907）。
    let english = vec![
        row("Ni", CandidateSource::EnglishDictionary),
        row("Ninja", CandidateSource::EnglishDictionary),
    ];
    let emoji = vec![
        plain("😀", CandidateSource::Emoji),
        plain("😁", CandidateSource::Emoji),
    ];
    let kaomoji = vec![
        plain("(^_^)", CandidateSource::Kaomoji),
        plain("(T_T)", CandidateSource::Kaomoji),
    ];
    let list = insert_mixed_rows(chinese(), english, emoji, kaomoji, None);
    assert_eq!(
        words(&list),
        vec!["你", "Ni", "倪", "Ninja", "😀", "😁", "(^_^)", "(T_T)"]
    );
    // 接不上的行每组只留前三行。
    let many = (0..5)
        .map(|index| plain(&format!("表情{index}"), CandidateSource::Emoji))
        .collect();
    let list = insert_mixed_rows(chinese(), Vec::new(), many, Vec::new(), None);
    assert_eq!(words(&list), vec!["你", "倪", "表情0", "表情1", "表情2"]);
}

#[test]
fn expressive_rows_follow_the_word_they_depict() {
    // #5667 的截图：54（li、ji）是 里 李 鸡 🐔 几。
    let list = vec![
        row("里", CandidateSource::Database),
        row("李", CandidateSource::Database),
        row("鸡", CandidateSource::Database),
        row("几", CandidateSource::Database),
    ];
    let emoji = vec![
        depicting("🐔", CandidateSource::Emoji, "鸡 鸡头 chicken"),
        plain("🎁", CandidateSource::Emoji),
    ];
    let merged = insert_mixed_rows(list, Vec::new(), emoji, Vec::new(), None);
    assert_eq!(words(&merged), vec!["里", "李", "鸡", "🐔", "几", "🎁"]);

    // 🇺🇲 只是编码以 meiguo 开头，接不上 美国，排到末尾；🇺🇸 紧跟 美国（#5907）。
    let list = vec![
        row("美国", CandidateSource::Database),
        row("没过", CandidateSource::Database),
    ];
    let emoji = vec![
        depicting("🇺🇲", CandidateSource::Emoji, "美国本土外小岛屿 flag:"),
        depicting("🇺🇸", CandidateSource::Emoji, "美国 美利坚 星条旗"),
    ];
    let merged = insert_mixed_rows(list, Vec::new(), emoji, Vec::new(), None);
    assert_eq!(words(&merged), vec!["美国", "🇺🇸", "没过", "🇺🇲"]);
    // 关键词要整个相等，「美」不算。
    let merged = insert_mixed_rows(
        vec![
            row("美", CandidateSource::Database),
            row("", CandidateSource::Database),
        ],
        Vec::new(),
        vec![depicting("🇺🇸", CandidateSource::Emoji, "美国 星条旗")],
        Vec::new(),
        None,
    );
    assert_eq!(words(&merged), vec!["美", "", "🇺🇸"]);
}

#[test]
fn short_expressive_anchor_scan_does_not_allocate_word_index() {
    let mut candidates = Vec::with_capacity(3);
    candidates.extend(chinese());
    let emoji = vec![depicting("🐔", CandidateSource::Emoji, "倪 chicken")];

    let (list, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        insert_mixed_rows(candidates, Vec::new(), emoji, Vec::new(), None)
    });

    assert_eq!(words(&list), vec!["你", "倪", "🐔"]);
    assert_eq!(
        allocations, 0,
        "短表情锚定不应为候选词索引分配临时缓冲：{allocations}"
    );
}

#[test]
fn several_rows_on_one_word_keep_emoji_before_kaomoji_in_query_order() {
    let list = vec![
        row("开心", CandidateSource::Database),
        row("凯", CandidateSource::Database),
        row("害羞", CandidateSource::Database),
    ];
    let emoji = vec![
        depicting("😄", CandidateSource::Emoji, "开心 高兴"),
        depicting("😊", CandidateSource::Emoji, "害羞"),
        depicting("😆", CandidateSource::Emoji, "高兴 开心"),
    ];
    let kaomoji = vec![
        depicting("(^_^)", CandidateSource::Kaomoji, "kai xin 开心"),
        depicting("(*/ω＼*)", CandidateSource::Kaomoji, "hai xiu 害羞"),
        plain("(T_T)", CandidateSource::Kaomoji),
    ];
    let merged = insert_mixed_rows(list, Vec::new(), emoji, kaomoji, None);
    assert_eq!(
        words(&merged),
        vec![
            "开心",
            "😄",
            "(^_^)",
            "凯",
            "害羞",
            "😊",
            "(*/ω＼*)",
            "😆",
            "(T_T)"
        ]
    );
    // 词在列表里出现两次时接在第一次后面；混入的行不互相接。
    let list = vec![
        row("开心", CandidateSource::Database),
        row("开心", CandidateSource::CloudSuggestion),
    ];
    let merged = insert_mixed_rows(
        list,
        Vec::new(),
        vec![depicting("😄", CandidateSource::Emoji, "开心")],
        vec![depicting("(^_^)", CandidateSource::Kaomoji, "😄")],
        None,
    );
    assert_eq!(words(&merged), vec!["开心", "😄", "开心", "(^_^)"]);
}

#[test]
fn anchored_expressive_rows_do_not_crowd_later_words() {
    let candidates = vec![
        row("有", CandidateSource::Database),
        row("由", CandidateSource::Database),
        row("又", CandidateSource::Database),
        row("游", CandidateSource::Database),
    ];
    let emoji = (0..6)
        .map(|index| depicting(&format!("表情{index}"), CandidateSource::Emoji, "有"))
        .collect();
    let merged = insert_mixed_rows(candidates, Vec::new(), emoji, Vec::new(), None);
    assert_eq!(
        words(&merged),
        vec!["有", "表情0", "由", "又", "游", "表情1", "表情2", "表情3"]
    );
}

#[test]
fn mixed_expressive_rows_leave_only_one_on_the_first_page() {
    let candidates = (0..6)
        .map(|index| row(&format!("候选{index}"), CandidateSource::Database))
        .collect();
    let emoji = vec![
        depicting("😀", CandidateSource::Emoji, "候选0"),
        depicting("😁", CandidateSource::Emoji, "候选1"),
    ];
    let kaomoji = vec![depicting("(^_^)", CandidateSource::Kaomoji, "候选2")];
    let merged = insert_mixed_rows_with_japanese(
        candidates,
        Vec::new(),
        emoji,
        kaomoji,
        Vec::new(),
        None,
        None,
        1,
        6,
    );
    assert_eq!(
        words(&merged),
        vec![
            "候选0", "😀", "候选1", "候选2", "候选3", "候选4", "候选5", "😁", "(^_^)"
        ]
    );
}

#[test]
fn anchored_rows_follow_their_word_behind_cloud_and_english_rows() {
    // 首选、云候选之后是英文首行，AI 行在引擎里排在最后；emoji 不看这些位置，只跟着它描绘的词，哪怕词就是云候选或英文词。
    let list = vec![
        row("你", CandidateSource::Database),
        row("美国", CandidateSource::CloudSuggestion),
        row("倪", CandidateSource::Database),
        row("智", CandidateSource::AiSuggestion),
    ];
    let merged = insert_mixed_rows(
        list,
        vec![
            row("Ni", CandidateSource::EnglishDictionary),
            row("Ninja", CandidateSource::EnglishDictionary),
        ],
        vec![
            depicting("🇺🇸", CandidateSource::Emoji, "美国"),
            depicting("🥷", CandidateSource::Emoji, "忍者 Ninja"),
            plain("😀", CandidateSource::Emoji),
        ],
        vec![depicting("(^_^)", CandidateSource::Kaomoji, "你")],
        None,
    );
    assert_eq!(
        words(&merged),
        vec!["你", "(^_^)", "美国", "🇺🇸", "Ni", "倪", "智", "Ninja", "🥷", "😀"]
    );
}

#[test]
fn a_cloud_row_pushes_the_priority_slot_back() {
    let mut list = chinese();
    list.insert(1, row("云", CandidateSource::CloudSuggestion));
    let with_cloud = insert_mixed_rows(
        list,
        vec![row("Ni", CandidateSource::EnglishDictionary)],
        Vec::new(),
        Vec::new(),
        None,
    );
    assert_eq!(words(&with_cloud), vec!["你", "云", "Ni", "倪"]);
}

/// AI 行不占英文的优先位置：它排在首选和云候选之后的哪里（引擎现在放在最后，旧规则放在第 2 位），英文行在其余候选中的位置都和没有 AI 行时一样（#6888）。
#[test]
fn an_ai_row_does_not_move_the_english_slot() {
    let english = || vec![row("Ni", CandidateSource::EnglishDictionary)];
    let others = |list: &[WordItem]| -> Vec<String> {
        list.iter()
            .filter(|item| !item.source.holds_ai_seat())
            .map(|item| item.word.to_string())
            .collect()
    };
    for cloud in [false, true] {
        let base = || {
            let mut list = chinese();
            if cloud {
                list.insert(1, row("云", CandidateSource::CloudSuggestion));
            }
            list
        };
        let without = insert_mixed_rows(base(), english(), Vec::new(), Vec::new(), None);
        for at in [2, base().len()] {
            let mut list = base();
            list.insert(at, row("智", CandidateSource::AiSuggestion));
            let with_ai = insert_mixed_rows(list, english(), Vec::new(), Vec::new(), None);
            assert_eq!(
                others(&with_ai),
                others(&without),
                "cloud {cloud}, AI at {at}"
            );
        }
    }
}

#[test]
fn an_empty_list_starts_with_the_extra_rows() {
    let list = insert_mixed_rows(
        Vec::new(),
        vec![
            row("Ni", CandidateSource::EnglishDictionary),
            row("Ninja", CandidateSource::EnglishDictionary),
        ],
        vec![plain("😀", CandidateSource::Emoji)],
        Vec::new(),
        None,
    );
    assert_eq!(words(&list), vec!["Ni", "Ninja", "😀"]);
}

#[test]
fn nine_key_expressive_rows_use_the_same_rules() {
    let emoji = || {
        vec![
            depicting("🐔", CandidateSource::Emoji, "鸡"),
            plain("😁", CandidateSource::Emoji),
        ]
    };
    let kaomoji = || vec![plain("(^_^)", CandidateSource::Kaomoji)];
    let list = || {
        vec![
            row("里", CandidateSource::Database),
            row("鸡", CandidateSource::Database),
        ]
    };
    assert_eq!(
        insert_expressive_rows(list(), emoji(), kaomoji(), Vec::new()),
        insert_mixed_rows(list(), Vec::new(), emoji(), kaomoji(), None)
    );
    assert_eq!(
        words(&insert_expressive_rows(
            list(),
            emoji(),
            kaomoji(),
            Vec::new()
        )),
        vec!["里", "鸡", "🐔", "😁", "(^_^)"]
    );
    // 与列表里已有的行重复的不再出现。
    let duplicate = insert_expressive_rows(
        chinese(),
        vec![depicting("倪", CandidateSource::Emoji, "你")],
        Vec::new(),
        Vec::new(),
    );
    assert_eq!(words(&duplicate), vec!["你", "倪"]);
}

#[test]
fn mixed_rows_reserve_the_extra_candidate_capacity() {
    let list = insert_mixed_rows(
        vec![row("你", CandidateSource::Database)],
        (0..5)
            .map(|index| row(&format!("en{index}"), CandidateSource::EnglishDictionary))
            .collect(),
        (0..3)
            .map(|index| plain(&format!("😀{index}"), CandidateSource::Emoji))
            .collect(),
        (0..3)
            .map(|index| depicting(&format!("ka{index}"), CandidateSource::Kaomoji, "你"))
            .collect(),
        None,
    );

    assert_eq!(list.len(), 12);
    assert_eq!(list.capacity(), 12);
}

#[test]
fn mixed_merge_keeps_bounded_dedup_state_off_the_heap() {
    let mut candidates = Vec::with_capacity(128 + 5 + MIXED_FETCH_LIMIT * 2);
    for index in 0..128 {
        candidates.push(row(&format!("候选{index}"), CandidateSource::Database));
    }
    let english = (0..5)
        .map(|index| row(&format!("英文{index}"), CandidateSource::EnglishDictionary))
        .collect();
    // 每组取满 `MIXED_FETCH_LIMIT` 行，一半接得上候选词。
    let emoji = (0..MIXED_FETCH_LIMIT)
        .map(|index| {
            depicting(
                &format!("表情{index}"),
                CandidateSource::Emoji,
                &format!("候选{}", index * 2),
            )
        })
        .collect();
    let kaomoji = (0..MIXED_FETCH_LIMIT)
        .map(|index| {
            depicting(
                &format!("颜文字{index}"),
                CandidateSource::Kaomoji,
                &format!("候选{}", index * 2 + 1),
            )
        })
        .collect();

    let (merged, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        insert_mixed_rows(candidates, english, emoji, kaomoji, None)
    });

    assert_eq!(merged.len(), 128 + 5 + MIXED_FETCH_LIMIT * 2);
    assert!(
        allocations <= 1,
        "mixed merge allocated {allocations} times"
    );
}

#[test]
fn the_extra_lists_are_deduplicated_against_each_other() {
    let list = insert_mixed_rows(
        chinese(),
        vec![row("Ni", CandidateSource::EnglishDictionary)],
        vec![
            plain("Ni", CandidateSource::Emoji),
            plain("😀", CandidateSource::Emoji),
            plain("😀", CandidateSource::Emoji),
        ],
        vec![plain("😀", CandidateSource::Kaomoji)],
        None,
    );
    assert_eq!(words(&list), vec!["你", "Ni", "倪", "😀"]);
    assert_eq!(list[3].source, CandidateSource::Emoji);
}

#[test]
fn mixed_passes_through_when_it_does_not_apply() {
    let mut queries = CandidateQueries::new(&RuntimePaths::default(), default_profile());
    let on = EnglishInputOptions {
        mixed_candidates: true,
        minimum_prefix: 2,

        first_page_count: 1,
    };
    let expressive_on = MixedExpressiveOptions {
        emoji_candidates: true,
        kaomoji_candidates: true,
        symbol_candidates: true,
    };
    let cases = [
        (
            SchemeType::Quanpin,
            EnglishInputOptions::default(),
            MixedExpressiveOptions::default(),
            false,
            LocalInputMode::None,
            "ni",
        ),
        (
            SchemeType::Wubi,
            on,
            expressive_on,
            false,
            LocalInputMode::None,
            "ni",
        ),
        (
            SchemeType::JapaneseRomaji,
            on,
            expressive_on,
            false,
            LocalInputMode::None,
            "ni",
        ),
        (
            SchemeType::Korean,
            on,
            expressive_on,
            false,
            LocalInputMode::None,
            "ni",
        ),
        (
            SchemeType::Quanpin,
            on,
            expressive_on,
            true,
            LocalInputMode::None,
            "ni",
        ),
        (
            SchemeType::Shuangpin,
            on,
            expressive_on,
            false,
            LocalInputMode::Emoji,
            "ni",
        ),
        (
            SchemeType::Quanpin,
            on,
            expressive_on,
            false,
            LocalInputMode::None,
            "",
        ),
    ];
    for (scheme, english, expressive, dedicated, local, prefix) in cases {
        let list = queries.mixed(
            chinese(),
            prefix,
            scheme,
            english,
            expressive,
            dedicated,
            local,
            true,
            true,
            None,
            6,
            true,
        );
        assert_eq!(
            list,
            chinese(),
            "{scheme:?} {dedicated} {local:?} {prefix:?}"
        );
    }
    assert!(
        queries.english.is_none(),
        "no pass-through opens the English dictionary"
    );
}

#[test]
fn temporary_english_reserves_the_generated_row_capacity() {
    let directory = tempfile::tempdir().unwrap();
    let words = [
        ("he00", "he00", 0),
        ("he01", "he01", 0),
        ("he02", "he02", 0),
        ("he03", "he03", 0),
        ("he04", "he04", 0),
        ("he05", "he05", 0),
        ("he06", "he06", 0),
        ("he07", "he07", 0),
        ("he08", "he08", 0),
        ("he09", "he09", 0),
    ];
    let database = directory.path().join(assets::ENGLISH_DICTIONARY);
    crate::ensure_english_schema(&database).unwrap();
    let connection = Connection::open(&database).unwrap();
    for word in words {
        connection
            .execute(
                "INSERT INTO english_words(word,display,weight) VALUES(?1,?2,?3)",
                word,
            )
            .unwrap();
    }
    let paths = RuntimePaths {
        dictionaries: directory.path().to_owned(),
        ..RuntimePaths::default()
    };
    let mut queries = CandidateQueries::new(&paths, default_profile());

    let candidates = queries.temporary_english("he");

    assert_eq!(candidates.len(), 11);
    assert_eq!(candidates.capacity(), 11);
}

fn japanese(word: &str, lead: bool) -> Option<MixedJapaneseRow> {
    let mut item = WordItem::new("kaishi", word, 0, CandidateSource::MixedJapanese, "");
    item.scheme = SchemeType::JapaneseRomaji;
    Some(MixedJapaneseRow { item, lead })
}

fn kaishi_chinese() -> Vec<WordItem> {
    vec![
        WordItem::new("kaishi", "开始", 1, CandidateSource::Database, "kai'shi"),
        WordItem::new("kai", "开", 1, CandidateSource::Database, "kai"),
    ]
}

/// 领先的日文行占首位；不领先时进优先位置，排在英文那一行前面；emoji 照旧接在它描绘的词后面。
#[test]
fn a_japanese_row_leads_or_takes_the_priority_slot_ahead_of_english() {
    let led = insert_mixed_rows_with_japanese(
        kaishi_chinese(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        japanese("開始", true),
        1,
        0,
    );
    assert_eq!(words(&led), vec!["開始", "开始", "开"]);

    let slotted = insert_mixed_rows_with_japanese(
        kaishi_chinese(),
        vec![english("kaishi", "kaishi")],
        vec![depicting("🎬", CandidateSource::Emoji, "开始")],
        Vec::new(),
        Vec::new(),
        None,
        japanese("開始", false),
        1,
        0,
    );
    assert_eq!(words(&slotted), vec!["开始", "🎬", "開始", "kaishi", "开"]);

    // 只有一行中文时，不领先的日文跟在它后面、英文前面。
    let short = insert_mixed_rows_with_japanese(
        vec![WordItem::new(
            "kaishi",
            "开始",
            1,
            CandidateSource::Database,
            "kai'shi",
        )],
        vec![english("kaishi", "kaishi")],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        japanese("開始", false),
        1,
        0,
    );
    assert_eq!(words(&short), vec!["开始", "開始", "kaishi"]);
}

/// 英文按拼音拆不开、完全匹配占了首位时，领先的日文排第二。
#[test]
fn a_leading_japanese_row_follows_a_leading_english_word() {
    let list = insert_mixed_rows_with_japanese(
        hello_chinese(),
        vec![english("hello", "hello")],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Some("hello"),
        japanese("へっぉ", true),
        1,
        0,
    );
    assert_eq!(words(&list), vec!["hello", "へっぉ", "何咯", "和"]);
    // 英文没有领先（只是补全）时日文占首位。
    let list = insert_mixed_rows_with_japanese(
        hello_chinese(),
        vec![english("hellos", "hellos")],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Some("hello"),
        japanese("へっぉ", true),
        1,
        0,
    );
    assert_eq!(words(&list), vec!["へっぉ", "何咯", "hellos", "和"]);
}

/// 有云候选时，不领先的日文和英文一样往后让，领先的仍在首位；AI 行（引擎排在最后）不让它再往后。
#[test]
fn japanese_rows_respect_the_cloud_seat() {
    let slot = 2;
    for ai in [None, Some(CandidateSource::AiSuggestion)] {
        let with_online = || {
            let mut list = kaishi_chinese();
            list.insert(1, row("云", CandidateSource::CloudSuggestion));
            if let Some(ai) = ai {
                list.push(row("智", ai));
            }
            list
        };
        let slotted = insert_mixed_rows_with_japanese(
            with_online(),
            vec![english("kaishi", "kaishi")],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            japanese("開始", false),
            1,
            0,
        );
        assert_eq!(slotted[slot].word, "開始", "{ai:?} {:?}", words(&slotted));
        assert_eq!(slotted[slot + 1].word, "kaishi", "{ai:?}");
        let led = insert_mixed_rows_with_japanese(
            with_online(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            japanese("開始", true),
            1,
            0,
        );
        assert_eq!(led[0].word, "開始", "{ai:?}");
    }
}

/// 日文文字和已有候选（含混进来的英文）重复时不加。
#[test]
fn a_duplicate_japanese_row_is_dropped() {
    let mut list = kaishi_chinese();
    list.push(WordItem::new(
        "kaishi",
        "開始",
        1,
        CandidateSource::Database,
        "kai'shi",
    ));
    let merged = insert_mixed_rows_with_japanese(
        list,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        japanese("開始", true),
        1,
        0,
    );
    assert_eq!(words(&merged), vec!["开始", "开", "開始"]);
    assert!(merged
        .iter()
        .all(|item| item.source != CandidateSource::MixedJapanese));

    let merged = insert_mixed_rows_with_japanese(
        kaishi_chinese(),
        vec![english("kaishi", "OK")],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        japanese("OK", false),
        1,
        0,
    );
    assert_eq!(words(&merged), vec!["开始", "OK", "开"]);
    assert_eq!(merged[1].source, CandidateSource::EnglishDictionary);
}

/// 只开了日文混输（英文、emoji、颜文字都关）时 `mixed` 也要把日文行混进去。
#[test]
fn mixed_inserts_a_japanese_row_with_everything_else_off() {
    let mut queries = CandidateQueries::new(
        &RuntimePaths::default(),
        crate::shuangpin::profile::default_profile(),
    );
    let list = queries.mixed(
        kaishi_chinese(),
        "kaishi",
        SchemeType::Quanpin,
        EnglishInputOptions::default(),
        MixedExpressiveOptions::default(),
        false,
        LocalInputMode::None,
        true,
        true,
        japanese("開始", false),
        6,
        true,
    );
    assert_eq!(words(&list), vec!["开始", "開始", "开"]);
}

/// 候选混输总开关（`SessionOptions::mixed_candidates`，Windows `utility.mixed_candidates`）关掉时，
/// 英文、emoji、颜文字、符号和日文行各分成员照常传进来也不查，列表原样返回。
#[test]
fn the_mixed_candidates_master_switch_gates_every_member() {
    let mut queries = CandidateQueries::new(
        &RuntimePaths::default(),
        crate::shuangpin::profile::default_profile(),
    );
    let candidates = kaishi_chinese();
    let expected = words(&candidates);
    let list = queries.mixed(
        candidates.clone(),
        "kaishi",
        SchemeType::Quanpin,
        EnglishInputOptions {
            mixed_candidates: true,
            ..EnglishInputOptions::default()
        },
        MixedExpressiveOptions {
            emoji_candidates: true,
            kaomoji_candidates: true,
            symbol_candidates: true,
        },
        false,
        LocalInputMode::None,
        true,
        true,
        japanese("開始", false),
        6,
        false,
    );
    assert_eq!(words(&list), expected);
}

/// 英文库里的一行：`key` 是小写词，`display` 是显示的写法。
fn english(key: &str, display: &str) -> WordItem {
    WordItem::new(key, display, 1, CandidateSource::EnglishDictionary, "")
}

/// 真实词库里 `hello` 拆不开（he'l'lo），全拼给出的是拼起来的 何咯 和单字 和。
fn hello_chinese() -> Vec<WordItem> {
    vec![
        WordItem::new("hello", "何咯", 1, CandidateSource::Generated, "he'lo"),
        WordItem::new("he", "和", 1, CandidateSource::Database, "he"),
    ]
}

/// 首页英文候选数（`mixed_input.first_page_count`，Windows `cn_en_mixed_input_first_page_count`）：
/// 第一行英文进优先位置之后，其余英文紧跟它继续占首页的空位（最多到 `first_page_count` 个），
/// 首页放不下或数量为 1 时照旧接在列表末尾——列表比页短时末尾仍在首页，与 Windows 去 `items.end()` 一致。
#[test]
fn first_page_count_limits_english_rows_on_the_first_page() {
    let rows = || {
        vec![
            english("hello", "hello"),
            english("hellos", "hellos"),
            english("helmet", "helmet"),
        ]
    };
    let merge = |count: usize, page: usize| {
        insert_mixed_rows_with_japanese(
            hello_chinese(),
            rows(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            count,
            page,
        )
    };
    assert_eq!(
        words(&merge(1, 6)),
        ["何咯", "hello", "和", "hellos", "helmet"]
    );
    assert_eq!(
        words(&merge(2, 6)),
        ["何咯", "hello", "hellos", "和", "helmet"]
    );
    assert_eq!(
        words(&merge(3, 6)),
        ["何咯", "hello", "hellos", "helmet", "和"]
    );
    // 首页只放得下第一行英文时，数量再大也不展开，其余接在列表末尾。
    assert_eq!(
        words(&merge(3, 2)),
        ["何咯", "hello", "和", "hellos", "helmet"]
    );
}

#[test]
fn an_exact_english_word_leads_input_pinyin_cannot_spell() {
    let rows = || vec![english("hello", "hello"), english("hellos", "hellos")];
    let led = insert_mixed_rows(
        hello_chinese(),
        rows(),
        Vec::new(),
        Vec::new(),
        Some("hello"),
    );
    assert_eq!(words(&led), vec!["hello", "何咯", "和", "hellos"]);
    // 调用方没判定可以领先时仍是优先位置。
    let slotted = insert_mixed_rows(hello_chinese(), rows(), Vec::new(), Vec::new(), None);
    assert_eq!(words(&slotted), vec!["何咯", "hello", "和", "hellos"]);
    // 第一行只是补全（输入 `hell`）时不领先。
    let completion = insert_mixed_rows(
        hello_chinese(),
        rows(),
        Vec::new(),
        Vec::new(),
        Some("hell"),
    );
    assert_eq!(words(&completion), vec!["何咯", "hello", "和", "hellos"]);
}

#[test]
fn only_the_first_exact_english_row_leads() {
    let list = insert_mixed_rows(
        hello_chinese(),
        vec![
            english("hello", "hello"),
            english("hello", "Hello"),
            english("hellos", "hellos"),
        ],
        Vec::new(),
        Vec::new(),
        Some("hello"),
    );
    assert_eq!(words(&list), vec!["hello", "何咯", "和", "Hello", "hellos"]);
}

#[test]
fn a_leading_english_word_keeps_the_first_seat_ahead_of_cloud_and_ai_rows() {
    for ai in [CandidateSource::AiSuggestion, CandidateSource::AiPending] {
        let mut list = hello_chinese();
        list.insert(1, row("云", CandidateSource::CloudSuggestion));
        list.insert(2, row("智", ai));
        let merged = insert_mixed_rows(
            list,
            vec![english("hello", "hello")],
            Vec::new(),
            Vec::new(),
            Some("hello"),
        );
        assert_eq!(
            words(&merged),
            vec!["hello", "何咯", "云", "智", "和"],
            "{ai:?}"
        );
    }
}

#[test]
fn a_deduplicated_exact_word_lets_no_completion_lead() {
    // 拼音词库里也有拉丁写法的词（`GitHub`），完全匹配的英文行和它重复时被去掉，剩下的补全词仍进优先位置。
    let mut list = hello_chinese();
    list.push(WordItem::new(
        "hello",
        "hello",
        1,
        CandidateSource::Database,
        "",
    ));
    let merged = insert_mixed_rows(
        list,
        vec![english("hello", "hello"), english("hellos", "hellos")],
        Vec::new(),
        Vec::new(),
        Some("hello"),
    );
    assert_eq!(words(&merged), vec!["何咯", "hellos", "和", "hello"]);
    assert_eq!(merged[3].source, CandidateSource::Database);
}

/// 用给定英文词建一个英文库，返回查询器；`TempDir` 要活到查询结束。
fn queries_with_english(
    profile: &'static ShuangpinProfile,
    rows: &[(&str, &str, i64)],
) -> (tempfile::TempDir, CandidateQueries) {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join(assets::ENGLISH_DICTIONARY);
    crate::ensure_english_schema(&database).unwrap();
    let connection = Connection::open(&database).unwrap();
    for row in rows {
        connection
            .execute(
                "INSERT INTO english_words(word,display,weight) VALUES(?1,?2,?3)",
                *row,
            )
            .unwrap();
    }
    let paths = RuntimePaths {
        dictionaries: directory.path().to_owned(),
        ..RuntimePaths::default()
    };
    (directory, CandidateQueries::new(&paths, profile))
}

fn mix(
    queries: &mut CandidateQueries,
    candidates: Vec<WordItem>,
    prefix: &str,
    scheme: SchemeType,
    minimum_prefix: usize,
    english_may_lead: bool,
) -> Vec<WordItem> {
    queries.mixed(
        candidates,
        prefix,
        scheme,
        EnglishInputOptions {
            mixed_candidates: true,
            minimum_prefix,

            first_page_count: 1,
        },
        MixedExpressiveOptions::default(),
        false,
        LocalInputMode::None,
        english_may_lead,
        true,
        None,
        6,
        true,
    )
}

#[test]
fn short_exact_english_is_available_without_completions_or_a_leading_seat() {
    let (_directory, mut queries) = queries_with_english(
        default_profile(),
        &[
            ("home", "home", 10),
            ("homeland", "homeland", 1000),
            ("cd", "CD", 100),
        ],
    );
    for scheme in [SchemeType::Quanpin, SchemeType::Shuangpin] {
        for _ in 0..2 {
            for (input, english) in [("home", "home"), ("cd", "CD")] {
                let chinese = vec![WordItem::new(
                    input,
                    "合成词",
                    1,
                    CandidateSource::Database,
                    "",
                )];
                let list = mix(&mut queries, chinese, input, scheme, 5, true);
                assert_eq!(words(&list), ["合成词", english]);
                assert_eq!(list[1].pinyin, input);
                assert_eq!(list[1].source, CandidateSource::EnglishDictionary);
            }
            assert!(mix(&mut queries, Vec::new(), "hom", scheme, 5, true).is_empty());
            assert!(mix(&mut queries, Vec::new(), "h", scheme, 5, true).is_empty());
        }
    }
}

#[test]
fn quanpin_english_leads_only_input_that_is_not_whole_syllables() {
    let (_directory, mut queries) = queries_with_english(
        default_profile(),
        &[
            ("hello", "hello", 100),
            ("change", "change", 100),
            ("women", "women", 100),
            ("home", "home", 100),
        ],
    );
    let quanpin = SchemeType::Quanpin;
    let list = mix(&mut queries, hello_chinese(), "hello", quanpin, 5, true);
    assert_eq!(words(&list), vec!["hello", "何咯", "和"]);
    // 会话不让英文领先时（光标前缀、辅助码）仍在优先位置。
    let list = mix(&mut queries, hello_chinese(), "hello", quanpin, 5, false);
    assert_eq!(words(&list), vec!["何咯", "hello", "和"]);
    // chang'e、wo'men 是完整音节：英文完全匹配也只进优先位置。
    let chinese =
        |key: &str, word: &str| vec![WordItem::new(key, word, 1, CandidateSource::Database, key)];
    let list = mix(
        &mut queries,
        chinese("chang'e", "嫦娥"),
        "change",
        quanpin,
        5,
        true,
    );
    assert_eq!(words(&list), vec!["嫦娥", "change"]);
    let list = mix(
        &mut queries,
        chinese("wo'men", "我们"),
        "women",
        quanpin,
        5,
        true,
    );
    assert_eq!(words(&list), vec!["我们", "women"]);
    // 短完整词仍可选；`home`（ho'me 拆不开）在门槛 5 时不领先，放宽到 4 才领先。
    let list = mix(
        &mut queries,
        chinese("hou'me", "后面"),
        "home",
        quanpin,
        5,
        true,
    );
    assert_eq!(words(&list), vec!["后面", "home"]);
    let list = mix(
        &mut queries,
        chinese("hou'me", "后面"),
        "home",
        quanpin,
        4,
        true,
    );
    assert_eq!(words(&list), vec!["home", "后面"]);
}

#[test]
fn shuangpin_english_leads_only_keys_that_are_not_whole_syllables() {
    // 小鹤：奇数长度的 `hello` 拆不成两键一个音节；`home` 是 ho（huo）me，两键都成音节。
    let (_directory, mut queries) = queries_with_english(
        default_profile(),
        &[("hello", "hello", 100), ("home", "home", 100)],
    );
    let shuangpin = SchemeType::Shuangpin;
    let chinese =
        |key: &str, word: &str| vec![WordItem::new(key, word, 1, CandidateSource::Database, "")];
    let list = mix(
        &mut queries,
        chinese("hello", "和"),
        "hello",
        shuangpin,
        4,
        true,
    );
    assert_eq!(words(&list), vec!["hello", "和"]);
    let list = mix(
        &mut queries,
        chinese("home", "火么"),
        "home",
        shuangpin,
        4,
        true,
    );
    assert_eq!(words(&list), vec!["火么", "home"]);
}

// ---- 打拼音出符号 ----

/// 一行符号，`anchor` 是它名称那个词。
fn symbol(word: &str, anchor: &'static str, ambiguous: bool, unanchored: bool) -> SymbolRow {
    SymbolRow {
        item: WordItem::new("x", word, 0, CandidateSource::Emoji, ""),
        anchors: vec![anchor],
        ambiguous,
        unanchored,
    }
}

fn database(words: &[&str]) -> Vec<WordItem> {
    words
        .iter()
        .map(|word| row(word, CandidateSource::Database))
        .collect()
}

#[test]
fn contact_candidates_replace_dictionary_duplicates_with_name_and_phone() {
    let mut queries = CandidateQueries::new(&RuntimePaths::default(), default_profile());
    queries.set_mentions(&[MentionEntry {
        text: "拟好".into(),
        key: "ni'hao".into(),
        phone: "202-555-0101".into(),
    }]);
    for input in ["nihao", "ni'hao", "nh"] {
        let mut rows = database(&["你好", "拟好"]);
        queries.append_contact_candidates(input, &mut rows);
        assert_eq!(words(&rows), ["拟好", "拟好 202-555-0101", "你好"]);
        assert!(rows[..2]
            .iter()
            .all(|row| row.source == CandidateSource::Contact));
    }
}

#[test]
fn contacts_prioritize_exact_names_and_ignore_plain_mentions() {
    let mut queries = CandidateQueries::new(&RuntimePaths::default(), default_profile());
    queries.set_mentions(&[
        MentionEntry {
            text: "合成甲乙".into(),
            key: "he'cheng'jia'yi".into(),
            phone: "202-555-0101".into(),
        },
        MentionEntry {
            text: "合成甲".into(),
            key: "he'cheng'jia".into(),
            phone: "202-555-0102".into(),
        },
        MentionEntry {
            text: "普通名单".into(),
            key: "he'cheng'jia".into(),
            phone: String::new(),
        },
    ]);
    let mut rows = database(&["合成甲", "其他词"]);
    queries.append_contact_candidates("hechengjia", &mut rows);
    assert_eq!(
        words(&rows),
        [
            "合成甲",
            "合成甲 202-555-0102",
            "合成甲乙",
            "合成甲乙 202-555-0101",
            "其他词"
        ]
    );
    for invalid in ["", "'", "he1", "HE", "其他"] {
        let mut rows = database(&["其他词"]);
        queries.append_contact_candidates(invalid, &mut rows);
        assert_eq!(words(&rows), ["其他词"]);
    }
}

fn with_symbols(list: Vec<WordItem>, symbols: Vec<SymbolRow>) -> Vec<WordItem> {
    insert_mixed_rows_with_japanese(
        list,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        symbols,
        None,
        None,
        1,
        0,
    )
}

#[test]
fn symbols_follow_their_name_ahead_of_emoji_and_kaomoji() {
    let merged = insert_mixed_rows_with_japanese(
        database(&["正负", "政府", "正副"]),
        Vec::new(),
        vec![depicting("➕", CandidateSource::Emoji, "正负")],
        vec![depicting("(+_-)", CandidateSource::Kaomoji, "正负")],
        vec![symbol("±", "正负", false, true)],
        None,
        None,
        1,
        0,
    );
    assert_eq!(
        words(&merged),
        vec!["正负", "±", "➕", "(+_-)", "政府", "正副"]
    );
    // 名称不在首位时接在它后面。
    let merged = with_symbols(
        database(&["政府", "正负", "正副"]),
        vec![symbol("±", "正负", false, true)],
    );
    assert_eq!(words(&merged), vec!["政府", "正负", "±", "正副"]);
    // 同一个名称的几个符号按查询的先后排在一起。
    let merged = with_symbols(
        database(&["平方米", "平方", "平房"]),
        vec![
            symbol("㎡", "平方米", false, true),
            symbol("m²", "平方米", false, true),
        ],
    );
    assert_eq!(words(&merged), vec!["平方米", "㎡", "m²", "平方", "平房"]);
}

#[test]
fn single_syllable_symbols_wait_until_the_fourth_place() {
    let merged = with_symbols(
        database(&["派", "排", "牌", "拍", "怕"]),
        vec![symbol("π", "派", true, false)],
    );
    assert_eq!(words(&merged), vec!["派", "排", "牌", "π", "拍", "怕"]);
    // 名称本来就排在后面时照样紧跟它。
    let merged = with_symbols(
        database(&["排", "牌", "拍", "怕", "派"]),
        vec![symbol("π", "派", true, false)],
    );
    assert_eq!(words(&merged), vec!["排", "牌", "拍", "怕", "派", "π"]);
    // 列表只有两行时接在末尾。
    let merged = with_symbols(
        database(&["派", "排"]),
        vec![symbol("π", "派", true, false)],
    );
    assert_eq!(words(&merged), vec!["派", "排", "π"]);
    // 名称不在候选里时不出。
    let merged = with_symbols(
        database(&["排", "牌"]),
        vec![symbol("π", "派", true, false)],
    );
    assert_eq!(words(&merged), vec!["排", "牌"]);
}

#[test]
fn number_symbols_preserve_the_first_three_words_and_require_the_number_anchor() {
    let numbers = || {
        query_mixed_symbols(
            "yi",
            SchemeType::Quanpin,
            crate::shuangpin::profile::default_profile(),
        )
    };
    let merged = with_symbols(database(&["一", "已", "以", "易", "衣"]), numbers());
    assert_eq!(
        words(&merged),
        vec!["一", "已", "以", "①", "⑴", "⒈", "易", "衣"]
    );
    let merged = with_symbols(database(&["已", "以", "易"]), numbers());
    assert_eq!(words(&merged), vec!["已", "以", "易"]);
}

#[test]
fn a_symbol_shared_by_several_names_follows_the_earliest_of_them() {
    let shared = || SymbolRow {
        item: WordItem::new("dg", "√", 0, CandidateSource::Emoji, ""),
        anchors: vec!["对钩", "打钩"],
        ambiguous: false,
        unanchored: false,
    };
    let merged = with_symbols(database(&["打钩", "大哥", "对钩"]), vec![shared()]);
    assert_eq!(words(&merged), vec!["打钩", "√", "大哥", "对钩"]);
    // 表里靠前的名称不在候选里时跟着在的那个，不因此消失。
    let merged = with_symbols(database(&["大哥", "打钩"]), vec![shared()]);
    assert_eq!(words(&merged), vec!["大哥", "打钩", "√"]);
}

#[test]
fn unanchored_symbols_take_the_last_place_of_the_first_page_or_nothing() {
    let seven = || database(&["一", "二", "三", "四", "五", "六", "七"]);
    let merged = with_symbols(seven(), vec![symbol("◎", "同心圆", false, true)]);
    assert_eq!(words(&merged)[5], "◎");
    assert_eq!(merged.len(), 8);
    // 列表短时接在末尾。
    let merged = with_symbols(
        database(&["一", "二"]),
        vec![symbol("◎", "同心圆", false, true)],
    );
    assert_eq!(words(&merged), vec!["一", "二", "◎"]);
    // 首字母匹配和单音节在名称不在时不出。
    let merged = with_symbols(
        seven(),
        vec![
            symbol("℃", "摄氏度", false, false),
            symbol("π", "派", true, false),
        ],
    );
    assert_eq!(merged, seven());
    // 列表空时不加，空格键不会上屏符号。
    assert!(with_symbols(Vec::new(), vec![symbol("±", "正负", false, true)]).is_empty());
}

#[test]
fn a_symbol_never_takes_the_first_place() {
    // 线性同余伪随机：列表长短不一、名称有时在首位、有时在中间、有时不在。
    let mut state = 0x2545_f491_u64;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((state >> 33) as usize) % bound
    };
    let names = ["正负", "派", "摄氏度", "同心圆"];
    for _ in 0..500 {
        let length = next(80);
        let mut list: Vec<WordItem> = (0..length)
            .map(|index| row(&format!("词{index}"), CandidateSource::Database))
            .collect();
        for name in names {
            if length > 0 && next(2) == 0 {
                let at = next(length);
                list[at] = row(name, CandidateSource::Database);
            }
        }
        let symbols = vec![
            symbol("±", "正负", false, true),
            symbol("π", "派", true, false),
            symbol("℃", "摄氏度", false, false),
            symbol("◎", "同心圆", false, true),
        ];
        let merged = with_symbols(list, symbols);
        if let Some(first) = merged.first() {
            assert_ne!(first.source, CandidateSource::Emoji, "{:?}", words(&merged));
        }
    }
}

#[test]
fn leading_expressive_rows_move_behind_the_first_word() {
    let mut list = vec![
        row(">", CandidateSource::Emoji),
        row("(>_<)", CandidateSource::Kaomoji),
        row("大于", CandidateSource::Database),
        row("大", CandidateSource::Database),
    ];
    keep_expressive_rows_off_the_lead(&mut list);
    assert_eq!(words(&list), vec!["大于", ">", "(>_<)", "大"]);
    // 首位已经是词时不动；整个列表都是这些行时也不动。
    keep_expressive_rows_off_the_lead(&mut list);
    assert_eq!(words(&list), vec!["大于", ">", "(>_<)", "大"]);
    let mut only = vec![
        row("😀", CandidateSource::Emoji),
        row("(^_^)", CandidateSource::Kaomoji),
    ];
    keep_expressive_rows_off_the_lead(&mut only);
    assert_eq!(words(&only), vec!["😀", "(^_^)"]);
    keep_expressive_rows_off_the_lead(&mut []);

    // 固定在第 3 位的词和第 2 位的云候选原地不动，提到首位的是后面第一个普通词。
    let mut fixed = row("大于", CandidateSource::Database);
    fixed.fixed_position = 3;
    let mut list = vec![
        row(">", CandidateSource::Emoji),
        row("大鱼", CandidateSource::CloudSuggestion),
        fixed,
        row("＞", CandidateSource::Emoji),
        row("大", CandidateSource::Database),
        row("达", CandidateSource::Database),
    ];
    keep_expressive_rows_off_the_lead(&mut list);
    assert_eq!(words(&list), vec!["大", "大鱼", "大于", ">", "＞", "达"]);
    // 只剩固定词时退而取第一个词。
    let mut fixed = row("大于", CandidateSource::Database);
    fixed.fixed_position = 3;
    let mut list = vec![row(">", CandidateSource::Emoji), fixed];
    keep_expressive_rows_off_the_lead(&mut list);
    assert_eq!(words(&list), vec!["大于", ">"]);
}

/// #11896：拆不成音节的输入（`gi`、`wi`）只剩 emoji 行，云候选开着时引擎在第二格留一个占位席位。席位和 AI 行都不是词，也不能被选中；退而取第一个词的那一步以前会把席位提到首位，而 Windows 候选窗不画这一行，于是整页一个高亮行也没有（`Invalid candidate highlight`），Server 在输入队列上停机。没有可挪的词时就留在原样。
#[test]
fn online_seats_never_take_the_lead_from_expressive_rows() {
    for seat in [
        CandidateSource::CloudPending,
        CandidateSource::AiPending,
        CandidateSource::CloudSuggestion,
        CandidateSource::AiSuggestion,
    ] {
        let mut list = vec![
            row("🎁", CandidateSource::Emoji),
            row("☁", seat),
            row("🧡", CandidateSource::Emoji),
        ];
        keep_expressive_rows_off_the_lead(&mut list);
        assert_eq!(words(&list), vec!["🎁", "☁", "🧡"], "{seat:?}");
    }
    // 席位前面没有词、后面有词时，提到首位的仍是那个词，席位跟着表情行往后挪。
    let mut list = vec![
        row("🎁", CandidateSource::Emoji),
        row("☁", CandidateSource::CloudPending),
        row("鸡", CandidateSource::Database),
        row("🧡", CandidateSource::Emoji),
    ];
    keep_expressive_rows_off_the_lead(&mut list);
    assert_eq!(words(&list), vec!["鸡", "☁", "🎁", "🧡"]);
}

#[test]
fn symbols_are_deduplicated_and_win_over_emoji_presentation() {
    // 列表里已有同样文字时不再加。
    let merged = with_symbols(
        database(&["大于", ">"]),
        vec![
            symbol(">", "大于", false, true),
            symbol("＞", "大于", false, true),
        ],
    );
    assert_eq!(words(&merged), vec!["大于", "＞", ">"]);
    // ✔️ 与符号 ✔ 只差 U+FE0F：留符号行，去掉 emoji 行；文字完全相同的 emoji 行同样去掉。
    let merged = insert_mixed_rows_with_japanese(
        database(&["对号", "对好"]),
        Vec::new(),
        vec![
            depicting("✔\u{FE0F}", CandidateSource::Emoji, "对号"),
            depicting("√", CandidateSource::Emoji, "对号"),
            depicting("👍", CandidateSource::Emoji, "对号"),
        ],
        Vec::new(),
        vec![
            symbol("√", "对号", false, true),
            symbol("✔", "对号", false, true),
        ],
        None,
        None,
        1,
        0,
    );
    assert_eq!(words(&merged), vec!["对号", "√", "✔", "👍", "对好"]);
}

#[test]
fn latin_symbols_follow_the_english_row_of_their_name() {
    let merged = insert_mixed_rows_with_japanese(
        database(&["嘎嘛", "噶"]),
        vec![english("gamma", "gamma")],
        Vec::new(),
        Vec::new(),
        vec![
            symbol("γ", "gamma", false, true),
            symbol("Γ", "gamma", false, true),
        ],
        Some("gamma"),
        None,
        1,
        0,
    );
    assert_eq!(words(&merged), vec!["gamma", "γ", "Γ", "嘎嘛", "噶"]);
    // 英文不领先时进优先位置，符号照样跟着它。
    let merged = insert_mixed_rows_with_japanese(
        database(&["嘎嘛", "噶"]),
        vec![english("gamma", "gamma")],
        Vec::new(),
        Vec::new(),
        vec![symbol("γ", "gamma", false, true)],
        None,
        None,
        1,
        0,
    );
    assert_eq!(words(&merged), vec!["嘎嘛", "gamma", "γ", "噶"]);
}

#[test]
fn mixed_adds_symbols_only_when_switched_on_and_allowed() {
    let mut queries = CandidateQueries::new(&RuntimePaths::default(), default_profile());
    let list = || database(&["政府", "正负", "正副"]);
    let symbols_on = MixedExpressiveOptions {
        symbol_candidates: true,
        ..MixedExpressiveOptions::default()
    };
    let mix = |queries: &mut CandidateQueries, expressive, allowed, scheme| {
        queries.mixed(
            list(),
            "zhengfu",
            scheme,
            EnglishInputOptions::default(),
            expressive,
            false,
            LocalInputMode::None,
            true,
            allowed,
            None,
            6,
            true,
        )
    };
    assert_eq!(
        words(&mix(&mut queries, symbols_on, true, SchemeType::Quanpin)),
        vec!["政府", "正负", "±", "正副"]
    );
    // 开关关着、调用方不允许（光标前缀解码、辅助码激活）、五笔：列表原样。
    assert_eq!(
        mix(
            &mut queries,
            MixedExpressiveOptions::default(),
            true,
            SchemeType::Quanpin
        ),
        list()
    );
    assert_eq!(
        mix(&mut queries, symbols_on, false, SchemeType::Quanpin),
        list()
    );
    assert_eq!(
        mix(&mut queries, symbols_on, true, SchemeType::Wubi),
        list()
    );
    assert!(queries.english.is_none());
}
