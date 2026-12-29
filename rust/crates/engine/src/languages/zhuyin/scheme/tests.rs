use rusqlite::Connection;

use super::*;
use crate::language_dictionary::{open_read_only, FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};

const ENTRIES: [(&str, &str, i64); 15] = [
    ("ㄋㄧˇ", "你", 1000),
    ("ㄋㄧˇ", "妳", 300),
    ("ㄋㄧˇ", "擬", 50),
    ("ㄏㄠˇ", "好", 2000),
    ("ㄏㄠˇ", "郝", 10),
    ("ㄋㄧˇ ㄏㄠˇ", "你好", 500),
    ("ㄊㄞˊ", "台", 900),
    ("ㄊㄞˊ", "臺", 400),
    ("ㄨㄢ", "彎", 500),
    ("ㄨㄢ", "灣", 300),
    ("ㄊㄞˊ ㄨㄢ", "臺灣", 800),
    ("ㄊㄞˊ ㄨㄢ", "台灣", 600),
    ("ㄇㄚ˙", "嗎", 800),
    ("ㄇㄚ", "媽", 700),
    ("ㄢ", "安", 100),
];

fn syllable(keys: &str, readings: &[&str]) -> Syllable {
    Syllable {
        keys: keys.to_owned(),
        readings: readings
            .iter()
            .map(|reading| (*reading).to_owned())
            .collect(),
        locked: None,
    }
}

#[test]
fn editing_keys_append_syllables_and_pending_keys_in_order() {
    let syllables = vec![syllable("su3", &["ㄋㄧˇ"]), syllable("lc3", &["ㄏㄠˇ"])];
    let pending = PendingSyllable {
        initial: Some('ㄇ'),
        medial: Some('ㄚ'),
        rime: None,
    };

    assert_eq!(build_editing_keys(&syllables, &pending, 0), "su3lc3a8");
}

#[test]
fn list_positions_keep_allowed_readings_on_the_stack() {
    let syllables = [
        syllable("su3", &["ㄋㄧˇ"]),
        syllable("28c", &["ㄋㄧˇ", "ㄌㄧˇ"]),
    ];

    let positions = list_positions(&syllables);

    assert_eq!(positions[0], &["ㄋㄧˇ".to_owned()]);
    assert_eq!(positions[1], &["ㄋㄧˇ".to_owned(), "ㄌㄧˇ".to_owned()]);
}

#[test]
fn short_reading_dedup_keeps_first_rows_without_temporary_heap_state() {
    let mut entries = (0..32)
        .map(|index| {
            (
                format!("key-{index}"),
                LanguageEntry {
                    text: format!("字{}", index % 18),
                    weight: index as i64,
                },
            )
        })
        .collect::<Vec<_>>();
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        deduplicate_reading_entries(&mut entries);
    });
    assert_eq!(allocations, 0);
    assert_eq!(entries.len(), 18);
    assert_eq!(entries[0].1.text, "字0");
    assert_eq!(entries[17].1.text, "字17");

    let mut large = (0..=SMALL_READING_DEDUP)
        .map(|index| {
            (
                format!("key-{index}"),
                LanguageEntry {
                    text: format!("大字{index}"),
                    weight: index as i64,
                },
            )
        })
        .collect::<Vec<_>>();
    large.push((
        "duplicate".to_owned(),
        LanguageEntry {
            text: "大字0".to_owned(),
            weight: 0,
        },
    ));
    deduplicate_reading_entries(&mut large);
    assert_eq!(large.len(), SMALL_READING_DEDUP + 1);
    assert_eq!(large[0].1.text, "大字0");
}

#[test]
fn opening_a_list_reserves_only_unique_reading_rows() {
    let entries = [
        ("r0", "字", 0),
        ("r1", "字", 0),
        ("r2", "字", 0),
        ("r3", "字", 0),
        ("r4", "字", 0),
        ("r5", "字", 0),
        ("r6", "字", 0),
        ("r7", "字", 0),
    ];
    let (_dir, mut scheme) = scheme_with(&entries);
    scheme.syllables = vec![syllable(
        "keys",
        &["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7"],
    )];

    scheme.open_list().unwrap();

    assert_eq!(scheme.list.len(), 1);
    assert!(scheme.list.capacity() < entries.len());
}

#[test]
fn reconversion_buffers_keep_allowed_readings_and_ambiguity_on_the_stack() {
    let syllables = [
        syllable("su3", &["ㄋㄧˇ"]),
        syllable("28c", &["ㄋㄧˇ", "ㄌㄧˇ"]),
    ];

    let (positions, ambiguous) = reconversion_buffers(&syllables);

    assert_eq!(positions[0], &["ㄋㄧˇ".to_owned()]);
    assert_eq!(positions[1], &["ㄋㄧˇ".to_owned(), "ㄌㄧˇ".to_owned()]);
    assert_eq!(&ambiguous[..2], &[false, true]);
}

// 大千下每个位置只有一个读音，缓存键就是词库键；九键的多读音位置以 `|` 连接，钉住后只剩钉住的那个。
#[test]
fn cache_keys_describe_the_allowed_readings_in_order() {
    let mut syllables = [
        syllable("su3", &["ㄋㄧˇ"]),
        syllable("lc3", &["ㄏㄠˇ"]),
        syllable("28c", &["ㄋㄧˇ", "ㄌㄧˇ"]),
    ];
    let positions: Vec<&[String]> = syllables.iter().map(Syllable::allowed).collect();
    let mut description = String::new();
    describe(&positions[..2], &mut description);
    assert_eq!(description, "ㄋㄧˇ ㄏㄠˇ");
    describe(&positions, &mut description);
    assert_eq!(description, "ㄋㄧˇ ㄏㄠˇ ㄋㄧˇ|ㄌㄧˇ");
    syllables[2].locked = Some(1);
    let positions: Vec<&[String]> = syllables.iter().map(Syllable::allowed).collect();
    describe(&positions[1..], &mut description);
    assert_eq!(description, "ㄏㄠˇ ㄌㄧˇ");
}

#[test]
fn cache_key_description_needs_only_the_output_allocation() {
    let syllables = [
        syllable("su3", &["ㄋㄧˇ"]),
        syllable("lc3", &["ㄏㄠˇ"]),
        syllable("28c", &["ㄋㄧˇ", "ㄌㄧˇ"]),
    ];
    let positions: Vec<&[String]> = syllables.iter().map(Syllable::allowed).collect();

    let (description, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        let mut description = String::new();
        describe(&positions, &mut description);
        description
    });

    assert_eq!(description, "ㄋㄧˇ ㄏㄠˇ ㄋㄧˇ|ㄌㄧˇ");
    assert_eq!(allocations, 1);
}

#[test]
fn reading_pending_suffix_buffer_allocates_once() {
    let (_dir, mut scheme) = scheme();
    scheme.conversion = (0..MAX_SYLLABLES)
        .map(|start| Span {
            start,
            end: start + 1,
            key: "ㄋㄧˇ".to_owned(),
            text: "合".to_owned(),
        })
        .collect();
    for digits in [false, true] {
        scheme.pending = if digits {
            PendingSyllable::default()
        } else {
            PendingSyllable {
                initial: Some('ㄇ'),
                medial: Some('ㄧ'),
                rime: Some('ㄢ'),
            }
        };
        scheme.pending_digits = if digits { b"28".to_vec() } else { Vec::new() };
        let expected = format!(
            "{}{}",
            "合".repeat(MAX_SYLLABLES),
            if digits { "28" } else { "ㄇㄧㄢ" }
        );
        let mut reading = String::with_capacity(16);
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            scheme.reading_into(&mut reading);
        });
        assert_eq!(reading, expected);
        assert_eq!(allocations, 1, "待定符号和数字应纳入一次容量预留");
        let (reading, allocations) =
            crate::ime::personal_rerank::allocations::count(|| scheme.reading());
        assert_eq!(reading, expected);
        assert_eq!(allocations, 1);
    }
}

#[test]
fn editing_pending_digits_buffer_allocates_once() {
    let (_dir, mut scheme) = scheme();
    scheme.syllables = (0..MAX_SYLLABLES)
        .map(|_| syllable("28c", &["ㄋㄧˇ"]))
        .collect();
    scheme.pending_digits.extend_from_slice(b"28");
    let expected = format!("{}28", "28c".repeat(MAX_SYLLABLES));
    let mut keys = String::with_capacity(16);
    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        scheme.editing_text_into(&mut keys);
    });
    assert_eq!(keys, expected);
    assert_eq!(allocations, 1, "待定数字应纳入一次按键容量预留");
    let (keys, allocations) =
        crate::ime::personal_rerank::allocations::count(|| scheme.editing_text());
    assert_eq!(keys, expected);
    assert_eq!(allocations, 1);
}

#[test]
fn editing_keys_growing_buffer_allocates_once() {
    let syllables = (0..MAX_SYLLABLES)
        .map(|_| syllable("su3", &["ㄋㄧˇ"]))
        .collect::<Vec<_>>();
    let pending = PendingSyllable {
        initial: Some('ㄇ'),
        medial: None,
        rime: Some('ㄚ'),
    };
    let expected = format!("{}a8", "su3".repeat(MAX_SYLLABLES));
    for capacity in [16, 0, 128] {
        let mut keys = String::with_capacity(capacity);
        if capacity > 0 {
            keys.push_str("舊值");
        }
        let old_capacity = keys.capacity();
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            append_editing_keys(&syllables, &pending, 0, &mut keys);
        });
        assert_eq!(keys, expected);
        assert_eq!(allocations, usize::from(old_capacity < expected.len()));
        let capacity = keys.capacity();
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            append_editing_keys(&[], &PendingSyllable::default(), 0, &mut keys);
        });
        assert!(keys.is_empty());
        assert_eq!(allocations, 0);
        assert_eq!(keys.capacity(), capacity);
    }
}

#[test]
fn converted_text_growing_buffer_allocates_once() {
    let spans = (0..MAX_SYLLABLES)
        .map(|start| Span {
            start,
            end: start + 1,
            key: "ㄋㄧˇ".to_owned(),
            text: "合".to_owned(),
        })
        .collect::<Vec<_>>();
    let expected = "合".repeat(MAX_SYLLABLES);
    for capacity in [16, 0, 128] {
        let mut text = String::with_capacity(capacity);
        if capacity > 0 {
            text.push_str("舊值");
        }
        let old_capacity = text.capacity();
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            append_converted_text(&spans, 0, &mut text);
        });
        assert_eq!(text, expected);
        assert_eq!(allocations, usize::from(old_capacity < expected.len()));
        let capacity = text.capacity();
        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            append_converted_text(&[], 0, &mut text);
        });
        assert!(text.is_empty());
        assert_eq!(allocations, 0);
        assert_eq!(text.capacity(), capacity);
    }
}

#[test]
fn converted_text_appends_spans_in_order() {
    let spans = vec![
        Span {
            start: 0,
            end: 2,
            key: "ㄋㄧˇ ㄏㄠˇ".to_owned(),
            text: "你好".to_owned(),
        },
        Span {
            start: 2,
            end: 3,
            key: "ㄇㄚ˙".to_owned(),
            text: "嗎".to_owned(),
        },
    ];

    assert_eq!(build_converted_text(&spans), "你好嗎");
}

fn scheme() -> (tempfile::TempDir, ZhuyinScheme) {
    scheme_with(&ENTRIES)
}

fn scheme_with(entries: &[(&str, &str, i64)]) -> (tempfile::TempDir, ZhuyinScheme) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("msime-zhuyin.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    for &(key, text, weight) in entries {
        connection
            .execute(
                "INSERT INTO entries VALUES (?1, ?2, ?3)",
                (key, text, weight),
            )
            .unwrap();
        for syllable in key.split(' ') {
            connection
                .execute("INSERT OR IGNORE INTO syllables VALUES (?1)", (syllable,))
                .unwrap();
        }
    }
    drop(connection);
    let scheme = ZhuyinScheme::new(open_read_only(&path).unwrap());
    (dir, scheme)
}

/// Types `keys` as characters and returns what each claimed.
fn type_keys(scheme: &mut ZhuyinScheme, keys: &str) -> Vec<bool> {
    keys.bytes()
        .map(|byte| scheme.handle_key(ZhuyinKey::Char(byte)).unwrap())
        .collect()
}

fn texts(scheme: &ZhuyinScheme) -> Vec<(&str, usize)> {
    scheme
        .candidates()
        .iter()
        .map(|candidate| (candidate.text.as_str(), candidate.start))
        .collect()
}

#[test]
fn idle_claims_phonetic_keys_but_not_tone_keys() {
    let (_dir, mut scheme) = scheme();
    assert_eq!(scheme.spelling_symbols(), IDLE_SYMBOLS);
    for byte in *b"3467 " {
        assert!(!scheme.handle_key(ZhuyinKey::Char(byte)).unwrap());
        assert!(!scheme.is_composing());
    }
    for key in [
        ZhuyinKey::Enter,
        ZhuyinKey::Escape,
        ZhuyinKey::Backspace,
        ZhuyinKey::OpenList,
    ] {
        assert!(!scheme.handle_key(key).unwrap());
    }
    // Uppercase letters and other ASCII are not Dachen keys.
    assert_eq!(type_keys(&mut scheme, "A!'"), [false, false, false]);
    for start in ["1", ",", "-", "a"] {
        scheme.reset();
        assert_eq!(type_keys(&mut scheme, start), [true]);
        assert!(scheme.is_composing());
        assert_eq!(scheme.spelling_symbols(), DACHEN_SYMBOLS);
    }
    assert_eq!(scheme.reading(), "ㄇ");
    assert_eq!(scheme.editing_text(), "a");
}

#[test]
fn slots_are_replaced_by_keys_of_the_same_kind() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "sxuj");
    assert_eq!(scheme.reading(), "ㄌㄨ");
    assert_eq!(scheme.editing_text(), "xj");
    type_keys(&mut scheme, "sul3");
    assert_eq!(scheme.converted_text(), "");
    assert_eq!(scheme.reading(), "ㄋㄧㄠ");
    type_keys(&mut scheme, "c");
    type_keys(&mut scheme, "j");
    assert_eq!(scheme.reading(), "ㄏㄨㄠ");
}

#[test]
fn tone_keys_complete_only_known_syllables() {
    let (_dir, mut scheme) = scheme();
    // ㄋˇ is not in the inventory: the key is consumed and ㄋ stays pending.
    assert_eq!(type_keys(&mut scheme, "s3"), [true, true]);
    assert_eq!(scheme.reading(), "ㄋ");
    assert_eq!(scheme.editing_text(), "s");
    type_keys(&mut scheme, "u3");
    assert_eq!(scheme.reading(), "你");
    assert_eq!(scheme.editing_text(), "su3");
    // A tone digit with nothing pending is swallowed.
    assert_eq!(type_keys(&mut scheme, "4"), [true]);
    assert_eq!(scheme.reading(), "你");
    // Space is tone 1 and 7 the neutral tone.
    type_keys(&mut scheme, "a8 a87");
    assert_eq!(scheme.reading(), "你媽嗎");
    assert_eq!(scheme.editing_text(), "su3a8 a87");
    assert_eq!(scheme.take_committed(), "");
}

#[test]
fn conversion_prefers_words() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3cl3");
    assert_eq!(scheme.converted_text(), "你好");
    type_keys(&mut scheme, "a8");
    assert_eq!(scheme.reading(), "你好ㄇㄚ");
    scheme.reset();
    type_keys(&mut scheme, "w96j0 ");
    assert_eq!(scheme.converted_text(), "臺灣");
}

#[test]
fn the_list_holds_suffix_spans_longest_first() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "w96j0 ");
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());
    assert!(scheme.list_open());
    assert_eq!(scheme.spelling_symbols(), LIST_OPEN_SYMBOLS);
    assert_eq!(
        texts(&scheme),
        [("臺灣", 0), ("台灣", 0), ("彎", 1), ("灣", 1)]
    );
    // Command 16 again closes it.
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());
    assert!(!scheme.list_open());
    assert!(scheme.candidates().is_empty());
    // Space with nothing pending opens it too.
    assert!(scheme.handle_key(ZhuyinKey::Char(b' ')).unwrap());
    assert!(scheme.list_open());
}

#[test]
fn the_list_holds_every_entry_of_a_span() {
    // ㄧˋ has 215 single characters in the real data; the list must not cut off the light ones.
    let texts: Vec<String> = (0..215u32)
        .map(|index| char::from_u32(0x4E00 + index).unwrap().to_string())
        .collect();
    let entries: Vec<(&str, &str, i64)> = texts
        .iter()
        .zip((1..=215i64).rev())
        .map(|(text, weight)| ("ㄧˋ", text.as_str(), weight))
        .collect();
    let (_dir, mut scheme) = scheme_with(&entries);
    type_keys(&mut scheme, "u4");
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());
    assert_eq!(scheme.candidates().len(), 215);
    assert_eq!(scheme.list.capacity(), scheme.list.len());
    assert_eq!(scheme.candidates()[214].text, texts[214]);
}

#[test]
fn reopening_the_list_reuses_its_row_storage() {
    let texts: Vec<String> = (0..215u32)
        .map(|index| char::from_u32(0x4E00 + index).unwrap().to_string())
        .collect();
    let mut entries: Vec<(&str, &str, i64)> = texts
        .iter()
        .zip((1..=215i64).rev())
        .map(|(text, weight)| ("ㄧˋ", text.as_str(), weight))
        .collect();
    entries.push(("ㄋㄧˇ", "你", 1));
    let (_dir, mut scheme) = scheme_with(&entries);

    type_keys(&mut scheme, "u4");
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());
    let capacity = scheme.list.capacity();
    assert_eq!(scheme.list.len(), 215);
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());

    scheme.reset();
    type_keys(&mut scheme, "su3");
    assert!(scheme.handle_key(ZhuyinKey::OpenList).unwrap());
    assert_eq!(scheme.list.len(), 1);
    assert!(scheme.list.capacity() >= capacity);
}

#[test]
fn select_pins_without_committing_and_pins_survive_reconversion() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3 ");
    assert_eq!(texts(&scheme), [("你", 0), ("妳", 0), ("擬", 0)]);
    assert!(scheme.select(1).unwrap());
    assert!(!scheme.list_open());
    assert_eq!(scheme.take_committed(), "");
    assert_eq!(scheme.reading(), "妳");
    // The pinned 妳 holds even though 你好 is the better word.
    type_keys(&mut scheme, "cl3");
    assert_eq!(scheme.converted_text(), "妳好");
    // Choosing the longer span replaces the pin it overlaps.
    type_keys(&mut scheme, " ");
    assert_eq!(texts(&scheme), [("你好", 0), ("好", 1), ("郝", 1)]);
    assert!(scheme.select(2).unwrap());
    assert_eq!(scheme.converted_text(), "妳郝");
    type_keys(&mut scheme, " ");
    assert!(scheme.select(0).unwrap());
    assert_eq!(scheme.converted_text(), "你好");
    type_keys(&mut scheme, "w96");
    assert_eq!(scheme.converted_text(), "你好台");
    assert!(!scheme.select(0).unwrap());
    assert!(!scheme.list_open());
    // Backspace drops the last syllable; the pin on the others stays.
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    assert_eq!(scheme.converted_text(), "你好");
    assert_eq!(scheme.take_committed(), "");
}

#[test]
fn selecting_a_list_row_moves_its_owned_fields_into_the_pin() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3 ");
    let candidate = &scheme.list[1];
    let text = candidate.text.as_ptr();
    let key = candidate.key.as_ptr();

    assert!(scheme.select(1).unwrap());

    assert!(!scheme.list_open());
    assert_eq!(scheme.pins.len(), 1);
    assert_eq!(scheme.pins[0].text.as_ptr(), text);
    assert_eq!(scheme.pins[0].key.as_ptr(), key);
    assert_eq!(scheme.take_committed(), "");
}

#[test]
fn selecting_a_missing_list_row_keeps_the_list_open() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3 ");
    let before = texts(&scheme)
        .into_iter()
        .map(|(text, start)| (text.to_owned(), start))
        .collect::<Vec<_>>();

    assert!(!scheme.select(before.len()).unwrap());

    assert!(scheme.list_open());
    assert_eq!(
        texts(&scheme)
            .into_iter()
            .map(|(text, start)| (text.to_owned(), start))
            .collect::<Vec<_>>(),
        before
    );
}

#[test]
fn list_keys_close_or_fall_through() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3 ");
    assert!(scheme.list_open());
    // Selection digits and Space belong to the session while the list is open.
    assert_eq!(type_keys(&mut scheme, "1 3"), [false, false, false]);
    assert!(scheme.list_open());
    // 0 closes the list and types ㄢ.
    assert_eq!(type_keys(&mut scheme, "0"), [true]);
    assert!(!scheme.list_open());
    assert_eq!(scheme.reading(), "你ㄢ");
    type_keys(&mut scheme, " ");
    assert_eq!(scheme.reading(), "你安");
    // Esc and Backspace only close an open list.
    type_keys(&mut scheme, " ");
    assert!(scheme.handle_key(ZhuyinKey::Escape).unwrap());
    assert!(!scheme.list_open());
    assert_eq!(scheme.reading(), "你安");
    type_keys(&mut scheme, " ");
    assert!(scheme.handle_key(ZhuyinKey::Backspace).unwrap());
    assert_eq!(scheme.reading(), "你安");
    // A letter closes it and composes.
    type_keys(&mut scheme, " ");
    assert_eq!(type_keys(&mut scheme, "c"), [true]);
    assert!(!scheme.list_open());
    assert_eq!(scheme.reading(), "你安ㄏ");
}

#[test]
fn enter_commits_the_conversion_and_esc_clears() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3cl3a");
    assert!(scheme.handle_key(ZhuyinKey::Enter).unwrap());
    assert_eq!(scheme.take_committed(), "你好");
    assert!(!scheme.is_composing());

    type_keys(&mut scheme, "su3cl3");
    assert!(scheme.handle_key(ZhuyinKey::Escape).unwrap());
    assert!(!scheme.is_composing());
    assert_eq!(scheme.take_committed(), "");

    type_keys(&mut scheme, "su3");
    assert_eq!(scheme.take_text(), "你");
    assert!(!scheme.is_composing());
}

#[test]
fn backspace_drops_a_symbol_then_a_syllable() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3cl3ju");
    let mut shown = vec![scheme.reading()];
    while scheme.is_composing() {
        assert!(scheme.handle_key(ZhuyinKey::Backspace).unwrap());
        shown.push(scheme.reading());
    }
    assert_eq!(shown, ["你好ㄧ", "你好", "你", ""]);
    assert_eq!(scheme.spelling_symbols(), IDLE_SYMBOLS);
}

#[test]
fn shift_punctuation_commits_then_inserts_the_mark() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, "su3cl3a");
    assert_eq!(type_keys(&mut scheme, "<"), [true]);
    assert_eq!(scheme.take_committed(), "你好，");
    assert!(!scheme.is_composing());
    assert_eq!(type_keys(&mut scheme, "["), [true]);
    assert_eq!(scheme.take_committed(), "「");
    type_keys(&mut scheme, "su3 ");
    assert_eq!(type_keys(&mut scheme, "?"), [true]);
    assert_eq!(scheme.take_committed(), "你？");
    assert!(!scheme.list_open());
}

#[test]
fn the_21st_syllable_commits_the_leftmost_word() {
    let (_dir, mut scheme) = scheme();
    type_keys(&mut scheme, &"su3cl3".repeat(10));
    assert_eq!(scheme.converted_text(), "你好".repeat(10));
    assert_eq!(scheme.take_committed(), "");
    type_keys(&mut scheme, "su");
    assert_eq!(scheme.take_committed(), "");
    type_keys(&mut scheme, "3");
    assert_eq!(scheme.take_committed(), "你好");
    assert_eq!(scheme.converted_text(), format!("{}你", "你好".repeat(9)));
    assert_eq!(scheme.editing_text(), format!("{}su3", "su3cl3".repeat(9)));
    // The lookup cache keeps no key longer than the syllables that are left.
    let longest = scheme
        .best
        .entries
        .keys()
        .map(|key| key.split(' ').count())
        .max();
    assert_eq!(longest, Some(scheme.syllables.len()));

    // A pin to the right of the shifted word moves with its syllables.
    scheme.reset();
    type_keys(&mut scheme, &"su3cl3".repeat(10));
    type_keys(&mut scheme, " ");
    assert!(scheme.select(2).unwrap());
    assert_eq!(scheme.converted_text(), format!("{}你郝", "你好".repeat(9)));
    type_keys(&mut scheme, "su3");
    assert_eq!(scheme.take_committed(), "你好");
    assert_eq!(
        scheme.converted_text(),
        format!("{}你郝你", "你好".repeat(8))
    );
}

// ---- 注音九键 ----

/// 大千夹具加上与 ㄋㄧˇ 同为 `28` + ˇ 的 ㄌㄧˇ、ㄉㄧˇ，以及三个符号的 ㄏㄨㄚ。
fn nine_key_scheme() -> (tempfile::TempDir, ZhuyinScheme) {
    let mut entries = ENTRIES.to_vec();
    entries.extend([
        ("ㄌㄧˇ", "李", 1200),
        ("ㄉㄧˇ", "底", 600),
        ("ㄏㄨㄚ", "花", 500),
    ]);
    let (dir, mut scheme) = scheme_with(&entries);
    scheme.set_nine_key(true);
    (dir, scheme)
}

fn spellings(scheme: &ZhuyinScheme) -> Vec<&str> {
    scheme.spellings().iter().map(String::as_str).collect()
}

#[test]
fn nine_key_tone_keys_end_a_syllable_against_every_matching_reading() {
    let (_dir, mut scheme) = nine_key_scheme();
    assert_eq!(scheme.spelling_symbols(), nine_key::IDLE_SYMBOLS);
    assert_eq!(type_keys(&mut scheme, "28"), [true, true]);
    assert_eq!(scheme.reading(), "28");
    assert_eq!(scheme.spelling_symbols(), nine_key::SYMBOLS);
    assert!(scheme.spellings().is_empty());
    // ˇ 结束音节：ㄋㄧˇ、ㄌㄧˇ、ㄉㄧˇ 都在 28 上，单字里 李 最重。
    assert_eq!(type_keys(&mut scheme, "c"), [true]);
    assert_eq!(scheme.reading(), "李");
    assert_eq!(scheme.editing_text(), "28c");
    assert_eq!(spellings(&scheme), ["ㄌㄧˇ", "ㄋㄧˇ", "ㄉㄧˇ"]);
    // 你好 够重，过得了九键的权重下限，双音节词按长度平方胜出；当前用的读音排到最前，其余按单字权重。
    type_keys(&mut scheme, "39c");
    assert_eq!(scheme.converted_text(), "你好");
    assert_eq!(scheme.editing_text(), "28c39c");
    assert_eq!(spellings(&scheme), ["ㄋㄧˇ", "ㄌㄧˇ", "ㄉㄧˇ"]);
    assert_eq!(scheme.conversion[0].key, "ㄋㄧˇ ㄏㄠˇ");
    assert_eq!(scheme.take_committed(), "");
}

#[test]
fn spelling_refresh_failure_clears_previous_choices() {
    for count in [3, SMALL_SPELLING_RANK + 1] {
        let (dir, mut scheme) = nine_key_scheme();
        type_keys(&mut scheme, "28c");
        assert!(!scheme.spellings().is_empty());
        if count > SMALL_SPELLING_RANK {
            scheme.syllables[0].readings = (0..count)
                .map(|index| format!("測試讀音{index:03}"))
                .collect::<Vec<_>>()
                .into();
        }
        scheme.best.clear();
        Connection::open(dir.path().join("msime-zhuyin.db"))
            .unwrap()
            .execute_batch("DROP TABLE entries")
            .unwrap();

        assert!(scheme.refresh_spellings().is_err());
        assert!(scheme.spellings().is_empty());
        assert_eq!(scheme.spelling_target, None);
    }
}

#[test]
fn spelling_refresh_handles_changing_choice_counts() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c");
    for count in [SMALL_SPELLING_RANK + 1, 2, 4] {
        let readings = (0..count)
            .map(|index| format!("測試讀音{index:03}"))
            .collect::<Vec<_>>();
        scheme.syllables[0].readings = readings.clone().into();
        scheme.refresh_spellings().unwrap();
        assert_eq!(scheme.spellings(), readings);
        assert_eq!(scheme.spelling_target, Some(0));
    }
    scheme.syllables[0].locked = Some(0);
    scheme.refresh_spellings().unwrap();
    assert!(scheme.spellings().is_empty());
    assert_eq!(scheme.spelling_target, None);
    scheme.syllables[0].locked = None;
    scheme.refresh_spellings().unwrap();
    assert_eq!(scheme.spellings(), &*scheme.syllables[0].readings);
}

#[test]
fn cached_best_preserves_rows_misses_and_query_errors() {
    let (dir, scheme) = nine_key_scheme();
    let mut best = BestCache::default();
    let readings = ["ㄋㄧˇ".to_owned(), "ㄌㄧˇ".to_owned()];
    let missing = ["測試缺失讀音".to_owned()];
    let uncached = ["ㄉㄧˇ".to_owned()];
    let check = |entry: Option<&(String, LanguageEntry)>| {
        let (key, entry) = entry.unwrap();
        assert_eq!(key, "ㄌㄧˇ");
        assert_eq!(entry.text, "李");
        assert_eq!(entry.weight, 1200);
        (key.as_ptr(), entry.text.as_ptr())
    };
    let pointers = cached_best(&scheme.dictionary, &mut best, &[&readings], check).unwrap();
    assert!(
        cached_best(&scheme.dictionary, &mut best, &[&missing], |entry| entry
            .is_none())
        .unwrap()
    );
    assert_eq!(best.entries.len(), 2);
    Connection::open(dir.path().join("msime-zhuyin.db"))
        .unwrap()
        .execute_batch("DROP TABLE entries")
        .unwrap();

    let cached_pointers = cached_best(&scheme.dictionary, &mut best, &[&readings], check).unwrap();
    assert_eq!(cached_pointers, pointers);
    assert!(
        cached_best(&scheme.dictionary, &mut best, &[&missing], |entry| entry
            .is_none())
        .unwrap()
    );
    for _ in 0..2 {
        assert!(
            cached_best(&scheme.dictionary, &mut best, &[&uncached], |_| {
                panic!("词库查询失败不应消费词条")
            })
            .is_err()
        );
    }
    assert_eq!(best.entries.len(), 2);
    let capacity = best.description.capacity();
    best.clear();
    assert!(best.entries.is_empty());
    assert!(best.description.is_empty());
    assert_eq!(best.description.capacity(), capacity);
    assert!(cached_best(&scheme.dictionary, &mut best, &[&readings], |_| ()).is_err());
}

#[test]
fn rejected_cached_single_rows_do_not_become_fallbacks() {
    let (_dir, mut scheme) = scheme_with(&[
        ("ㄋㄧˇ", "甲", 0),
        ("ㄏㄠˇ", "乙", 0),
        ("ㄇㄚ", "丙", 0),
        ("ㄊㄞˊ", "丁", -20),
        ("ㄏㄠˇ ㄇㄚ", "乙丙", 0),
        ("ㄇㄚ ㄊㄞˊ", "丙丁", -10),
    ]);
    scheme.syllables = ["ㄋㄧˇ", "ㄏㄠˇ", "ㄇㄚ", "ㄊㄞˊ"]
        .into_iter()
        .map(|reading| syllable("合成按鍵", &[reading]))
        .collect();

    scheme.reconvert().unwrap();

    assert_eq!(
        scheme
            .conversion
            .iter()
            .map(|span| span.text.as_str())
            .collect::<Vec<_>>(),
        ["甲", "乙", "丙丁"]
    );
    assert_eq!(scheme.conversion[2].key, "ㄇㄚ ㄊㄞˊ");
}

#[test]
fn warmed_dense_conversion_only_clones_improving_paths() {
    let entries = (1..=MAX_SYLLABLES)
        .map(|len| (vec!["ㄋㄧˇ"; len].join(" "), "合".repeat(len), len as i64))
        .collect::<Vec<_>>();
    let rows = entries
        .iter()
        .map(|(key, text, weight)| (key.as_str(), text.as_str(), *weight))
        .collect::<Vec<_>>();
    let (dir, mut scheme) = scheme_with(&rows);
    scheme.syllables = (0..MAX_SYLLABLES)
        .map(|_| syllable("su3", &["ㄋㄧˇ"]))
        .collect();
    scheme.reconvert().unwrap();
    Connection::open(dir.path().join("msime-zhuyin.db"))
        .unwrap()
        .execute_batch("DROP TABLE entries")
        .unwrap();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        scheme.reconvert().unwrap();
    });

    assert_eq!(scheme.conversion.len(), 1);
    assert_eq!(scheme.conversion[0].key, entries.last().unwrap().0);
    assert_eq!(scheme.conversion[0].text, entries.last().unwrap().1);
    assert_eq!(
        allocations,
        MAX_SYLLABLES * 2 + 1,
        "只应复制首次改善路径的二十组词条字符串，并分配返回向量"
    );
}

#[test]
fn warmed_conversion_cache_queries_do_not_allocate_descriptions() {
    for readings in [
        vec!["ㄋㄧˇ".to_owned()],
        vec!["ㄋㄧˇ".to_owned(), "ㄌㄧˇ".to_owned()],
    ] {
        let (dir, scheme) = nine_key_scheme();
        let expected = if readings.len() == 1 {
            ("ㄋㄧˇ", "你", 1000)
        } else {
            ("ㄌㄧˇ", "李", 1200)
        };
        let positions = [readings.as_slice(); MAX_SYLLABLES];
        let mut best = BestCache::default();
        for _ in 0..2 {
            for start in 0..positions.len() {
                for end in start + 1..=positions.len() {
                    cached_best(
                        &scheme.dictionary,
                        &mut best,
                        &positions[start..end],
                        |_| (),
                    )
                    .unwrap();
                }
            }
        }
        Connection::open(dir.path().join("msime-zhuyin.db"))
            .unwrap()
            .execute_batch("DROP TABLE entries")
            .unwrap();

        let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
            for start in 0..positions.len() {
                for end in start + 1..=positions.len() {
                    cached_best(
                        &scheme.dictionary,
                        &mut best,
                        &positions[start..end],
                        |entry| {
                            if end == start + 1 {
                                let (key, entry) = entry.unwrap();
                                assert_eq!(key, expected.0);
                                assert_eq!(entry.text, expected.1);
                                assert_eq!(entry.weight, expected.2);
                            } else {
                                assert!(entry.is_none());
                            }
                        },
                    )
                    .unwrap();
                }
            }
        });
        assert_eq!(allocations, 0, "热缓存查询不应分配临时描述键");
    }
}

#[test]
fn cached_single_reading_weights_keep_hits_misses_and_errors() {
    let (dir, scheme) = nine_key_scheme();
    let mut best = BestCache::default();
    let reading = ["ㄌㄧˇ".to_owned()];
    let missing = ["測試缺失讀音".to_owned()];
    assert_eq!(
        cached_best_weight(&scheme.dictionary, &mut best, &[&reading]).unwrap(),
        Some(1200)
    );
    assert_eq!(
        cached_best_weight(&scheme.dictionary, &mut best, &[&missing]).unwrap(),
        None
    );
    Connection::open(dir.path().join("msime-zhuyin.db"))
        .unwrap()
        .execute_batch("DROP TABLE entries")
        .unwrap();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert_eq!(
            cached_best_weight(&scheme.dictionary, &mut best, &[&reading]).unwrap(),
            Some(1200)
        );
        assert_eq!(
            cached_best_weight(&scheme.dictionary, &mut best, &[&missing]).unwrap(),
            None
        );
    });
    assert_eq!(allocations, 0);
    let readings = ["ㄌㄧˇ".to_owned(), "ㄋㄧˇ".to_owned()];
    assert!(cached_best_weight(&scheme.dictionary, &mut best, &[&readings]).is_err());
    assert!(cached_best_weight(&scheme.dictionary, &mut best, &[&reading, &reading]).is_err());
    assert_eq!(best.entries.len(), 2);
}

#[test]
fn refreshing_short_spelling_choices_does_not_allocate_ranking_state() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c");
    assert_eq!(scheme.spellings.len(), 3);
    scheme.spellings.reserve(scheme.syllables[0].readings.len());

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        scheme.refresh_spellings().unwrap();
    });

    assert_eq!(
        allocations, 0,
        "读取已有单读音词频仍分配了 {allocations} 次"
    );
    assert_eq!(spellings(&scheme), ["ㄌㄧˇ", "ㄋㄧˇ", "ㄉㄧˇ"]);
}

/// 今天 + 去 的读音和冷僻的 監聽器 落在同样的数字串上：ㄐㄧㄣ/ㄐㄧㄢ 都是 480，ㄊㄧㄢ/ㄊㄧㄥ 都是 280，ㄑㄩˋ/ㄑㄧˋ 都是 48ˋ。
const AMBIGUOUS_WORD_ENTRIES: [(&str, &str, i64); 8] = [
    ("ㄐㄧㄣ", "今", 33812),
    ("ㄊㄧㄢ", "天", 31487),
    ("ㄑㄩˋ", "去", 28394),
    ("ㄐㄧㄣ ㄊㄧㄢ", "今天", 25469),
    ("ㄐㄧㄢ", "監", 100),
    ("ㄊㄧㄥ", "聽", 3000),
    ("ㄑㄧˋ", "器", 900),
    ("ㄐㄧㄢ ㄊㄧㄥ ㄑㄧˋ", "監聽器", 9),
];

#[test]
fn nine_key_light_long_words_do_not_beat_heavy_shorter_ones() {
    let (_dir, mut scheme) = scheme_with(&AMBIGUOUS_WORD_ENTRIES);
    scheme.set_nine_key(true);
    type_keys(&mut scheme, "480 280 48v");
    // 只比长度的话三音节的 監聽器（9）会压过 今天（25469）+ 去（28394）。
    assert_eq!(scheme.converted_text(), "今天去");
    // 钉住 ㄐㄧㄢ 之后今天不再匹配，这个位置的单字只剩 監（100），監聽器 过得了下限。
    let jian = scheme
        .spellings()
        .iter()
        .position(|reading| reading == "ㄐㄧㄢ")
        .unwrap();
    assert!(scheme.choose_spelling(jian).unwrap());
    assert_eq!(scheme.converted_text(), "監聽器");

    // 大千下每个位置只有一个读音，照旧按长度：打出 監聽器 的读音就得到 監聽器。
    let (_dir, mut scheme) = scheme_with(&AMBIGUOUS_WORD_ENTRIES);
    type_keys(&mut scheme, "ru0 wu/ fu4");
    assert_eq!(scheme.converted_text(), "監聽器");
}

#[test]
fn nine_key_confirming_the_readings_in_use_keeps_the_text() {
    // 適之 和 是 + 之 用的是同一组读音，权重却低得过不了下限；5 上 ㄓˋ/ㄕˋ、ㄓ/ㄔ 两两同键，两个位置打出来都有歧义。
    let (_dir, mut scheme) = scheme_with(&[
        ("ㄕˋ", "是", 160_000),
        ("ㄓ", "之", 120_000),
        ("ㄕˋ ㄓ", "適之", 1),
        ("ㄓˋ", "至", 500),
        ("ㄔ", "吃", 800),
    ]);
    scheme.set_nine_key(true);
    type_keys(&mut scheme, "5v5 ");
    assert_eq!(scheme.converted_text(), "是之");
    // 读音条第一个就是当前用的读音；逐个确认，歧义仍按打字时算，適之 不会因为两个位置都钉住而冒出来。
    let mut confirmed = 0;
    while !scheme.spellings().is_empty() {
        assert!(scheme.choose_spelling(0).unwrap());
        assert_eq!(scheme.converted_text(), "是之");
        confirmed += 1;
    }
    assert_eq!(confirmed, 2);
}

#[test]
fn nine_key_space_and_z_are_the_first_tone() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "29x80 ");
    assert_eq!(scheme.converted_text(), "臺灣");
    assert_eq!(scheme.editing_text(), "29x80 ");
    scheme.reset();
    assert_eq!(type_keys(&mut scheme, "29x80z"), [true; 6]);
    assert_eq!(scheme.converted_text(), "臺灣");
    scheme.reset();
    type_keys(&mut scheme, "17b17 ");
    assert_eq!(scheme.converted_text(), "嗎媽");
    assert!(scheme.nine_key());
}

#[test]
fn nine_key_digit_edits_reuse_pending_storage() {
    let (_dir, mut scheme) = nine_key_scheme();
    scheme.nine_key_index().unwrap();
    scheme.pending_digits.reserve(nine_key::MAX_DIGITS);
    let pointer = scheme.pending_digits.as_ptr();

    let ((), allocations) = crate::ime::personal_rerank::allocations::count(|| {
        assert!(scheme.handle_key(ZhuyinKey::Char(b'2')).unwrap());
        assert!(scheme.handle_key(ZhuyinKey::Char(b'8')).unwrap());
        assert!(scheme.handle_key(ZhuyinKey::Char(b'2')).unwrap());
        assert_eq!(scheme.pending_digits, b"28");
        assert!(scheme.handle_key(ZhuyinKey::Backspace).unwrap());
        assert!(scheme.handle_key(ZhuyinKey::Char(b'9')).unwrap());
    });

    assert_eq!(allocations, 0);
    assert_eq!(scheme.pending_digits.as_ptr(), pointer);
    assert_eq!(scheme.pending_digits, b"29");
    assert_eq!(scheme.reading(), "29");
}

#[test]
fn nine_key_completed_syllables_reuse_pending_digit_storage() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28");
    let pointer = scheme.pending_digits.as_ptr();
    let capacity = scheme.pending_digits.capacity();
    assert!(scheme.handle_key(ZhuyinKey::Char(b'c')).unwrap());
    assert!(scheme.pending_digits.is_empty());

    let (claimed, allocations) = crate::ime::personal_rerank::allocations::count(|| {
        scheme.handle_key(ZhuyinKey::Char(b'2')).unwrap()
    });
    assert!(claimed);
    assert_eq!(allocations, 0);
    assert_eq!(scheme.pending_digits.as_ptr(), pointer);
    assert_eq!(scheme.pending_digits.capacity(), capacity);
    assert_eq!(scheme.pending_digits, b"2");
    assert_eq!(scheme.reading(), "李2");
}

#[test]
fn nine_key_tone_index_failure_restores_pending_digits() {
    let (dir, mut scheme) = nine_key_scheme();
    scheme.pending_digits.extend_from_slice(b"28");
    let pointer = scheme.pending_digits.as_ptr();
    Connection::open(dir.path().join("msime-zhuyin.db"))
        .unwrap()
        .execute_batch("DROP TABLE syllables")
        .unwrap();

    assert!(scheme.handle_key(ZhuyinKey::Char(b'c')).is_err());
    assert_eq!(scheme.pending_digits, b"28");
    assert_eq!(scheme.pending_digits.as_ptr(), pointer);
    assert!(scheme.syllables.is_empty());
    assert!(scheme.is_composing());
    assert_eq!(scheme.reading(), "28");
}

#[test]
fn nine_key_index_failure_restores_pending_digits() {
    let (dir, mut scheme) = nine_key_scheme();
    scheme.pending_digits.extend_from_slice(b"2");
    let pointer = scheme.pending_digits.as_ptr();
    Connection::open(dir.path().join("msime-zhuyin.db"))
        .unwrap()
        .execute_batch("DROP TABLE syllables")
        .unwrap();

    assert!(scheme.handle_key(ZhuyinKey::Char(b'8')).is_err());

    assert_eq!(scheme.pending_digits, b"2");
    assert_eq!(scheme.pending_digits.as_ptr(), pointer);
}

#[test]
fn nine_key_unknown_codes_stay_pending_and_extra_digits_are_swallowed() {
    let (_dir, mut scheme) = nine_key_scheme();
    // 28 加 ˋ 没有合法音节：声调键被认领，数字留着。
    assert_eq!(type_keys(&mut scheme, "28v"), [true, true, true]);
    assert_eq!(scheme.reading(), "28");
    // 282 不是任何音节的前缀，第三个数字被吞掉。
    assert_eq!(type_keys(&mut scheme, "2"), [true]);
    assert_eq!(scheme.reading(), "28");
    scheme.reset();
    // 三个符号已满，第四个数字被吞掉。
    type_keys(&mut scheme, "3871");
    assert_eq!(scheme.reading(), "387");
    type_keys(&mut scheme, " ");
    assert_eq!(scheme.reading(), "花");
    // 数字从空闲开始组字；夹具里没有 ㄐㄑㄒ 的音节，4 打不出任何音节，只被吞掉。
    scheme.reset();
    assert_eq!(type_keys(&mut scheme, "4"), [true]);
    assert!(!scheme.is_composing());
}

#[test]
fn nine_key_claims_tone_letters_and_digits_but_no_other_letters() {
    let (_dir, mut scheme) = nine_key_scheme();
    // 空闲时声调字母、空格和其他字母都不认领：实体键盘上打 z 要上屏 z。
    assert_eq!(type_keys(&mut scheme, "zxcvb"), [false; 5]);
    assert!(!scheme.is_composing());
    assert_eq!(type_keys(&mut scheme, " sa"), [false, false, false]);
    // 组字中：大千键和其他字母都不认领。
    type_keys(&mut scheme, "28c");
    assert_eq!(type_keys(&mut scheme, "sau,"), [false; 4]);
    assert_eq!(scheme.reading(), "李");
    // 没有数字时声调字母被吞掉。
    assert_eq!(type_keys(&mut scheme, "x"), [true]);
    assert_eq!(scheme.reading(), "李");
    // Shift 标点照常提交转换文字再加标点。
    type_keys(&mut scheme, "39c2");
    assert_eq!(type_keys(&mut scheme, "?"), [true]);
    assert_eq!(scheme.take_committed(), "你好？");
    assert!(!scheme.is_composing());
}

#[test]
fn nine_key_choosing_a_spelling_pins_the_reading() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c39c");
    assert!(!scheme.choose_spelling(3).unwrap());
    assert!(scheme.choose_spelling(1).unwrap());
    assert_eq!(scheme.converted_text(), "李好");
    assert_eq!(scheme.take_committed(), "");
    // 39c 只有一个读音，没有下一个目标。
    assert!(scheme.spellings().is_empty());
    assert!(!scheme.choose_spelling(0).unwrap());
    // 确认与当前转换相同的读音也会钉住，目标右移。
    type_keys(&mut scheme, "28c");
    assert_eq!(spellings(&scheme), ["ㄌㄧˇ", "ㄋㄧˇ", "ㄉㄧˇ"]);
    assert!(scheme.choose_spelling(0).unwrap());
    assert_eq!(scheme.converted_text(), "李好李");
    assert!(scheme.spellings().is_empty());
    assert_eq!(scheme.syllables[2].allowed(), ["ㄌㄧˇ"]);
    // Enter 提交转换文字，丢掉还没结束的数字。
    type_keys(&mut scheme, "2");
    assert_eq!(scheme.reading(), "李好李2");
    assert!(scheme.handle_key(ZhuyinKey::Enter).unwrap());
    assert_eq!(scheme.take_committed(), "李好李");
    assert!(!scheme.is_composing());
}

#[test]
fn nine_key_list_rows_carry_keys_and_hide_the_spellings() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c39c");
    // 没有数字时空格打开列表。
    assert_eq!(type_keys(&mut scheme, " "), [true]);
    assert!(scheme.list_open());
    assert_eq!(scheme.spelling_symbols(), nine_key::LIST_OPEN_SYMBOLS);
    assert!(scheme.spellings().is_empty());
    assert!(!scheme.choose_spelling(0).unwrap());
    let rows: Vec<(&str, usize, &str)> = scheme
        .candidates()
        .iter()
        .map(|row| (row.text.as_str(), row.start, row.key.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("你好", 0, "ㄋㄧˇ ㄏㄠˇ"),
            ("好", 1, "ㄏㄠˇ"),
            ("郝", 1, "ㄏㄠˇ")
        ]
    );
    // 列表打开时空格留给运行时选行；数字关闭列表继续拼写。
    assert_eq!(type_keys(&mut scheme, " "), [false]);
    assert_eq!(type_keys(&mut scheme, "2"), [true]);
    assert!(!scheme.list_open());
    assert_eq!(scheme.reading(), "你好2");
    // 声调字母同样关闭列表。
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    type_keys(&mut scheme, " ");
    assert!(scheme.list_open());
    assert_eq!(type_keys(&mut scheme, "c"), [true]);
    assert!(!scheme.list_open());
    assert_eq!(spellings(&scheme), ["ㄋㄧˇ", "ㄌㄧˇ", "ㄉㄧˇ"]);
}

#[test]
fn nine_key_list_selection_resolves_the_syllables_it_covers() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c ");
    let rows: Vec<(&str, &str)> = scheme
        .candidates()
        .iter()
        .map(|row| (row.text.as_str(), row.key.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("李", "ㄌㄧˇ"),
            ("你", "ㄋㄧˇ"),
            ("底", "ㄉㄧˇ"),
            ("妳", "ㄋㄧˇ"),
            ("擬", "ㄋㄧˇ")
        ]
    );
    assert!(scheme.select(1).unwrap());
    assert_eq!(scheme.converted_text(), "你");
    assert_eq!(scheme.pins[0].key, "ㄋㄧˇ");
    // 被 pin 覆盖的音节算已解析，不再是钉读音的目标，也不写 `locked`。
    assert!(scheme.spellings().is_empty());
    assert_eq!(scheme.syllables[0].locked, None);
    type_keys(&mut scheme, "39c");
    assert_eq!(scheme.converted_text(), "你好");
    assert!(scheme.spellings().is_empty());
    // 删掉 pin 结尾的音节时 pin 一起删掉，音节恢复歧义。
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    assert!(!scheme.is_composing());
    type_keys(&mut scheme, "28c ");
    assert!(scheme.select(1).unwrap());
    type_keys(&mut scheme, "39c");
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    assert_eq!(scheme.converted_text(), "你");
    assert!(scheme.spellings().is_empty());
    // 再删 39c 之后的那一步删掉的是 28c 和以它结尾的 pin。
    scheme.handle_key(ZhuyinKey::Backspace).unwrap();
    type_keys(&mut scheme, "28c");
    assert_eq!(scheme.converted_text(), "李");
    assert_eq!(spellings(&scheme), ["ㄌㄧˇ", "ㄋㄧˇ", "ㄉㄧˇ"]);
}

#[test]
fn current_spelling_lookup_does_not_allocate() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c");
    let conversion = &scheme.conversion;
    let (current, allocations) =
        crate::ime::personal_rerank::allocations::count(|| current_spelling(conversion, 0));

    assert_eq!(allocations, 0);
    assert_eq!(current, Some("ㄌㄧˇ"));
}

#[test]
fn nine_key_backspace_drops_a_digit_then_a_syllable_with_its_lock() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c39c");
    assert!(scheme.choose_spelling(1).unwrap());
    type_keys(&mut scheme, "28");
    let mut shown = vec![(scheme.reading(), scheme.spelling_symbols())];
    while scheme.is_composing() {
        assert!(scheme.handle_key(ZhuyinKey::Backspace).unwrap());
        shown.push((scheme.reading(), scheme.spelling_symbols()));
    }
    assert_eq!(
        shown,
        [
            ("李好28".to_owned(), nine_key::SYMBOLS),
            ("李好2".to_owned(), nine_key::SYMBOLS),
            ("李好".to_owned(), nine_key::SYMBOLS),
            ("李".to_owned(), nine_key::SYMBOLS),
            (String::new(), nine_key::IDLE_SYMBOLS),
        ]
    );
    // 钉住的读音随音节一起删掉。
    type_keys(&mut scheme, "28c39c");
    assert_eq!(scheme.converted_text(), "你好");
    assert_eq!(spellings(&scheme), ["ㄋㄧˇ", "ㄌㄧˇ", "ㄉㄧˇ"]);
    // 列表打开时 Backspace 只关闭列表。
    type_keys(&mut scheme, " ");
    assert!(scheme.handle_key(ZhuyinKey::Backspace).unwrap());
    assert!(!scheme.list_open());
    assert_eq!(scheme.converted_text(), "你好");
}

#[test]
fn nine_key_locks_stay_aligned_across_an_auto_shift() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, &"28c39c".repeat(10));
    assert_eq!(scheme.converted_text(), "你好".repeat(10));
    // 先确认第一个音节的读音，目标移到第三个音节，再把它钉成 ㄌㄧˇ。
    assert!(scheme.choose_spelling(0).unwrap());
    assert_eq!(scheme.spelling_target, Some(2));
    assert!(scheme.choose_spelling(1).unwrap());
    assert_eq!(scheme.spelling_target, Some(4));
    assert_eq!(
        scheme.converted_text(),
        format!("你好李好{}", "你好".repeat(8))
    );
    type_keys(&mut scheme, "28c");
    assert_eq!(scheme.take_committed(), "你好");
    assert_eq!(scheme.syllables.len(), MAX_SYLLABLES - 1);
    assert_eq!(scheme.syllables[0].allowed(), ["ㄌㄧˇ"]);
    assert_eq!(
        scheme.converted_text(),
        format!("李好{}李", "你好".repeat(8))
    );
    assert_eq!(scheme.spelling_target, Some(2));
}

#[test]
fn nine_key_mode_switches_clear_the_composition_and_reset_keeps_the_mode() {
    let (_dir, mut scheme) = nine_key_scheme();
    type_keys(&mut scheme, "28c3");
    scheme.reset();
    assert!(scheme.nine_key());
    assert!(!scheme.is_composing());
    type_keys(&mut scheme, "28c3");
    scheme.set_nine_key(false);
    assert!(!scheme.is_composing());
    assert!(!scheme.nine_key());
    // 回到大千：数字按大千键处理，没有候选读音。
    assert_eq!(scheme.spelling_symbols(), IDLE_SYMBOLS);
    type_keys(&mut scheme, "su3");
    assert_eq!(scheme.reading(), "你");
    assert!(scheme.spellings().is_empty());
    assert!(!scheme.choose_spelling(0).unwrap());
    scheme.set_nine_key(true);
    assert!(!scheme.is_composing());
    assert_eq!(scheme.spelling_symbols(), nine_key::IDLE_SYMBOLS);
}
