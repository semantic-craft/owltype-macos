use super::*;
use crate::user_dictionary::replay::tests::{sql, weight};
use rusqlite::Connection;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

fn paths(root: &Path) -> RuntimePaths {
    let path = |name: &str| {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    };
    RuntimePaths {
        resources: path("resources"),
        user_data: path("user"),
        cache: path("cache"),
        dictionaries: path("dictionaries"),
    }
}

// dictionary_revision.rs `framing_is_length_prefixed_and_big_endian`.
#[test]
fn framing_is_length_prefixed_and_big_endian() {
    let mut actual = Revision::new();
    actual.text("synthetic");
    actual.integer(258);
    let mut expected = Sha256::new();
    let domain = b"msime-local-dictionary-state-v1";
    expected.update((domain.len() as u64).to_be_bytes());
    expected.update(domain);
    expected.update(9_u64.to_be_bytes());
    expected.update(b"synthetic");
    expected.update([0, 0, 0, 0, 0, 0, 1, 2]);
    assert_eq!(actual.finish(), hex::encode(expected.finalize()));
}

#[test]
fn text_boundaries_cannot_collide() {
    let mut first = Revision::new();
    first.text("ab");
    first.text("c");
    let mut second = Revision::new();
    second.text("a");
    second.text("bc");
    assert_ne!(first.finish(), second.finish());
}

// dictionary_revision.rs `real_journal_covers_every_record_and_field_without_mutation`, on the legacy journal shape the bridge tests use.
#[test]
fn real_journal_covers_every_record_and_field_without_mutation() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let journal = paths.user(assets::USER_JOURNAL);
    sql(
        &journal,
        "CREATE TABLE user_dictionary_operations (
            dictionary TEXT, key TEXT, value TEXT, weight INTEGER,
            display TEXT, operation TEXT, user_inserted INTEGER);
         CREATE TABLE fixed_candidate_positions (
            context_key TEXT, entry_key TEXT, value TEXT, position INTEGER);
         CREATE TABLE candidate_selection_state (
            context_key TEXT, entry_key TEXT, value TEXT, selection_count INTEGER);
         INSERT INTO user_dictionary_operations VALUES
            ('wubi', 'synthetic-key', '测试', 258, 'fixture', 'upsert', 1),
            ('quick', 'synthetic-key', '测试', 258, 'fixture', 'upsert', 1),
            ('pinyin', 'synthetic-key', '测试', 258, 'fixture', 'upsert', 1),
            ('english', 'synthetic-key', '测试', -2, 'fixture', 'delete', 0);
         INSERT INTO fixed_candidate_positions VALUES ('ctx', 'key', '测试', 3);
         INSERT INTO candidate_selection_state VALUES ('ctx', 'key', '测试', 7);",
    );
    let mut expected = Revision::new();
    for kind in ["english", "pinyin", "quick", "wubi"] {
        expected.text("entry");
        expected.text(kind);
        expected.text("synthetic-key");
        expected.text("测试");
        expected.integer(if kind == "english" {
            (-2_i64) as u64
        } else {
            258
        });
        expected.text("fixture");
        expected.integer(u64::from(kind == "english"));
        expected.integer(u64::from(kind != "english"));
    }
    for (kind, number) in [("position", 3), ("selection", 7)] {
        expected.text(kind);
        expected.text("ctx");
        expected.text("key");
        expected.text("测试");
        expected.integer(number);
    }
    let original = fs::read(&journal).unwrap();
    let revision = dictionary_state_revision(&paths).unwrap();
    assert_eq!(revision, expected.finish());
    assert_eq!(fs::read(&journal).unwrap(), original);
    for update in [
        "UPDATE user_dictionary_operations SET dictionary='quick' WHERE dictionary='english'",
        "UPDATE user_dictionary_operations SET key='changed'",
        "UPDATE user_dictionary_operations SET value='changed'",
        "UPDATE user_dictionary_operations SET weight=259",
        "UPDATE user_dictionary_operations SET display='changed'",
        "UPDATE user_dictionary_operations SET operation='delete'",
        "UPDATE user_dictionary_operations SET user_inserted=0",
        "UPDATE fixed_candidate_positions SET context_key='changed'",
        "UPDATE fixed_candidate_positions SET entry_key='changed'",
        "UPDATE fixed_candidate_positions SET value='changed'",
        "UPDATE fixed_candidate_positions SET position=4",
        "UPDATE candidate_selection_state SET context_key='changed'",
        "UPDATE candidate_selection_state SET entry_key='changed'",
        "UPDATE candidate_selection_state SET value='changed'",
        "UPDATE candidate_selection_state SET selection_count=8",
    ] {
        sql(&journal, update);
        assert_ne!(
            dictionary_state_revision(&paths).unwrap(),
            revision,
            "{update}"
        );
        fs::write(&journal, &original).unwrap();
        assert_eq!(dictionary_state_revision(&paths).unwrap(), revision);
    }
}

/// 缓存版修订号：日志没动时直接给上次的结果、不再读日志；主文件或 `-wal` 一有写入就重新计算；刚写过的日志不记缓存。`later` 当作已经过了 [`REVISION_SETTLE`]。
#[test]
fn the_cached_revision_is_reused_only_while_the_journal_is_untouched() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let journal = paths.user(assets::USER_JOURNAL);
    let later = || {
        let stamp = JournalStamp::read(&journal).unwrap();
        let last = stamp
            .0
            .iter()
            .flatten()
            .filter_map(FileStamp::last_change)
            .max();
        last.unwrap_or(SystemTime::UNIX_EPOCH) + REVISION_SETTLE * 30
    };
    let cached = |paths: &RuntimePaths| state_revision(paths, true, later).unwrap();
    let entry = |journal: &Path| {
        revision_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(journal)
            .cloned()
    };

    let empty = dictionary_state_revision(&paths).unwrap();
    assert_eq!(cached(&paths), empty);
    assert_eq!(
        entry(&journal).map(|(_, revision)| revision),
        Some(empty.clone())
    );

    sql(
        &journal,
        "CREATE TABLE user_dictionary_operations (
            dictionary TEXT, key TEXT, value TEXT, weight INTEGER,
            display TEXT, operation TEXT, user_inserted INTEGER);
         CREATE TABLE fixed_candidate_positions (
            context_key TEXT, entry_key TEXT, value TEXT, position INTEGER);
         CREATE TABLE candidate_selection_state (
            context_key TEXT, entry_key TEXT, value TEXT, selection_count INTEGER);
         INSERT INTO user_dictionary_operations VALUES
            ('pinyin', 'synthetic-key', '测试', 1, '', 'upsert', 1);",
    );
    let first = dictionary_state_revision(&paths).unwrap();
    assert_ne!(first, empty);
    // 刚写过的日志：照常算出新结果，但不记缓存。
    assert_eq!(cached_dictionary_state_revision(&paths).unwrap(), first);
    let stamp = JournalStamp::read(&journal).unwrap();
    assert!(entry(&journal).is_none_or(|(cached, _)| cached != stamp));

    assert_eq!(cached(&paths), first);
    // 命中时不读日志：把记下的结果换掉，缓存版原样给回来。
    revision_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&journal)
        .unwrap()
        .1 = "synthetic".to_owned();
    assert_eq!(cached(&paths), "synthetic");
    // 不走缓存的版本照常读日志，并把记下的结果改回来。
    assert_eq!(state_revision(&paths, false, later).unwrap(), first);
    assert_eq!(cached(&paths), first);

    // 回滚日志模式的提交改主文件：一行带溢出页的记录让它变长。
    let long = "x".repeat(4_000);
    sql(
        &journal,
        &format!(
            "INSERT INTO user_dictionary_operations VALUES
                ('pinyin', 'long', '{long}', 1, '{long}', 'upsert', 1);"
        ),
    );
    let second = cached(&paths);
    assert_ne!(second, first);
    assert_eq!(second, dictionary_state_revision(&paths).unwrap());

    // WAL 模式的提交只追加到 `-wal`，主文件不动。
    let writer = Connection::open(&journal).unwrap();
    writer
        .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .unwrap();
    assert_eq!(cached(&paths), second);
    writer
        .execute_batch("UPDATE user_dictionary_operations SET weight=7 WHERE key='long'")
        .unwrap();
    let mut wal = journal.as_os_str().to_owned();
    wal.push("-wal");
    assert!(fs::metadata(&wal).unwrap().len() > 0);
    let third = cached(&paths);
    assert_ne!(third, second);
    assert_eq!(third, dictionary_state_revision(&paths).unwrap());
}

// engine-bridge tests.rs `dictionary_revision_uses_real_journal_and_rejects_corruption`.
#[test]
fn a_missing_journal_is_not_created_and_a_corrupt_one_is_not_rewritten() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let before = dictionary_state_revision(&paths).unwrap();
    assert_eq!(before.len(), 64);
    assert_eq!(before, dictionary_state_revision(&paths).unwrap());
    let journal = paths.user(assets::USER_JOURNAL);
    assert!(!journal.exists());
    fs::write(&journal, b"synthetic invalid database").unwrap();
    let error = dictionary_state_revision(&paths).unwrap_err();
    assert_eq!(error.to_string(), diagnostics::INVALID_DICTIONARY_STATE);
    assert_eq!(fs::read(&journal).unwrap(), b"synthetic invalid database");
}

#[test]
fn unknown_kinds_text_that_is_not_utf8_and_a_stopped_export_are_invalid() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let journal = paths.user(assets::USER_JOURNAL);
    sql(
        &journal,
        "CREATE TABLE user_dictionary_operations(dictionary TEXT,key TEXT,value TEXT,weight INTEGER,display TEXT,operation TEXT,user_inserted INTEGER);
         CREATE TABLE fixed_candidate_positions(context_key TEXT,entry_key TEXT,value TEXT,position INTEGER);
         CREATE TABLE candidate_selection_state(context_key TEXT,entry_key TEXT,value TEXT,selection_count INTEGER);
         INSERT INTO user_dictionary_operations VALUES('pinyin','ni','你',1,'','upsert',1);",
    );
    let mut seen = 0;
    let stopped = stream_dictionary_state(&paths, &mut |_| {
        seen += 1;
        false
    });
    assert_eq!(
        stopped.unwrap_err().to_string(),
        diagnostics::INVALID_DICTIONARY_STATE
    );
    assert_eq!(seen, 1);
    for corruption in [
        "INSERT INTO user_dictionary_operations VALUES('japanese','ni','你',1,'','upsert',1)",
        "INSERT INTO user_dictionary_operations VALUES('wubi','ni',CAST(x'ff' AS TEXT),1,'','upsert',1)",
        "INSERT INTO user_dictionary_operations VALUES('wubi','ni',NULL,1,'','upsert',1)",
    ] {
        let original = fs::read(&journal).unwrap();
        sql(&journal, corruption);
        let error = dictionary_state_revision(&paths).unwrap_err();
        assert_eq!(error.to_string(), diagnostics::INVALID_DICTIONARY_STATE, "{corruption}");
        fs::write(&journal, &original).unwrap();
    }
    assert!(dictionary_state_revision(&paths).is_ok());
}

#[test]
fn oversized_state_text_is_rejected_before_export() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let journal = paths.user(assets::USER_JOURNAL);
    sql(
        &journal,
        "CREATE TABLE user_dictionary_operations(dictionary TEXT,key TEXT,value TEXT,weight INTEGER,display TEXT,operation TEXT,user_inserted INTEGER);
         CREATE TABLE fixed_candidate_positions(context_key TEXT,entry_key TEXT,value TEXT,position INTEGER);
         CREATE TABLE candidate_selection_state(context_key TEXT,entry_key TEXT,value TEXT,selection_count INTEGER);",
    );
    let huge = "x".repeat(MAX_KEY_BYTES + 1);
    Connection::open(&journal)
        .unwrap()
        .execute(
            "INSERT INTO user_dictionary_operations VALUES('pinyin',?1,'你',1,'','upsert',1)",
            [&huge],
        )
        .unwrap();

    assert!(dictionary_state_revision(&paths).is_err());
}

fn resources(root: &Path) -> PathBuf {
    let resources = root.join("resources");
    fs::create_dir_all(&resources).unwrap();
    // Synthetic resource schema of the pinned test_dictionary_state.cpp.
    sql(
        &resources.join(assets::MAIN_DICTIONARY),
        "CREATE TABLE tbl_2_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);
         INSERT INTO tbl_2_n VALUES('ni''hao','nh','你好',100),('ni''hao','nh','拟好',80);
         CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);
         CREATE TABLE quick_parases(key TEXT,value TEXT,weight INTEGER);
         CREATE INDEX idx_quick_parases_key_weight ON quick_parases(key,weight DESC);",
    );
    sql(
        &resources.join(assets::ENGLISH_DICTIONARY),
        "CREATE TABLE english_words(word TEXT COLLATE BINARY NOT NULL,display TEXT NOT NULL,
         weight INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(word,display)) WITHOUT ROWID;
         CREATE TABLE en_zh_glosses(english TEXT COLLATE BINARY PRIMARY KEY,chinese_gloss TEXT NOT NULL) WITHOUT ROWID;
         CREATE TABLE zh_en_glosses(chinese TEXT COLLATE BINARY PRIMARY KEY,english_gloss TEXT NOT NULL) WITHOUT ROWID;
         PRAGMA user_version=3;",
    );
    resources
}

fn entry(
    kind: PersonalDictionaryKind,
    key: &str,
    value: &str,
    weight: i64,
    display: &str,
    deleted: bool,
    user_inserted: bool,
) -> DictionaryStateRecord {
    DictionaryStateRecord::Entry {
        kind,
        key: key.into(),
        value: value.into(),
        weight,
        display: display.into(),
        deleted,
        user_inserted,
    }
}

/// engine-bridge dictionary_stage/tests.rs `records()`.
fn records() -> Vec<DictionaryStateRecord> {
    use PersonalDictionaryKind::*;
    vec![
        entry(Pinyin, "ni'hao", "你好", 0, "", true, true),
        entry(Pinyin, "ni'hao", "拟好", 200, "", false, false),
        entry(Pinyin, "ni'hao", "拟蒿", 150, "", false, true),
        entry(Wubi, "fixture", "合成五笔", 100, "", false, true),
        entry(QuickPhrase, "fixture", "合成短语", 100, "", false, true),
        entry(
            English,
            "cloudfixture",
            "Cloudfixture",
            100,
            "Cloudfixture",
            false,
            true,
        ),
        DictionaryStateRecord::Position {
            context: "ni'hao".into(),
            key: "ni'hao".into(),
            value: "拟蒿".into(),
            position: 1,
        },
        DictionaryStateRecord::Selection {
            context: "ni'hao".into(),
            key: "ni'hao".into(),
            value: "拟好".into(),
            count: 7,
        },
    ]
}

fn stage(
    resources: &Path,
    generation: &Path,
    records: Vec<DictionaryStateRecord>,
) -> Result<RuntimePaths> {
    stage_dictionary_state(
        resources,
        generation,
        "fixture",
        &mut records.into_iter().map(Ok),
        100,
    )
}

fn streamed(paths: &RuntimePaths) -> Vec<DictionaryStateRecord> {
    let mut records = Vec::new();
    stream_dictionary_state(paths, &mut |record| {
        records.push(record.clone());
        true
    })
    .unwrap();
    records
}

// dictionary_stage/tests.rs `complete_state_rebuild_changes_real_engine_candidates_without_touching_source`: the rebuilt tables row by row; `a_session_on_a_staged_generation_offers_its_candidates` checks what a session makes of them.
#[test]
fn a_complete_state_rebuild_replays_into_fresh_dictionaries_without_touching_resources() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let original = fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap();
    let restored = stage(&resources, &root.path().join("restored"), records()).unwrap();
    assert_eq!(restored.resources, resources);
    assert_eq!(restored.user_data, root.path().join("restored/user"));
    assert_eq!(restored.cache, root.path().join("restored/cache"));
    assert_eq!(
        restored.dictionaries,
        root.path().join("restored/user/dictionaries/fixture")
    );
    let journal = restored.user(assets::USER_JOURNAL);
    assert_eq!(
        weight(&journal, "SELECT count(*) FROM user_dictionary_operations"),
        Some(6)
    );
    let deletion: (String, i64) = Connection::open(&journal)
        .unwrap()
        .query_row(
            "SELECT operation,user_inserted FROM user_dictionary_operations WHERE value='你好'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(deletion, ("delete".into(), 1));
    assert_eq!(
        weight(
            &journal,
            "SELECT selection_count FROM candidate_selection_state"
        ),
        Some(7)
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT position FROM fixed_candidate_positions WHERE value='拟蒿'"
        ),
        Some(1)
    );
    let main = restored.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(&main, "SELECT count(*) FROM tbl_2_n WHERE value='你好'"),
        Some(0)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM tbl_2_n WHERE value='拟好'"),
        Some(200)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM tbl_2_n WHERE value='拟蒿'"),
        Some(150)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM wubi86 WHERE value='合成五笔'"),
        Some(100)
    );
    assert_eq!(
        weight(
            &main,
            "SELECT weight FROM quick_parases WHERE value='合成短语'"
        ),
        Some(100)
    );
    assert_eq!(
        weight(
            &restored.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='cloudfixture' AND display='Cloudfixture'"
        ),
        Some(100)
    );
    assert_eq!(
        fs::read(resources.join(assets::MAIN_DICTIONARY)).unwrap(),
        original
    );

    // Export and restage round-trip every record, ownership of tombstones included (test_dictionary_state.cpp:86-128).
    let exported = streamed(&restored);
    assert_eq!(exported.len(), records().len());
    let second = stage(&resources, &root.path().join("second"), exported.clone()).unwrap();
    assert_eq!(streamed(&second), exported);
    assert_eq!(
        dictionary_state_revision(&second).unwrap(),
        dictionary_state_revision(&restored).unwrap()
    );

    // An empty replacement starts from the immutable resources, never the restored overlay.
    let empty = stage(&resources, &root.path().join("empty"), vec![]).unwrap();
    assert_eq!(
        weight(
            &empty.dictionary(assets::MAIN_DICTIONARY),
            "SELECT weight FROM tbl_2_n WHERE value='你好'"
        ),
        Some(100)
    );
    assert!(streamed(&empty).is_empty());
}

/// test_dictionary_state.cpp:129-147: a session opened on the staged generation reads its dictionaries and journal, so the fixed 拟蒿 leads and the deleted 你好 is gone; an empty stage offers the resource rows again.
#[test]
fn a_session_on_a_staged_generation_offers_its_candidates() {
    use crate::session::{Session, SessionOptions};
    let words = |paths: RuntimePaths| {
        let mut options = SessionOptions::new(paths);
        options.learning = false;
        let mut session = Session::new(options).unwrap();
        for letter in "nihao".bytes() {
            session.character(letter, false);
        }
        session
            .snapshot()
            .candidates
            .into_iter()
            .map(|item| item.word.into_string())
            .collect::<Vec<_>>()
    };
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let restored = words(stage(&resources, &root.path().join("restored"), records()).unwrap());
    assert_eq!(
        restored.first().map(String::as_str),
        Some("拟蒿"),
        "{restored:?}"
    );
    assert!(!restored.iter().any(|word| word == "你好"), "{restored:?}");
    let empty = words(stage(&resources, &root.path().join("empty"), vec![]).unwrap());
    assert_eq!(empty.first().map(String::as_str), Some("你好"), "{empty:?}");
}

#[test]
fn an_export_is_one_consistent_read_despite_a_concurrent_writer() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let first = stage(&resources, &root.path().join("first"), records()).unwrap();
    let journal = first.user(assets::USER_JOURNAL);
    Connection::open(&journal)
        .unwrap()
        .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .unwrap();
    let mut wrote = false;
    let mut count = 0;
    stream_dictionary_state(&first, &mut |_| {
        count += 1;
        if !wrote {
            wrote = true;
            sql(
                &journal,
                "INSERT INTO fixed_candidate_positions VALUES('ni''hao','ni''hao','拟好',2)",
            );
        }
        true
    })
    .unwrap();
    assert_eq!(count, records().len());
    assert_eq!(streamed(&first).len(), records().len() + 1);
}

// dictionary_stage/tests.rs `rejected_records_and_transport_failures_remove_only_new_generation` and test_dictionary_state.cpp:148-208.
#[test]
fn rejected_records_and_transport_failures_remove_only_the_new_generation() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let target = root.path().join("rejected");
    let mut duplicate = records();
    duplicate.push(duplicate[0].clone());
    let mut conflicting_slot = records();
    conflicting_slot.push(DictionaryStateRecord::Position {
        context: "ni'hao".into(),
        key: "ni'hao".into(),
        value: "拟好".into(),
        position: 1,
    });
    let position = |slot| DictionaryStateRecord::Position {
        context: "ctx".into(),
        key: "key".into(),
        value: "value".into(),
        position: slot,
    };
    let selection = |context: &str, count| DictionaryStateRecord::Selection {
        context: context.into(),
        key: "key".into(),
        value: "value".into(),
        count,
    };
    for invalid in [
        duplicate,
        conflicting_slot,
        vec![position(i64::MAX)],
        vec![position(0)],
        vec![position(6)],
        vec![selection("ctx", -1)],
        vec![selection("ctx", 11)],
        vec![selection("ctx\0bad", 1)],
        vec![selection("", 1)],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "ni",
            "你",
            -1,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "ni",
            "你",
            100_000_001,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "",
            "你",
            1,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "ni",
            "",
            1,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            &"n".repeat(513),
            "你",
            1,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "ni",
            &"你".repeat(1366),
            1,
            "",
            false,
            true,
        )],
        vec![entry(
            PersonalDictionaryKind::Pinyin,
            "ni",
            "你",
            1,
            &"x".repeat(4097),
            false,
            true,
        )],
    ] {
        let error = stage(&resources, &target, invalid).unwrap_err();
        assert_eq!(error.to_string(), diagnostics::INVALID_DICTIONARY_STATE);
        assert!(!target.exists());
    }
    for maximum in [0, 1] {
        assert!(stage_dictionary_state(
            &resources,
            &target,
            "fixture",
            &mut records().into_iter().map(Ok),
            maximum
        )
        .is_err());
        assert!(!target.exists());
    }
    // A checksum or truncation error after the last record is not a successful EOF, and its error reaches the caller unchanged.
    let mut stream =
        records()
            .into_iter()
            .map(Ok)
            .chain(std::iter::once(Err(EngineError::failed(
                diagnostics::SNAPSHOT_STREAM_FAILED,
            ))));
    let error = stage_dictionary_state(&resources, &target, "fixture", &mut stream, 8).unwrap_err();
    assert_eq!(error.to_string(), diagnostics::SNAPSHOT_STREAM_FAILED);
    assert!(!target.exists());
    let error = stage_dictionary_state(
        &resources,
        &target,
        "../escape",
        &mut records().into_iter().map(Ok),
        8,
    )
    .unwrap_err();
    assert_eq!(error.to_string(), diagnostics::INVALID_RUNTIME_CONTENT_ID);
    assert!(!target.exists());

    let existing = stage(&resources, &target, records()).unwrap();
    let revision = dictionary_state_revision(&existing).unwrap();
    assert!(stage(&resources, &target, vec![]).is_err());
    assert_eq!(dictionary_state_revision(&existing).unwrap(), revision);
    let inside_resources = resources.join("forbidden");
    assert!(stage(&resources, &inside_resources, records()).is_err());
    assert!(!inside_resources.exists());
    assert!(stage(
        Path::new("resources"),
        &root.path().join("relative"),
        records()
    )
    .is_err());
    assert!(!root.path().join("relative").exists());
}

// dictionary_stage/tests.rs `stream_is_lazy_and_rebuild_failure_cleans_staging`.
#[test]
fn the_stream_is_consumed_lazily_and_a_rebuild_failure_cleans_up() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let target = root.path().join("limited");
    let consumed = Rc::new(Cell::new(0));
    let counter = consumed.clone();
    let mut stream = (0..100_000).map(move |index| {
        counter.set(counter.get() + 1);
        Ok(entry(
            PersonalDictionaryKind::QuickPhrase,
            &format!("fixture{index}"),
            "合成短语",
            100,
            "",
            false,
            true,
        ))
    });
    assert!(stage_dictionary_state(&resources, &target, "fixture", &mut stream, 2).is_err());
    assert_eq!(consumed.get(), 3);
    assert!(!target.exists());

    // Every record is valid, but copying the dictionaries fails after the stream is consumed.
    let missing = root.path().join("missing-resources");
    fs::create_dir(&missing).unwrap();
    assert!(stage(&missing, &target, records()).is_err());
    assert!(!target.exists());
    assert!(missing.is_dir());
}

fn position(context: &str, key: &str, value: &str, slot: i64) -> DictionaryStateRecord {
    DictionaryStateRecord::Position {
        context: context.into(),
        key: key.into(),
        value: value.into(),
        position: slot,
    }
}

fn selection(context: &str, key: &str, value: &str, count: i64) -> DictionaryStateRecord {
    DictionaryStateRecord::Selection {
        context: context.into(),
        key: key.into(),
        value: value.into(),
        count,
    }
}

fn merge(
    paths: &RuntimePaths,
    records: Vec<DictionaryStateRecord>,
) -> Result<DictionaryStateMerge> {
    merge_dictionary_state(paths, true, &mut records.into_iter().map(Ok), 100)
}

/// 本机已有拟好的学习调权、拟蒿这个自造词和它的固定位置，以及两条选词计数。
fn local_state(resources: &Path, generation: &Path) -> RuntimePaths {
    use PersonalDictionaryKind::*;
    stage(
        resources,
        generation,
        vec![
            entry(Pinyin, "ni'hao", "拟好", 200, "", false, false),
            entry(Pinyin, "ni'hao", "拟蒿", 150, "", false, true),
            position("ni'hao", "ni'hao", "拟蒿", 1),
            selection("ni'hao", "ni'hao", "拟好", 7),
            selection("ni'hao", "ni'hao", "你好", 2),
        ],
    )
    .unwrap()
}

fn backup_records() -> Vec<DictionaryStateRecord> {
    use PersonalDictionaryKind::*;
    vec![
        // 本机已有这个词的日志行：保留本机的 200。
        entry(Pinyin, "ni'hao", "拟好", 999, "", false, false),
        // 用户在旧设备上删掉的随包词。
        entry(Pinyin, "ni'hao", "你好", 0, "", true, true),
        // 旧设备学到的一条调权，本机还没有。
        entry(Pinyin, "ni'hao", "泥好", 120, "", false, false),
        // 用户自己的词由个人词库队列合并，这里只计数。
        entry(Pinyin, "ni'hao", "拟蒿", 150, "", false, true),
        // 编码里有空音节，拼不出表名。
        entry(Pinyin, "ni''hao", "坏键", 120, "", false, false),
        // 同一个词本机已固定在 1。
        position("ni'hao", "ni'hao", "拟蒿", 3),
        // 位置 1 已被本机占用。
        position("ni'hao", "ni'hao", "泥好", 1),
        position("ni'hao", "ni'hao", "泥好", 2),
        // 本机是 7，取大保留本机。
        selection("ni'hao", "ni'hao", "拟好", 3),
        // 本机是 2，取大调成 5。
        selection("ni'hao", "ni'hao", "你好", 5),
        selection("ni", "ni", "你", 4),
    ]
}

#[test]
fn a_merge_keeps_local_rows_takes_the_larger_count_and_writes_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let local = local_state(&resources, &root.path().join("local"));
    let merged = merge(&local, backup_records()).unwrap();
    assert_eq!(
        merged,
        DictionaryStateMerge {
            entries: 2,
            positions: 1,
            selections: 2,
            kept: 4,
            words: 1,
            skipped: 1,
        }
    );
    let journal = local.user(assets::USER_JOURNAL);
    let main = local.dictionary(assets::MAIN_DICTIONARY);
    assert_eq!(
        weight(&main, "SELECT weight FROM tbl_2_n WHERE value='拟好'"),
        Some(200)
    );
    assert_eq!(
        weight(&main, "SELECT count(*) FROM tbl_2_n WHERE value='你好'"),
        Some(0)
    );
    assert_eq!(
        weight(&main, "SELECT weight FROM tbl_2_n WHERE value='泥好'"),
        Some(120)
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT weight FROM user_dictionary_operations WHERE value='拟好'"
        ),
        Some(200)
    );
    let rows: Vec<(String, String, i64)> = Connection::open(&journal)
        .unwrap()
        .prepare("SELECT value,operation,user_inserted FROM user_dictionary_operations WHERE value IN ('你好','泥好') ORDER BY value")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("你好".into(), "delete".into(), 1),
            ("泥好".into(), "upsert".into(), 0),
        ]
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT count(*) FROM user_dictionary_operations WHERE key='ni''''hao'"
        ),
        Some(0)
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT position FROM fixed_candidate_positions WHERE value='拟蒿'"
        ),
        Some(1)
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT position FROM fixed_candidate_positions WHERE value='泥好'"
        ),
        Some(2)
    );
    for (value, count) in [("拟好", 7), ("你好", 5), ("你", 4)] {
        assert_eq!(
            weight(
                &journal,
                &format!(
                    "SELECT selection_count FROM candidate_selection_state WHERE value='{value}'"
                )
            ),
            Some(count),
            "{value}"
        );
    }

    // 再合并一次什么也不改：上一次写进来的都成了本机已有的。
    let revision = dictionary_state_revision(&local).unwrap();
    let again = merge(&local, backup_records()).unwrap();
    assert_eq!(
        again,
        DictionaryStateMerge {
            entries: 0,
            positions: 0,
            selections: 0,
            kept: 9,
            words: 1,
            skipped: 1,
        }
    );
    assert_eq!(dictionary_state_revision(&local).unwrap(), revision);
}

#[test]
fn a_failed_merge_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let local = local_state(&resources, &root.path().join("local"));
    let main = local.dictionary(assets::MAIN_DICTIONARY);
    let revision = dictionary_state_revision(&local).unwrap();
    let dictionary = fs::read(&main).unwrap();
    let mut invalid = backup_records();
    invalid.push(position("ni", "ni", "你", 6));
    assert_eq!(
        merge(&local, invalid).unwrap_err().to_string(),
        diagnostics::INVALID_DICTIONARY_STATE
    );
    let mut stream = backup_records()
        .into_iter()
        .map(Ok)
        .chain(std::iter::once(Err(EngineError::failed(
            diagnostics::SNAPSHOT_STREAM_FAILED,
        ))));
    assert_eq!(
        merge_dictionary_state(&local, true, &mut stream, 100)
            .unwrap_err()
            .to_string(),
        diagnostics::SNAPSHOT_STREAM_FAILED
    );
    assert!(
        merge_dictionary_state(&local, true, &mut backup_records().into_iter().map(Ok), 2).is_err()
    );
    assert_eq!(dictionary_state_revision(&local).unwrap(), revision);
    assert_eq!(fs::read(&main).unwrap(), dictionary);
}

/// 词库里没有那张表的行跳过，合并照常提交；写库时别的 SQL 错误整体回滚，不当成跳过。
#[test]
fn a_missing_table_is_skipped_but_a_write_failure_rolls_back() {
    use PersonalDictionaryKind::*;
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let local = local_state(&resources, &root.path().join("local"));
    // 测试词库里没有 wubi98 这张表。
    let merged = merge(
        &local,
        vec![
            entry(Wubi98, "wqvb", "你好", 120, "", false, false),
            selection("ni", "ni", "你", 4),
        ],
    )
    .unwrap();
    assert_eq!(
        (merged.entries, merged.selections, merged.skipped),
        (0, 1, 1)
    );

    // 写词库时出错（这里用触发器模拟，真实情况是磁盘满或 I/O 失败）：前面已经调大的选词计数也一起撤销。
    sql(
        &local.dictionary(assets::MAIN_DICTIONARY),
        "CREATE TRIGGER synthetic_failure BEFORE INSERT ON tbl_2_n BEGIN SELECT RAISE(ABORT,'synthetic write failure'); END;",
    );
    let revision = dictionary_state_revision(&local).unwrap();
    assert!(merge(
        &local,
        vec![
            selection("ni", "ni", "你", 9),
            entry(Pinyin, "ni'hao", "泥好", 120, "", false, false),
        ],
    )
    .is_err());
    assert_eq!(dictionary_state_revision(&local).unwrap(), revision);
    assert_eq!(
        weight(
            &local.user(assets::USER_JOURNAL),
            "SELECT selection_count FROM candidate_selection_state WHERE value='你'"
        ),
        Some(4)
    );
}

/// 没有中文词库的代次只收英文行，其余计入 skipped，日志不动。
#[test]
fn a_generation_without_the_main_dictionary_merges_english_rows_only() {
    use PersonalDictionaryKind::*;
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let local = stage(&resources, &root.path().join("local"), vec![]).unwrap();
    let merged = merge_dictionary_state(
        &local,
        false,
        &mut vec![
            entry(Pinyin, "ni'hao", "泥好", 120, "", false, false),
            entry(
                English,
                "cloudfixture",
                "Cloudfixture",
                300,
                "Cloudfixture",
                false,
                false,
            ),
        ]
        .into_iter()
        .map(Ok),
        100,
    )
    .unwrap();
    assert_eq!((merged.entries, merged.skipped), (1, 1));
    assert_eq!(
        weight(
            &local.dictionary(assets::ENGLISH_DICTIONARY),
            "SELECT weight FROM english_words WHERE word='cloudfixture' AND display='Cloudfixture'"
        ),
        Some(300)
    );
    assert_eq!(
        weight(
            &local.user(assets::USER_JOURNAL),
            "SELECT count(*) FROM user_dictionary_operations"
        ),
        Some(1)
    );
}

/// 粤语词写进一代的日志：已有同一个词的保留已有的那一行，超出日志上限的跳过；学到的权重（`user_inserted=0`）照原样写入；不是粤语的、或已删的记录整批拒绝、什么也不写。
#[test]
fn cantonese_words_are_added_to_a_generation_and_existing_rows_are_kept() {
    use PersonalDictionaryKind::*;
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let staged = stage(&resources, &root.path().join("staged"), vec![]).unwrap();
    let journal = staged.user(assets::USER_JOURNAL);
    let count = || {
        weight(
            &journal,
            "SELECT count(*) FROM user_dictionary_operations WHERE dictionary='cantonese' AND operation='upsert' AND user_inserted=1",
        )
    };
    assert_eq!(
        add_cantonese_words(
            &staged,
            &[
                entry(Cantonese, "nei hou", "你好", 100_000, "", false, true),
                entry(
                    Cantonese,
                    &"a".repeat(MAX_KEY_BYTES + 1),
                    "你",
                    1,
                    "",
                    false,
                    true
                ),
            ],
        )
        .unwrap(),
        1
    );
    assert_eq!(
        add_cantonese_words(
            &staged,
            &[
                entry(Cantonese, "nei hou", "你好", 7, "", false, true),
                entry(Cantonese, "m goi", "唔該", 9, "", false, true),
                entry(Cantonese, "nei hou", "妳好", 901, "", false, false),
            ],
        )
        .unwrap(),
        2
    );
    assert_eq!(count(), Some(2));
    // 学到的权重照样带过去，仍不算用户的词。
    assert_eq!(
        weight(
            &journal,
            "SELECT weight FROM user_dictionary_operations WHERE dictionary='cantonese' AND value='妳好' AND user_inserted=0"
        ),
        Some(901)
    );
    assert_eq!(
        weight(
            &journal,
            "SELECT weight FROM user_dictionary_operations WHERE dictionary='cantonese' AND value='你好'"
        ),
        Some(100_000)
    );
    for rejected in [
        entry(Pinyin, "ni'hao", "你好", 1, "", false, true),
        entry(Cantonese, "sik faan", "食飯", 0, "", true, true),
    ] {
        assert!(add_cantonese_words(
            &staged,
            &[
                entry(Cantonese, "sik faan", "食飯", 1, "", false, true),
                rejected
            ],
        )
        .is_err());
    }
    assert_eq!(count(), Some(2));
}

// test_dictionary_state.cpp `--capacity`: a large state stages and streams back whole.
#[test]
fn a_large_state_stages_and_streams_back_whole() {
    let root = tempfile::tempdir().unwrap();
    let resources = resources(root.path());
    let total = 20_000;
    let mut stream = (0..total).map(|index| {
        Ok(entry(
            PersonalDictionaryKind::QuickPhrase,
            &format!("bulk{index}"),
            &format!("合成短语{index}"),
            100,
            "",
            false,
            true,
        ))
    });
    let staged = stage_dictionary_state(
        &resources,
        &root.path().join("capacity"),
        "fixture",
        &mut stream,
        DEFAULT_MAXIMUM_RECORDS,
    )
    .unwrap();
    let mut received = 0;
    stream_dictionary_state(&staged, &mut |record| {
        assert!(matches!(
            record,
            DictionaryStateRecord::Entry {
                user_inserted: true,
                weight: 100,
                ..
            }
        ));
        received += 1;
        true
    })
    .unwrap();
    assert_eq!(received, total);
    assert_eq!(
        weight(
            &staged.dictionary(assets::MAIN_DICTIONARY),
            "SELECT count(*) FROM quick_parases"
        ),
        Some(total as i64)
    );
}
