//! Dictionary-state export and import (user-dictionary.md §14, api-contract §5.13): one consistent read of the journal's entries, fixed positions and selection counts, its SHA-256 revision, and staging a complete replacement generation from a record stream.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use rusqlite::{params, OpenFlags, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::assets;
use crate::diagnostics;
use crate::error::{EngineError, Result};
use crate::paths::RuntimePaths;
use crate::types::{PersonalDictionaryKind, SchemeSet};
use crate::user_dictionary::generation::{
    prepare_runtime_paths_for, roots_overlap, weakly_canonical,
};
use crate::user_dictionary::journal::{ensure_schema, open_database};

pub const DEFAULT_MAXIMUM_RECORDS: usize = 500_000;

const MAX_KEY_BYTES: usize = 512;
const MAX_VALUE_BYTES: usize = 4_096;
const MAX_STAGED_WEIGHT: i64 = 100_000_000;
const MAX_STAGED_SELECTION_COUNT: i64 = 10;

/// The domain separator every revision starts with; Apple's `DictionaryStateRevision` uses the same bytes.
const REVISION_DOMAIN: &str = "msime-local-dictionary-state-v1";

/// The host's record shape (engine-bridge `DictionaryStateRecord`); positions and counts are range-checked on import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictionaryStateRecord {
    Entry {
        kind: PersonalDictionaryKind,
        key: String,
        value: String,
        weight: i64,
        display: String,
        deleted: bool,
        user_inserted: bool,
    },
    Position {
        context: String,
        key: String,
        value: String,
        position: i64,
    },
    Selection {
        context: String,
        key: String,
        value: String,
        count: i64,
    },
}

/// Every failure reading or staging a state has the one message the reference's `require` threw (DS:18-22): hosts show it as is, and the cause is not user-actionable.
fn invalid_state() -> EngineError {
    EngineError::failed(diagnostics::INVALID_DICTIONARY_STATE)
}

fn require(condition: bool) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid_state())
    }
}

/// Operations by (dictionary, key, value), then positions, then selections, in one read transaction with `query_only` (DS:93-138). `emit` returning false stops. A missing journal emits nothing and is not created; a corrupt one is an error and is left untouched.
///
/// Stopping is reported as `INVALID_DICTIONARY_STATE`, as the reference threw for a cancelled export. Text is read strictly: a row that is not UTF-8 is an invalid state rather than a lossy copy, because an import would otherwise store different bytes than were exported.
pub fn stream_dictionary_state(
    paths: &RuntimePaths,
    emit: &mut dyn FnMut(&DictionaryStateRecord) -> bool,
) -> Result<()> {
    paths.validate()?;
    let file = paths.user(assets::USER_JOURNAL);
    if !file.exists() {
        return Ok(());
    }
    read_state(&file, emit).map_err(|error| match error {
        EngineError::Sqlite(_) => invalid_state(),
        other => other,
    })
}

fn read_state(file: &Path, emit: &mut dyn FnMut(&DictionaryStateRecord) -> bool) -> Result<()> {
    // SQLite may need to create WAL coordination files even for a reader, so the connection may write files, but `query_only` forbids changing the journal itself (DS:98-102).
    let mut connection = open_database(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.execute_batch("PRAGMA query_only=ON")?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let mut records = 0usize;
    {
        let mut rows = transaction.prepare(
            "SELECT dictionary,key,value,weight,display,operation,user_inserted,
                    length(CAST(dictionary AS BLOB)),length(CAST(key AS BLOB)),
                    length(CAST(value AS BLOB)),length(CAST(display AS BLOB)),
                    length(CAST(operation AS BLOB))
             FROM user_dictionary_operations ORDER BY dictionary,key,value",
        )?;
        let mut cursor = rows.query([])?;
        while let Some(row) = cursor.next()? {
            require(records < DEFAULT_MAXIMUM_RECORDS)?;
            require(
                row.get::<_, Option<i64>>(7)?
                    .is_some_and(|length| (0..=32).contains(&length))
                    && row
                        .get::<_, Option<i64>>(8)?
                        .is_some_and(|length| (0..=MAX_KEY_BYTES as i64).contains(&length))
                    && row
                        .get::<_, Option<i64>>(9)?
                        .is_some_and(|length| (0..=MAX_VALUE_BYTES as i64).contains(&length))
                    && row
                        .get::<_, Option<i64>>(10)?
                        .is_some_and(|length| (0..=MAX_VALUE_BYTES as i64).contains(&length))
                    && row
                        .get::<_, Option<i64>>(11)?
                        .is_some_and(|length| (0..=16).contains(&length)),
            )?;
            // 这一版不认识的种类（更新的版本写下的，降级后读到）仍让整份状态失败，不像回放那样跳过：云同步上传是整份替换云端快照，悄悄少掉这些行的快照传上去，会把别的设备的这些词从云端删掉。代价是降级的设备上依赖整份状态的功能（快照准备和激活、WebDAV 读本机词库）停到升级回去为止。
            let kind = PersonalDictionaryKind::from_journal_name(&row.get::<_, String>(0)?)
                .ok_or_else(invalid_state)?;
            // `sqlite3_column_int64` reads NULL as 0; legacy journals built without NOT NULL can hold one.
            let record = DictionaryStateRecord::Entry {
                kind,
                key: row.get(1)?,
                value: row.get(2)?,
                weight: row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                display: row.get(4)?,
                deleted: row.get::<_, String>(5)? == "delete",
                user_inserted: row.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
            };
            require(emit(&record))?;
            records += 1;
        }
    }
    for fixed in [true, false] {
        let mut rows = transaction.prepare(if fixed {
            "SELECT context_key,entry_key,value,position,
                    length(CAST(context_key AS BLOB)),length(CAST(entry_key AS BLOB)),
                    length(CAST(value AS BLOB))
             FROM fixed_candidate_positions ORDER BY context_key,entry_key,value"
        } else {
            "SELECT context_key,entry_key,value,selection_count,
                    length(CAST(context_key AS BLOB)),length(CAST(entry_key AS BLOB)),
                    length(CAST(value AS BLOB))
             FROM candidate_selection_state ORDER BY context_key,entry_key,value"
        })?;
        let mut cursor = rows.query([])?;
        while let Some(row) = cursor.next()? {
            require(records < DEFAULT_MAXIMUM_RECORDS)?;
            require(
                row.get::<_, Option<i64>>(4)?
                    .is_some_and(|length| (0..=MAX_KEY_BYTES as i64).contains(&length))
                    && row
                        .get::<_, Option<i64>>(5)?
                        .is_some_and(|length| (0..=MAX_KEY_BYTES as i64).contains(&length))
                    && row
                        .get::<_, Option<i64>>(6)?
                        .is_some_and(|length| (0..=MAX_VALUE_BYTES as i64).contains(&length)),
            )?;
            let context: String = row.get(0)?;
            let key: String = row.get(1)?;
            let value: String = row.get(2)?;
            let number = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
            let record = if fixed {
                DictionaryStateRecord::Position {
                    context,
                    key,
                    value,
                    position: number,
                }
            } else {
                DictionaryStateRecord::Selection {
                    context,
                    key,
                    value,
                    count: number,
                }
            };
            require(emit(&record))?;
            records += 1;
        }
    }
    transaction.commit()?;
    Ok(())
}

/// SHA-256 hex over `text("msime-local-dictionary-state-v1")` and every streamed record, where `text(s)` is `integer(len)` then the bytes and `integer` is a big-endian u64 (dictionary_revision.rs). Apple computes the same digest; keep the framing byte for byte.
///
/// 每次都完整读一遍日志。算完顺带把结果记进 [`cached_dictionary_state_revision`](crate::host::cached_dictionary_state_revision) 的缓存，所以准备、激活快照这些必须拿精确值的地方算出来的新结果，之后的预览也直接用上。
pub fn dictionary_state_revision(paths: &RuntimePaths) -> Result<String> {
    state_revision(paths, false, SystemTime::now)
}

/// 与 [`dictionary_state_revision`] 结果相同，但日志主文件和 `-wal`、`-journal` 旁路文件自上次完整计算以来都没变时，直接返回上次的结果，不打开 SQLite。
///
/// 宿主在每次失焦、每隔几秒的空闲轮询里都要拿这个修订号发布本机词库版本，日志动辄几十万行，每次都排序全表扫描再做 SHA-256，低端机上就是持续的耗电和发热，而绝大多数时候日志根本没动。判断“没动”只看 stat：长度、修改时间，unix 上再加设备号、inode 和状态改变时间。SQLite 的每次提交都会改主文件（回滚日志模式）或追加、重写 `-wal`（WAL 模式），所以内容变了这几项必然有一项变；检查点、换文件这类内容不变的改动只会多算一次，不会少算。长度为零的旁路文件里没有任何页，与不存在等价，按不存在处理，免得会话开关连接时建了又删的空 `-wal` 让缓存每次都失效。
///
/// 修改时间的精度有限（Linux 按时钟节拍取粗粒度时间，部分文件系统只到秒），同一个时间粒度里先 stat、后又写入的话 stat 可能完全一样。所以只有文件的最后改动离现在已经超过 [`REVISION_SETTLE`] 时才记缓存，跟 git 处理 racy-clean 索引是同一个思路：之后的任何写入都会带上比记下的更晚的时间戳。刚写过的日志每次都完整计算。stat 失败也一律完整计算、不记缓存。
pub fn cached_dictionary_state_revision(paths: &RuntimePaths) -> Result<String> {
    state_revision(paths, true, SystemTime::now)
}

/// `now` 只在要记缓存时才取：wasm32-unknown-unknown 上取系统时间会 panic，而那里 stat 本来就失败，走不到这一步。
fn state_revision(
    paths: &RuntimePaths,
    use_cache: bool,
    now: impl FnOnce() -> SystemTime,
) -> Result<String> {
    paths.validate()?;
    let journal = paths.user(assets::USER_JOURNAL);
    // 开始读日志之前取：读的过程中又有写入的话，之后再 stat 必然与它不同，不会拿这次的结果去回答。
    let stamp = JournalStamp::read(&journal);
    if use_cache {
        if let Some(stamp) = &stamp {
            let cache = revision_cache()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some((cached, revision)) = cache.get(&journal) {
                if cached == stamp {
                    return Ok(revision.clone());
                }
            }
        }
    }
    let mut revision = Revision::new();
    stream_dictionary_state(paths, &mut |record| {
        revision.record(record);
        true
    })?;
    let revision = revision.finish();
    if let Some(stamp) = stamp.filter(|stamp| stamp.settled(now())) {
        let mut cache = revision_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= REVISION_CACHE_LIMIT && !cache.contains_key(&journal) {
            cache.clear();
        }
        cache.insert(journal, (stamp, revision.clone()));
    }
    Ok(revision)
}

/// 日志文件最后一次改动要早于现在多久，这次算出的修订号才记进缓存，见 [`cached_dictionary_state_revision`]。两秒盖过 FAT 这类最粗的两秒时间精度。
pub(crate) const REVISION_SETTLE: Duration = Duration::from_secs(2);

/// 宿主进程里通常只有一份日志；准备快照时会多出暂存代次的日志，测试里是各自的临时目录。满了就整个清掉重来。
const REVISION_CACHE_LIMIT: usize = 16;

/// 按日志路径记下的 stat 和修订号。
fn revision_cache() -> &'static Mutex<HashMap<PathBuf, (JournalStamp, String)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (JournalStamp, String)>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// 日志主文件、`-wal`、`-journal` 各自的 stat，`None` 是不存在（旁路文件长度为零也算）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct JournalStamp([Option<FileStamp>; 3]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    length: u64,
    modified: SystemTime,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl JournalStamp {
    /// 任何一个文件 stat 失败（不存在除外）时是 `None`，这次不查也不记缓存。
    fn read(journal: &Path) -> Option<Self> {
        let side = |suffix: &str| {
            let mut name = journal.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        };
        Some(Self([
            FileStamp::read(journal, false)?,
            FileStamp::read(&side("-wal"), true)?,
            FileStamp::read(&side("-journal"), true)?,
        ]))
    }

    fn settled(&self, now: SystemTime) -> bool {
        let Some(horizon) = now.checked_sub(REVISION_SETTLE) else {
            return false;
        };
        self.0
            .iter()
            .flatten()
            .all(|file| file.last_change().is_some_and(|time| time < horizon))
    }
}

impl FileStamp {
    fn read(path: &Path, empty_is_absent: bool) -> Option<Option<Self>> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Some(None),
            Err(_) => return None,
        };
        if empty_is_absent && metadata.len() == 0 {
            return Some(None);
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok()?,
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }))
    }

    /// 修改时间与（unix 上）状态改变时间里较晚的一个；状态改变时间换算不了时是 `None`，不记缓存。
    fn last_change(&self) -> Option<SystemTime> {
        #[cfg(unix)]
        {
            let seconds = u64::try_from(self.changed.0).ok()?;
            let nanos = u32::try_from(self.changed.1).ok()?;
            let changed = SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, nanos))?;
            Some(self.modified.max(changed))
        }
        #[cfg(not(unix))]
        Some(self.modified)
    }
}

/// The framing of `dictionary_revision.rs` and `hash_dictionary_state` (bridge.cpp:441-466).
struct Revision(Sha256);

impl Revision {
    fn new() -> Self {
        let mut revision = Self(Sha256::new());
        revision.text(REVISION_DOMAIN);
        revision
    }

    fn integer(&mut self, value: u64) {
        self.0.update(value.to_be_bytes());
    }

    fn text(&mut self, value: &str) {
        self.integer(value.len() as u64);
        self.0.update(value.as_bytes());
    }

    /// Negative numbers are hashed as their two's-complement `u64`, the reference's `static_cast<uint64_t>`.
    fn record(&mut self, record: &DictionaryStateRecord) {
        match record {
            DictionaryStateRecord::Entry {
                kind,
                key,
                value,
                weight,
                display,
                deleted,
                user_inserted,
            } => {
                self.text("entry");
                self.text(kind.journal_name());
                self.text(key);
                self.text(value);
                self.integer(*weight as u64);
                self.text(display);
                self.integer(u64::from(*deleted));
                self.integer(u64::from(*user_inserted));
            }
            DictionaryStateRecord::Position {
                context,
                key,
                value,
                position,
            } => {
                self.text("position");
                self.text(context);
                self.text(key);
                self.text(value);
                self.integer(*position as u64);
            }
            DictionaryStateRecord::Selection {
                context,
                key,
                value,
                count,
            } => {
                self.text("selection");
                self.text(context);
                self.text(key);
                self.text(value);
                self.integer(*count as u64);
            }
        }
    }

    fn finish(self) -> String {
        hex::encode(self.0.finalize())
    }
}

/// Build a complete replacement in an exclusively created `generation/<content_id>` from `records`, consumed lazily. `None` from the iterator is verified EOF; an `Err` aborts. Duplicates and more than `maximum_records` records are rejected. Failure removes only the new directory (DS:144-231).
///
/// The journal lands in `generation/user` and the rebuilt dictionaries in `generation/user/dictionaries/<content_id>`; resources are copied afresh, so a replacement never inherits the dictionaries it replaces.
pub fn stage_dictionary_state(
    resources: &Path,
    generation: &Path,
    content_id: &str,
    records: &mut dyn Iterator<Item = Result<DictionaryStateRecord>>,
    maximum_records: usize,
) -> Result<RuntimePaths> {
    stage_dictionary_state_for(
        resources,
        generation,
        content_id,
        records,
        maximum_records,
        SchemeSet::ALL,
    )
}

/// [`stage_dictionary_state`]，词库按 `schemes` 准备（`prepare_runtime_paths_for`）：不读 `msime-pinyin.db` 的集合只复制 `msime-english.db`，记录照收，回放时只有英文行写进词库。
pub fn stage_dictionary_state_for(
    resources: &Path,
    generation: &Path,
    content_id: &str,
    records: &mut dyn Iterator<Item = Result<DictionaryStateRecord>>,
    maximum_records: usize,
    schemes: SchemeSet,
) -> Result<RuntimePaths> {
    require(resources.is_absolute() && generation.is_absolute())?;
    require(!roots_overlap(
        &weakly_canonical(resources)?,
        &weakly_canonical(generation)?,
    ))?;
    // Exclusive creation: an existing generation, published or not, is never touched (DS:150).
    match fs::create_dir(generation) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(invalid_state()),
        Err(error) => return Err(error.into()),
    }
    let staged = build_generation(
        resources,
        generation,
        content_id,
        records,
        maximum_records,
        schemes,
    );
    if staged.is_err() {
        // The directory is this call's own; the caller needs the error that stopped the staging, not whether its cleanup also failed (DS:225-230).
        let _ = fs::remove_dir_all(generation);
    }
    staged
}

fn build_generation(
    resources: &Path,
    generation: &Path,
    content_id: &str,
    records: &mut dyn Iterator<Item = Result<DictionaryStateRecord>>,
    maximum_records: usize,
    schemes: SchemeSet,
) -> Result<RuntimePaths> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(generation, fs::Permissions::from_mode(0o700))?;
    }
    let user = generation.join("user");
    fs::create_dir(&user)?;
    let journal = user.join(assets::USER_JOURNAL);
    // A connection of its own rather than the cached journal: this file is deleted with the directory if staging fails, and a cached handle would keep it open.
    let mut connection = open_database(
        &journal,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    ensure_schema(&connection).map_err(|_| invalid_state())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| invalid_state())?;
    {
        // Plain INSERTs: the primary keys and `UNIQUE(context_key,position)` reject duplicate identities and slots instead of letting a later record overwrite an earlier one.
        let mut entry = transaction
            .prepare("INSERT INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted) VALUES(?1,?2,?3,?4,?5,?6,?7)")
            .map_err(|_| invalid_state())?;
        let mut position = transaction
            .prepare("INSERT INTO fixed_candidate_positions(context_key,entry_key,value,position) VALUES(?1,?2,?3,?4)")
            .map_err(|_| invalid_state())?;
        let mut selection = transaction
            .prepare("INSERT INTO candidate_selection_state(context_key,entry_key,value,selection_count) VALUES(?1,?2,?3,?4)")
            .map_err(|_| invalid_state())?;
        let mut count = 0usize;
        for record in records {
            let record = record?;
            count += 1;
            require(count <= maximum_records)?;
            let inserted = match &record {
                DictionaryStateRecord::Entry {
                    kind,
                    key,
                    value,
                    weight,
                    display,
                    deleted,
                    user_inserted,
                } => {
                    require(
                        bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false),
                    )?;
                    require(bounded(display, MAX_VALUE_BYTES, true))?;
                    require((0..=MAX_STAGED_WEIGHT).contains(weight))?;
                    entry.execute(params![
                        kind.journal_name(),
                        key,
                        value,
                        if *deleted { "delete" } else { "upsert" },
                        weight,
                        display,
                        i64::from(*user_inserted),
                    ])
                }
                DictionaryStateRecord::Position {
                    context,
                    key,
                    value,
                    position: slot,
                } => {
                    require(
                        bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false),
                    )?;
                    require(bounded(context, MAX_KEY_BYTES, false))?;
                    require((1..=5).contains(slot))?;
                    position.execute(params![context, key, value, slot])
                }
                DictionaryStateRecord::Selection {
                    context,
                    key,
                    value,
                    count: selections,
                } => {
                    require(
                        bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false),
                    )?;
                    require(bounded(context, MAX_KEY_BYTES, false))?;
                    require((0..=MAX_STAGED_SELECTION_COUNT).contains(selections))?;
                    selection.execute(params![context, key, value, selections])
                }
            };
            inserted.map_err(|_| invalid_state())?;
        }
    }
    super::position_state::seed_display(&transaction, "main", None).map_err(|_| invalid_state())?;
    transaction.commit().map_err(|_| invalid_state())?;
    drop(connection);
    prepare_runtime_paths_for(
        resources,
        &user,
        &generation.join("cache"),
        content_id,
        schemes,
    )
}

/// [`merge_dictionary_state`](crate::host::merge_dictionary_state) 的结果：各类记录写进本机的条数，以及没写的条数和原因。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DictionaryStateMerge {
    /// 写进来的学习调权（`user_inserted = 0` 的 upsert）和删除记录。
    pub entries: usize,
    /// 写进来的固定位置。
    pub positions: usize,
    /// 新增或调大的选词计数。
    pub selections: usize,
    /// 本机已有、按规则保留本机的记录：同一个词本机已有日志行，同一个词或同一个位置本机已固定，本机的选词计数不小于记录里的。
    pub kept: usize,
    /// 用户自己的词（`user_inserted = 1` 的 upsert）。这里不写，由调用方经个人词库队列合并。
    pub words: usize,
    /// 这一代存不下的记录：没有中文词库的版本里的非英文行、编码拼不出拼音表名或词库里没有那张表的行、权重低于 1 的拼音调权（回放同样跳过它）。
    pub skipped: usize,
}

/// 把 `records`（一份词库状态，通常是本地备份里的快照）合并进本机正在用的日志和词库，而不是像 [`stage_dictionary_state`] 那样另建一代整份替换。全部在一个 IMMEDIATE 事务里完成，任何一条记录不合规、读流失败或写库出错（磁盘满、I/O 失败等）都整体回滚。
///
/// 合并规则是本机优先：学习调权和删除记录只在本机日志里还没有这个词（同一 `dictionary,key,value`）时写入，写法与个人词库编辑相同（先改工作词库，再记日志，`user_inserted` 照记录保留）；固定位置在本机既没有固定这个词、这个位置也没被占用时才写入；选词计数取两边较大的那个。用户自己的词不在这里写，只计数。`main_dictionary` 为假（代次里没有 `msime-pinyin.db`）时只写英文行，其余跳过。
///
/// 调用方必须持有词库的独占维护权：这里直接改工作词库，与会话的写入不能并发。
pub fn merge_dictionary_state(
    paths: &RuntimePaths,
    main_dictionary: bool,
    records: &mut dyn Iterator<Item = Result<DictionaryStateRecord>>,
    maximum_records: usize,
) -> Result<DictionaryStateMerge> {
    use super::personal::open_edit_connection;
    use rusqlite::OptionalExtension;

    paths.validate()?;
    let mut connection = open_edit_connection(paths, main_dictionary)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut merge = DictionaryStateMerge::default();
    {
        let mut existing = transaction.prepare(
            "SELECT 1 FROM personal_journal.user_dictionary_operations WHERE dictionary=?1 AND key=?2 AND value=?3",
        )?;
        let mut journal = transaction.prepare(
            "INSERT INTO personal_journal.user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )?;
        // 同一个词已固定，或同一个位置已被占用，都由主键和 `UNIQUE(context_key,position)` 拒绝，`OR IGNORE` 让本机的那条留下。
        let mut position = transaction.prepare(
            "INSERT OR IGNORE INTO personal_journal.fixed_candidate_positions(context_key,entry_key,value,position) VALUES(?1,?2,?3,?4)",
        )?;
        let mut selection = transaction.prepare(
            "INSERT INTO personal_journal.candidate_selection_state(context_key,entry_key,value,selection_count) VALUES(?1,?2,?3,?4) ON CONFLICT(context_key,entry_key,value) DO UPDATE SET selection_count=excluded.selection_count WHERE excluded.selection_count>selection_count",
        )?;
        let mut count = 0usize;
        for record in records {
            let record = record?;
            count += 1;
            require(count <= maximum_records)?;
            match &record {
                DictionaryStateRecord::Entry {
                    kind,
                    key,
                    value,
                    weight,
                    display,
                    deleted,
                    user_inserted,
                } => {
                    require(
                        bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false)
                            && bounded(display, MAX_VALUE_BYTES, true)
                            && (0..=MAX_STAGED_WEIGHT).contains(weight),
                    )?;
                    if *user_inserted && !*deleted {
                        merge.words += 1;
                        continue;
                    }
                    if (!main_dictionary && *kind != PersonalDictionaryKind::English)
                        || (!*deleted && *kind == PersonalDictionaryKind::Pinyin && *weight < 1)
                    {
                        merge.skipped += 1;
                        continue;
                    }
                    let name = kind.journal_name();
                    if existing
                        .query_row(params![name, key, value], |_| Ok(()))
                        .optional()?
                        .is_some()
                    {
                        merge.kept += 1;
                        continue;
                    }
                    let (key_bytes, value_bytes) = (key.as_bytes(), value.as_bytes());
                    // 编码拼不出表名（`Ok(false)`），或这一代词库里没有那张表（准备语句时报 no such table，什么也没执行），这一行就存不下，计入 skipped。别的 SQL 错误（磁盘满、I/O 失败、库损坏、约束）照常上抛，整个合并回滚，调用方留着待合并的文件下次再试，而不是把没写进去的记录当成跳过。
                    let applied = apply_entry(
                        &transaction,
                        *kind,
                        key_bytes,
                        value_bytes,
                        *deleted,
                        *weight,
                        display.as_bytes(),
                    );
                    let applied = match applied {
                        Ok(applied) => applied,
                        Err(error) if missing_table(&error) => false,
                        Err(error) => return Err(error.into()),
                    };
                    if !applied {
                        merge.skipped += 1;
                        continue;
                    }
                    journal.execute(params![
                        name,
                        key,
                        value,
                        if *deleted { "delete" } else { "upsert" },
                        weight,
                        display,
                        i64::from(*user_inserted),
                    ])?;
                    merge.entries += 1;
                }
                DictionaryStateRecord::Position {
                    context,
                    key,
                    value,
                    position: slot,
                } => {
                    require(
                        bounded(context, MAX_KEY_BYTES, false)
                            && bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false)
                            && (1..=5).contains(slot),
                    )?;
                    let already_present = transaction.query_row(
                        "SELECT EXISTS(SELECT 1 FROM personal_journal.fixed_candidate_position_state WHERE context_key=?1 AND entry_key=?2 AND value=?3)",
                        params![context, key, value],
                        |row| row.get::<_, bool>(0),
                    )?;
                    if !already_present
                        && position.execute(params![context, key, value, slot])? == 1
                    {
                        merge.positions += 1;
                    } else {
                        merge.kept += 1;
                    }
                }
                DictionaryStateRecord::Selection {
                    context,
                    key,
                    value,
                    count: selections,
                } => {
                    require(
                        bounded(context, MAX_KEY_BYTES, false)
                            && bounded(key, MAX_KEY_BYTES, false)
                            && bounded(value, MAX_VALUE_BYTES, false)
                            && (0..=MAX_STAGED_SELECTION_COUNT).contains(selections),
                    )?;
                    if selection.execute(params![context, key, value, selections])? == 1 {
                        merge.selections += 1;
                    } else {
                        merge.kept += 1;
                    }
                }
            }
        }
    }
    super::position_state::seed_display(&transaction, "personal_journal", None)?;
    transaction.commit()?;
    Ok(merge)
}

/// 整份换上云端快照时（host-api 的云同步「下载」激活），把旧的一代 `active` 日志里 `kinds` 这几种词库的行并进新的一代 `staged`。这几种是云同步还不收的（新世纪五笔）：云端快照里没有它们，不并过来的话每一次下载都会把它们删掉，连用户自己的词在内，而 [`merge_dictionary_state`] 不写用户自己的词。
///
/// 规则：新的一代日志里已有同一个词（`dictionary,key,value`）时保留新的一代；其余的行连同 `operation`、`weight`、`display`、`user_inserted`、`updated_at` 原样写进日志，并按回放的写法改工作词库（与 [`merge_dictionary_state`] 相同）。这一代没有那张表（还没并进新世纪表的代次，或没有 `msime-pinyin.db` 的版本）时只写日志，码表并进来后的那次回放再写（`generation::merge_downloaded_wubi`）；编码存不进去的行和 `operation` 不认识的行跳过。全部在一个 IMMEDIATE 事务里，写库出错整体回滚。旧的一代没有日志、或日志里没有这几种的行时不打开新的一代。返回写进来的行数。
///
/// 调用方必须持有词库的独占维护权，新的一代还没换入。
pub fn carry_dictionary_rows(
    active: &RuntimePaths,
    staged: &RuntimePaths,
    main_dictionary: bool,
    kinds: &[PersonalDictionaryKind],
) -> Result<usize> {
    carry_dictionary_rows_filtered(active, staged, main_dictionary, kinds, false)
}

/// `learning_only` 只搬调权和删除；用户词仍由云端快照决定。
pub(super) fn carry_dictionary_rows_filtered(
    active: &RuntimePaths,
    staged: &RuntimePaths,
    main_dictionary: bool,
    kinds: &[PersonalDictionaryKind],
    learning_only: bool,
) -> Result<usize> {
    use super::personal::open_edit_connection;
    use rusqlite::OptionalExtension;

    active.validate()?;
    staged.validate()?;
    let source = active.user(assets::USER_JOURNAL);
    if kinds.is_empty() || !source.exists() {
        return Ok(0);
    }
    // 先把要带的行读出来，再打开新的一代：大多数用户没有这几种的行，什么也不碰。
    let mut rows = Vec::new();
    {
        let connection = open_database(&source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut statement = connection.prepare(
            "SELECT key,value,operation,weight,display,user_inserted,updated_at
             FROM user_dictionary_operations WHERE dictionary=?1
             AND (?2=0 OR operation='delete' OR user_inserted=0)
             AND (?2=0 OR dictionary!='pinyin' OR operation='delete' OR weight>0)
             ORDER BY updated_at,rowid",
        )?;
        for kind in kinds {
            let mut cursor = statement.query(params![kind.journal_name(), learning_only])?;
            while let Some(row) = cursor.next()? {
                let operation: String = row.get(2)?;
                if operation != "upsert" && operation != "delete" {
                    continue;
                }
                rows.push((
                    *kind,
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    operation,
                    row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<i64>>(5)?.unwrap_or(0),
                    row.get::<_, Option<i64>>(6)?,
                ));
            }
        }
    }
    if rows.is_empty() {
        return Ok(0);
    }
    let mut connection = open_edit_connection(staged, main_dictionary)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut carried = 0usize;
    {
        let mut existing = transaction.prepare(
            "SELECT 1 FROM personal_journal.user_dictionary_operations WHERE dictionary=?1 AND key=?2 AND value=?3",
        )?;
        let mut journal = transaction.prepare(
            "INSERT INTO personal_journal.user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,COALESCE(?8,unixepoch()))",
        )?;
        for (kind, key, value, operation, weight, display, user_inserted, updated_at) in &rows {
            let name = kind.journal_name();
            if existing
                .query_row(params![name, key, value], |_| Ok(()))
                .optional()?
                .is_some()
            {
                continue;
            }
            let applied = match apply_entry(
                &transaction,
                *kind,
                key.as_bytes(),
                value.as_bytes(),
                operation == "delete",
                *weight,
                display.as_bytes(),
            ) {
                Ok(applied) => applied,
                // 没有那张表时行照样记进日志，回放在表并进来以后再写；回放对没有表的行同样只是跳过，不会因此失败。
                Err(error) if missing_table(&error) => true,
                Err(error) => return Err(error.into()),
            };
            if !applied {
                continue;
            }
            journal.execute(params![
                name,
                key,
                value,
                operation,
                weight,
                display,
                user_inserted,
                updated_at
            ])?;
            carried += 1;
        }
    }
    transaction.commit()?;
    Ok(carried)
}

/// 按回放的写法把一行改进工作词库（`transaction` 是 `open_edit_connection` 打开的连接）：编码拼不出表名时 `Ok(false)`，这一代没有那张表时是准备语句报的 no such table（[`missing_table`]）。
pub(super) fn apply_entry(
    transaction: &rusqlite::Connection,
    kind: PersonalDictionaryKind,
    key: &[u8],
    value: &[u8],
    deleted: bool,
    weight: i64,
    display: &[u8],
) -> rusqlite::Result<bool> {
    use super::replay::{apply_english, apply_pinyin, apply_simple};
    match kind {
        PersonalDictionaryKind::Pinyin => apply_pinyin(transaction, key, value, deleted, weight),
        PersonalDictionaryKind::Wubi
        | PersonalDictionaryKind::Wubi98
        | PersonalDictionaryKind::WubiXsj => apply_simple(
            transaction,
            kind.wubi_table().unwrap_or_default(),
            key,
            value,
            deleted,
            weight,
        ),
        PersonalDictionaryKind::QuickPhrase => {
            apply_simple(transaction, "quick_parases", key, value, deleted, weight)
        }
        PersonalDictionaryKind::English => {
            apply_english(transaction, key, value, deleted, weight, display)
        }
        // 粤语词没有工作表：用户自己加的和打字造的词由 `merge_dictionary_state` 按词计数；删除留下的墓碑和调频写下的权重不进快照，计入 skipped。
        PersonalDictionaryKind::Cantonese => Ok(false),
    }
}

/// 把粤语行（用户加的和打字造的词，以及调频学到的权重）写进 `paths` 的日志，日志里已有同一个词（同一 `dictionary,key,value`）的保留已有的那一行，返回写进去的条数。`user_inserted` 照原样写：学到的权重仍不进「我的词条」。
///
/// 粤语词没有工作表，日志就是它们存放的地方，而词库快照（云同步和本地备份共用的格式）装不下它们，所以 [`stage_dictionary_state`] 整份建出来的新一代里没有它们。宿主激活新一代前用 [`stream_dictionary_state`] 从旧的一代读出来，经这里写进新的一代；不这样做，用户加的粤语词和粤语学到的东西就随旧的一代一起被换掉，云端和备份里都没有，再也取不回来（#10544）。
///
/// `words` 里只能是粤语的、没删的词条，别的记录报 `INVALID_DICTIONARY_STATE`；编码、词或权重超出日志上限的词条跳过不写，不让一条坏行挡住整次激活。全部在一个 IMMEDIATE 事务里，写库失败整体回滚。调用方必须持有独占维护权。
pub fn add_cantonese_words(paths: &RuntimePaths, words: &[DictionaryStateRecord]) -> Result<usize> {
    paths.validate()?;
    if words.is_empty() {
        return Ok(0);
    }
    // A connection of its own, as `build_generation` opens: the caller is about to move this generation into place, and a cached handle would keep the file open.
    let mut connection = open_database(
        &paths.user(assets::USER_JOURNAL),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    ensure_schema(&connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut added = 0usize;
    {
        let mut insert = transaction.prepare(
            "INSERT OR IGNORE INTO user_dictionary_operations(dictionary,key,value,operation,weight,display,user_inserted) VALUES(?1,?2,?3,'upsert',?4,?5,?6)",
        )?;
        for word in words {
            let DictionaryStateRecord::Entry {
                kind: PersonalDictionaryKind::Cantonese,
                key,
                value,
                weight,
                display,
                deleted: false,
                user_inserted,
            } = word
            else {
                return Err(invalid_state());
            };
            if !(bounded(key, MAX_KEY_BYTES, false)
                && bounded(value, MAX_VALUE_BYTES, false)
                && bounded(display, MAX_VALUE_BYTES, true)
                && (0..=MAX_STAGED_WEIGHT).contains(weight))
            {
                continue;
            }
            added += insert.execute(params![
                PersonalDictionaryKind::Cantonese.journal_name(),
                key,
                value,
                weight,
                display,
                i64::from(*user_inserted),
            ])?;
        }
    }
    transaction.commit()?;
    Ok(added)
}

/// 语句准备时报「没有这张表」：SQLite 对它用通用的 `SQLITE_ERROR`，只能看消息区分。这时语句一条也没执行，跳过这一行不会留下半截修改。
pub(super) fn missing_table(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, Some(message))
            if failure.code == rusqlite::ErrorCode::Unknown && message.starts_with("no such table")
    )
}

/// Non-empty unless `allow_empty`, at most `maximum` bytes and free of NUL (DS:82-86); `String` already guarantees UTF-8.
fn bounded(text: &str, maximum: usize, allow_empty: bool) -> bool {
    (allow_empty || !text.is_empty()) && text.len() <= maximum && !text.contains('\0')
}

#[cfg(test)]
mod tests;
