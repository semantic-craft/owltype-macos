use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use msime_engine::host::EngineOptions;
use msime_engine::{
    reject_redirected_directory, roots_overlap, weakly_canonical, FrequencyAdjustmentMode,
    HelpcodeKeymap, SchemeSet, SchemeType, SentenceAssociationOptions, ShuangpinHelpcodeModes,
    ShuangpinProfileKind, WubiProfileKind,
};
use rusqlite::{Connection, OpenFlags};

#[cfg(target_os = "macos")]
fn clone_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::ffi::{c_char, c_int, CString};
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn clonefile(src: *const c_char, dst: *const c_char, flags: u32) -> c_int;
    }

    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // Both arguments are live, NUL-terminated strings for the duration of the call.
    if unsafe { clonefile(src.as_ptr(), dst.as_ptr(), 0) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub(crate) enum StageOutcome {
    Reused,
    Replaced,
    Created,
}

pub(crate) fn stage_file_if_needed(src: &Path, dst: &Path) -> std::io::Result<StageOutcome> {
    let src_meta = fs::metadata(src)?;
    let src_len = src_meta.len();
    let src_mtime = src_meta.modified().ok();
    let outcome = if let Ok(dst_meta) = fs::symlink_metadata(dst) {
        let dst_mtime = dst_meta.modified().ok();
        let mtime_ok = match (src_mtime, dst_mtime) {
            (Some(s), Some(d)) => d >= s,
            _ => true,
        };
        if dst_meta.is_file() && dst_meta.len() == src_len && mtime_ok {
            return Ok(StageOutcome::Reused);
        }
        fs::remove_file(dst)?;
        StageOutcome::Replaced
    } else {
        StageOutcome::Created
    };
    #[cfg(target_os = "macos")]
    if clone_file(src, dst).is_ok() {
        return Ok(outcome);
    }

    fs::copy(src, dst)?;
    Ok(outcome)
}

#[derive(Debug, Clone)]
pub(crate) struct SessionRoots {
    pub(crate) resources: PathBuf,
    pub(crate) user: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) dictionaries: PathBuf,
}

fn absolute_explicit_root(raw: &str, label: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} is empty"));
    }
    let raw_path = PathBuf::from(trimmed);
    if raw_path.is_absolute() {
        Ok(raw_path)
    } else {
        Ok(std::env::current_dir()
            .map_err(|e| format!("failed to resolve {label} against cwd: {e}"))?
            .join(raw_path))
    }
}

fn resolved_explicit_root(absolute: &Path, label: &str) -> Result<PathBuf, String> {
    weakly_canonical(absolute)
        .map_err(|e| format!("failed to resolve {label} {}: {e}", absolute.display()))
}

pub(crate) fn prepare_explicit_roots(
    resources: &str,
    user: &str,
    cache: &str,
    dictionaries: &str,
) -> Result<SessionRoots, String> {
    let requested = [
        (
            "resources_dir",
            absolute_explicit_root(resources, "resources_dir")?,
        ),
        (
            "user_data_dir",
            absolute_explicit_root(user, "user_data_dir")?,
        ),
        ("cache_dir", absolute_explicit_root(cache, "cache_dir")?),
        (
            "dictionaries_dir",
            absolute_explicit_root(dictionaries, "dictionaries_dir")?,
        ),
    ];
    for (label, path) in &requested {
        reject_redirected_directory(path)
            .map_err(|e| format!("failed to validate {label} {}: {e}", path.display()))?;
    }
    let planned = SessionRoots {
        resources: resolved_explicit_root(&requested[0].1, requested[0].0)?,
        user: resolved_explicit_root(&requested[1].1, requested[1].0)?,
        cache: resolved_explicit_root(&requested[2].1, requested[2].0)?,
        dictionaries: resolved_explicit_root(&requested[3].1, requested[3].0)?,
    };
    validate_explicit_roots(&planned)?;

    let roots = SessionRoots {
        resources: materialize_explicit_root(&planned.resources, "resources_dir")?,
        user: materialize_explicit_root(&planned.user, "user_data_dir")?,
        cache: materialize_explicit_root(&planned.cache, "cache_dir")?,
        dictionaries: materialize_explicit_root(&planned.dictionaries, "dictionaries_dir")?,
    };
    for (label, path) in &requested {
        reject_redirected_directory(path).map_err(|e| {
            format!(
                "failed to revalidate {label} {} after creation: {e}",
                path.display()
            )
        })?;
    }
    // Re-check after following any symlink changes made between planning and creation.
    validate_explicit_roots(&roots)?;
    Ok(roots)
}

pub(crate) fn validate_explicit_roots(roots: &SessionRoots) -> Result<(), String> {
    for (left, right) in [
        (&roots.resources, &roots.user),
        (&roots.resources, &roots.cache),
        (&roots.resources, &roots.dictionaries),
        (&roots.user, &roots.cache),
        (&roots.user, &roots.dictionaries),
        (&roots.cache, &roots.dictionaries),
    ] {
        if roots_overlap(left, right) {
            return Err(format!(
                "session roots overlap: {} and {}",
                left.display(),
                right.display()
            ));
        }
    }
    Ok(())
}

fn materialize_explicit_root(path: &Path, label: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(path)
        .map_err(|e| format!("failed to create {label} {}: {e}", path.display()))?;
    fs::canonicalize(path)
        .map_err(|e| format!("failed to canonicalize {label} {}: {e}", path.display()))
}

pub(crate) fn resolve_pinyin_source(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("pinyin_db_path is empty".to_owned());
    }
    let source = fs::canonicalize(trimmed)
        .map_err(|e| format!("failed to resolve pinyin_db_path {trimmed}: {e}"))?;
    if !source.is_file() {
        return Err(format!(
            "pinyin_db_path is not a file: {}",
            source.display()
        ));
    }
    Ok(source)
}

pub(crate) enum QuickPhraseReconciliation {
    Always,
    FreshStage,
    LegacyOnly,
}

fn has_legacy_tracking(conn: &Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(
                 SELECT 1 FROM sqlite_master
                 WHERE type='table' AND name='owl_host_quick_phrases' COLLATE NOCASE
             )",
        [],
        |row| row.get(0),
    )
    .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: inspect legacy tracking: {e}"))
}

fn normalized_schema_sql(sql: &str) -> String {
    sql.replace('(', " ( ")
        .replace(')', " ) ")
        .replace(',', " , ")
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn has_seed_quick_phrase_schema(conn: &Connection) -> rusqlite::Result<bool> {
    const SEED: &str = r#"( "key" text not null , "value" text not null , "weight" integer not null default 0 , unique ( "key" , "value" ) )"#;
    const MIGRATED: &str = r#"( "key" text , "value" text , "weight" integer default 0 )"#;
    const INDEX: &str =
        r#"create index idx_quick_parases_key_weight on quick_parases ( "key" , "weight" desc )"#;

    let mut stmt = conn.prepare(
        "SELECT type, name, sql FROM main.sqlite_master WHERE tbl_name='quick_parases' COLLATE NOCASE",
    )?;
    let mut rows = stmt.query([])?;
    let (mut table_requires_autoindex, mut index, mut autoindex) = (None, false, false);
    while let Some(row) = rows.next()? {
        let kind = row.get::<_, String>(0)?;
        let mut name = row.get::<_, String>(1)?;
        name.make_ascii_lowercase();
        let sql = row.get::<_, Option<String>>(2)?;
        match (kind.as_str(), name.as_str(), sql.as_deref()) {
            ("table", "quick_parases", Some(sql)) => {
                let normalized = normalized_schema_sql(sql);
                let definition = normalized
                    .strip_prefix("create table quick_parases ")
                    // ALTER TABLE RENAME quotes the table name in sqlite_master.
                    .or_else(|| normalized.strip_prefix(r#"create table "quick_parases" "#));
                table_requires_autoindex = match definition {
                    Some(SEED) => Some(true),
                    Some(MIGRATED) => Some(false),
                    _ => return Ok(false),
                };
            }
            ("index", "idx_quick_parases_key_weight", Some(sql))
                if normalized_schema_sql(sql) == INDEX =>
            {
                index = true;
            }
            ("index", "sqlite_autoindex_quick_parases_1", None) => autoindex = true,
            _ => return Ok(false),
        }
    }
    Ok(index && table_requires_autoindex == Some(autoindex))
}

pub(crate) fn has_sqlite_sidecar(path: &Path) -> bool {
    ["-wal", "-journal"].into_iter().any(|suffix| {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        Path::new(&sidecar).exists()
    })
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct SeedSchemaKey {
    path: PathBuf,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    change_counter: u32,
    schema_cookie: u32,
}

fn seed_schema_key(path: &Path) -> Option<SeedSchemaKey> {
    if has_sqlite_sidecar(path) {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let mut header = [0u8; 44];
    file.read_exact(&mut header).ok()?;
    if &header[..16] != b"SQLite format 3\0" {
        return None;
    }
    let change_counter = u32::from_be_bytes(header[24..28].try_into().ok()?);
    let schema_cookie = u32::from_be_bytes(header[40..44].try_into().ok()?);
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    };
    Some(SeedSchemaKey {
        path: path.to_path_buf(),
        #[cfg(unix)]
        dev,
        #[cfg(unix)]
        ino,
        len: metadata.len(),
        change_counter,
        schema_cookie,
    })
}

pub(crate) fn source_has_clean_seed_quick_phrase_schema(source: &Path) -> Result<bool, String> {
    static CACHE: OnceLock<Mutex<HashMap<SeedSchemaKey, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = seed_schema_key(source);
    if let Some(key) = key.as_ref() {
        let guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(&clean) = guard.get(key) {
            return Ok(clean);
        }
    }
    let conn = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: open database: {e}"))?;
    let clean = !has_legacy_tracking(&conn)?
        && has_seed_quick_phrase_schema(&conn)
            .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: inspect base schema: {e}"))?;
    if let Some(key) = key {
        let mut guard = cache.lock().unwrap_or_else(|p| p.into_inner());
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, clean);
    }
    Ok(clean)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct JournalFileStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    modified_secs: u64,
    modified_nanos: u32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ReconciledQuickPhraseKey {
    source: SeedSchemaKey,
    staged: SeedSchemaKey,
    journal: Option<JournalFileStamp>,
}

fn journal_file_stamp(path: &Path) -> Option<Option<JournalFileStamp>> {
    if has_sqlite_sidecar(path) {
        return None;
    }
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                return None;
            }
            let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            #[cfg(unix)]
            let (dev, ino) = {
                use std::os::unix::fs::MetadataExt;
                (metadata.dev(), metadata.ino())
            };
            Some(Some(JournalFileStamp {
                #[cfg(unix)]
                dev,
                #[cfg(unix)]
                ino,
                len: metadata.len(),
                modified_secs: modified.as_secs(),
                modified_nanos: modified.subsec_nanos(),
            }))
        }
    }
}

fn reconciled_quick_phrase_cache() -> &'static Mutex<HashMap<ReconciledQuickPhraseKey, ()>> {
    static CACHE: OnceLock<Mutex<HashMap<ReconciledQuickPhraseKey, ()>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn reconcile_generation_quick_phrases(
    source: &Path,
    staged: &Path,
    user_journal: &Path,
    freshly_staged: bool,
    legacy_table_exists: bool,
) -> Result<bool, String> {
    if source == staged {
        return Ok(false);
    }
    if !legacy_table_exists {
        if let (Some(source_key), Some(staged_key), Some(journal_stamp)) = (
            seed_schema_key(source),
            seed_schema_key(staged),
            journal_file_stamp(user_journal),
        ) {
            let key = ReconciledQuickPhraseKey {
                source: source_key.clone(),
                staged: staged_key.clone(),
                journal: journal_stamp.clone(),
            };
            {
                let cache = reconciled_quick_phrase_cache()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                if cache.contains_key(&key) {
                    return Ok(false);
                }
            }
            let untouched_from_seed = journal_stamp.is_none()
                && staged_key.len == source_key.len
                && staged_key.change_counter == source_key.change_counter
                && staged_key.schema_cookie == source_key.schema_cookie
                && source_has_clean_seed_quick_phrase_schema(source)?;
            if untouched_from_seed {
                let mut cache = reconciled_quick_phrase_cache()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                if cache.len() >= 16 {
                    cache.clear();
                }
                cache.insert(key, ());
                return Ok(false);
            }
        }
    }

    let mode = if freshly_staged {
        QuickPhraseReconciliation::FreshStage
    } else {
        QuickPhraseReconciliation::Always
    };
    let changed = reconcile_quick_phrases(source, staged, user_journal, mode)?;
    if let (Some(source_key), Some(staged_key), Some(journal_stamp)) = (
        seed_schema_key(source),
        seed_schema_key(staged),
        journal_file_stamp(user_journal),
    ) {
        let mut cache = reconciled_quick_phrase_cache()
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(
            ReconciledQuickPhraseKey {
                source: source_key,
                staged: staged_key,
                journal: journal_stamp,
            },
            (),
        );
    }
    Ok(changed)
}

pub(crate) fn reconcile_quick_phrases(
    source: &Path,
    staged: &Path,
    user_journal: &Path,
    mode: QuickPhraseReconciliation,
) -> Result<bool, String> {
    if source == staged {
        return Ok(false);
    }
    if matches!(mode, QuickPhraseReconciliation::FreshStage)
        && !user_journal.is_file()
        && !has_sqlite_sidecar(source)
        && !has_sqlite_sidecar(staged)
    {
        let conn = Connection::open_with_flags(staged, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: open database: {e}"))?;
        if !has_legacy_tracking(&conn)?
            && has_seed_quick_phrase_schema(&conn)
                .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: inspect base schema: {e}"))?
        {
            return Ok(false);
        }
    }
    if matches!(mode, QuickPhraseReconciliation::LegacyOnly) {
        let conn = Connection::open_with_flags(staged, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: open database: {e}"))?;
        if !has_legacy_tracking(&conn)? {
            return Ok(false);
        }
    }
    let mut conn = Connection::open(staged)
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: open database: {e}"))?;

    conn.execute(
        "ATTACH DATABASE ?1 AS owl_seed_source",
        [source.to_string_lossy().as_ref()],
    )
    .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: attach seed source: {e}"))?;
    if let Some(moved) = msime_engine::quarantine_corrupt_journal(user_journal)
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: quarantine user journal: {e}"))?
    {
        eprintln!(
            "msime: user dictionary journal is not a database, moved aside to {}",
            moved.display()
        );
    }
    let has_journal = user_journal.is_file();
    if has_journal {
        conn.execute(
            "ATTACH DATABASE ?1 AS personal_journal",
            [user_journal.to_string_lossy().as_ref()],
        )
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: attach user journal: {e}"))?;
    }
    let transaction = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: begin transaction: {e}"))?;
    transaction
        .execute_batch(
            "DROP TABLE IF EXISTS quick_parases_migrated;
             CREATE TABLE quick_parases_migrated (
                 \"key\" TEXT,
                 \"value\" TEXT,
                 \"weight\" INTEGER DEFAULT 0
             );
             INSERT INTO quick_parases_migrated (\"key\", \"value\", \"weight\")
             SELECT \"key\", \"value\", \"weight\"
             FROM owl_seed_source.quick_parases;",
        )
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: copy base rows: {e}"))?;

    let has_operations = if has_journal {
        transaction
            .query_row(
                "SELECT EXISTS(
                     SELECT 1 FROM personal_journal.sqlite_master
                     WHERE type='table' AND name='user_dictionary_operations'
                 )",
                [],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: inspect user journal: {e}"))?
    } else {
        false
    };
    if has_operations {
        let operations = {
            let mut statement = transaction
                .prepare(
                    "SELECT \"key\", \"value\", \"operation\", \"weight\"
                     FROM personal_journal.user_dictionary_operations
                     WHERE dictionary='quick'
                     ORDER BY updated_at, rowid",
                )
                .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: read user journal: {e}"))?;
            let operations = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, rusqlite::types::Value>(0)?,
                        row.get::<_, rusqlite::types::Value>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    ))
                })
                .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: read user journal: {e}"))?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: read user journal: {e}"))?;
            operations
        };
        for (key, value, operation, weight) in operations {
            match operation.as_str() {
                "delete" => {
                    transaction
                        .execute(
                            "DELETE FROM quick_parases_migrated
                             WHERE \"key\"=?1 AND \"value\"=?2",
                            rusqlite::params![key, value],
                        )
                        .map_err(|e| {
                            format!("HOST_PHRASE_CLEANUP_FAILED: replay user deletion: {e}")
                        })?;
                }
                "upsert" => {
                    let changed = transaction
                        .execute(
                            "UPDATE quick_parases_migrated SET \"weight\"=?1
                             WHERE \"key\"=?2 AND \"value\"=?3",
                            rusqlite::params![weight, key, value],
                        )
                        .map_err(|e| {
                            format!("HOST_PHRASE_CLEANUP_FAILED: replay user weight: {e}")
                        })?;
                    if changed == 0 {
                        transaction
                            .execute(
                                "INSERT INTO quick_parases_migrated
                                 (\"key\", \"value\", \"weight\") VALUES (?1, ?2, ?3)",
                                rusqlite::params![key, value, weight],
                            )
                            .map_err(|e| {
                                format!("HOST_PHRASE_CLEANUP_FAILED: replay user row: {e}")
                            })?;
                    }
                }
                _ => {}
            }
        }
    }
    transaction
        .execute_batch(
            "DROP TABLE quick_parases;
             ALTER TABLE quick_parases_migrated RENAME TO quick_parases;
             DROP TABLE IF EXISTS owl_host_quick_phrases;
             CREATE INDEX idx_quick_parases_key_weight
             ON quick_parases (\"key\", \"weight\" DESC);",
        )
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: replace base rows: {e}"))?;
    transaction
        .commit()
        .map_err(|e| format!("HOST_PHRASE_CLEANUP_FAILED: commit: {e}"))?;
    Ok(true)
}

pub(crate) fn product_engine_options(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    dictionaries: &Path,
    page_size: u8,
) -> EngineOptions {
    EngineOptions {
        korean_layout: 0,
        multilingual_languages: Vec::new(),
        next_word_prediction: false,
        resources: resources.to_string_lossy().into_owned(),
        user_data: user_data.to_string_lossy().into_owned(),
        cache: cache.to_string_lossy().into_owned(),
        dictionaries: dictionaries.to_string_lossy().into_owned(),
        scheme: SchemeType::Quanpin as u8,
        enabled_schemes: SchemeSet::of(&[SchemeType::Quanpin]),
        shuangpin_profile: ShuangpinProfileKind::Xiaohe as u8,
        shuangpin_custom_profile: None,
        shuangpin_preedit_uses_raw: true,
        shuangpin_preedit_separated: false,
        force_cantonese_shuangpin: false,
        cantonese_output_conversion: None,
        single_character_only: false,
        caret_edit_suffix: false,
        learning: true,
        learn_english_on_enter: true,
        autocorrect_transposition: true,
        autocorrect_neighbor: true,
        fuzzy_pinyin_rules: 0,
        wubi_mixed_pinyin: false,
        wubi_z_wildcard: false,
        wubi_profile: WubiProfileKind::Wubi86 as u8,
        wubi_reverse_code: true,
        wubi_phrase_placement: 0,
        helpcode: false,
        strict_quanpin_helpcode: false,
        component_filter_backtick: false,
        show_helpcode: false,
        shuangpin_helpcode_modes: ShuangpinHelpcodeModes::default(),
        grid_helpcode: false,
        precise_nine_key: false,
        helpcode_schema: "ziranma".to_owned(),
        helpcode_trigger_key: None,
        helpcode_table: Some(Arc::new(HelpcodeKeymap::default())),
        helpcode_fallback_resources: None,
        custom_helpcode_root: None,
        chinese_punctuation: true,
        paired_punctuation: true,
        punctuation_lock: 0,
        corner_quotes: false,
        hollow_brackets: false,
        enumeration_comma_backslash: true,
        enumeration_comma_slash: false,
        preserve_english_punctuation: msime_engine::PreservedEnglish::default(),
        frequency_mode: FrequencyAdjustmentMode::Promote.name().to_owned(),
        frequency_trigger_count: 1,
        frequency_linear_step: 1,
        mixed_candidates: true,
        mixed_english: true,
        english_minimum_prefix: 5,
        english_first_page_count: 1,
        mixed_emoji: true,
        mixed_kaomoji: false,
        mixed_symbols: true,
        mixed_japanese: false,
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
        local_temporary_japanese: false,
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
        quick_phrase_table_in_candidates: false,
        // Native capability is available; fresh mixed_input.quick_phrase defaults OFF.
        quick_phrase_candidates: false,
        quick_phrase_frequency: true,
        quick_phrase_first: false,
        sentence_association: SentenceAssociationOptions::default(),
        rescoring_context: String::new(),
        sentence_alternatives: true,
        first_page_rows: usize::from(page_size),
        vietnamese_input_method: 0,
        vietnamese_tone_style: 0,
        cantonese_dictionary: String::new(),
        zhuyin_dictionary: String::new(),
        stroke_dictionary: String::new(),
        japanese_dictionary: String::new(),
        wubi_dictionary: String::new(),
    }
}

