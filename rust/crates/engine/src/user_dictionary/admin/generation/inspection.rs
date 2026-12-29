//! Validate dictionary formats and cache inspections of untouched databases.

use super::copy::has_sqlite_sidecar;
use super::{
    assets, needs_reverse_indexes, Connection, Duration, EngineError, LruCache, Mutex,
    NonZeroUsize, OnceLock, OpenFlags, Path, PathBuf, PoisonError, Read, Result, RuntimePaths,
};

#[derive(Clone, Copy, Default)]
pub(super) struct MainDictionaryInspection {
    pub(super) needs_reverse_indexes: bool,
    pub(super) probed_table_exists: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct MainInspectionKey {
    path: PathBuf,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    change_counter: u32,
    schema_cookie: u32,
    probe_table: Option<String>,
}

const MAIN_INSPECTION_CACHE_CAPACITY: usize = 16;

static MAIN_INSPECTION_CACHE: OnceLock<
    Mutex<LruCache<MainInspectionKey, MainDictionaryInspection>>,
> = OnceLock::new();

fn main_inspection_cache() -> &'static Mutex<LruCache<MainInspectionKey, MainDictionaryInspection>>
{
    MAIN_INSPECTION_CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(MAIN_INSPECTION_CACHE_CAPACITY).unwrap(),
        ))
    })
}

// SQLite v3 header: change_counter is bytes 24..28 and schema_cookie is bytes 40..44.
fn sqlite_header_cache_key(
    resolved: &Path,
    probe_table: Option<&str>,
) -> Option<MainInspectionKey> {
    if has_sqlite_sidecar(resolved) {
        return None;
    }
    let mut file = crate::paths::open_file_no_follow(resolved).ok()?;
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
    Some(MainInspectionKey {
        path: resolved.to_path_buf(),
        #[cfg(unix)]
        dev,
        #[cfg(unix)]
        ino,
        len: metadata.len(),
        change_counter,
        schema_cookie,
        probe_table: probe_table.map(str::to_owned),
    })
}

pub(super) fn record_untouched_main_inspection(
    path: &Path,
    probe_table: Option<&str>,
    inspection: MainDictionaryInspection,
) {
    let Ok(resolved) = crate::paths::sqlite_read_only_path_no_follow(path) else {
        return;
    };
    if let Some(key) = sqlite_header_cache_key(&resolved, probe_table) {
        let mut cache = main_inspection_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.put(key, inspection);
    }
}

pub(super) fn inspect_main_dictionary(
    path: &Path,
    name: &str,
    probe_table: Option<&str>,
) -> Result<MainDictionaryInspection> {
    let Ok(resolved) = crate::paths::sqlite_read_only_path_no_follow(path) else {
        return Ok(MainDictionaryInspection {
            needs_reverse_indexes: true,
            probed_table_exists: probe_table.is_some(),
        });
    };
    let cache_key = sqlite_header_cache_key(&resolved, probe_table);
    if let Some(key) = cache_key.as_ref() {
        let mut cache = main_inspection_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(&cached) = cache.get(key) {
            return Ok(cached);
        }
    }
    let Ok(connection) = Connection::open_with_flags(
        &resolved,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Ok(MainDictionaryInspection {
            needs_reverse_indexes: true,
            probed_table_exists: probe_table.is_some(),
        });
    };
    if connection.busy_timeout(Duration::ZERO).is_err() {
        return Ok(MainDictionaryInspection {
            needs_reverse_indexes: true,
            probed_table_exists: probe_table.is_some(),
        });
    }
    match crate::format::check_format_version(&connection, name) {
        Ok(_) | Err(EngineError::Sqlite(_)) => {}
        Err(error) => return Err(error),
    }
    let needs_reverse = needs_reverse_indexes(&connection).unwrap_or(true);
    let probed_table_exists = match probe_table {
        Some(table) => connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1 COLLATE NOCASE)",
                [table],
                |row| row.get(0),
            )
            .unwrap_or(true),
        None => false,
    };
    let inspection = MainDictionaryInspection {
        needs_reverse_indexes: needs_reverse,
        probed_table_exists,
    };
    if let Some(key) = cache_key {
        let mut cache = main_inspection_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.put(key, inspection);
    }
    Ok(inspection)
}

/// 资源目录里的主库或五笔库在复制、合并进代次之前先查文件内版本（[`crate::format::check_format_version`]）：比这个引擎新的格式拒绝，旧格式和没有 `metadata` 表的旧发布照常使用。`name` 只用于错误信息。文件不在、打不开或不是数据库时这里不报错，复制与合并照原来的方式报告它。
pub(crate) fn check_dictionary_format(path: &Path, name: &str) -> Result<()> {
    let Ok(resolved) = crate::paths::sqlite_read_only_path_no_follow(path) else {
        return Ok(());
    };
    let Ok(connection) = Connection::open_with_flags(
        &resolved,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Ok(());
    };
    // 与 `copy_database` 一样不等锁：资源文件没有写者，读不了就交给后面的步骤报告。
    if connection.busy_timeout(Duration::ZERO).is_err() {
        return Ok(());
    }
    match crate::format::check_format_version(&connection, name) {
        Ok(_) | Err(EngineError::Sqlite(_)) => Ok(()),
        Err(error) => Err(error),
    }
}

/// 只读布局（代次目录就是资源目录，网页引擎、后端和部分测试这样用）没有准备代次这一步，建会话时在这里查主库和五笔库的文件内版本，规则与准备代次时相同。其他布局什么也不做：它们的文件在准备代次时已经查过。
pub(crate) fn check_read_only_layout(paths: &RuntimePaths) -> Result<()> {
    if paths.dictionaries != paths.resources {
        return Ok(());
    }
    for name in [assets::MAIN_DICTIONARY, assets::WUBI_DICTIONARY] {
        check_dictionary_format(&paths.dictionary(name), name)?;
    }
    Ok(())
}
