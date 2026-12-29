//! The port of the removed C++ bridge's `crates/engine-bridge/src/tests.rs` (tests-inventory.md §4.2) against the Rust facade, plus the two annotation tests of `engine-bridge/src/dictionary_stage/tests.rs` that exercise the host snapshot rule (fixtures written straight into the generation instead of staged), and unit tests of the bridge-local helpers.

use std::path::Path;

use rusqlite::Connection;

use super::glosses::{candidate_gloss_display, candidate_gloss_key};
use super::*;
use crate::types::{CandidateSource, SchemeType, WordItem};
use crate::{
    CommandTableEntry, DictionaryStateRecord, HelpcodeKeymap, MentionEntry, QuickPhraseEntry,
    SentenceAssociationOptions,
};

fn options(root: &Path) -> EngineOptions {
    let path = |name| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    EngineOptions {
        resources: path("resources"),
        user_data: path("user"),
        cache: path("cache"),
        dictionaries: path("dictionaries"),
        first_page_rows: crate::types::DEFAULT_FIRST_PAGE_ROWS,
        scheme: 0,
        enabled_schemes: crate::types::SchemeSet::ALL,
        shuangpin_profile: 0,
        shuangpin_custom_profile: None,
        shuangpin_preedit_uses_raw: true,
        shuangpin_preedit_separated: false,
        force_cantonese_shuangpin: false,
        cantonese_output_conversion: None,
        single_character_only: false,
        caret_edit_suffix: false,
        learning: false,
        learn_english_on_enter: true,
        next_word_prediction: false,
        autocorrect_transposition: true,
        autocorrect_neighbor: true,
        fuzzy_pinyin_rules: 0,
        wubi_mixed_pinyin: false,
        wubi_z_wildcard: false,
        wubi_reverse_code: true,
        wubi_phrase_placement: 0,
        wubi_profile: 0,
        helpcode: false,
        strict_quanpin_helpcode: false,
        component_filter_backtick: false,
        show_helpcode: true,
        shuangpin_helpcode_modes: crate::types::ShuangpinHelpcodeModes::default(),
        grid_helpcode: false,
        precise_nine_key: false,
        helpcode_schema: "ziranma".into(),
        helpcode_trigger_key: None,
        chinese_punctuation: true,
        paired_punctuation: true,
        punctuation_lock: 0,
        corner_quotes: false,
        hollow_brackets: false,
        enumeration_comma_backslash: true,
        enumeration_comma_slash: false,
        preserve_english_punctuation: crate::punctuation::PreservedEnglish::NONE,
        frequency_mode: "promote".into(),
        frequency_trigger_count: 1,
        frequency_linear_step: 1,
        mixed_candidates: true,
        mixed_english: true,
        english_minimum_prefix: 5,
        english_first_page_count: 1,
        mixed_emoji: false,
        mixed_kaomoji: false,
        mixed_symbols: false,
        mixed_japanese: false,
        multilingual_languages: Vec::new(),
        local_unicode: true,
        local_date_time: true,
        local_date_time_inline: true,
        local_date_time_menu: true,
        local_quick_phrase: true,
        local_emoji: true,
        local_kaomoji: true,
        local_super_jianpin: true,
        local_super_jianpin_slash: true,
        local_temporary_english: true,
        local_temporary_japanese: true,
        local_expression: false,
        local_command: false,
        local_mention: false,
        local_chaizi: false,
        local_symbol: true,
        local_shift_letter_entry: true,
        chaizi_traditional_output: false,
        command_table: Vec::new(),
        plugin_commands: Vec::new(),
        mention_entries: Vec::new(),
        quick_phrase_table: Vec::new(),
        quick_phrase_table_in_candidates: true,
        quick_phrase_candidates: false,
        quick_phrase_frequency: true,
        quick_phrase_first: false,
        helpcode_table: None,
        helpcode_fallback_resources: None,
        custom_helpcode_root: None,
        sentence_association: SentenceAssociationOptions {
            word_lattice: true,
            neural_keyboard: false,
            show_next_on_duplicate: false,
            ..Default::default()
        },
        rescoring_context: String::new(),
        sentence_alternatives: true,
        vietnamese_input_method: 0,
        vietnamese_tone_style: 0,
        korean_layout: 0,
        cantonese_dictionary: String::new(),
        zhuyin_dictionary: String::new(),
        stroke_dictionary: String::new(),
        japanese_dictionary: String::new(),
        wubi_dictionary: String::new(),
    }
}

fn type_text(session: &mut Session, text: &[u8]) {
    for character in text {
        session.character(*character, false).unwrap();
    }
}

const ENGLISH_SCHEMA: &str = "CREATE TABLE english_words(word TEXT,display TEXT,weight INTEGER);
    CREATE TABLE en_zh_glosses(english TEXT PRIMARY KEY,chinese_gloss TEXT);
    CREATE TABLE zh_en_glosses(chinese TEXT PRIMARY KEY,english_gloss TEXT);";

fn offline_gloss_database(path: &Path, language: &str, version: i32) {
    Connection::open(path)
        .unwrap()
        .execute_batch(&format!(
            "CREATE TABLE zh_glosses(chinese TEXT PRIMARY KEY, gloss TEXT NOT NULL, source TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
             INSERT INTO meta VALUES('target_language', '{language}');
             INSERT INTO zh_glosses VALUES('猫', 'chat, chatte; félin', 'cat; cat');
             INSERT INTO zh_glosses VALUES('天', 'jour; ciel; firmament', 'day; sky; heaven');
             PRAGMA user_version = {version};"
        ))
        .unwrap();
}

fn pronunciation_database(path: &Path, kind: &str, version: i32) {
    let database = Connection::open(path).unwrap();
    database
        .execute_batch(&format!(
            "CREATE TABLE en_phonetics(word TEXT PRIMARY KEY, phonetic TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
             INSERT INTO meta VALUES('kind', '{kind}');
             INSERT INTO en_phonetics VALUES('love', 'lʌv');
             INSERT INTO en_phonetics VALUES('sky', 'skaɪ');
             PRAGMA user_version = {version};"
        ))
        .unwrap();
}

fn reset_learned_data_under_root(component: &str) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join(component);
    std::fs::create_dir_all(&root).unwrap();
    let value = options(&root);
    let resources = Path::new(&value.resources);
    let dictionaries = Path::new(&value.dictionaries);
    Connection::open(resources.join("msime-pinyin.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
             INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100);
             CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
             CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);",
        )
        .unwrap();
    Connection::open(resources.join("msime-english.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE english_words(word TEXT,display TEXT,weight INTEGER);
             CREATE TABLE en_zh_glosses(english TEXT PRIMARY KEY,chinese_gloss TEXT);
             CREATE TABLE zh_en_glosses(chinese TEXT PRIMARY KEY,english TEXT);
             INSERT INTO english_words VALUES('word','word',100);",
        )
        .unwrap();
    std::fs::copy(
        resources.join("msime-pinyin.db"),
        dictionaries.join("msime-pinyin.db"),
    )
    .unwrap();
    std::fs::copy(
        resources.join("msime-english.db"),
        dictionaries.join("msime-english.db"),
    )
    .unwrap();
    let journal = Path::new(&value.user_data).join("msime_user.db");
    Connection::open(&journal)
        .unwrap()
        .execute_batch(
            "CREATE TABLE user_dictionary_operations(dictionary TEXT,key TEXT,value TEXT,operation TEXT,weight INTEGER,display TEXT,user_inserted INTEGER);
             CREATE TABLE personal_dictionary_receipts(request_id TEXT PRIMARY KEY,payload TEXT);
             CREATE TABLE candidate_selection_state(context_key TEXT,entry_key TEXT,value TEXT,selection_count INTEGER);
             CREATE TABLE fixed_candidate_positions(context_key TEXT,entry_key TEXT,value TEXT,position INTEGER);
             INSERT INTO user_dictionary_operations VALUES('pinyin','ni''hao','你好','upsert',1,'',1);
             INSERT INTO candidate_selection_state VALUES('ni''hao','ni''hao','你好',7);",
        )
        .unwrap();
    Connection::open(dictionaries.join("msime-pinyin.db"))
        .unwrap()
        .execute("UPDATE tbl_2_n SET weight=1", [])
        .unwrap();

    reset_learned_data(&value).unwrap();

    let weight: i64 = Connection::open(dictionaries.join("msime-pinyin.db"))
        .unwrap()
        .query_row(
            "SELECT weight FROM tbl_2_n WHERE key='ni''hao'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(weight, 100);
    let journal = Connection::open(journal).unwrap();
    let count = |table: &str| -> i64 {
        journal
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!(count("user_dictionary_operations"), 0);
    assert_eq!(count("candidate_selection_state"), 0);
}

#[test]
fn prepared_options_disable_quanpin_autocorrect_by_default() {
    let root = tempfile::tempdir().unwrap();
    let resources = root.path().join("resources");
    std::fs::create_dir_all(&resources).unwrap();
    for name in ["msime-pinyin.db", "msime-english.db"] {
        Connection::open(resources.join(name)).unwrap();
    }
    let prepared = prepare_options(
        resources.to_str().unwrap(),
        root.path().join("user").to_str().unwrap(),
        root.path().join("cache").to_str().unwrap(),
        "synthetic-defaults",
    )
    .unwrap();
    assert!(!prepared.autocorrect_transposition);
    assert!(!prepared.autocorrect_neighbor);
    assert_eq!(prepared.english_minimum_prefix, 5);
    // 日文混输是实验选项，产品默认关。
    assert!(!prepared.mixed_japanese);
    assert_eq!(
        Path::new(&prepared.dictionaries),
        root.path()
            .join("user")
            .join("dictionaries")
            .join("synthetic-defaults")
    );
    // The defaults must build a session as they stand.
    Session::new(&prepared).unwrap();
}

#[test]
fn staging_rejects_a_zero_limit_and_reports_transport_failures() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let generation = dir.path().join("generation");
    let generation = generation.to_str().unwrap();
    let error =
        stage_dictionary_state(&value, generation, "zero", 0, std::iter::empty()).unwrap_err();
    assert_eq!(error.to_string(), "Invalid snapshot record limit");
    let error = stage_dictionary_state(
        &value,
        generation,
        "broken",
        10,
        std::iter::once(Err(SnapshotReadError)),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "Snapshot record stream failed");
    assert!(!Path::new(generation).join("broken").exists());
}

#[test]
fn invalid_options_return_errors_instead_of_unwinding_into_rust() {
    let dir = tempfile::tempdir().unwrap();
    let mut value = options(dir.path());
    let message = |value: &EngineOptions| Session::new(value).err().unwrap().to_string();
    value.scheme = 255;
    assert_eq!(message(&value), "Unsupported input scheme");
    value.scheme = 0;
    value.shuangpin_profile = 255;
    assert_eq!(message(&value), "Unsupported shuangpin profile");
    value.shuangpin_profile = 0;
    value.wubi_profile = 3;
    assert_eq!(message(&value), "Unsupported wubi profile");
    value.wubi_profile = 1;
    value.frequency_mode = "sometimes".into();
    assert_eq!(message(&value), "Unsupported frequency mode");
    value.frequency_mode = "promote".into();
    value.vietnamese_input_method = 2;
    assert_eq!(message(&value), "Unsupported Vietnamese input method");
    value.vietnamese_input_method = 1;
    value.vietnamese_tone_style = 2;
    assert_eq!(message(&value), "Unsupported Vietnamese tone style");
    value.vietnamese_tone_style = 1;
    value.korean_layout = 2;
    assert_eq!(message(&value), "Unsupported Korean layout");
    value.korean_layout = 1;
    assert!(Session::new(&value).is_ok());
    value.resources = "relative".into();
    assert_eq!(message(&value), "Runtime directories must be absolute");
}

/// 小鹤的键位，zh 换到 a，ing 换到 `;`，零声母改用 o 引导。
fn custom_table() -> crate::types::ShuangpinCustomTable {
    let pairs = |entries: &[(&str, &str)]| -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(unit, key)| ((*unit).to_owned(), (*key).to_owned()))
            .collect()
    };
    crate::types::ShuangpinCustomTable {
        initials: pairs(&[("zh", "a"), ("ch", "i"), ("sh", "u")]),
        finals: pairs(&[
            ("iu", "q"),
            ("ei", "w"),
            ("e", "e"),
            ("uan", "r"),
            ("ue", "t"),
            ("ve", "t"),
            ("un", "y"),
            ("u", "u"),
            ("i", "i"),
            ("uo", "o"),
            ("o", "o"),
            ("ie", "p"),
            ("a", "a"),
            ("ong", "s"),
            ("iong", "s"),
            ("ai", "d"),
            ("en", "f"),
            ("eng", "g"),
            ("ang", "h"),
            ("an", "j"),
            ("uai", "k"),
            ("ing", ";"),
            ("uang", "l"),
            ("iang", "l"),
            ("ou", "z"),
            ("ua", "x"),
            ("ia", "x"),
            ("ao", "c"),
            ("ui", "v"),
            ("v", "v"),
            ("in", "b"),
            ("iao", "n"),
            ("ian", "m"),
        ]),
        zero_initials: pairs(&[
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
    }
}

/// 换上的本地墙钟就是日期时间模式读的那一个：评测靠它钉住行内日期时间行，同一份输入在哪天跑都打出同样的候选。
#[test]
fn a_replaced_clock_is_what_the_date_time_mode_reads() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    session.set_clock(crate::Clock {
        steady: Box::new(std::time::Instant::now),
        local: std::sync::Arc::new(|| crate::LocalDateTime {
            year: 2026,
            month: 1,
            day: 5,
            weekday: 1,
            hour: 10,
            minute: 0,
            second: 0,
        }),
    });
    assert!(session.character(b'T', true).unwrap().handled);
    type_text(&mut session, b"sj");
    let snapshot = session.snapshot().unwrap();
    assert!(
        snapshot
            .candidates
            .iter()
            .any(|candidate| candidate == "2026-01-05 10:00:00"),
        "{:?}",
        snapshot.candidates
    );
}

/// 录制器的单词条日文模型（读音 かな，词 甲），与 golden 场景 `ri_japanese_model_a` 同一份字节。
const JAPANESE_MODEL_KANA: &str = "MSJPDT1\u{0}\u{1}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}8\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}L\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}N\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\t\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{6}\u{0}\u{6}\u{0}\u{0}\u{0}\u{3}\u{0}\u{0}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{0}\u{0}かな甲";

fn japanese_candidates(value: &EngineOptions) -> Vec<String> {
    let mut session = Session::new(value).unwrap();
    type_text(&mut session, b"kana");
    session.snapshot().unwrap().candidates
}

fn english_word_count(value: &EngineOptions, word: &str) -> i64 {
    let database = Path::new(&value.dictionaries).join("msime-english.db");
    if !database.exists() {
        return 0;
    }
    let database = Connection::open(database).unwrap();
    let tables: i64 = database
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='english_words'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    if tables == 0 {
        return 0;
    }
    database
        .query_row(
            "SELECT COUNT(*) FROM english_words WHERE word=?1",
            [word],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn host_argument_checks_use_the_bridge_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&options(dir.path())).unwrap();
    let message = |error: crate::EngineError| error.to_string();
    assert_eq!(
        message(session.character(200, false).unwrap_err()),
        "Engine character must be ASCII"
    );
    assert_eq!(
        message(session.punctuation(128).unwrap_err()),
        "Engine punctuation must be ASCII"
    );
    assert_eq!(
        message(
            session
                .balance_paired_punctuation_after_auto_close(0xE3)
                .unwrap_err()
        ),
        "Paired punctuation opening must be ASCII"
    );
    for position in [0, 6] {
        assert_eq!(
            message(session.fix_candidate_position(0, position).unwrap_err()),
            "Invalid candidate position"
        );
    }
    assert_eq!(
        message(session.set_punctuation_lock(3).unwrap_err()),
        "Invalid punctuation lock"
    );
    session.set_punctuation_lock(2).unwrap();
}

#[test]
fn translation_sidecar_prefers_the_user_file_and_is_removed_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let target = Path::new(&value.dictionaries).join("custom_translations.txt");
    let user = Path::new(&value.user_data).join("custom_translations.txt");
    let resource = Path::new(&value.resources).join("custom_translations.txt");
    std::fs::write(&resource, "天\tpackaged\n").unwrap();
    super::options::prepare_translation_sidecar(&value).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "天\tpackaged\n");
    std::fs::write(&user, "天\tmine\n").unwrap();
    super::options::prepare_translation_sidecar(&value).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "天\tmine\n");
    std::fs::remove_file(&user).unwrap();
    std::fs::remove_file(&resource).unwrap();
    Session::new(&value).unwrap();
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn translation_sidecar_publication_keeps_open_readers_on_complete_old_content() {
    use std::io::Read;

    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let target = Path::new(&value.dictionaries).join("custom_translations.txt");
    let resource = Path::new(&value.resources).join("custom_translations.txt");
    let user = Path::new(&value.user_data).join("custom_translations.txt");
    std::fs::write(&resource, b"fixture\told\n").unwrap();
    super::options::prepare_translation_sidecar(&value).unwrap();
    let mut previous = std::fs::File::open(&target).unwrap();

    std::fs::write(&user, b"fixture\tnew\n").unwrap();
    super::options::prepare_translation_sidecar(&value).unwrap();

    let mut old_contents = String::new();
    previous.read_to_string(&mut old_contents).unwrap();
    assert_eq!(old_contents, "fixture\told\n");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "fixture\tnew\n");
}

#[test]
fn translation_sidecar_copy_rejects_an_oversized_source() {
    let dir = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let resource = Path::new(&value.resources).join("custom_translations.txt");
    std::fs::File::create(&resource)
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();

    assert_eq!(
        super::options::prepare_translation_sidecar(&value)
            .unwrap_err()
            .to_string(),
        "Unable to prepare custom translation sidecar"
    );
    assert!(!Path::new(&value.dictionaries)
        .join("custom_translations.txt")
        .exists());
}

#[cfg(unix)]
#[test]
fn translation_sidecar_copy_rejects_a_symlinked_user_file() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let target = Path::new(&value.dictionaries).join("custom_translations.txt");
    let user = Path::new(&value.user_data).join("custom_translations.txt");
    let resource = Path::new(&value.resources).join("custom_translations.txt");
    std::fs::write(&resource, "天\tpackaged\n").unwrap();
    std::fs::write(
        outside.path().join("custom_translations.txt"),
        "天\texternal\n",
    )
    .unwrap();
    symlink(outside.path().join("custom_translations.txt"), &user).unwrap();

    super::options::prepare_translation_sidecar(&value).unwrap();
    assert_eq!(std::fs::read_to_string(target).unwrap(), "天\tpackaged\n");
}

#[cfg(unix)]
#[test]
fn translation_sidecar_copy_rejects_a_symlinked_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let target = Path::new(&value.dictionaries).join("custom_translations.txt");
    let user = Path::new(&value.user_data).join("custom_translations.txt");
    let external = outside.path().join("target.txt");
    std::fs::write(&user, "天\tuser\n").unwrap();
    std::fs::write(&external, "keep\n").unwrap();
    symlink(&external, &target).unwrap();

    assert_eq!(
        super::options::prepare_translation_sidecar(&value)
            .unwrap_err()
            .to_string(),
        "Unable to prepare custom translation sidecar"
    );
    assert_eq!(std::fs::read_to_string(external).unwrap(), "keep\n");
}

#[cfg(unix)]
#[test]
fn translation_sidecar_writer_does_not_follow_a_replaced_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = dir.path().join("custom_translations.txt");
    let external = outside.path().join("target.txt");
    std::fs::write(&external, "keep\n").unwrap();
    symlink(&external, &target).unwrap();

    assert!(super::options::write_private_file_no_follow(&target, b"overwrite\n").is_err());
    assert_eq!(std::fs::read_to_string(external).unwrap(), "keep\n");
}

#[cfg(any(unix, windows))]
#[test]
fn translation_sidecar_writer_rejects_a_hard_linked_target() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = dir.path().join("custom_translations.txt");
    let external = outside.path().join("target.txt");
    std::fs::write(&external, "keep\n").unwrap();
    std::fs::hard_link(&external, &target).unwrap();

    assert!(super::options::write_private_file_no_follow(&target, b"overwrite\n").is_err());
    assert_eq!(std::fs::read_to_string(external).unwrap(), "keep\n");
}

#[cfg(unix)]
#[test]
fn translation_sidecar_copy_rejects_a_symlinked_target_parent() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let value = options(dir.path());
    let dictionaries = Path::new(&value.dictionaries).to_path_buf();
    std::fs::remove_dir(&dictionaries).unwrap();
    symlink(outside.path(), &dictionaries).unwrap();
    std::fs::write(
        Path::new(&value.resources).join("custom_translations.txt"),
        "天\tpackaged\n",
    )
    .unwrap();

    assert_eq!(
        super::options::prepare_translation_sidecar(&value)
            .unwrap_err()
            .to_string(),
        "Unable to prepare custom translation sidecar"
    );
    assert!(!outside.path().join("custom_translations.txt").exists());
}

#[test]
fn emoji_catalog_wrappers_page_through_others_db() {
    let dir = tempfile::tempdir().unwrap();
    let resources = dir.path().to_str().unwrap();
    Connection::open(dir.path().join("msime-others.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE emoji(emoji TEXT, category TEXT, keywords TEXT, pinyin TEXT, sort_order INTEGER);
             INSERT INTO emoji VALUES('😀','smileys','grin','xiao',1),('😀','smileys','grin','xiao',2),('🐱','animals','cat','mao',3);
             CREATE TABLE kaomoji_catalog(kaomoji TEXT, keywords TEXT, sort_order INTEGER);
             INSERT INTO kaomoji_catalog VALUES('(^_^)','smile',1);
             CREATE TABLE symbol_catalog(symbol TEXT, category TEXT, parent_category TEXT, keywords TEXT, sort_order INTEGER);
             INSERT INTO symbol_catalog VALUES('→','arrows','math','right',1);",
        )
        .unwrap();
    let page = emoji_catalog_filtered_page(resources, "", "", "", 0, 10, "").unwrap();
    assert_eq!(
        page.iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>(),
        ["😀", "🐱"]
    );
    let slice = emoji_catalog_slice(resources, "", "", "", 0, 2, "").unwrap();
    assert_eq!(slice.items.len(), 2);
    assert_eq!(slice.next_offset, 2);
    assert!(!slice.complete);
    assert_eq!(
        emoji_catalog_slice(resources, "", "", "", 0, 0, "")
            .unwrap_err()
            .to_string(),
        "Invalid emoji catalog page"
    );
    assert_eq!(
        emoji_catalog_groups(resources, "").unwrap(),
        ["smileys", "animals"]
    );
    assert_eq!(emoji_catalog_groups(resources, "kaomoji").unwrap(), ["All"]);
    let groups = emoji_symbol_groups(resources).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        (groups[0].parent.as_str(), groups[0].title.as_str()),
        ("math", "arrows")
    );
    let missing = tempfile::tempdir().unwrap();
    assert_eq!(
        emoji_symbol_groups(missing.path().to_str().unwrap())
            .unwrap_err()
            .to_string(),
        "Emoji catalog unavailable"
    );
}

/// ni'hao 你好 100 / 拟好 80 plus the english schema v3 (`dictionary_stage/tests.rs:6-30`), written into the resources and the generation alike instead of staged.
pub(super) fn helpcode_fixture(root: &Path, extra_sql: &str, helpcodes: &str) -> EngineOptions {
    let mut options = options(root);
    for directory in [&options.resources, &options.dictionaries] {
        let directory = Path::new(directory);
        Connection::open(directory.join("msime-pinyin.db"))
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
                 INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100),('ni''hao','nh','拟好',80);
                 CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
                 CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);
                 CREATE INDEX idx_quick_parases_key_weight ON quick_parases(key,weight DESC);
                 {extra_sql}"
            ))
            .unwrap();
        crate::ensure_english_schema(&directory.join("msime-english.db")).unwrap();
    }
    let directory = Path::new(&options.resources).join("helpcodes");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("zrm_helpcode_big_unique.txt"), helpcodes).unwrap();
    options.helpcode = true;
    options
}

pub(super) fn generated_mode_options(root: &Path) -> EngineOptions {
    let mut value = options(root);
    value.local_expression = true;
    value.local_command = true;
    value.local_mention = true;
    value.command_table = vec![CommandTableEntry {
        trigger: "hi".into(),
        title: "问候".into(),
        template: "你好".into(),
    }];
    value.mention_entries = vec![MentionEntry {
        phone: String::new(),
        text: "Alice".into(),
        key: String::new(),
    }];
    value.quick_phrase_table = vec![QuickPhraseEntry {
        key: "dh".into(),
        text: "电话".into(),
        position: None,
    }];
    value
}

#[test]
fn generated_local_modes_map_through_the_options() {
    let dir = tempfile::tempdir().unwrap();
    let resources = dir.path().join("resources");
    std::fs::create_dir_all(&resources).unwrap();
    for name in ["msime-pinyin.db", "msime-english.db"] {
        Connection::open(resources.join(name)).unwrap();
    }
    let defaults = prepare_options(
        resources.to_str().unwrap(),
        dir.path().join("user").to_str().unwrap(),
        dir.path().join("cache").to_str().unwrap(),
        "generated-modes",
    )
    .unwrap();
    assert!(!defaults.local_expression && !defaults.local_command && !defaults.local_mention);
    assert!(defaults.command_table.is_empty() && defaults.mention_entries.is_empty());
    assert!(defaults.quick_phrase_table.is_empty());
    let value = generated_mode_options(dir.path());
    let mapped = super::options::session_options(&value).unwrap();
    assert!(
        mapped.local_modes.expression && mapped.local_modes.command && mapped.local_modes.mention
    );
    assert_eq!(mapped.command_table, value.command_table);
    assert_eq!(mapped.mention_entries, value.mention_entries);
    assert_eq!(mapped.quick_phrase_table, value.quick_phrase_table);
    let off = super::options::session_options(&options(dir.path())).unwrap();
    assert!(!off.local_modes.expression && !off.local_modes.command && !off.local_modes.mention);
}

#[test]
fn generated_local_modes_publish_their_spelling_symbols_and_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(&generated_mode_options(dir.path())).unwrap();
    assert_eq!(session.snapshot().unwrap().spelling_symbols, "/@");
    assert!(session.character(b'V', true).unwrap().handled);
    type_text(&mut session, b"2*3");
    let view = session.snapshot().unwrap();
    assert_eq!(view.local_mode, "expression");
    assert_eq!(view.spelling_symbols, "0123456789+-*/.()%^");
    assert_eq!(view.candidates[0], "6");
    assert!(!session.online_query().unwrap().available);
    session.command(Command::Cancel).unwrap();

    assert!(session.character(b'/', false).unwrap().handled);
    type_text(&mut session, b"h");
    let view = session.snapshot().unwrap();
    assert_eq!(view.local_mode, "command");
    assert_eq!(view.candidates, ["你好"]);
    assert_eq!(view.candidate_codes, ["hi"]);
    assert_eq!(view.candidate_annotations, ["问候"]);
    session.command(Command::Cancel).unwrap();

    assert!(session.character(b'@', false).unwrap().handled);
    type_text(&mut session, b"al");
    assert_eq!(session.snapshot().unwrap().candidates, ["Alice"]);
    session
        .set_mention_entries(&[MentionEntry {
            phone: String::new(),
            text: "Alan".into(),
            key: String::new(),
        }])
        .unwrap();
    assert_eq!(session.snapshot().unwrap().candidates, ["Alan"]);
    session.command(Command::Cancel).unwrap();
    session
        .set_command_table(&[CommandTableEntry {
            trigger: "yo".into(),
            title: "招呼".into(),
            template: "哟".into(),
        }])
        .unwrap();
    session.character(b'/', false).unwrap();
    type_text(&mut session, b"y");
    // 内置的农历命令 `yinli` 也以 y 开头，排在指令表之后；它的文字随真实时钟变，只核对触发词。
    let view = session.snapshot().unwrap();
    assert_eq!(view.candidates[0], "哟");
    assert_eq!(view.candidate_codes, ["yo", "yinli"]);
}

#[test]
fn only_generated_modes_are_left_out_of_typing_statistics() {
    for mode in ["expression", "command", "mention"] {
        assert!(!local_mode_counts_as_typing(mode), "{mode}");
    }
    // 拆字上屏的字是用户挑出来的，和 E、J 一样计入打字统计。
    for mode in [
        "none",
        "unicode",
        "date_time",
        "temporary_english",
        "chaizi",
        "unknown",
        "",
    ] {
        assert!(local_mode_counts_as_typing(mode), "{mode}");
    }
}

/// `z` 临时拼音反查的码表：全拼有词组和单字，五笔 86 与 98 各有编码。
const PINYIN_LOOKUP_SQL: &str = "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
     INSERT INTO tbl_1_n VALUES('ni','n','你',100);
     CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);
     INSERT INTO tbl_1_h VALUES('hao','h','好',100);
     INSERT INTO wubi86 VALUES('wqvb','你好',300),('wq','你',200),('wqiy','你',100),('vbg','好',100);
     CREATE TABLE wubi98(key TEXT,value TEXT,weight INTEGER);
     INSERT INTO wubi98 VALUES('abcd','你好',300);";

fn pinyin_lookup_options(root: &Path) -> EngineOptions {
    let mut options = helpcode_fixture(root, PINYIN_LOOKUP_SQL, "");
    options.scheme = SchemeType::Wubi as u8;
    options.wubi_mixed_pinyin = false;
    options.show_helpcode = false;
    options
}

fn annotation_of(view: &EngineSnapshot, word: &str) -> String {
    let index = view
        .candidates
        .iter()
        .position(|candidate| candidate == word)
        .unwrap_or_else(|| panic!("{word} missing from {:?}", view.candidates));
    view.candidate_annotations[index].clone()
}

fn multilingual_fixture(root: &Path) -> EngineOptions {
    let mut value = helpcode_fixture(root, "", "");
    value.helpcode = false;
    value.mixed_english = false;
    value.multilingual_languages = vec![
        crate::multilingual::Language::Chinese,
        crate::multilingual::Language::English,
        crate::multilingual::Language::Japanese,
    ];
    Connection::open(Path::new(&value.dictionaries).join("msime-english.db"))
        .unwrap()
        .execute_batch("INSERT INTO english_words VALUES('hello','hello',100);")
        .unwrap();
    std::fs::write(
        Path::new(&value.resources).join("msime-japanese.dat"),
        crate::japanese::decoder::test_model::bytes(
            &[("おはよう", "おはよう", 0, 0, 500)],
            1,
            &[0],
        ),
    )
    .unwrap();
    value
}

#[test]
fn host_multilingual_options_map_the_selected_languages() {
    let root = tempfile::tempdir().unwrap();
    let value = multilingual_fixture(root.path());
    assert_eq!(
        options::session_options(&value)
            .unwrap()
            .multilingual_languages,
        value.multilingual_languages
    );
}
mod delivery;
mod dictionary;
mod schemes;
