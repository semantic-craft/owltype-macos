use rusqlite::Connection;

use super::*;
use crate::dictionary::fixtures::{eval_resources, pinyin_db};

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

#[test]
fn longer_phrase_prefix_allocates_one_result_string() {
    let prefix = longer_phrase_prefix(&strings(&["ping", "guo"]));
    assert_eq!(prefix, "ping'guo'");
    assert_eq!(prefix.capacity(), prefix.len());
}

fn values(rows: &[DictRow]) -> Vec<&str> {
    rows.iter().map(|row| row.value.as_str()).collect()
}

#[test]
fn table_key_lookup_scans_existing_keys() {
    let keys = vec!["ni'hao".to_owned()];
    assert!(contains_table_key(&keys, "ni'hao"));
    assert!(!contains_table_key(&keys, "ni'he"));
}

#[test]
fn small_exact_segmentation_batches_avoid_transition_vector_allocation() {
    let segmentations = [strings(&["ni", "hao"]), strings(&["ni", "men"])];
    let (keys, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        exact_segmentations_by_table(&segmentations)
    });
    assert_eq!(keys["tbl_2_n"], ["ni'hao", "ni'men"]);
    assert!(allocations <= 7, "unexpected allocations: {allocations}");
}

#[test]
fn batch_sql_writes_placeholders_without_intermediate_vectors() {
    assert_eq!(
        batch_sql("tbl_2_n", 3, 32),
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_2_n\" WHERE \"key\" IN (?,?,?) ORDER BY \"weight\" DESC LIMIT 32"
    );
}

#[test]
fn limit_len_counts_the_written_digits() {
    for limit in [0, 7, 10, 32, 128, i64::from(i32::MAX), -5] {
        let mut written = String::new();
        push_limit(&mut written, limit);
        assert_eq!(limit_len(limit), written.len(), "{limit}");
    }
}

#[test]
fn exact_sql_writes_the_lookup_statement_directly() {
    let sql = exact_sql("tbl_2_n", 2147483647);
    assert_eq!(
        sql,
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_2_n\" WHERE \"key\" = ? ORDER BY \"weight\" DESC LIMIT 2147483647"
    );
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn range_sql_writes_the_lookup_statement_directly() {
    let sql = range_sql("tbl_2_n", 32);
    assert_eq!(
        sql,
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_2_n\" WHERE \"key\" >= ? AND \"key\" < ? ORDER BY \"weight\" DESC LIMIT 32"
    );
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn jianpin_sql_writes_the_lookup_statement_directly() {
    let sql = jianpin_sql("tbl_2_n", 128);
    assert_eq!(
        sql,
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_2_n\" WHERE \"jp\" = ? ORDER BY \"weight\" DESC LIMIT 128"
    );
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn han_char_exists_sql_writes_the_lookup_statement_directly() {
    let sql = han_char_exists_sql("tbl_1_n");
    assert_eq!(sql, "SELECT 1 FROM \"tbl_1_n\" WHERE value=?1 LIMIT 1");
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn find_weight_sql_writes_the_lookup_statement_directly() {
    let sql = find_weight_sql("tbl_2_n");
    assert_eq!(
        sql,
        "SELECT weight FROM \"tbl_2_n\" WHERE key=?1 AND value=?2 LIMIT 1"
    );
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn insert_word_sql_writes_the_lookup_statement_directly() {
    let sql = insert_word_sql("tbl_2_n");
    assert_eq!(
        sql,
        "INSERT INTO \"tbl_2_n\" (\"key\", \"jp\", \"value\", \"weight\") VALUES (?1, ?2, ?3, ?4)"
    );
    assert_eq!(sql.capacity(), sql.len());
}

#[test]
fn initial_sql_writes_the_lookup_statement_directly() {
    let sql = initial_sql(b'n', 24);
    assert_eq!(
        sql,
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_1_n\" WHERE \"key\" >= ?1 AND \"key\" < ?2 ORDER BY \"weight\" DESC LIMIT 24"
    );
    assert_eq!(sql.capacity(), sql.len());
}

fn cascade_fixture(directory: &Path) -> PinyinDatabase {
    let path = pinyin_db(
        directory,
        &[
            ("tbl_1_n", "ni", "你", 100),
            ("tbl_1_n", "na", "那", 90),
            ("tbl_1_n", "nin", "您", 95),
            ("tbl_2_n", "ni'hao", "你好", 1000),
            ("tbl_2_n", "ni'hao", "拟好", 800),
            ("tbl_2_n", "ni'hao", "你好", 10),
            ("tbl_2_n", "ni'men", "你们", 900),
            ("tbl_2_n", "nan'hai", "男孩", 500),
            ("tbl_2_s", "shi'jian", "时间", 900),
            ("tbl_2_s", "shi'jie", "世界", 700),
            ("tbl_2_z", "zha'ba", "扎吧", 1),
            ("tbl_2_z", "zha'ba", "扎吧", 1),
        ],
    );
    PinyinDatabase::open(&path)
}

// ---- Connection, change detection and the pinyin-free lookups ----

#[test]
fn dictionary_connections_map_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    let mapped: i64 = database
        .connection
        .as_ref()
        .unwrap()
        .query_row("PRAGMA mmap_size", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mapped, DICTIONARY_MMAP_SIZE);
    // 映射只改读法，查询结果照旧。
    assert_eq!(
        values(&database.query_exact_keys_per_key(&["ni'hao".to_string()], 1)["ni'hao"]),
        ["你好"]
    );
}

#[test]
fn a_missing_file_stays_missing_and_answers_empty() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("msime-pinyin.db");
    let mut database = PinyinDatabase::open(&path);
    assert!(!database.is_open());
    assert!(!path.exists(), "opening must not create the dictionary");
    assert!(!database.database_changed());
    assert!(database.query_initial("n", 10).is_empty());
    assert!(!database.han_char_exists("你"));
    assert!(database.insert_word("ni", "你").is_err());

    let empty = PinyinDatabase::open(Path::new(""));
    assert!(!empty.is_open());
}

#[test]
fn initial_lookup_ranges_over_the_single_letter_table() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    assert!(database.is_open());
    let rows = database.query_initial("n", 10);
    assert_eq!(rows.capacity(), 10);
    assert_eq!(values(&rows), ["你", "您", "那"]);
    assert_eq!(
        rows[0],
        DictRow {
            key: "ni".into(),
            value: "你".into(),
            weight: 100
        }
    );
    assert_eq!(values(&database.query_initial("n", 2)), ["你", "您"]);
    assert_eq!(values(&database.query_initial("ni", 10)), ["你", "您"]);
    // `i`, `u` and `v` name tables that do not exist; that is no rows, not an error.
    assert!(database.query_initial("i", 10).is_empty());
    assert!(database.query_initial("N", 10).is_empty());
    assert!(database.query_initial("", 10).is_empty());
    assert!(database.query_initial("n", 0).is_empty());
}

#[test]
fn han_char_existence_checks_only_single_character_tables() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    assert!(database.han_char_exists("你"));
    assert!(database.han_char_exists("那"));
    assert!(!database.han_char_exists("你好"));
    assert!(!database.han_char_exists("好"));
    assert!(!database.han_char_exists(""));
}

#[test]
fn data_version_moves_only_for_writes_from_other_connections() {
    let directory = tempfile::tempdir().unwrap();
    let mut database = cascade_fixture(directory.path());
    assert!(!database.database_changed());
    let other = Connection::open(directory.path().join("msime-pinyin.db")).unwrap();
    other
        .execute(
            "INSERT INTO tbl_1_n (key, jp, value, weight) VALUES ('ni', 'n', '伱', 1)",
            (),
        )
        .unwrap();
    assert!(database.database_changed());
    assert!(!database.database_changed());
}

#[test]
fn weights_beyond_i32_survive() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(directory.path(), &[("tbl_1_n", "ni", "你", 23_135_851_162)]);
    let database = PinyinDatabase::open(&path);
    assert_eq!(database.query_initial("n", 1)[0].weight, 23_135_851_162);
}

// ---- The cascade and the lookups built on the pinyin helpers ----

#[test]
fn cascade_prefers_exact_then_prefix_then_mixed_then_pure_jianpin() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    let query = |segments: &[&str], limit| {
        database.query_segments_keyed_flat(&strings(segments), limit, QuerySource::Quanpin)
    };

    // Exact key, deduplicated by value with the heavier row kept.
    let exact = query(&["ni", "hao"], usize::MAX);
    assert_eq!(values(&exact), ["你好", "拟好"]);
    assert_eq!(exact[0].weight, 1000);

    // Prefix range over the last, incomplete syllable.
    assert_eq!(values(&query(&["ni", "ha"], usize::MAX)), ["你好", "拟好"]);
    assert_eq!(values(&query(&["ni", "m"], usize::MAX)), ["你们"]);

    // An inner single letter keeps its literal `%`, so the range misses and the mixed jianpin filter answers.
    assert_eq!(values(&query(&["n", "hao"], usize::MAX)), ["你好", "拟好"]);
    assert_eq!(values(&query(&["s", "jie"], usize::MAX)), ["世界"]);

    // Pure jianpin: the mixed filter already admits every row with those initials.
    assert_eq!(
        values(&query(&["n", "h"], usize::MAX)),
        ["你好", "拟好", "男孩"]
    );
    assert_eq!(values(&query(&["s", "j"], usize::MAX)), ["时间", "世界"]);

    // A single letter is a prefix range over its single-character table.
    assert_eq!(values(&query(&["n"], usize::MAX)), ["你", "您", "那"]);

    assert_eq!(values(&query(&["ni", "hao"], 1)), ["你好"]);
    assert!(query(&["ni", "hao"], 0).is_empty());
    assert!(query(&["i"], usize::MAX).is_empty());
    assert!(query(&["ni", "xyz"], usize::MAX).is_empty());
    assert!(query(&[], usize::MAX).is_empty());
    // Duplicate shipped rows are tolerated.
    assert_eq!(values(&query(&["zha", "ba"], usize::MAX)), ["扎吧"]);
}

#[test]
fn jianpin_batch_sql_lists_one_placeholder_per_code() {
    assert_eq!(
        jianpin_batch_sql("tbl_2_m", 3, 64),
        "SELECT \"key\", \"value\", \"weight\" FROM \"tbl_2_m\" WHERE \"jp\" IN (?,?,?) ORDER BY \"weight\" DESC LIMIT 64"
    );
}

/// 九宫格简拼（#5640）：同样长度的一组简拼按首字母分表查，合起来按权重排、按词去重；没有的表（i、u、v 开头）当作没有行。
#[test]
fn jianpin_codes_merge_their_tables_by_weight() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    let codes = strings(&["nh", "sj", "ih", "mh", "nh"]);
    assert_eq!(
        values(&database.query_jianpin_codes(&codes, 10)),
        ["你好", "时间", "拟好", "世界", "男孩"]
    );
    assert_eq!(
        values(&database.query_jianpin_codes(&codes, 2)),
        ["你好", "时间"]
    );
    // 简拼只比整码：nh 不会带出 n 开头的单字或三音节的词。
    assert_eq!(
        values(&database.query_jianpin_codes(&strings(&["n"]), 10)),
        ["你", "您", "那"]
    );
    assert!(database.query_jianpin_codes(&codes, 0).is_empty());
    assert!(database.query_jianpin_codes(&[], 10).is_empty());

    // 只截每张表：n 表的前两行和 s 表的前两行都在，合起来不再截到两行（#6185）。
    assert_eq!(
        values(&database.query_jianpin_codes_per_table(&codes, 2)),
        ["你好", "时间", "拟好", "世界"]
    );
    assert!(database.query_jianpin_codes_per_table(&codes, 0).is_empty());
}

#[test]
fn mixed_jianpin_filter_reserves_the_requested_limit() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    let rows = database.query_single_cut_keyed(&strings(&["n", "hao"]), 1, QuerySource::Quanpin);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows.capacity(), 1);
}

#[test]
fn shuangpin_treats_zh_ch_sh_as_initial_tokens() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_2_s", "shi'jian", "时间", 900),
            ("tbl_2_s", "si'jian", "四件", 800),
        ],
    );
    let database = PinyinDatabase::open(&path);
    let shuangpin = database.query_segments_keyed_flat(
        &strings(&["sh", "jian"]),
        usize::MAX,
        QuerySource::Shuangpin,
    );
    assert_eq!(values(&shuangpin), ["时间"]);
}

#[test]
fn fixed_tail_cascade_matches_the_tail_syllable_exactly() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_2_g", "gu'gan", "骨干", 1000),
            ("tbl_2_g", "gu'gao", "鼓高", 900),
            ("tbl_2_s", "shi'ga", "是嘎", 800),
            ("tbl_2_s", "shi'gan", "实干", 700),
            ("tbl_2_s", "si'ga", "四嘎", 600),
        ],
    );
    let database = PinyinDatabase::open(&path);
    // 全拼末段可能还没打完，gu'ga 照旧补全。
    let quanpin = database.query_segments_keyed_flat(
        &strings(&["gu", "ga"]),
        usize::MAX,
        QuerySource::Quanpin,
    );
    assert_eq!(values(&quanpin), ["骨干", "鼓高"]);
    // 双拼两键定出的 ga 不补全（#10842）。
    assert!(database
        .query_fixed_tail_segments_keyed_flat(&strings(&["gu", "ga"]), usize::MAX)
        .is_empty());
    assert_eq!(
        values(
            &database.query_fixed_tail_segments_keyed_flat(&strings(&["gu", "gan"]), usize::MAX)
        ),
        ["骨干"]
    );
    // 手动分隔留下的单键 sh 仍按声母展开，末段 ga 仍须原样相同。
    assert_eq!(
        values(&database.query_fixed_tail_segments_keyed_flat(&strings(&["sh", "ga"]), usize::MAX)),
        ["是嘎"]
    );
}

#[test]
fn longer_phrases_continue_whole_syllables_only() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_2_p", "ping'guo", "苹果", 1000),
            ("tbl_3_p", "ping'guo'shu", "苹果树", 300),
            ("tbl_3_p", "ping'guo'yuan", "苹果园", 200),
            ("tbl_3_p", "ping'guoa'x", "错键", 900),
            ("tbl_4_p", "ping'guo'shou'ji", "苹果手机", 500),
            ("tbl_4_p", "ping'guo'shu'ye", "苹果树", 100),
            ("tbl_5_p", "ping'guo'shou'ji'ke", "苹果手机壳", 50),
        ],
    );
    let database = PinyinDatabase::open(&path);
    let segments = strings(&["ping", "guo"]);
    assert_eq!(
        values(&database.query_longer_phrases(&segments, 3, 12)),
        ["苹果手机", "苹果树", "苹果园", "苹果手机壳"]
    );
    assert_eq!(
        values(&database.query_longer_phrases(&segments, 1, 12)),
        ["苹果树", "苹果园"]
    );
    assert_eq!(
        values(&database.query_longer_phrases(&segments, 3, 2)),
        ["苹果手机", "苹果树"]
    );
    assert!(database
        .query_longer_phrases(&strings(&["ping"]), 3, 12)
        .is_empty());
    assert!(database
        .query_longer_phrases(&strings(&["ping", "g"]), 3, 12)
        .is_empty());
    assert!(database.query_longer_phrases(&segments, 0, 12).is_empty());
    assert!(database.query_longer_phrases(&segments, 3, 0).is_empty());
}

#[test]
fn next_word_continuations_filter_han_prefix_before_limiting() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_2_c", "chi'fan", "迟返", 1000),
            ("tbl_2_c", "chi'fan", "吃饭", 100),
            ("tbl_2_c", "chi'fan", "吃饭", 50),
            ("tbl_3_c", "chi'dong'xi", "吃东西", 80),
            ("tbl_2_c", "chi'hao", "吃好", 70),
            ("tbl_2_c", "chuan'fan", "吃错", 900),
            ("tbl_2_c", "chi'fan", "吃", 200),
        ],
    );
    let database = PinyinDatabase::open(&path);
    let rows = database.query_next_words("吃", "chi", 2);
    assert_eq!(values(&rows), ["饭", "东西"]);
    assert_eq!(rows[0].key, "fan");
    assert_eq!(rows[1].key, "dong'xi");
    assert!(database.query_next_words("", "chi", 2).is_empty());
    assert!(database.query_next_words("吃", "ch", 2).is_empty());
    assert!(database.query_next_words("吃", "chi", 0).is_empty());
    assert!(database.query_next_words("吃%", "chi", 2).is_empty());
}

#[test]
fn next_word_continuations_handle_multi_character_and_supplementary_han() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_3_p", "ping'guo'shu", "苹果树", 100),
            ("tbl_4_p", "ping'guo'shou'ji", "苹果手机", 90),
            ("tbl_2_j", "ji'xiang", "𠮷祥", 80),
        ],
    );
    let database = PinyinDatabase::open(&path);
    assert_eq!(
        values(&database.query_next_words("苹果", "ping'guo", 8)),
        ["树", "手机"]
    );
    assert_eq!(values(&database.query_next_words("𠮷", "ji", 8)), ["祥"]);
}

#[test]
fn value_dedup_skips_trivial_row_lists() {
    let mut rows = vec![DictRow {
        key: "ni".to_owned(),
        value: "你".to_owned(),
        weight: 1,
    }];

    deduplicate_by_value(&mut rows);

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value, "你");
}

#[test]
fn value_dedup_for_longer_phrases_does_not_allocate() {
    let mut rows = (0..36)
        .map(|index| DictRow {
            key: format!("key-{index}"),
            value: format!("value-{}", index % 18),
            weight: index,
        })
        .collect::<Vec<_>>();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        deduplicate_by_value(&mut rows);
    });

    assert_eq!(allocations, 0);
    assert_eq!(rows.len(), 18);
}

#[test]
fn exact_segmentation_key_dedup_uses_no_temporary_heap_state_for_small_batches() {
    let mut table_keys = (0..16)
        .map(|index| ("tbl_2_n".to_owned(), format!("ni'{}", index % 8)))
        .collect::<Vec<_>>();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        deduplicate_table_keys(&mut table_keys);
    });

    assert_eq!(allocations, 0);
    assert_eq!(
        table_keys,
        (0..8)
            .map(|index| ("tbl_2_n".to_owned(), format!("ni'{index}")))
            .collect::<Vec<_>>()
    );
}

#[test]
fn exact_segmentation_key_dedup_keeps_first_rows_on_both_sides_of_the_boundary() {
    for length in [0, 1, 15, 16, 17, 64, 128] {
        let mut table_keys = (0..length)
            .map(|index| (format!("table-{index}"), format!("key-{}", index % 17)))
            .collect::<Vec<_>>();
        let expected = table_keys[..length.min(17)].to_vec();
        let pointer = table_keys.as_ptr();
        let capacity = table_keys.capacity();

        deduplicate_table_keys(&mut table_keys);

        assert_eq!(table_keys, expected, "length={length}");
        assert_eq!(table_keys.as_ptr(), pointer);
        assert_eq!(table_keys.capacity(), capacity);
    }
}

#[test]
fn exact_key_query_dedup_avoids_temporary_heap_state_for_small_batches() {
    let keys = strings(&["ni", "ni", "hao", "ni"]);
    let mut seen = None;
    let mut accepted = 0;
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        for index in 0..keys.len() {
            if query_key_is_new(&keys, index, &mut seen) {
                accepted += 1;
            }
        }
    });

    assert_eq!(allocations, 0);
    assert_eq!(accepted, 2);
}

#[test]
fn exact_key_query_dedup_switches_to_hashing_after_small_batch_boundary() {
    for length in [SMALL_QUERY_KEY_BATCH, SMALL_QUERY_KEY_BATCH + 1] {
        let keys = (0..length)
            .map(|index| format!("key-{}", index % (length / 2).max(1)))
            .collect::<Vec<_>>();
        let mut seen = (length > SMALL_QUERY_KEY_BATCH).then(|| HashSet::with_capacity(length));
        let mut unique = 0;
        for index in 0..keys.len() {
            if query_key_is_new(&keys, index, &mut seen) {
                unique += 1;
            }
        }
        assert_eq!(unique, length / 2, "length={length}");
    }
}

#[test]
fn exact_segmentations_batch_per_table_without_value_dedup() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_1_x", "xian", "先", 500),
            ("tbl_1_x", "xian", "西安", 50),
            ("tbl_2_x", "xi'an", "西安", 800),
            ("tbl_2_x", "xi'an", "西岸", 500),
            ("tbl_2_x", "xi'ang", "嘻昂", 1),
        ],
    );
    let database = PinyinDatabase::open(&path);
    let rows = database.query_exact_segmentations_keyed_flat(
        &[
            strings(&["xian"]),
            strings(&["xi", "an"]),
            strings(&["xi", "an"]),
            strings(&["x", "an"]),
        ],
        128,
    );
    // tbl_1_x runs before tbl_2_x; the stable weight sort keeps that order among equal weights.
    let keyed: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.key.as_str(), row.value.as_str()))
        .collect();
    assert_eq!(
        keyed,
        [
            ("xi'an", "西安"),
            ("xian", "先"),
            ("xi'an", "西岸"),
            ("xian", "西安")
        ]
    );
    assert_eq!(
        database
            .query_exact_segmentations_keyed_flat(&[strings(&["xi", "an"])], 1)
            .len(),
        1
    );
    assert!(database
        .query_exact_segmentations_keyed_flat(&[], 128)
        .is_empty());
    assert!(database
        .query_exact_segmentations_keyed_flat(&[strings(&["xi", "an"])], 0)
        .is_empty());
}

#[test]
fn per_key_lookup_caps_each_key_and_omits_misses() {
    let directory = tempfile::tempdir().unwrap();
    let database = cascade_fixture(directory.path());
    let result = database.query_exact_keys_per_key(
        &strings(&[
            "ni", "ni'hao", "ni'hao", "ni'men", "n'h", "nan'hao", "shi'jie",
        ]),
        2,
    );
    let mut keys: Vec<&str> = result.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["ni", "ni'hao", "ni'men", "shi'jie"]);
    assert_eq!(values(&result["ni"]), ["你"]);
    assert_eq!(values(&result["ni'hao"]), ["你好", "拟好"]);
    assert_eq!(values(&result["ni'men"]), ["你们"]);
    assert_eq!(values(&result["shi'jie"]), ["世界"]);
    assert!(database
        .query_exact_keys_per_key(&strings(&["ni"]), 0)
        .is_empty());
}

// test_pinyin.cpp:640-665: the real lookup never hands the lattice a prefix row and canonicalises the accepted ü spellings first.
#[test]
fn lattice_span_is_exact_and_canonicalises_umlaut_spellings() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("msime-pinyin.db");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE tbl_2_g (key TEXT, value TEXT, weight INTEGER);
             CREATE TABLE tbl_1_j (key TEXT, value TEXT, weight INTEGER);
             CREATE TABLE tbl_1_l (key TEXT, value TEXT, weight INTEGER);
             INSERT INTO tbl_2_g VALUES ('gun''qiu', '滚球', 30000), ('gun''qi', '滚起', 12000);
             INSERT INTO tbl_1_j VALUES ('ju', '居', 10000);
             INSERT INTO tbl_1_l VALUES ('lve', '略', 10000);",
        )
        .unwrap();
    let database = PinyinDatabase::open(&path);
    let gun_qi = database.query_lattice_span(&strings(&["gun", "qi"]), 32);
    assert_eq!(
        gun_qi,
        [DictRow {
            key: "gun'qi".into(),
            value: "滚起".into(),
            weight: 12000
        }]
    );
    assert_eq!(
        values(&database.query_lattice_span(&strings(&["jv"]), 32)),
        ["居"]
    );
    assert_eq!(
        values(&database.query_lattice_span(&strings(&["lue"]), 32)),
        ["略"]
    );
    assert!(database
        .query_lattice_span(&strings(&["gun", "q"]), 32)
        .is_empty());
}

#[test]
fn lattice_trailing_initial_is_bounded_exact_elsewhere_and_keeps_full_keys() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("msime-pinyin.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_2_g(key TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_2_g VALUES('gong''ju','工具',700),\
             ('gong''ji','公鸡',100),('gong''jing','工井',500),\
             ('gong''zuo','工作',9000);\
             CREATE TABLE tbl_1_z(key TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_z VALUES('zi','子',100),('zhi','知',9000);\
             CREATE TABLE tbl_2_j(key TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_2_j VALUES('ju''gong','居功',300);\
             CREATE TABLE tbl_others_n(key TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_others_n VALUES('ni''ni''ni''ni''ni''ni''ni''qi','合成八字词',100),\
             ('ni''ni''ni''ni''ni''ni''ni''qing''jiu','合成九字词',9000);",
        )
        .unwrap();
    let database = PinyinDatabase::open(&path);
    let query = |keys: &[&str], limit| {
        database.query_lattice_span_with_trailing_initial(&strings(keys), limit)
    };
    let rows = query(&["gong", "j"], 32);
    assert_eq!(values(&rows), ["工具", "工井", "公鸡"]);
    assert_eq!(rows[0].key, "gong'ju");
    assert_eq!(values(&query(&["gong", "j"], 1)), ["工具"]);
    assert_eq!(values(&query(&["gong", "ji"], 32)), ["公鸡"]);
    assert_eq!(values(&query(&["z"], 32)), ["子"]);
    assert_eq!(values(&query(&["jv", "g"], 32)), ["居功"]);
    assert_eq!(
        values(&query(&["ni", "ni", "ni", "ni", "ni", "ni", "ni", "q"], 32)),
        ["合成八字词"]
    );
    assert!(query(&["gong", "j"], 0).is_empty());
    assert!(query(&["g", "j"], 32).is_empty());
    assert!(query(&["gong", "ia"], 32).is_empty());
    assert!(query(&[], 32).is_empty());
    assert!(database
        .query_lattice_span(&strings(&["gong", "j"]), 32)
        .is_empty());
}

#[test]
fn lattice_span_accepts_incomplete_quanpin_segments_in_the_middle() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("msime-pinyin.db");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_2_y(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_2_y VALUES('yu''dao','yd','遇到',900);\
             CREATE TABLE tbl_4_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_4_d VALUES('de''wen''ti''shi','dwts','的问题是',800);\
             CREATE TABLE tbl_others_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_others_d VALUES('dang''qian''yu''dao''de''wen''ti''shi','dqyddwts','当前遇到的问题是',1000);",
        )
        .unwrap();
    let database = PinyinDatabase::open(&path);
    let query =
        |keys: &[&str]| database.query_lattice_span_with_incomplete_segments(&strings(keys), 32);

    assert_eq!(values(&query(&["yu", "d"])), ["遇到"]);
    assert_eq!(values(&query(&["de", "w", "t", "s"])), ["的问题是"]);
    assert_eq!(
        values(&query(&["dang", "q", "y", "d", "d", "w", "t", "s"])),
        ["当前遇到的问题是"]
    );
    assert!(database
        .query_lattice_span(&strings(&["dang", "q", "y", "d", "d", "w", "t", "s"]), 32,)
        .is_empty());
}

#[test]
fn inserted_words_get_the_user_weight_and_their_jianpin() {
    let directory = tempfile::tempdir().unwrap();
    let path = pinyin_db(
        directory.path(),
        &[
            ("tbl_2_c", "ce'li", "策立", 20_000),
            ("tbl_1_n", "ni", "你", 100),
        ],
    );
    let database = PinyinDatabase::open(&path);
    assert_eq!(database.find_weight("ce'li", "测棂"), None);
    database.insert_word("ce'li", "测棂").unwrap();
    assert_eq!(database.find_weight("ce'li", "测棂"), Some(INSERTED_WEIGHT));
    let jp: String = Connection::open(&path)
        .unwrap()
        .query_row("SELECT jp FROM tbl_2_c WHERE value='测棂'", (), |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(jp, "cl");

    assert_eq!(database.find_weight("ni", "你"), Some(100));
    assert_eq!(database.find_weight("", "你"), None);
    assert_eq!(database.find_weight("ia", "你"), None);
    // No table for the key: the write fails rather than landing anywhere else.
    assert!(database.insert_word("ia", "呀").is_err());
    assert!(database.insert_word("", "呀").is_err());
}

#[test]
fn warm_up_runs_on_open_and_closed_databases() {
    let directory = tempfile::tempdir().unwrap();
    cascade_fixture(directory.path()).warm_up();
    PinyinDatabase::open(&directory.path().join("absent.db")).warm_up();
}

#[test]
fn real_dictionary_answers_the_common_lookups() {
    let Some(resources) = eval_resources("real_dictionary_answers_the_common_lookups") else {
        return;
    };
    let database = PinyinDatabase::open(&resources.join(crate::assets::MAIN_DICTIONARY));
    assert!(database.is_open());
    database.warm_up();
    let nihao = database.query_segments_keyed_flat(
        &strings(&["ni", "hao"]),
        usize::MAX,
        QuerySource::Quanpin,
    );
    assert_eq!(nihao[0].value, "你好");
    assert!(nihao.iter().any(|row| row.value == "拟好"));
    let lattice = database.query_lattice_span(&strings(&["ni", "hao"]), 32);
    assert!(lattice.iter().all(|row| row.key == "ni'hao"));
    assert!(database.han_char_exists("你"));
    assert!(!database.query_initial("n", 5).is_empty());
    assert!(database.find_weight("ni'hao", "你好").is_some());
}
