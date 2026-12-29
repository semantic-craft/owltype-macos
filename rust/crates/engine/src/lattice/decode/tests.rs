use std::collections::HashSet;

use super::super::ngram::tests::{pair_table, triple_table};
use super::super::personal::tests::record_run;
use super::*;

pub(crate) type Table = HashMap<String, Vec<LatticeLexeme>>;

pub(crate) fn row(key: &str, value: &str, weight: i64) -> LatticeLexeme {
    LatticeLexeme {
        key: key.to_owned(),
        value: value.to_owned(),
        weight,
    }
}

/// Rows keyed by the `'`-joined span, the C++ `make_table_lattice_lookup`.
pub(crate) fn table(entries: &[(&str, &[(&str, i64)])]) -> Table {
    entries
        .iter()
        .map(|(key, rows)| {
            (
                (*key).to_owned(),
                rows.iter()
                    .map(|(value, weight)| row(key, value, *weight))
                    .collect(),
            )
        })
        .collect()
}

pub(crate) fn lookup(table: &Table) -> impl FnMut(&[String]) -> Vec<LatticeLexeme> + '_ {
    move |span: &[String]| table.get(&span.join("'")).cloned().unwrap_or_default()
}

pub(crate) fn syllables(text: &str) -> Vec<String> {
    text.split('\'').map(str::to_owned).collect()
}

fn decode(text: &str, rows: &Table, options: &LatticeOptions<'_>) -> Vec<SentencePath> {
    decode_sentences(&syllables(text), &mut lookup(rows), options)
}

fn best(text: &str, rows: &Table, options: &LatticeOptions<'_>) -> String {
    let paths = decode(text, rows, options);
    assert!(!paths.is_empty(), "the lattice decoded nothing for {text}");
    paths[0].sentence.clone()
}

#[test]
fn sentence_lookup_scans_existing_paths() {
    let paths = vec![SentencePath {
        sentence: "你好".to_owned(),
        key: "ni'hao".to_owned(),
        log_prob: 0.0,
        words: vec!["你".to_owned(), "好".to_owned()],
        typo_edges: 0,
    }];
    assert!(contains_sentence(&paths, "你好"));
    assert!(!contains_sentence(&paths, "泥好"));
}

#[test]
fn a_complete_phrase_does_not_lose_to_extra_frequency_terms() {
    let rows = table(&[
        ("xing'he", &[("星禾", 50_000)]),
        ("mian'ban", &[("面板", 20_000)]),
        ("xing'he'mian'ban", &[("星河面板", 100)]),
    ]);
    assert_eq!(
        best("xing'he'mian'ban", &rows, &LatticeOptions::default()),
        "星河面板"
    );
}

#[test]
fn edge_log_prob_projects_unigrams_and_rewards_phrases() {
    let options = LatticeOptions::default();
    assert!((edge_log_prob(1_000_000, 1, &options) - 0.0).abs() < 1e-12);
    assert_eq!(edge_log_prob(0, 1, &options), -(1e6f64).ln());
    assert_eq!(
        edge_log_prob(-5, 1, &options),
        edge_log_prob(1, 1, &options)
    );
    assert!((edge_log_prob(100, 2, &options) - (100f64.ln() + 20.0)).abs() < 1e-12);
    let odd = LatticeOptions {
        unigram_z: 0.5,
        ..LatticeOptions::default()
    };
    assert_eq!(edge_log_prob(10, 1, &odd), edge_log_prob(10, 1, &options));
}

#[test]
fn columns_reserve_their_incoming_beam_fanout() {
    let edge = |end| Edge {
        end,
        word: "词".to_owned(),
        key: "ci".to_owned(),
        log_prob: 0.0,
        typo: false,
    };
    let graph = vec![vec![edge(1), edge(2)], vec![edge(2)], vec![]];
    let extra = vec![vec![], vec![edge(2)], vec![]];

    assert_eq!(column_capacities(&graph, Some(&extra), 4), [1, 1, 3, 0]);
}

#[test]
fn decode_without_bigram_does_not_allocate_bigram_rows() {
    let graph = vec![Vec::new()];
    let options = LatticeOptions::default();
    let (paths, allocations) =
        crate::ime::personal_rerank::allocations::count(|| decode_graph(&graph, &options, None));

    assert!(paths.is_empty());
    assert_eq!(allocations, 3);
}

#[test]
fn bigram_row_allocations_do_not_grow_with_column_count() {
    use crate::ime::personal_rerank::allocations::measure;

    let directory = tempfile::tempdir().unwrap();
    let bigram = Arc::new(pair_table(
        directory.path(),
        "zero.bin",
        &[("甲", "甲", 0.0)],
    ));
    for length in [1, 2, 8, 32] {
        let graph = (0..length)
            .map(|position| {
                vec![Edge {
                    end: position + 1,
                    word: "甲".to_owned(),
                    key: "jia".to_owned(),
                    log_prob: -1.0,
                    typo: false,
                }]
            })
            .collect();
        let options = LatticeOptions {
            beam: 1,
            nbest: 1,
            ..LatticeOptions::default()
        };
        let (plain, without) = measure(|| decode_graph(&graph, &options, None));
        let options = LatticeOptions {
            bigram: Some(Arc::clone(&bigram)),
            ..options
        };
        let (scored, with) = measure(|| decode_graph(&graph, &options, None));
        assert_eq!(scored, plain);
        assert_eq!(with.remaining_bytes, without.remaining_bytes);
        assert_eq!(with.minimum_bytes, 0);
        assert!(with.peak_bytes <= without.peak_bytes + 256);
        assert!(
            with.allocations <= without.allocations + 3,
            "{length} 列：无表 {without:?}，有表 {with:?}"
        );
    }
}

/// test_pinyin.cpp:540-548, like the other fake-lookup lattice cases of `test_word_lattice` (:534-677) ported here and in merge.rs; the SQLite lookup case (:641-666) is in dictionary/pinyin.rs.
#[test]
fn nie_zi_prefers_the_phrase() {
    let rows = table(&[
        ("nie", &[("捏", 8000), ("聂", 4000), ("镊", 3000)]),
        ("zi", &[("子", 9000)]),
        ("nie'zi", &[("镊子", 18000), ("孽子", 2000)]),
    ]);
    assert_eq!(best("nie'zi", &rows, &LatticeOptions::default()), "镊子");
}

/// test_pinyin.cpp:550-564.
#[test]
fn five_syllables_join_the_best_phrases() {
    let rows = table(&[
        ("gao", &[("高", 12000), ("搞", 11000)]),
        ("tan", &[("谈", 9000), ("碳", 4000), ("摊", 3500)]),
        ("gang", &[("刚", 9000), ("钢", 5000), ("岗", 4000)]),
        ("nie", &[("捏", 8000), ("镊", 3000)]),
        ("zi", &[("子", 9000)]),
        ("gao'tan", &[("高谈", 20000)]),
        ("tan'gang", &[("碳钢", 16000)]),
        ("nie'zi", &[("镊子", 18000)]),
    ]);
    let paths = decode("gao'tan'gang'nie'zi", &rows, &LatticeOptions::default());
    assert_eq!(paths[0].sentence, "高碳钢镊子");
    assert_eq!(paths[0].key, "gao'tan'gang'nie'zi");
    assert_eq!(paths[0].words, ["高", "碳钢", "镊子"]);
    assert_eq!(paths[0].typo_edges, 0);
}

#[test]
fn a_sentence_final_particle_beats_a_commoner_homophone() {
    let rows = table(&[
        ("zhai'quan", &[("债券", 5000)]),
        ("ma", &[("马", 9000), ("吗", 3000)]),
    ]);
    assert_eq!(
        best("zhai'quan'ma", &rows, &LatticeOptions::default()),
        "债券吗"
    );
}

#[test]
fn the_particle_bonus_is_only_for_the_last_word() {
    let rows = table(&[
        ("ma", &[("马", 9000), ("吗", 3000)]),
        ("shang", &[("上", 9000)]),
    ]);
    assert_eq!(best("ma'shang", &rows, &LatticeOptions::default()), "马上");
}

/// 一句话开头的第一条边是只出现在句尾的语气词时扣分：聊天里一条消息开头的 ba'ken'ding 是「爸肯定」，不是「吧肯定」。权重取自锁定词库。句中（`opens_sentence` 为假）照旧按词频。
#[test]
fn a_sentence_does_not_open_with_a_final_particle() {
    let rows = table(&[
        ("ba", &[("吧", 8425271), ("爸", 6909598)]),
        ("ken'ding", &[("肯定", 1530000)]),
    ]);
    let mut options = LatticeOptions::default();
    assert_eq!(best("ba'ken'ding", &rows, &options), "吧肯定");
    options.opens_sentence = true;
    assert_eq!(best("ba'ken'ding", &rows, &options), "爸肯定");
    assert!(opens_sentence(""));
    assert!(opens_sentence("好的\n"));
    assert!(opens_sentence("到了。"));
    assert!(!opens_sentence("你和"));
}

/// 「高铁 | 飘了」两个条目各拿一份成词奖励，「高铁票 | 了」的「了」一份也没有，不计 n-gram 时前者领先 8.7。单独的助词拿到加分后，两者差距不到 1，交给 n-gram 和逐键模型决定（产品的二元表里「票」接「了」，评测里这句因此改对）。权重取自锁定词库。
#[test]
fn a_lone_function_word_competes_with_entries_that_swallow_it() {
    let rows = table(&[
        ("gao'tie", &[("高铁", 60812)]),
        ("gao'tie'piao", &[("高铁票", 3413)]),
        ("piao", &[("票", 179517), ("飘", 56068)]),
        ("le", &[("了", 52009647)]),
        ("piao'le", &[("飘了", 17738)]),
    ]);
    let paths = decode("gao'tie'piao'le", &rows, &LatticeOptions::default());
    let score = |sentence: &str, words: usize| {
        paths
            .iter()
            .find(|path| path.sentence == sentence && path.words.len() == words)
            .map(|path| path.log_prob)
            .unwrap_or_else(|| panic!("{sentence} is not among {paths:?}"))
    };
    let swallowed = score("高铁飘了", 2);
    let split = score("高铁票了", 2);
    assert!((swallowed - split).abs() < 1.0, "{swallowed} vs {split}");
    let span = |reading: &str| reading.split('\'').map(str::to_string).collect::<Vec<_>>();
    assert_eq!(function_word_bonus("了", &span("le")), FUNCTION_WORD_BONUS);
    assert_eq!(function_word_bonus("的", &span("de")), FUNCTION_WORD_BONUS);
    // 读音不是轻声助词时不加：「了」读 liao、「的」读 di、「着」读 zhao。
    assert_eq!(function_word_bonus("了", &span("liao")), 0.0);
    assert_eq!(function_word_bonus("的", &span("di")), 0.0);
    assert_eq!(function_word_bonus("着", &span("zhao")), 0.0);
    // 只加给单独成边的助词，多字条目照旧。
    assert_eq!(function_word_bonus("飘了", &span("piao'le")), 0.0);
}

/// 只认「下周四上线」这一句的打分器：它的前缀每字 -1，别的每字 -6。数一数被要了几条文字的分，看备忘有没有用上。
struct PrefersOneSentence {
    sentence: &'static str,
    scored: std::sync::atomic::AtomicUsize,
}

impl crate::ordering::SentenceScorer for PrefersOneSentence {
    fn log_probabilities(&self, _context: &str, candidates: &[&str]) -> Vec<f32> {
        self.scored
            .fetch_add(candidates.len(), std::sync::atomic::Ordering::Relaxed);
        candidates
            .iter()
            .map(|text| {
                if self.sentence.starts_with(text) {
                    -1.0
                } else {
                    -6.0
                }
            })
            .collect()
    }
}

/// 只看词频，「下周死上线」领先「下周四上线」。模型在每一列剪枝之后给束里的前缀打分，分数随假设带到后面的列，「下周四」一路领先，成为首选；交出去的分里不带它的模型分，仍是它在词网格里的分。同一段上文再解一遍，前面各列的分全从备忘里取，不再问模型。
#[test]
fn the_beam_model_scores_prefixes_and_remembers_them() {
    let rows = table(&[
        ("xia'zhou", &[("下周", 50000)]),
        ("si", &[("死", 9000), ("四", 8000)]),
        ("si'shang", &[("死伤", 20000)]),
        ("shang", &[("上", 9000)]),
        ("xian", &[("线", 8000), ("闲", 7000)]),
        ("shang'xian", &[("上线", 20000)]),
    ]);
    let mut options = LatticeOptions {
        beam: 2,
        ..LatticeOptions::default()
    };
    let plain = decode("xia'zhou'si'shang'xian", &rows, &options);
    assert_eq!(plain[0].sentence, "下周死上线");
    let lattice_score = plain
        .iter()
        .find(|path| path.sentence == "下周四上线")
        .map(|path| path.log_prob)
        .unwrap_or_else(|| panic!("下周四上线 is not among {plain:?}"));

    let scorer = PrefersOneSentence {
        sentence: "下周四上线",
        scored: Default::default(),
    };
    let memo = RefCell::default();
    options.beam_model = Some(BeamModel {
        scorer: &scorer,
        context: "",
        weight: BEAM_MODEL_WEIGHT,
        memo: &memo,
    });
    let scored_paths = decode("xia'zhou'si'shang'xian", &rows, &options);
    assert_eq!(scored_paths[0].sentence, "下周四上线");
    assert!((scored_paths[0].log_prob - lattice_score).abs() < 1e-9);
    let scored = scorer.scored.load(std::sync::atomic::Ordering::Relaxed);
    assert!(scored > 0);
    assert_eq!(
        best("xia'zhou'si'shang'xian", &rows, &options),
        "下周四上线"
    );
    assert_eq!(
        scorer.scored.load(std::sync::atomic::Ordering::Relaxed),
        scored
    );
}

#[test]
fn reduplicated_interjections_take_no_phrase_bonus() {
    assert_eq!(bonus_syllables("啊啊", 2), 1);
    assert_eq!(bonus_syllables("呃呃呃", 3), 1);
    assert_eq!(bonus_syllables("爸爸", 2), 2);
    assert_eq!(bonus_syllables("哈哈", 2), 2);
    assert_eq!(bonus_syllables("啊", 1), 1);
}

/// test_pinyin.cpp:598-612.
#[test]
fn hen_la_ji_beats_the_rarer_homophone() {
    let rows = table(&[
        ("xing", &[("性", 8000)]),
        ("neng", &[("能", 8000)]),
        ("hen", &[("很", 20000), ("狠", 3000)]),
        ("la", &[("拉", 5000)]),
        ("ji", &[("圾", 4000)]),
        ("xing'neng", &[("性能", 15000)]),
        ("la'ji", &[("垃圾", 14000)]),
    ]);
    let sentence = best("xing'neng'hen'la'ji", &rows, &LatticeOptions::default());
    assert!(
        sentence.contains("很垃圾") && !sentence.contains("狠垃圾"),
        "{sentence}"
    );
}

#[test]
fn paths_are_distinct_sorted_and_capped() {
    let rows = table(&[
        ("shu", &[("书", 9000), ("输", 8000), ("数", 7000)]),
        ("ru", &[("入", 9000), ("如", 8000)]),
        ("shu'ru", &[("输入", 20000)]),
    ]);
    let options = LatticeOptions {
        nbest: 3,
        ..LatticeOptions::default()
    };
    let paths = decode("shu'ru", &rows, &options);
    assert_eq!(paths.len(), 3);
    assert_eq!(paths[0].sentence, "输入");
    assert!(paths
        .windows(2)
        .all(|pair| pair[0].log_prob >= pair[1].log_prob));
    let sentences: HashSet<_> = paths.iter().map(|path| path.sentence.as_str()).collect();
    assert_eq!(sentences.len(), paths.len());
    assert!(decode_sentences(&[], &mut lookup(&rows), &options).is_empty());
    assert!(
        decode("shu'xx", &rows, &options).is_empty(),
        "an uncovered syllable leaves no path"
    );
}

#[test]
fn same_sentence_from_two_segmentations_is_listed_once() {
    let rows = table(&[("ma", &[("马", 9000)]), ("ma'ma", &[("马马", 100)])]);
    let paths = decode("ma'ma", &rows, &LatticeOptions::default());
    assert_eq!(paths.len(), 1);
    assert_eq!(
        paths[0].words,
        ["马马"],
        "the higher-scoring spelling survives"
    );
}

#[test]
fn sentence_path_dedup_uses_no_temporary_heap_state_for_small_beams() {
    let mut paths = (0..32)
        .map(|index| SentencePath {
            sentence: format!("句{}", index % 16),
            key: "a".to_owned(),
            log_prob: index as f64,
            words: vec!["句".to_owned()],
            typo_edges: 0,
        })
        .collect::<Vec<_>>();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        retain_unique_sentences(&mut paths, 12);
    });

    assert_eq!(allocations, 0);
    assert_eq!(paths.len(), 12);
}

#[test]
fn repeated_span_cache_keys_do_not_allocate_joined_strings() {
    let syllables = vec!["a".to_owned(); 8];
    let options = LatticeOptions {
        max_phrase_syllables: 3,
        ..LatticeOptions::default()
    };
    let (graph, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let mut lookup = |_: &[String]| Vec::new();
        build_graph(&syllables, &mut lookup, &options)
    });

    assert!(graph.iter().all(Vec::is_empty));
    assert!(
        allocations <= 8,
        "span cache should avoid joined key allocations: {allocations}"
    );
}

#[test]
fn span_limit_and_empty_values_are_respected() {
    let rows = table(&[("a", &[("", 900_000), ("甲", 10), ("乙", 1_000_000)])]);
    let options = LatticeOptions {
        span_limit: 2,
        ..LatticeOptions::default()
    };
    let paths = decode("a", &rows, &options);
    assert_eq!(paths.len(), 1, "the third row is past the span limit");
    assert_eq!(paths[0].sentence, "甲");
    let mut calls = 0;
    let mut counting = |span: &[String]| {
        calls += 1;
        rows.get(&span.join("'")).cloned().unwrap_or_default()
    };
    decode_sentences(&syllables("a'a'a"), &mut counting, &options);
    assert_eq!(calls, 3, "a, a'a and a'a'a are each looked up once");
}

#[test]
fn row_key_falls_back_to_the_span_key() {
    let mut rows = table(&[("ni", &[("你", 9000)]), ("hao", &[("好", 9000)])]);
    rows.insert("ni'hao".into(), vec![row("", "你好", 30000)]);
    let paths = decode("ni'hao", &rows, &LatticeOptions::default());
    assert_eq!(paths[0].sentence, "你好");
    assert_eq!(paths[0].key, "ni'hao");
}

#[test]
fn bigram_flips_the_transition() {
    let directory = tempfile::tempdir().unwrap();
    let rows = table(&[
        ("pei'zhi", &[("配置", 20000)]),
        ("yu", &[("于", 900000), ("与", 300000)]),
        ("quan'xian", &[("权限", 18000)]),
    ]);
    let text = "pei'zhi'yu'quan'xian";
    assert_eq!(best(text, &rows, &LatticeOptions::default()), "配置于权限");

    let bigram = Arc::new(pair_table(
        directory.path(),
        "transition.bin",
        &[("配置", "与", 3.0)],
    ));
    let mut options = LatticeOptions {
        bigram: Some(bigram),
        ..LatticeOptions::default()
    };
    let with = decode(text, &rows, &options);
    assert_eq!(
        with[0].sentence, "配置与权限",
        "one known pair flips the path"
    );
    // A pair the corpus never saw is not penalised into last place, which is what makes the table safe to ship against a partial corpus.
    assert!(with.len() > 1, "the alternative path is still generated");

    // The weight has to be able to turn the term off again.
    options.bigram_weight = 0.0;
    assert_eq!(best(text, &rows, &options), "配置于权限");
}

#[test]
fn an_unlikely_pair_does_not_lose_to_an_unseen_one() {
    let directory = tempfile::tempdir().unwrap();
    let rows = table(&[
        ("yi'da", &[("一大", 301240), ("益达", 200000)]),
        ("tuo", &[("拖", 463823)]),
    ]);
    let text = "yi'da'tuo";
    assert_eq!(best(text, &rows, &LatticeOptions::default()), "一大拖");

    // The shipped table has 句首 -> 一大 at -1.0 and no 句首 -> 益达 at all (#7583).
    let bigram = Arc::new(pair_table(
        directory.path(),
        "start.bin",
        &[(SENTENCE_START, "一大", -1.0)],
    ));
    let options = LatticeOptions {
        bigram: Some(bigram),
        ..LatticeOptions::default()
    };
    assert_eq!(
        best(text, &rows, &options),
        "一大拖",
        "a pair scored below chance weighs the same as a pair the table never kept"
    );
}

#[test]
fn trigram_reorders_the_finished_paths() {
    let directory = tempfile::tempdir().unwrap();
    let rows = table(&[
        ("shu'ru", &[("输入", 20000)]),
        ("fa", &[("法", 800000), ("发", 900000)]),
    ]);
    let text = "shu'ru'fa";
    let plain = decode(text, &rows, &LatticeOptions::default());
    assert!(plain.len() >= 2);
    assert_eq!(plain[0].sentence, "输入发");

    let trigram = Arc::new(triple_table(
        directory.path(),
        "triple.bin",
        &[(SENTENCE_START, "输入", "法", 4.0)],
    ));
    let mut options = LatticeOptions {
        trigram: Some(trigram),
        ..LatticeOptions::default()
    };
    assert_eq!(best(text, &rows, &options), "输入法");
    options.trigram_weight = 0.0;
    assert_eq!(
        best(text, &rows, &options),
        "输入发",
        "weight zero leaves the search order alone"
    );
}

#[test]
fn sentence_options_search_six() {
    let paths = RuntimePaths::default();
    let shown = make_sentence_lattice_options(&paths, false);
    assert_eq!(
        (shown.nbest, shown.emit),
        (6, 1),
        "the default searches six and shows one"
    );
    let all = make_sentence_lattice_options(&paths, true);
    assert_eq!(
        (all.nbest, all.emit),
        (6, 0),
        "alternatives search the same six and show them"
    );
    assert!(all.bigram.is_none() && all.trigram.is_none());
    assert_eq!(all.beam, 32);
    assert!(all.include_lattice_best && !all.show_next_on_duplicate);
}

#[test]
fn sentence_options_load_the_generation_tables() {
    let directory = tempfile::tempdir().unwrap();
    pair_table(
        directory.path(),
        assets::BIGRAM_TABLE,
        &[("配置", "与", 3.0)],
    );
    let paths = RuntimePaths {
        dictionaries: directory.path().to_path_buf(),
        ..RuntimePaths::default()
    };
    let options = make_sentence_lattice_options(&paths, true);
    assert_eq!(options.bigram.expect("bigram loads").len(), 1);
    assert!(options.trigram.is_none());
}

fn personal_lexicon() -> Table {
    // 想 leads 翔 by ln(4.5) = 1.5 nats of static evidence.
    table(&[
        ("wo", &[("我", 900000)]),
        ("ni", &[("你", 900000)]),
        ("xiang", &[("想", 450000), ("翔", 100000)]),
        ("qu", &[("去", 400000), ("区", 100000)]),
    ])
}

fn with_personal(personal: &PersonalNgram) -> LatticeOptions<'_> {
    LatticeOptions {
        personal: Some(personal),
        ..LatticeOptions::default()
    }
}

#[test]
fn empty_personal_model_changes_nothing() {
    let rows = personal_lexicon();
    let empty = PersonalNgram::default();
    let plain = decode("wo'xiang'qu", &rows, &LatticeOptions::default());
    let with_empty = decode("wo'xiang'qu", &rows, &with_personal(&empty));
    assert_eq!(plain, with_empty);
    assert_eq!(plain[0].sentence, "我想去");
}

#[test]
fn one_pick_flips_a_path_one_acceptance_does_not() {
    let rows = personal_lexicon();
    let mut accepted = PersonalNgram::default();
    record_run(&mut accepted, &["我", "翔"], 1);
    assert_eq!(best("wo'xiang", &rows, &with_personal(&accepted)), "我想");
    let mut picked = PersonalNgram::default();
    record_run(&mut picked, &["我", "翔"], 2);
    assert_eq!(best("wo'xiang", &rows, &with_personal(&picked)), "我翔");

    let silenced = LatticeOptions {
        personal_weight: 0.0,
        ..with_personal(&picked)
    };
    assert_eq!(best("wo'xiang", &rows, &silenced), "我想");
}

#[test]
fn personal_trigram_tells_contexts_apart() {
    // After 我想 the user picked 区, after 你想 去. The bigram 想 -> 区/去 is a tie; only the trigram can tell them apart, and it has to beat 去's static lead to do it.
    let rows = personal_lexicon();
    let mut model = PersonalNgram::default();
    for _ in 0..4 {
        record_run(&mut model, &["我", "想", "区"], 1);
        record_run(&mut model, &["你", "想", "去"], 1);
    }
    assert_eq!(best("wo'xiang'qu", &rows, &with_personal(&model)), "我想区");
    assert_eq!(best("ni'xiang'qu", &rows, &with_personal(&model)), "你想去");
}

#[test]
fn typo_sentence_needs_a_typo_edge_and_a_better_score() {
    let rows = table(&[
        ("shi", &[("是", 900000)]),
        ("jina", &[]),
        ("jian", &[("见", 500000)]),
        ("shi'jian", &[("时间", 30000)]),
        ("ta", &[("他", 900000)]),
    ]);
    let text = "ta'shi'jian";
    let mut rows_lookup = lookup(&rows);
    let options = LatticeOptions::default();
    let literal = decode_sentences(&syllables(text), &mut rows_lookup, &options);
    assert_eq!(literal[0].sentence, "他时间");

    let edge = |value: &str, weight: i64, penalty: f64| TypoEdge {
        start: 1,
        end: 3,
        key: "shi'jian".into(),
        value: value.into(),
        weight,
        penalty,
    };
    // A typo phrase worth more than the literal one wins and carries its own key.
    let typo = decode_typo_sentence(
        &syllables(text),
        &mut rows_lookup,
        &options,
        &literal[0],
        &[edge("事件", 90000, 0.5)],
    )
    .expect("the typo sentence outscores the literal one");
    assert_eq!(typo.sentence, "他事件");
    assert_eq!(typo.key, "ta'shi'jian");
    assert_eq!(typo.words, ["他", "事件"]);
    assert_eq!(typo.edges, 1);
    assert_eq!(typo.literal_score, literal[0].log_prob);
    assert!(typo.score > typo.literal_score);
    assert!(!typo.leads(f64::INFINITY));
    assert!(typo.leads(0.0));
    assert!(!typo.leads(typo.score - typo.literal_score));

    // Too expensive: the literal path stays best, so there is no typo sentence.
    assert!(decode_typo_sentence(
        &syllables(text),
        &mut rows_lookup,
        &options,
        &literal[0],
        &[edge("事件", 90000, 40.0)],
    )
    .is_none());
    // The same sentence as the literal best is not a correction.
    assert!(decode_typo_sentence(
        &syllables(text),
        &mut rows_lookup,
        &options,
        &literal[0],
        &[edge("时间", 900000, 0.0)],
    )
    .is_none());
    // Edges outside the input or without a value are ignored.
    let invalid = [
        TypoEdge {
            start: 2,
            end: 4,
            ..edge("事件", 90000, 0.0)
        },
        TypoEdge {
            start: 2,
            end: 2,
            ..edge("事件", 90000, 0.0)
        },
        edge("", 90000, 0.0),
    ];
    assert!(decode_typo_sentence(
        &syllables(text),
        &mut rows_lookup,
        &options,
        &literal[0],
        &invalid
    )
    .is_none());
    assert!(decode_typo_sentence(
        &syllables(text),
        &mut rows_lookup,
        &options,
        &literal[0],
        &[]
    )
    .is_none());
}

/// 双拼的首选规则（#10018）拿 nonleading 模式给的那条纠错整句和字面整句比分：它必须是解出的路径里分数最高的那条带纠错边的路径。nonleading 取的是 64 条 n-best 里第一条带纠错边的，这只有在 n-best 按分数从高到低排时才成立，这里把两件事都钉住。
#[test]
fn the_nonleading_typo_sentence_is_the_best_scoring_typo_path() {
    let rows = table(&[
        ("ta", &[("他", 1000), ("她", 900)]),
        ("shi", &[("时", 1000), ("是", 900)]),
        ("jian", &[("间", 1000), ("见", 900)]),
        ("ta'shi", &[("他时", 500)]),
    ]);
    let text = "ta'shi'jian";
    let options = LatticeOptions::default();
    let graph = build_graph(&syllables(text), &mut lookup(&rows), &options);
    let wide = LatticeOptions {
        nbest: 64,
        ..options.clone()
    };
    let paths = decode_graph(&graph, &wide, None);
    assert!(paths.len() > 3);
    assert!(paths
        .windows(2)
        .all(|pair| pair[0].log_prob >= pair[1].log_prob));
    let literal = &paths[0];
    let edge = |start, end, key: &str, value: &str, weight, penalty| TypoEdge {
        start,
        end,
        key: key.into(),
        value: value.into(),
        weight,
        penalty,
    };
    // 三条互相重叠（一条路径只能用上其中一条）的纠错边，词频相近、罚分各不相同。
    let edges = [
        edge(1, 3, "shi'jian", "事件", 9000, 6.0),
        edge(1, 3, "shi'jian", "实践", 9000, 2.0),
        edge(0, 2, "ta'shi", "他是", 3000, 4.0),
    ];
    let best = decode_typo_on_graph_with_policy(&graph, &options, literal, &edges, true)
        .expect("a typo path");
    for single in &edges {
        let alone = decode_typo_on_graph_with_policy(
            &graph,
            &options,
            literal,
            std::slice::from_ref(single),
            true,
        )
        .expect("each edge alone gives a typo path");
        assert!(
            alone.score <= best.score,
            "{} {}",
            alone.sentence,
            best.sentence
        );
    }
    assert_eq!(best.sentence, "他实践");
    assert_eq!(best.edges, 1);
    // 只给罚分最高的那一条时，nonleading 仍给出用它的那条路径，分数更低。
    let worse = decode_typo_on_graph_with_policy(&graph, &options, literal, &edges[..1], true)
        .expect("a nonleading typo path");
    assert!(worse.score < best.score);
}

#[test]
fn typo_leads_ignores_zero_edges() {
    let typo = TypoSentence {
        sentence: "甲".into(),
        key: "jia".into(),
        score: 10.0,
        words: vec!["甲".into()],
        edges: 0,
        literal_score: 0.0,
    };
    assert!(!typo.leads(0.0));
}

fn pinned(start: usize, end: usize, word: &str, key: &str) -> PinnedSpan {
    PinnedSpan {
        start,
        end,
        word: word.to_owned(),
        key: key.to_owned(),
    }
}

fn pinned_words(spans: &[PinnedSpan]) -> Vec<&str> {
    spans.iter().map(|span| span.word.as_str()).collect()
}

#[test]
fn pinned_decode_keeps_the_pin_and_reconverts_around_it() {
    let rows = table(&[
        ("bei", &[("被", 9000), ("北", 5000), ("背", 4000)]),
        ("jing", &[("经", 9000), ("京", 3000), ("景", 2000)]),
        ("bei'jing", &[("背景", 30000), ("北京", 20000)]),
        ("qu", &[("去", 9000)]),
    ]);
    let options = LatticeOptions::default();
    let text = syllables("qu'bei'jing");
    let free = decode_pinned(&text, &mut lookup(&rows), &options, &[]);
    assert_eq!(pinned_words(&free), ["去", "背景"]);
    assert_eq!(free[1], pinned(1, 3, "背景", "bei'jing"));

    // 钉住一个两字词：它原样出现，左边照常解码。
    let word = decode_pinned(
        &text,
        &mut lookup(&rows),
        &options,
        &[pinned(1, 3, "北京", "bei'jing")],
    );
    assert_eq!(pinned_words(&word), ["去", "北京"]);

    // 钉住词中间的一个字：跨过它的词不能再用，左边那个音节单独解码。
    let character = decode_pinned(
        &text,
        &mut lookup(&rows),
        &options,
        &[pinned(2, 3, "京", "jing")],
    );
    assert_eq!(pinned_words(&character), ["去", "被", "京"]);
    assert_eq!(character[2], pinned(2, 3, "京", "jing"));
}

#[test]
fn a_pin_missing_from_the_dictionary_still_decodes() {
    let rows = table(&[("qu", &[("去", 9000)]), ("bei", &[("被", 9000)])]);
    let spans = decode_pinned(
        &syllables("qu'bei"),
        &mut lookup(&rows),
        &LatticeOptions::default(),
        &[pinned(1, 2, "贝", "bei")],
    );
    assert_eq!(pinned_words(&spans), ["去", "贝"]);
    assert!(decode_pinned(
        &syllables("qu'bei"),
        &mut lookup(&rows),
        &LatticeOptions::default(),
        &[pinned(1, 3, "贝", "bei")],
    )
    .is_empty());
}
