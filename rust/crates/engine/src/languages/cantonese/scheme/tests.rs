use std::path::Path;

use rusqlite::Connection;

use super::*;
use crate::cantonese::syllable::tests::{inventory, SYLLABLES};
use crate::language_dictionary::{
    open_read_only, FORMAT_VERSION, METADATA_FORMAT_VERSION, METADATA_LICENSE,
    METADATA_SOURCE_COMMIT, SCHEMA,
};

const ENTRIES: [(&str, &str, i64); 17] = [
    ("nei hou", "你好", 900),
    ("nei hou", "妳好", 40),
    ("nei hoeng", "你向", 3),
    ("nei", "你", 5000),
    ("nei", "妳", 300),
    ("hou", "好", 4000),
    ("hou", "號", 500),
    ("gwong dung waa", "廣東話", 800),
    ("gwong dung", "廣東", 1200),
    ("gwong", "光", 2000),
    ("gwong", "廣", 900),
    ("dung", "東", 1500),
    ("waa", "話", 3000),
    ("ngo", "我", 6000),
    ("oi", "愛", 2500),
    ("ngoi", "外", 1000),
    // The same text under a different span is listed again, so 光 stays selectable for `gwong` alone.
    ("gwong dung waa", "光", 1),
];

fn build(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    for (name, value) in [
        (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        (
            METADATA_SOURCE_COMMIT,
            "259f0e48bba840c3a2e0d117539e96937f3d89bc".to_owned(),
        ),
        (METADATA_LICENSE, "CC-BY-4.0".to_owned()),
    ] {
        connection
            .execute("INSERT INTO metadata VALUES (?1, ?2)", (name, value))
            .unwrap();
    }
    for syllable in SYLLABLES {
        connection
            .execute("INSERT INTO syllables VALUES (?1)", (syllable,))
            .unwrap();
    }
    for (key, text, weight) in ENTRIES {
        connection
            .execute(
                "INSERT INTO entries VALUES (?1, ?2, ?3)",
                (key, text, weight),
            )
            .unwrap();
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    dictionary: LanguageDictionary,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-cantonese.db");
    build(&path);
    Fixture {
        dictionary: open_read_only(&path).unwrap(),
        _dir: dir,
    }
}

fn typed(keys: &str) -> CantoneseScheme {
    let mut scheme = CantoneseScheme::new(Arc::new(inventory()));
    for byte in keys.bytes() {
        scheme.handle_key(if byte == b'\'' {
            SchemeKey::Apostrophe
        } else {
            SchemeKey::Letter(byte)
        });
    }
    scheme
}

/// Each candidate as `text/syllables`.
fn listed(scheme: &CantoneseScheme, dictionary: &LanguageDictionary) -> Vec<String> {
    scheme
        .candidates(dictionary)
        .unwrap()
        .iter()
        .map(|candidate| format!("{}/{}", candidate.text, candidate.syllables))
        .collect()
}

fn candidate(text: &str, syllables: usize) -> CantoneseCandidate {
    CantoneseCandidate {
        text: text.to_owned(),
        weight: 1,
        key: "nei".to_owned(),
        syllables,
        end: 3,
        composed: false,
    }
}

#[test]
fn editing_text_growing_buffer_allocates_once() {
    for suffix in ["", "zz", "'"] {
        let input = format!("{}{suffix}", "nei".repeat(20));
        let scheme = typed(&input);
        let reading = scheme.segmentation();
        let expected_suffix = if suffix == "zz" { " zz" } else { suffix };
        let expected = format!("{}{expected_suffix}", vec!["nei"; 20].join(" "));
        for capacity in [16, 0, 128] {
            let mut text = String::with_capacity(capacity);
            if capacity > 0 {
                text.push_str("舊值");
            }
            let old_capacity = text.capacity();
            let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
                scheme.editing_text_into(&reading, &mut text);
            });
            assert_eq!(text, expected);
            assert_eq!(allocations, usize::from(old_capacity < expected.len()));
            let capacity = text.capacity();
            let empty = typed("");
            let reading = empty.segmentation();
            let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
                empty.editing_text_into(&reading, &mut text);
            });
            assert!(text.is_empty());
            assert_eq!(allocations, 0);
            assert_eq!(text.capacity(), capacity);
        }
    }
}

#[test]
fn editing_text_suffix_cold_buffer_allocates_once() {
    for suffix in ["zz", "'"] {
        let scheme = typed(&format!("{}{suffix}", "nei".repeat(20)));
        let reading = scheme.segmentation();
        let mut text = String::new();
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            scheme.editing_text_into(&reading, &mut text);
        });
        let suffix = if suffix == "zz" { " zz" } else { suffix };
        assert_eq!(text, format!("{}{suffix}", vec!["nei"; 20].join(" ")));
        assert_eq!(allocations, 1, "尾部与分隔符应纳入首次容量预留");
    }
}

#[test]
fn short_candidate_dedup_keeps_first_rows_without_temporary_heap_state() {
    let mut candidates = vec![
        candidate("你", 1),
        candidate("妳", 1),
        candidate("你", 1),
        candidate("你", 2),
    ];
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        deduplicate_candidates(&mut candidates);
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| (candidate.text.as_str(), candidate.syllables))
            .collect::<Vec<_>>(),
        [("你", 1), ("妳", 1), ("你", 2)]
    );

    let mut large = (0..=SMALL_CANDIDATE_DEDUP)
        .map(|index| candidate(&format!("字{index}"), 1))
        .collect::<Vec<_>>();
    large.push(candidate("字0", 1));
    deduplicate_candidates(&mut large);
    assert_eq!(large.len(), SMALL_CANDIDATE_DEDUP + 1);
    assert_eq!(large[0].text, "字0");
}

#[test]
fn the_whole_reading_comes_first_then_leading_spans() {
    let fixture = fixture();
    let scheme = typed("neihou");
    assert_eq!(scheme.editing_text(), "nei hou");
    assert_eq!(
        listed(&scheme, &fixture.dictionary),
        ["你好/2", "妳好/2", "你/1", "妳/1"]
    );
    let scheme = typed("gwongdungwaa");
    assert_eq!(scheme.editing_text(), "gwong dung waa");
    assert_eq!(
        listed(&scheme, &fixture.dictionary),
        ["廣東話/3", "光/3", "廣東/2", "光/1", "廣/1"]
    );
}

#[test]
fn two_key_codes_expand_against_the_existing_cantonese_inventory() {
    let fixture = fixture();
    let scheme = typed("nzhb");
    assert!(scheme.is_shuangpin());
    assert_eq!(scheme.input(), "nzhb");
    assert_eq!(scheme.editing_text(), "nz hb");
    let candidates = scheme.candidates(&fixture.dictionary).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| (candidate.text.as_str(), candidate.end))
            .collect::<Vec<_>>(),
        [("你好", 4), ("妳好", 4), ("你", 2), ("妳", 2)]
    );
}

#[test]
fn explicit_shuangpin_mode_decodes_a_code_that_is_also_jyutping() {
    let inventory = Arc::new(inventory());
    let mut plain = CantoneseScheme::new(inventory.clone());
    plain.set_raw_input("oi");
    assert!(!plain.is_shuangpin());
    assert_eq!(plain.shuangpin_expansions(), None);

    let mut selected = CantoneseScheme::new(inventory);
    selected.set_force_shuangpin(true);
    selected.set_raw_input("oi");
    assert!(selected.is_shuangpin());
    assert_eq!(
        selected.shuangpin_expansions(),
        Some(ShuangpinExpansion {
            readings: vec!["i".to_owned()],
            trailing: None,
        })
    );
    selected.reset();
    selected.set_raw_input("oi");
    assert!(selected.is_shuangpin());
}

/// 双拼回归用的小词库：读音和权重取自 #10085 报告里的输入，`ngo daap`、`daan` 这类行专门用来暴露旧的补全和重切问题。音节库存与发布的词库一样覆盖全部词条用到的音节（`maa` 只出现在额外写入的行里）。
const SHUANGPIN_SYLLABLES: [&str; 19] = [
    "ngo", "ngoi", "ng", "daa", "daai", "daap", "daan", "dei", "ei", "nei", "soeng", "soek",
    "cyun", "cyut", "cuk", "m", "maa", "aa", "i",
];
const SHUANGPIN_ENTRIES: [(&str, &str, i64); 22] = [
    ("ngo", "我", 6000),
    ("ngoi", "外", 1000),
    ("ngo daap", "我答", 7385),
    ("ngo daai", "我帶", 1690),
    ("ngo dei", "我哋", 8000),
    ("ngo nei", "我呢", 300),
    ("ngo ngoi", "我外", 200),
    ("ngo ng", "我五", 100),
    ("daa", "打", 4689),
    ("daap", "答", 900),
    ("daai", "大", 3500),
    ("daan", "蛋", 2000),
    ("ei", "誒", 10),
    ("nei", "你", 5000),
    ("daa nei", "打你", 500),
    ("soek", "削", 200),
    ("soeng", "上", 9000),
    ("soeng", "相", 5000),
    ("soeng cyun", "相傳", 978),
    ("cyun", "傳", 3000),
    ("cuk", "速", 2000),
    ("m", "唔", 7000),
];

fn shuangpin_fixture() -> Fixture {
    shuangpin_fixture_with(&[])
}

/// 在双拼小词库之外再写入 `extra` 行。
fn shuangpin_fixture_with(extra: &[(&str, String, i64)]) -> Fixture {
    let mut entries: Vec<(&str, &str, i64)> = SHUANGPIN_ENTRIES.to_vec();
    entries.extend(
        extra
            .iter()
            .map(|(key, text, weight)| (*key, text.as_str(), *weight)),
    );
    fixture_from(&SHUANGPIN_SYLLABLES, &entries)
}

/// 只含 `syllables` 和 `entries` 的词库。
fn fixture_from(syllables: &[&str], entries: &[(&str, &str, i64)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-cantonese.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    for syllable in syllables {
        connection
            .execute("INSERT INTO syllables VALUES (?1)", (syllable,))
            .unwrap();
    }
    for (key, text, weight) in entries {
        connection
            .execute(
                "INSERT INTO entries VALUES (?1, ?2, ?3)",
                (key, text, weight),
            )
            .unwrap();
    }
    drop(connection);
    Fixture {
        dictionary: open_read_only(&path).unwrap(),
        _dir: dir,
    }
}

/// `force` 对应独立「粤语双拼」入口，否则是「粤语」入口的自动识别。
fn shuangpin_typed(keys: &str, force: bool) -> CantoneseScheme {
    shuangpin_typed_with(&SHUANGPIN_SYLLABLES, keys, force)
}

fn shuangpin_typed_with(syllables: &[&str], keys: &str, force: bool) -> CantoneseScheme {
    let mut scheme = CantoneseScheme::new(Arc::new(Inventory::new(syllables.iter().copied())));
    scheme.set_force_shuangpin(force);
    for byte in keys.bytes() {
        scheme.handle_key(if byte == b'\'' {
            SchemeKey::Apostrophe
        } else {
            SchemeKey::Letter(byte)
        });
    }
    scheme
}

/// 把每个候选写成 `文字/音节数/末端位置`。
fn listed_with_end(scheme: &CantoneseScheme, dictionary: &LanguageDictionary) -> Vec<String> {
    scheme
        .candidates(dictionary)
        .unwrap()
        .iter()
        .map(|candidate| {
            format!(
                "{}/{}/{}",
                candidate.text, candidate.syllables, candidate.end
            )
        })
        .collect()
}

#[test]
fn shuangpin_does_not_complete_a_syllable_its_two_keys_already_fixed() {
    let fixture = shuangpin_fixture();
    // `da` 只能是 `daa`；`daap` 在 `c` 键上，`ngo daap`、`ngo daai` 不能靠补全混进来。首位是「我」「打」组出的整句。
    for force in [true, false] {
        let scheme = shuangpin_typed("voda", force);
        assert!(scheme.is_shuangpin());
        assert_eq!(
            listed_with_end(&scheme, &fixture.dictionary),
            ["我打/2/4", "我/1/2", "外/1/2"],
            "force={force}"
        );
    }
}

#[test]
fn shuangpin_expansions_keep_each_code_as_one_syllable() {
    let fixture = shuangpin_fixture();
    // 选「我」之后剩下的 `danz` 是 `daa nei`，不能被最长匹配重切成 `daan ei`。
    let mut scheme = shuangpin_typed("vodanz", true);
    let candidates = scheme.candidates(&fixture.dictionary).unwrap();
    let me = candidates.iter().find(|row| row.text == "我").unwrap();
    assert_eq!(me.end, 2);
    assert!(scheme.select(me));
    assert_eq!(scheme.input(), "danz");
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["打你/2/4", "打/1/2"]
    );
    // 自动识别入口进入双拼之后同样按两键一音节读。
    let scheme = shuangpin_typed("danz", false);
    assert!(scheme.is_shuangpin());
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["打你/2/4", "打/1/2"]
    );
    // 末尾刚敲下的分隔符不让整段退回普通粤拼。
    assert_eq!(
        listed_with_end(&shuangpin_typed("nz'", true), &fixture.dictionary),
        ["你/1/2"]
    );
}

#[test]
fn readings_of_one_code_merge_by_coverage_then_weight() {
    let fixture = shuangpin_fixture();
    // `sx` 解出 `soek`、`soeng`，字节序是 `soek` 在前，但「上」「相」更常用。
    assert_eq!(
        listed_with_end(&shuangpin_typed("sx", true), &fixture.dictionary),
        ["上/1/2", "相/1/2", "削/1/2"]
    );
    // `cr` 解出 `cuk`、`cyun`、`cyut`；覆盖两个音节的「相傳」排最前，单字仍按权重。
    let mut scheme = shuangpin_typed("sxcr", false);
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["相傳/2/4", "上/1/2", "相/1/2", "削/1/2"]
    );
    // 点选「上」只拿走前两键，剩下的 `cr` 继续按双拼出「傳」。
    let up = scheme
        .candidates(&fixture.dictionary)
        .unwrap()
        .into_iter()
        .find(|row| row.text == "上")
        .unwrap();
    assert!(scheme.select(&up));
    assert_eq!(scheme.input(), "cr");
    assert!(scheme.is_shuangpin());
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["傳/1/2", "速/1/2"]
    );
}

/// #10557：整段读音不是词库里的一个词时，由已有的词和单字组出整句放在首位。
#[test]
fn shuangpin_sentence_is_composed_from_dictionary_words() {
    let fixture = shuangpin_fixture();
    for force in [true, false] {
        let mut scheme = shuangpin_typed("vodanz", force);
        let candidates = scheme.candidates(&fixture.dictionary).unwrap();
        assert_eq!(
            listed_with_end(&scheme, &fixture.dictionary),
            ["我打你/3/6", "我/1/2", "外/1/2"],
            "force={force}"
        );
        let sentence = &candidates[0];
        assert_eq!(sentence.key, "ngo daa nei");
        assert_eq!(sentence.weight, 6000 + 500);
        // 选中整句一次上屏，组字清空。
        assert!(!scheme.select(sentence));
        assert!(scheme.is_empty());
    }
    // 整段本来就是一个词时不另加整句行。
    assert_eq!(
        listed_with_end(&shuangpin_typed("danz", true), &fixture.dictionary),
        ["打你/2/4", "打/1/2"]
    );
}

#[test]
fn a_trailing_single_key_row_stays_ahead_of_the_sentence() {
    let fixture = shuangpin_fixture_with(&[("ngo daa nei dei", "我打你哋".to_owned(), 5)]);
    // 末尾单键补全出的行覆盖四个音节，排在只覆盖前三个码的整句前面。
    assert_eq!(
        listed_with_end(&shuangpin_typed("vodanzd", true), &fixture.dictionary),
        ["我打你哋/4/7", "我打你/3/6", "我/1/2", "外/1/2"]
    );
    // 末尾单键补不出东西时，整句就是首选。
    assert_eq!(
        listed_with_end(&shuangpin_typed("vodanzc", true), &fixture.dictionary)[0],
        "我打你/3/6"
    );
    // 分隔符不改变整句覆盖的位置。
    let scheme = shuangpin_typed("vo'danz", true);
    let sentence = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert_eq!((sentence.text.as_str(), sentence.end), ("我打你", 7));
}

#[test]
fn a_rare_word_through_an_ambiguous_code_does_not_win_the_sentence() {
    // `vo` 解出 ngo、ngoi。权重 1 的「外打」靠长词优先会压过「我」「打」两个常用单字，经过多读音码时被下限挡住。
    let fixture = shuangpin_fixture_with(&[("ngoi daa", "外打".to_owned(), 1)]);
    assert_eq!(
        listed_with_end(&shuangpin_typed("vodavo", true), &fixture.dictionary)[0],
        "我打我/3/6"
    );
    // 普通粤拼每个位置只有一个读音，用户明确打了 ngoi，词条照常参与。
    let scheme = shuangpin_typed("ngoi'daa'ngo", false);
    assert!(!scheme.is_shuangpin());
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary)[0],
        "外打我/3/12"
    );
}

#[test]
fn plain_jyutping_composes_a_sentence_too() {
    let fixture = fixture();
    let scheme = typed("neihouwaa");
    assert_eq!(
        listed(&scheme, &fixture.dictionary),
        ["你好話/3", "你好/2", "妳好/2", "你/1", "妳/1"]
    );
    assert_eq!(
        scheme.candidates(&fixture.dictionary).unwrap()[0].key,
        "nei hou waa"
    );
    // 末尾还没拼完的音节不参与组句。
    let scheme = typed("waaneih");
    let rows = listed(&scheme, &fixture.dictionary);
    assert_eq!(rows[0], "話你/2", "{rows:?}");
    // 有音节连单字都查不到时不出整句，拉丁字母不混进句子。
    assert!(listed(&typed("hoeng'nei"), &fixture.dictionary).is_empty());
    // 超过上限不组句。
    let long = "nei'".repeat(SENTENCE_MAX_SYLLABLES) + "hou";
    let rows = typed(&long).candidates(&fixture.dictionary).unwrap();
    assert!(rows.iter().all(|row| row.syllables < 3), "{rows:?}");
    let long = "nei'".repeat(SENTENCE_MAX_SYLLABLES - 1) + "hou";
    let rows = typed(&long).candidates(&fixture.dictionary).unwrap();
    assert_eq!(rows[0].syllables, SENTENCE_MAX_SYLLABLES);
    assert_eq!(
        rows[0].text,
        "你".repeat(SENTENCE_MAX_SYLLABLES - 2) + "你好"
    );
}

#[test]
fn jyutping_display_expands_codes_with_the_leading_reading() {
    let inventory = Arc::new(Inventory::new(SHUANGPIN_SYLLABLES.iter().copied()));
    let mut scheme = CantoneseScheme::new(inventory);
    scheme.set_force_shuangpin(true);
    scheme.set_raw_input("vodanz");
    assert_eq!(
        scheme.jyutping_display(Some(("ngo daa nei", 6))).as_deref(),
        Some("ngo daa nei")
    );
    // 首选只覆盖开头时，其余码取库存里解出的第一个读音。
    assert_eq!(
        scheme.jyutping_display(Some(("ngoi", 2))).as_deref(),
        Some("ngoi daa nei")
    );
    assert_eq!(
        scheme.jyutping_display(None).as_deref(),
        Some("ngo daa nei")
    );
    // 末尾单独的声母键和分隔符照原样保留。
    scheme.set_raw_input("vo'danzd");
    assert_eq!(
        scheme
            .jyutping_display(Some(("ngo daa nei dei", 8)))
            .as_deref(),
        Some("ngo' daa nei d")
    );
    scheme.set_raw_input("vo'");
    assert_eq!(scheme.jyutping_display(None).as_deref(), Some("ngo'"));
    // 编辑文字仍是原始按键。
    scheme.set_raw_input("vodanz");
    assert_eq!(scheme.editing_text(), "vo da nz");
    // 不在双拼解释下没有展开文字。
    let plain = typed("neihou");
    assert_eq!(plain.jyutping_display(None), None);
    // 自动识别入口进了双拼后，偶数长度仍按双拼展开；奇数长度改按普通粤拼查候选，不再按两键一码展开，宿主退回原来的预编辑。
    let auto = shuangpin_typed("vodanz", false);
    assert!(auto.is_shuangpin());
    assert_eq!(auto.jyutping_display(None).as_deref(), Some("ngo daa nei"));
    let auto = shuangpin_typed("vod", false);
    assert!(auto.is_shuangpin());
    assert_eq!(auto.shuangpin_expansions(), None);
    assert_eq!(auto.jyutping_display(Some(("ngo", 2))), None);
    assert_eq!(auto.jyutping_display(None), None);
}

#[test]
fn a_reviewed_three_syllable_word_comes_first_for_its_codes() {
    // #10369：`zk gt lp` 解出 zau/zaau、git/gek、lun/lut/lung/leon。词库收进「周杰倫」整词后，它覆盖全部三个音节，排在只覆盖一个音节的单字前面；权重 711 低于「杰倫」和各个单字也不影响。
    const SYLLABLES: [&str; 8] = ["zau", "zaau", "git", "gek", "leon", "lun", "lut", "lung"];
    let entries = [
        ("zau", "周", 9000),
        ("zaau", "找", 8000),
        ("git", "杰", 3000),
        ("gek", "屐", 100),
        ("leon", "倫", 2000),
        ("lung", "龍", 5000),
        ("git leon", "杰倫", 1182),
        ("zau git leon", "周杰倫", 711),
    ];
    let fixture = fixture_from(&SYLLABLES, &entries);
    for force in [true, false] {
        let scheme = shuangpin_typed_with(&SYLLABLES, "zkgtlp", force);
        assert!(scheme.is_shuangpin(), "force={force}");
        assert_eq!(
            listed_with_end(&scheme, &fixture.dictionary),
            ["周杰倫/3/6", "周/1/2", "找/1/2"],
            "force={force}"
        );
    }
    // 没有整词时由「周」和「杰倫」组出整句排在首位，不必像 #10369 报告的那样分两次选。
    let fixture = fixture_from(&SYLLABLES, &entries[..entries.len() - 1]);
    let scheme = shuangpin_typed_with(&SYLLABLES, "zkgtlp", true);
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["周杰倫/3/6", "周/1/2", "找/1/2"]
    );
    let sentence = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert_eq!(sentence.key, "zau git leon");
}

#[test]
fn a_trailing_single_key_completes_from_its_initial_in_forced_shuangpin() {
    let fixture = shuangpin_fixture();
    let scheme = shuangpin_typed("vod", true);
    assert_eq!(scheme.editing_text(), "vo d");
    assert_eq!(
        listed_with_end(&scheme, &fixture.dictionary),
        ["我哋/2/3", "我答/2/3", "我帶/2/3", "我/1/2", "外/1/2"]
    );
    // `n` 前缀也会补出 `ngoi`、`ng`，它们在双拼里属于 `v`、`o` 键，必须筛掉。
    assert_eq!(
        listed_with_end(&shuangpin_typed("von", true), &fixture.dictionary),
        ["我呢/2/3", "我/1/2", "外/1/2"]
    );
    // 零声母键 `o` 补出鼻音音节 `ng`，不补出 `ngoi`。
    assert_eq!(
        listed_with_end(&shuangpin_typed("voo", true), &fixture.dictionary),
        ["我五/2/3", "我/1/2", "外/1/2"]
    );
    // 只有一个键时直接按声母列单音节词，`daai`、`daan` 都在 `d` 下。
    assert_eq!(
        listed_with_end(&shuangpin_typed("d", true), &fixture.dictionary),
        ["打/1/1", "大/1/1", "蛋/1/1", "答/1/1"]
    );
    // 选中覆盖末尾单键的候选会清空组字。
    let mut scheme = shuangpin_typed("vod", true);
    let ours = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert!(!scheme.select(&ours));
    assert!(scheme.is_empty());
    // 自动识别入口的奇数长度仍交给普通粤拼，避免把正在拼的粤拼音节当成下一个声母。
    assert_eq!(shuangpin_typed("vod", false).shuangpin_expansions(), None);
}

#[test]
fn a_trailing_single_key_keeps_its_rows_when_other_keys_share_the_spelling() {
    // `n` 键的 `nei` 与 `v` 键的 `ngo` 同以 `n` 开头，零声母 `o` 键的 `m` 与 `m` 键的 `maa` 同以 `m` 开头；别的键上比上限还多的重行不能把本键的行挤掉。
    let mut extra = Vec::new();
    for index in 0..SPAN_LIMIT + 10 {
        let weight = 20_000 + i64::try_from(index).unwrap();
        extra.push(("ngo", format!("我{index}"), weight));
        extra.push(("maa", format!("媽{index}"), weight));
    }
    let fixture = shuangpin_fixture_with(&extra);
    assert_eq!(
        listed_with_end(&shuangpin_typed("n", true), &fixture.dictionary),
        ["你/1/1"]
    );
    let rows = listed_with_end(&shuangpin_typed("o", true), &fixture.dictionary);
    assert!(rows.contains(&"唔/1/1".to_owned()), "{rows:?}");
    assert!(rows.contains(&"誒/1/1".to_owned()), "{rows:?}");
    assert!(
        !rows
            .iter()
            .any(|row| row.starts_with('我') || row.starts_with('媽')),
        "{rows:?}"
    );
}

#[test]
fn every_row_of_a_key_up_to_the_span_limit_is_offered() {
    // 发布库里条目最多的键（zi、ji、jyu）都在上限以内，构建器的 verify 保证这一点；上限内排在最后的一行也要能翻到（#10448 的「逾」曾排在 jyu 的第 201 位而打不出）。
    let rows: Vec<(&str, String, i64)> = (0..=SPAN_LIMIT)
        .map(|index| {
            let weight = 100_000 - i64::try_from(index).unwrap();
            ("jyu", format!("字{index}"), weight)
        })
        .collect();
    let entries: Vec<(&str, &str, i64)> = rows
        .iter()
        .map(|(key, text, weight)| (*key, text.as_str(), *weight))
        .collect();
    let fixture = fixture_from(&["jyu"], &entries);
    let code = shuangpin::encode("jyu").unwrap();
    let code = std::str::from_utf8(&code).unwrap();
    for (keys, force) in [("jyu", false), (code, true)] {
        let texts: Vec<String> = shuangpin_typed_with(&["jyu"], keys, force)
            .candidates(&fixture.dictionary)
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.text)
            .collect();
        assert_eq!(texts.len(), SPAN_LIMIT, "{keys}");
        assert_eq!(texts.last().unwrap(), &format!("字{}", SPAN_LIMIT - 1));
    }
}

#[test]
fn apostrophe_boundaries_reset_pairing_and_candidate_span() {
    let fixture = fixture();
    let scheme = typed("nz'hb");
    assert!(scheme.is_shuangpin());
    assert_eq!(scheme.editing_text(), "nz' hb");
    let candidates = scheme.candidates(&fixture.dictionary).unwrap();
    assert_eq!(candidates[0].text, "你好");
    assert_eq!(candidates[0].end, 5);
}

#[test]
fn host_edits_rebuild_the_double_pinyin_state() {
    let mut scheme = CantoneseScheme::new(Arc::new(inventory()));
    scheme.set_raw_input("nz'hb");
    assert!(scheme.is_shuangpin());
    assert_eq!(scheme.editing_text(), "nz' hb");
}

#[test]
fn candidates_reserve_each_dictionary_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-cantonese.db");
    build(&path);
    let connection = Connection::open(&path).unwrap();
    connection.execute("DELETE FROM entries", []).unwrap();
    for index in 0..23 {
        connection
            .execute(
                "INSERT INTO entries VALUES (?1, ?2, ?3)",
                ("nei haa", format!("字{index:02}"), index),
            )
            .unwrap();
    }
    drop(connection);
    let dictionary = open_read_only(&path).unwrap();

    let candidates = typed("neih").candidates(&dictionary).unwrap();
    assert_eq!(candidates.len(), 23);
    assert_eq!(candidates.capacity(), candidates.len());
}

#[test]
fn candidates_into_reuses_candidate_rows_on_requery() {
    let fixture = fixture();
    let scheme = typed("neihou");
    let mut buffer = CantoneseQueryBuffer::default();
    let mut candidates = Vec::new();
    scheme
        .candidates_into((&fixture.dictionary).into(), &mut buffer, &mut candidates)
        .unwrap();
    let pointers = candidates
        .iter()
        .map(|candidate| (candidate.text.as_ptr(), candidate.key.as_ptr()))
        .collect::<Vec<_>>();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        scheme
            .candidates_into((&fixture.dictionary).into(), &mut buffer, &mut candidates)
            .unwrap();
    });
    assert!(
        allocations <= 8,
        "重复查询只应保留分段所需的少量分配：{allocations}"
    );
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| (candidate.text.as_ptr(), candidate.key.as_ptr()))
            .collect::<Vec<_>>(),
        pointers
    );
}

#[test]
fn ime_scheme_exposes_the_active_cantonese_state() {
    let scheme = crate::ime::scheme::Scheme::Cantonese(typed("neih"));
    assert_eq!(scheme.as_cantonese().unwrap().input(), "neih");
}

/// 用户的粤语词按发布词的规则排进各段：同一个键下的同一个词合成一行、取较大的权重，补全末音节时也列出；调频学到的权重（`user_inserted=0`）同样合进来；删除留下的墓碑和别的种类都不算。日志被别的连接改过以后，下一次刷新就读到。
#[test]
fn user_words_rank_with_the_dictionary_rows_and_follow_the_journal() {
    use crate::cantonese::{CantoneseLexicon, UserWords};

    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("msime-user.db");
    let mut words = UserWords::new(journal.clone());
    // 日志还不存在：什么也不打开，候选与只查发布词库时相同。
    words.refresh();
    let texts = |scheme: &CantoneseScheme, words: &UserWords| -> Vec<String> {
        let mut candidates = Vec::new();
        scheme
            .candidates_into(
                CantoneseLexicon::new(&fixture.dictionary, Some(words)),
                &mut CantoneseQueryBuffer::default(),
                &mut candidates,
            )
            .unwrap();
        candidates
            .iter()
            .map(|candidate| format!("{}/{}", candidate.text, candidate.syllables))
            .collect()
    };
    assert_eq!(
        texts(&typed("neihou"), &words),
        listed(&typed("neihou"), &fixture.dictionary)
    );

    crate::user_dictionary::journal::ensure_user_database(&journal).unwrap();
    let writer = Connection::open(&journal).unwrap();
    writer
        .execute_batch(
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted) VALUES
             ('cantonese','nei hou','禮好','upsert',100000,1),
             ('cantonese','nei hou','你好','upsert',10,1),
             ('cantonese','nei hoeng','你響','upsert',2000,1),
             ('cantonese','nei hou','刪除','delete',0,1),
             ('cantonese','nei hou','妳好','upsert',950,0),
             ('pinyin','nei''hou','拼音','upsert',99999,1);",
        )
        .unwrap();
    words.refresh();
    assert_eq!(
        texts(&typed("neihou"), &words),
        ["禮好/2", "妳好/2", "你好/2", "你/1", "妳/1"]
    );
    assert_eq!(
        texts(&typed("neih"), &words),
        ["禮好/2", "你響/2", "妳好/2", "你好/2", "你向/2", "你/1", "妳/1"]
    );

    writer
        .execute(
            "UPDATE user_dictionary_operations SET operation='delete', weight=0 WHERE dictionary='cantonese' AND value='禮好'",
            [],
        )
        .unwrap();
    words.refresh();
    assert_eq!(
        texts(&typed("neihou"), &words),
        ["妳好/2", "你好/2", "你/1", "妳/1"]
    );
}

/// 向用户日志写入粤语词（`user_inserted=1` 的 upsert），返回写入用的连接。
fn user_journal_with(journal: &Path, rows: &[(&str, &str, i64)]) -> Connection {
    crate::user_dictionary::journal::ensure_user_database(journal).unwrap();
    let writer = Connection::open(journal).unwrap();
    for (key, text, weight) in rows {
        writer
            .execute(
                "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted) VALUES ('cantonese',?1,?2,'upsert',?3,1)",
                (key, text, weight),
            )
            .unwrap();
    }
    writer
}

/// 首行的 `文字/音节数` 和键，用同一个会话缓冲查。
fn first_row(
    scheme: &CantoneseScheme,
    lexicon: CantoneseLexicon<'_>,
    buffer: &mut CantoneseQueryBuffer,
) -> (String, String) {
    let mut candidates = Vec::new();
    scheme
        .candidates_into(lexicon, buffer, &mut candidates)
        .unwrap();
    let first = &candidates[0];
    (
        format!("{}/{}", first.text, first.syllables),
        first.key.clone(),
    )
}

/// 用户加的粤语词和发布词一样参与组句：多音节词按长词优先拼进整句，单字词与发布的同键同字合成一行、取较大的权重。
#[test]
fn user_words_take_part_in_the_composed_sentence() {
    use crate::cantonese::UserWords;

    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("msime-user.db");
    let _writer = user_journal_with(&journal, &[("oi waa", "噯哇", 10), ("gwong", "廣", 5000)]);
    let mut words = UserWords::new(journal);
    words.refresh();
    let with_user = CantoneseLexicon::new(&fixture.dictionary, Some(&words));

    // 只查发布词库时，`ngo oi waa` 只能由三个单字拼成。
    let scheme = typed("ngo'oi'waa");
    assert_eq!(listed(&scheme, &fixture.dictionary), ["我愛話/3", "我/1"]);
    let mut buffer = CantoneseQueryBuffer::default();
    let mut candidates = Vec::new();
    scheme
        .candidates_into(with_user, &mut buffer, &mut candidates)
        .unwrap();
    let sentence = &candidates[0];
    assert_eq!(
        (
            sentence.text.as_str(),
            sentence.key.as_str(),
            sentence.weight
        ),
        ("我噯哇", "ngo oi waa", 6000 + 10)
    );

    // 单个位置：用户的「廣」（5000）比发布的「光」（2000）重，整句用它；发布库里「廣」原本只有 900，合并取较大的权重。
    let scheme = typed("gwong'waa");
    assert_eq!(listed(&scheme, &fixture.dictionary)[0], "光話/2");
    let mut candidates = Vec::new();
    scheme
        .candidates_into(with_user, &mut buffer, &mut candidates)
        .unwrap();
    assert_eq!(
        (candidates[0].text.as_str(), candidates[0].weight),
        ("廣話", 5000 + 3000)
    );
}

/// 组句缓存 `best` 跨按键保留，但用户词在会话中途变了（`UserWords::refresh` 重读）时要整体作废：加词后不能还用缓存里「查不到」的结果，删词后不能还用缓存里那个词。内容没变的重读（别的种类的词改了）不作废。
#[test]
fn sentence_cache_follows_user_word_changes() {
    use crate::cantonese::UserWords;

    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("msime-user.db");
    let writer = user_journal_with(&journal, &[]);
    let mut words = UserWords::new(journal);
    words.refresh();
    let scheme = typed("ngo'oi'waa");
    let mut buffer = CantoneseQueryBuffer::default();

    // 先在没有用户词时组一次句，缓存记下 `oi waa` 查不到词。
    assert_eq!(
        first_row(
            &scheme,
            CantoneseLexicon::new(&fixture.dictionary, Some(&words)),
            &mut buffer
        ),
        ("我愛話/3".to_owned(), "ngo oi waa".to_owned())
    );
    assert!(buffer.best.contains_key("oi waa"));

    writer
        .execute(
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted) VALUES ('cantonese','oi waa','噯哇','upsert',10,1)",
            [],
        )
        .unwrap();
    words.refresh();
    assert_eq!(
        first_row(
            &scheme,
            CantoneseLexicon::new(&fixture.dictionary, Some(&words)),
            &mut buffer
        )
        .0,
        "我噯哇/3"
    );
    let generation = buffer.best_generation;

    // 别的种类的词改了：日志的 data_version 变了，粤语词没变，缓存保留。
    writer
        .execute(
            "INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,user_inserted) VALUES ('pinyin','ai''wa','哎哇','upsert',10,1)",
            [],
        )
        .unwrap();
    words.refresh();
    assert_eq!(words.generation, generation);
    assert_eq!(
        first_row(
            &scheme,
            CantoneseLexicon::new(&fixture.dictionary, Some(&words)),
            &mut buffer
        )
        .0,
        "我噯哇/3"
    );

    // 删掉唯一的粤语词：词表变空、`CantoneseLexicon` 不再带用户词，缓存里的「噯哇」也要作废。
    writer
        .execute(
            "UPDATE user_dictionary_operations SET operation='delete', weight=0 WHERE dictionary='cantonese' AND value='噯哇'",
            [],
        )
        .unwrap();
    words.refresh();
    assert_ne!(words.generation, generation);
    assert_eq!(
        first_row(
            &scheme,
            CantoneseLexicon::new(&fixture.dictionary, Some(&words)),
            &mut buffer
        )
        .0,
        "我愛話/3"
    );
}

#[test]
fn a_trailing_prefix_is_completed() {
    let fixture = fixture();
    let scheme = typed("neih");
    assert_eq!(scheme.editing_text(), "nei h");
    let candidates = scheme.candidates(&fixture.dictionary).unwrap();
    let rows: Vec<_> = candidates
        .iter()
        .map(|candidate| (candidate.text.as_str(), candidate.key.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("你好", "nei hou"),
            ("妳好", "nei hou"),
            ("你向", "nei hoeng"),
            ("你", "nei"),
            ("妳", "nei")
        ]
    );
    assert_eq!(candidates[0].end, 4);
    assert_eq!(candidates[3].end, 3);
    // A prefix as the only syllable completes against single-syllable keys only.
    assert_eq!(listed(&typed("gw"), &fixture.dictionary), ["光/1", "廣/1"]);
}

#[test]
fn a_complete_trailing_syllable_that_starts_a_longer_one_is_completed_too() {
    let fixture = fixture();
    // `ho` is a syllable with no `nei ho` entry; 你好 must stay listed between `neih` and `neihou`.
    let syllables = Inventory::new(SYLLABLES.iter().copied().chain(["ho"]));
    let mut scheme = CantoneseScheme::new(Arc::new(syllables));
    scheme.set_raw_input("neiho");
    assert_eq!(scheme.editing_text(), "nei ho");
    assert_eq!(
        listed(&scheme, &fixture.dictionary),
        ["你好/2", "妳好/2", "你向/2", "你/1", "妳/1"]
    );
    // Exact entries of the whole reading come before its completions: 我 for `ngo`, then 外 for `ngoi`.
    let scheme = typed("ngo");
    assert_eq!(listed(&scheme, &fixture.dictionary), ["我/1", "外/1"]);
}

#[test]
fn the_apostrophe_and_the_longer_syllable() {
    let fixture = fixture();
    let scheme = typed("ngo'oi");
    assert_eq!(scheme.editing_text(), "ngo oi");
    // 两个完整音节没有整段词条，组出的整句排在单字前面。
    assert_eq!(listed(&scheme, &fixture.dictionary), ["我愛/2", "我/1"]);
    let scheme = typed("ngoi");
    assert_eq!(scheme.editing_text(), "ngoi");
    assert_eq!(listed(&scheme, &fixture.dictionary), ["外/1"]);
    let scheme = typed("nei'");
    assert_eq!(scheme.editing_text(), "nei'");
    assert_eq!(listed(&scheme, &fixture.dictionary), ["你/1", "妳/1"]);
}

#[test]
fn unread_letters_leave_the_leading_spans() {
    let fixture = fixture();
    let scheme = typed("neihoux");
    assert_eq!(scheme.editing_text(), "nei hou x");
    assert_eq!(
        listed(&scheme, &fixture.dictionary),
        ["你好/2", "妳好/2", "你/1", "妳/1"]
    );
    let scheme = typed("xx");
    assert_eq!(scheme.editing_text(), "xx");
    assert!(listed(&scheme, &fixture.dictionary).is_empty());
    let scheme = typed("nei'qq");
    assert_eq!(scheme.editing_text(), "nei qq");
}

#[test]
fn selecting_a_partial_span_keeps_the_rest_composing() {
    let fixture = fixture();
    let mut scheme = typed("nei'hou");
    let candidates = scheme.candidates(&fixture.dictionary).unwrap();
    let you = candidates.iter().find(|c| c.text == "你").unwrap();
    assert_eq!(you.syllables, 1);
    assert!(scheme.select(you));
    // The boundary after the selected letters goes with them.
    assert_eq!(scheme.input(), "hou");
    assert_eq!(listed(&scheme, &fixture.dictionary), ["好/1", "號/1"]);
    let good = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert!(!scheme.select(&good));
    assert!(scheme.is_empty());

    let mut scheme = typed("neihou");
    let whole = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert_eq!(whole.text, "你好");
    assert!(!scheme.select(&whole));
    assert!(scheme.is_empty());

    // Letters no syllable reads stay composing after a selection.
    let mut scheme = typed("neihoux");
    let first = scheme.candidates(&fixture.dictionary).unwrap().remove(0);
    assert!(scheme.select(&first));
    assert_eq!(scheme.input(), "x");
}

#[test]
fn keys_and_host_edits() {
    let mut scheme = typed("'nei''");
    assert_eq!(scheme.input(), "nei'");
    for key in [
        SchemeKey::Letter(b'N'),
        SchemeKey::Letter(b'1'),
        SchemeKey::Semicolon,
        SchemeKey::Minus,
        SchemeKey::Symbol(b' '),
        SchemeKey::Requery,
    ] {
        scheme.handle_key(key);
    }
    assert_eq!(scheme.input(), "nei'");
    scheme.handle_key(SchemeKey::Backspace);
    scheme.handle_key(SchemeKey::Backspace);
    assert_eq!(scheme.input(), "ne");

    scheme.set_raw_input("'Nei'' hou1");
    assert_eq!(scheme.input(), "nei'hou");
    let editing = scheme.editing_text();
    assert_eq!(editing, "nei hou");
    assert_eq!(editing.capacity(), editing.len());
    scheme.reset();
    assert!(scheme.is_empty());
    assert_eq!(scheme.editing_text(), "");
    let fixture = fixture();
    assert!(scheme.candidates(&fixture.dictionary).unwrap().is_empty());
}

#[test]
fn set_raw_input_reserves_source_capacity() {
    let source: String = (0..100)
        .map(|index| if index % 5 == 3 { ' ' } else { 'a' })
        .collect();
    let mut scheme = CantoneseScheme::new(Arc::new(inventory()));
    scheme.set_raw_input(&source);
    assert_eq!(scheme.input.len(), source.len());
    assert_eq!(scheme.input.capacity(), source.len());
}

#[test]
fn build_request_reuses_request_strings() {
    let mut scheme = typed("nei'hou");
    let mut request = scheme.build_request();
    let pointers = [
        request.raw_input.as_ptr(),
        request.raw_input_with_cases.as_ptr(),
        request.normalized_input.as_ptr(),
        request.raw_segmentation.as_ptr(),
        request.normalized_segmentation.as_ptr(),
        request.segmentation.as_ptr(),
    ];

    scheme.handle_key(SchemeKey::Requery);
    scheme.build_request_into(&mut request);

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
fn an_edit_of_the_spaced_text_keeps_the_shown_boundaries() {
    // `ngo'oi` shows `ngo oi`; deleting its `o` must leave `ngo` and `i`, not the single syllable `ngoi`.
    let mut scheme = typed("ngo'oi");
    let mut text = scheme.editing_text();
    text.remove(4);
    assert_eq!(text, "ngo i");
    scheme.set_raw_input(&text);
    assert_eq!(scheme.input(), "ngo'i");
    assert_eq!(scheme.editing_text(), "ngo i");
    // A spaced reading read back is the same reading, with the boundaries made explicit.
    let mut scheme = typed("neihou");
    let text = scheme.editing_text();
    scheme.set_raw_input(&text);
    assert_eq!(scheme.input(), "nei'hou");
    assert_eq!(scheme.editing_text(), "nei hou");
}

#[test]
fn the_dictionary_opens_with_its_inventory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-cantonese.db");
    build(&path);
    let opened = crate::cantonese::CantoneseDictionary::open(&path).unwrap();
    let mut scheme = CantoneseScheme::new(opened.inventory());
    scheme.set_raw_input("gwongdungwaa");
    assert_eq!(
        listed(&scheme, opened.dictionary()),
        ["廣東話/3", "光/3", "廣東/2", "光/1", "廣/1"]
    );
    assert!(crate::cantonese::CantoneseDictionary::open(&dir.path().join("missing.db")).is_err());
}

/// 留一评估：从发布词库里取 3 到 6 个音节的词条，把它们从词库副本里删掉，再按双拼和普通粤拼打出它们的读音，看组出的首选能否还原原词。这是合成的回归集，不是母语者审校的开发集。另外逐键打较长的输入，报告每次按键的查询耗时。
#[test]
#[ignore = "需要通过 MSIME_TEST_CANTONESE_DICTIONARY 指定发布的粤语词库，用 --release 单独运行"]
fn shipped_dictionary_leave_one_out_sentences() {
    let source = std::env::var_os("MSIME_TEST_CANTONESE_DICTIONARY").expect("指定发布的粤语词库");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-cantonese.db");
    std::fs::copy(source, &path).unwrap();
    let connection = Connection::open(&path).unwrap();
    // 每个键只看最重的词面；词面的字数要等于音节数，每个音节都要能编成双拼码。
    let mut rows = connection
        .prepare(
            "SELECT key, text, weight FROM entries e WHERE weight = (SELECT max(weight) FROM entries WHERE key = e.key) ORDER BY weight DESC, key ASC, text ASC",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .filter(|(key, text, _)| {
            let syllables = key.split(' ').collect::<Vec<_>>();
            (3..=6).contains(&syllables.len())
                && text.chars().count() == syllables.len()
                && syllables.iter().all(|syllable| shuangpin::encode(syllable).is_some())
        })
        .collect::<Vec<_>>();
    rows.dedup_by(|left, right| left.0 == right.0);
    // 两组：最常用的 300 条，以及在其余词条里等距取的 300 条。
    let common = rows.iter().take(300).cloned().collect::<Vec<_>>();
    let step = (rows.len() - 300) / 300;
    let spread = rows[300..]
        .iter()
        .step_by(step.max(1))
        .take(300)
        .cloned()
        .collect::<Vec<_>>();
    for (key, _, _) in common.iter().chain(&spread) {
        connection
            .execute("DELETE FROM entries WHERE key = ?1", (key,))
            .unwrap();
    }
    // 第二类：把常用的双音节词两两、三三接起来，看组句能否按词还原。接起来的读音本身是词条时跳过。
    let words = connection
        .prepare(
            "SELECT key, text FROM entries e WHERE length(key) - length(replace(key, ' ', '')) = 1 AND weight = (SELECT max(weight) FROM entries WHERE key = e.key) ORDER BY weight DESC, key ASC, text ASC LIMIT 2000",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .filter(|(key, text)| {
            text.chars().count() == 2
                && key.split(' ').all(|syllable| shuangpin::encode(syllable).is_some())
        })
        .collect::<Vec<_>>();
    let mut sequences = Vec::new();
    for (length, take) in [(2, 300), (3, 200)] {
        for group in words.chunks_exact(length).take(take) {
            let key = group
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let text = group
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<String>();
            let exists: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM entries WHERE key = ?1)",
                    (&key,),
                    |row| row.get(0),
                )
                .unwrap();
            if !exists {
                sequences.push((key, text, 0));
            }
        }
    }
    drop(connection);
    let opened = crate::cantonese::CantoneseDictionary::open(&path).unwrap();
    let dictionary = opened.dictionary();
    let lexicon = CantoneseLexicon::from(dictionary);
    let floors = [1, 10, 100, 1000, 10_000, i64::MAX];
    for (name, set) in [
        ("common", &common),
        ("spread", &spread),
        ("words", &sequences),
    ] {
        let mut first_shuangpin = 0;
        let mut first_plain = 0;
        let mut by_floor = [0; 6];
        for (key, text, _) in set.iter() {
            let mut buffer = CantoneseQueryBuffer::default();
            let codes = key
                .split(' ')
                .map(|syllable| {
                    let code = shuangpin::encode(syllable).unwrap();
                    String::from_utf8(code.to_vec()).unwrap()
                })
                .collect::<String>();
            let mut scheme = CantoneseScheme::new(opened.inventory());
            scheme.set_force_shuangpin(true);
            scheme.set_raw_input(&codes);
            let mut candidates = Vec::new();
            scheme
                .candidates_into(lexicon, &mut buffer, &mut candidates)
                .unwrap();
            if candidates.first().is_some_and(|row| &row.text == text) {
                first_shuangpin += 1;
            } else if std::env::var_os("MSIME_TEST_CANTONESE_FAILURES").is_some() {
                println!(
                    "  {name} 未还原：{text} {key} -> {:?}",
                    candidates
                        .first()
                        .map(|row| (&row.text, &row.key, row.syllables))
                );
            }
            let positions = scheme.sentence_positions(true);
            for (index, floor) in floors.iter().enumerate() {
                let sentence = compose_sentence(lexicon, &mut buffer, &positions, *floor).unwrap();
                if sentence.is_some_and(|sentence| &sentence.text == text) {
                    by_floor[index] += 1;
                }
            }
            let mut plain = CantoneseScheme::new(opened.inventory());
            plain.set_raw_input(&key.replace(' ', ""));
            if plain
                .candidates(dictionary)
                .unwrap()
                .first()
                .is_some_and(|row| &row.text == text)
            {
                first_plain += 1;
            }
        }
        println!(
            "{name}: {} 条，双拼首选还原 {first_shuangpin}，普通粤拼首选还原 {first_plain}；双拼整句按下限 {floors:?} 还原 {by_floor:?}",
            set.len()
        );
    }

    // 逐键打 16 个码：把几条常用词条的码接起来，每次按键都像会话那样整段重查。
    let mut warm = Vec::new();
    let mut cold = Vec::new();
    let mut baseline = Vec::new();
    for group in common.chunks(4).take(40) {
        let codes = group
            .iter()
            .flat_map(|(key, _, _)| key.split(' '))
            .take(16)
            .map(|syllable| {
                String::from_utf8(shuangpin::encode(syllable).unwrap().to_vec()).unwrap()
            })
            .collect::<String>();
        let mut buffer = CantoneseQueryBuffer::default();
        let mut candidates = Vec::new();
        let mut scheme = CantoneseScheme::new(opened.inventory());
        scheme.set_force_shuangpin(true);
        for length in 1..=codes.len() {
            scheme.set_raw_input(&codes[..length]);
            let started = std::time::Instant::now();
            scheme
                .candidates_into(lexicon, &mut buffer, &mut candidates)
                .unwrap();
            warm.push(started.elapsed());
            let started = std::time::Instant::now();
            scheme
                .candidates_into(
                    lexicon,
                    &mut CantoneseQueryBuffer::default(),
                    &mut candidates,
                )
                .unwrap();
            cold.push(started.elapsed());
            // 不组句时的同一次查询，作对照。
            let started = std::time::Instant::now();
            match scheme.shuangpin_expansions() {
                Some(expansion) => scheme
                    .shuangpin_candidates_into(lexicon, &mut buffer, &expansion, &mut candidates)
                    .unwrap(),
                None => scheme
                    .candidates_into_jyutping(lexicon, &mut buffer, &mut candidates, true)
                    .unwrap(),
            }
            baseline.push(started.elapsed());
        }
    }
    for (name, samples) in [
        ("连续打字（缓存）", &mut warm),
        ("每键冷缓存", &mut cold),
        ("不组句的对照", &mut baseline),
    ] {
        samples.sort();
        let at = |fraction: f64| samples[((samples.len() - 1) as f64 * fraction) as usize];
        println!(
            "{name}: {} 次按键，p50 {:?}，p95 {:?}，p99 {:?}，最大 {:?}",
            samples.len(),
            at(0.5),
            at(0.95),
            at(0.99),
            samples[samples.len() - 1]
        );
    }
}
