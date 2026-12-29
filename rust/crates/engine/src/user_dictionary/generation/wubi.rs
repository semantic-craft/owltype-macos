//! Inspect split Wubi tables and replay interrupted merges.

use super::inspection::check_dictionary_format;
use super::paths::is_real_file;
use super::{
    assets, diagnostics, index_reverse_lookup, open_database, replay_into, Connection, EngineError,
    GenerationDictionaries, OpenFlags, Path, Result, RuntimePaths,
};

/// `msime-wubi.db` 里单独发布、准备代次时并回工作主词库的五笔码表。逐表并入：旧的发布没有 `wubixsj`，之后下载的码表带着它时只补这一张。
const SPLIT_WUBI_TABLES: [&str; 3] = ["wubi86", "wubi98", "wubixsj"];

/// 建会话时把下载的码表并进代次（[`merge_downloaded_wubi`]）后、回放日志完成前，工作主词库里留着的标记表。与并进来的表在同一个事务里建，回放成功后删掉：回放失败（例如另一个进程占着写锁）时表已经在了，下一次建会话看到它就再回放一遍，不会因为表都在了就再也不回放。
pub(super) const WUBI_REPLAY_PENDING: &str = "msime_wubi_replay_pending";

/// 资源目录不带 `msime-wubi.db`、五笔码表来自宿主另行下载的那份 `wubi`（`EngineOptions::wubi_dictionary`，macOS 的 `wubi` 资源包）时，把它并进代次的工作主词库，再回放一遍日志：准备代次时码表还不在，日志里的五笔行被跳过（`replay`），并进来之后才有地方写。返回是否并入了码表。
///
/// `wubi` 里的五笔表工作主词库都已经有了、代次就是资源目录（只读布局）、没有工作主词库（不读拼音库的版本），或者 `wubi` 不是普通文件 `msime-wubi.db` 时什么也不做。逐表判断：代次是用旧的码表准备的（有 `wubi86`/`wubi98`、没有 `wubixsj`），之后下载的码表带着新世纪表时只并入这一张，已有的表和学到的权重不动。表都在时只读两个文件的 schema，所以每次建会话都调用也不贵。
///
/// 并表和回放不在同一个事务里：并进来的表先提交，回放另开连接。所以并表时在同一个事务里留下 [`WUBI_REPLAY_PENDING`]，回放成功后才删掉；回放失败（另一个进程占着写锁超时等）时下一次建会话看到它，表都在了也再回放一遍，日志里这几张表的学习和个人词不会一直写不进去。
pub(crate) fn merge_downloaded_wubi(paths: &RuntimePaths, wubi: &Path) -> Result<bool> {
    let Some(lacking) = downloaded_wubi_work(paths, wubi)? else {
        return Ok(false);
    };
    let Some(directory) = wubi.parent() else {
        return Ok(false);
    };
    let main_db = paths.dictionary(assets::MAIN_DICTIONARY);
    if lacking {
        merge_split_wubi_marked(directory, &main_db, true)?;
    }
    // 有工作主词库的代次一定也有英文库（读主库的集合要求它）。
    let dictionaries = GenerationDictionaries {
        main: true,
        english: true,
    };
    replay_into(paths, &paths.dictionaries, dictionaries)?;
    // 删不掉标记只是下一次建会话再回放一遍：回放按日志重写，结果相同。所以只记下来，不当作并表失败，照常建反查索引、报告已并入。
    if let Err(error) =
        open_database(&main_db, OpenFlags::SQLITE_OPEN_READ_WRITE).and_then(|connection| {
            connection
                .execute_batch(&format!("DROP TABLE IF EXISTS \"{WUBI_REPLAY_PENDING}\""))
                .map_err(Into::into)
        })
    {
        crate::logging::warn(format_args!(
            "wubi replay marker not dropped, the next session replays again: {error}"
        ));
    }
    index_reverse_lookup(&paths.dictionaries, dictionaries);
    Ok(true)
}

/// [`merge_downloaded_wubi`] 对 `wubi` 要做的事：`None` 是什么也不做（条件见那里）；`Some(true)` 是还缺表，要并表再回放；`Some(false)` 是表都在、只是上一次的回放没做完（[`WUBI_REPLAY_PENDING`]），要再回放。只读两个文件的 schema。
fn downloaded_wubi_work(paths: &RuntimePaths, wubi: &Path) -> Result<Option<bool>> {
    let main_db = paths.dictionary(assets::MAIN_DICTIONARY);
    if paths.dictionaries == paths.resources
        || !is_real_file(&main_db)
        || wubi.file_name() != Some(std::ffi::OsStr::new(assets::WUBI_DICTIONARY))
        || !is_real_file(wubi)
        || wubi.parent().is_none()
    {
        return Ok(None);
    }
    let mut present = tables_present(
        &main_db,
        &[
            SPLIT_WUBI_TABLES[0],
            SPLIT_WUBI_TABLES[1],
            SPLIT_WUBI_TABLES[2],
            WUBI_REPLAY_PENDING,
        ],
    )
    .map_err(|error| {
        EngineError::failed(format!("cannot read {}: {error}", assets::MAIN_DICTIONARY))
    })?;
    let pending = present.contains(&WUBI_REPLAY_PENDING);
    present.retain(|table| *table != WUBI_REPLAY_PENDING);
    let lacking = lacks_offered_tables(&present, wubi);
    Ok((pending || lacking).then_some(lacking))
}

/// [`merge_downloaded_wubi`] 对 `wubi` 还有没有事要做（并表或回放）。为假时它只做几次 schema 读取，在输入线程上调用也不贵；为真时那是几十秒级的写入（安卓模拟器上 142 MB 的码表要 18–25 秒），宿主应在输入线程之外做完。主词库读不了是错误。
pub(crate) fn downloaded_wubi_pending(paths: &RuntimePaths, wubi: &Path) -> Result<bool> {
    Ok(downloaded_wubi_work(paths, wubi)?.is_some())
}

/// `database` 里有 [`SPLIT_WUBI_TABLES`] 中的哪几张表。
fn split_wubi_tables(database: &Path) -> rusqlite::Result<Vec<&'static str>> {
    tables_present(database, &SPLIT_WUBI_TABLES)
}

/// `database` 里有 `tables` 中的哪几张表，只读打开。
fn tables_present(database: &Path, tables: &[&'static str]) -> rusqlite::Result<Vec<&'static str>> {
    let path = crate::paths::sqlite_read_only_path_no_follow(database)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    let connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut present = Vec::new();
    for table in tables {
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            present.push(*table);
        }
    }
    Ok(present)
}

/// 工作主词库 `main_db` 是否还缺下载的码表 `wubi` 里有的五笔表。一张五笔表都没有时为真，不看 `wubi`（与并入时一样，读不了它由并入去报告）；三张都在时为假；只有一部分时看 `wubi` 里有没有它缺的那几张，`wubi` 读不了按不缺算。主词库读不了是错误。
pub(crate) fn lacks_split_wubi_tables(main_db: &Path, wubi: &Path) -> Result<bool> {
    let present = split_wubi_tables(main_db).map_err(|error| {
        EngineError::failed(format!("cannot read {}: {error}", assets::MAIN_DICTIONARY))
    })?;
    Ok(lacks_offered_tables(&present, wubi))
}

/// [`lacks_split_wubi_tables`] 的判断，`present` 是工作主词库里已有的五笔表。
fn lacks_offered_tables(present: &[&str], wubi: &Path) -> bool {
    if present.is_empty() {
        return true;
    }
    if present.len() == SPLIT_WUBI_TABLES.len() {
        return false;
    }
    split_wubi_tables(wubi)
        .map(|offered| offered.iter().any(|table| !present.contains(table)))
        .unwrap_or(false)
}

/// 词库发布把五笔码表单独放在只读的 `msime-wubi.db` 里，`msime-pinyin.db` 不再含 `wubi86`/`wubi98`/`wubixsj`。五笔的学习调序、删词、个人词典编辑与日志回放都写代次里的工作主词库，五笔 provider 也从它读，所以准备代次（以及重置学习数据）时把这些表连同索引并回工作副本：读写落在同一个文件上，学到的权重立即可见。逐表处理：资源目录没有 `msime-wubi.db`（旧的合并发布）时不动；`msime-wubi.db` 里没有的表（旧的发布没有 `wubixsj`）跳过；工作副本里已有的同名表不动，只补缺的那几张。
pub(crate) fn merge_split_wubi(resources: &Path, main_db: &Path) -> Result<()> {
    merge_split_wubi_marked(resources, main_db, false)
}

fn sqlite_read_only_uri(path: &Path) -> rusqlite::Result<String> {
    let text = path
        .to_str()
        .ok_or_else(|| rusqlite::Error::InvalidPath(path.to_owned()))?;
    let mut encoded = String::with_capacity(text.len() + 16);
    encoded.push_str("file:");
    #[cfg(windows)]
    let text = {
        let replaced = text.replace('\\', "/");
        if !replaced.starts_with('/') {
            encoded.push('/');
        }
        replaced
    };
    for ch in text.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3f"),
            '#' => encoded.push_str("%23"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?mode=ro");
    Ok(encoded)
}

/// [`merge_split_wubi`]；`mark_replay` 为真且确实并进了表时，在同一个事务里建 [`WUBI_REPLAY_PENDING`]，由调用方回放成功后删掉。
fn merge_split_wubi_marked(resources: &Path, main_db: &Path, mark_replay: bool) -> Result<()> {
    let source = resources.join(assets::WUBI_DICTIONARY);
    if !is_real_file(&source) {
        return Ok(());
    }
    check_dictionary_format(&source, assets::WUBI_DICTIONARY)?;
    let merged = (|| -> rusqlite::Result<()> {
        let source = crate::paths::sqlite_read_only_path_no_follow(&source)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        let main_db = crate::paths::sqlite_path_no_follow(main_db)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        let source_uri = sqlite_read_only_uri(&source)?;
        let mut output = Connection::open_with_flags(
            &main_db,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        output.busy_timeout(std::time::Duration::ZERO)?;
        output.execute("ATTACH DATABASE ?1 AS wubi_source", [source_uri.as_str()])?;
        let copy_result = (|| -> rusqlite::Result<()> {
            let transaction = output.transaction()?;
            let mut added = false;
            for table in SPLIT_WUBI_TABLES {
                let present: bool = transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name=?1)",
                    [table],
                    |row| row.get(0),
                )?;
                if present {
                    continue;
                }
                let schema = transaction
                    .prepare("SELECT sql FROM wubi_source.sqlite_master WHERE tbl_name=?1 AND sql IS NOT NULL ORDER BY type='index', rowid")?
                    .query_map([table], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let Some((create, indexes)) = schema.split_first() else {
                    continue;
                };
                transaction.execute_batch(create)?;
                let columns: Vec<String> = {
                    let select = transaction
                        .prepare(&format!("SELECT rowid,* FROM wubi_source.\"{table}\""))?;
                    select
                        .column_names()
                        .map(|name| format!("\"{}\"", name.replace('"', "\"\"")))
                        .collect()
                };
                let column_list = columns.join(",");
                transaction.execute_batch(&format!(
                    "INSERT INTO main.\"{table}\"({column_list}) SELECT {column_list} FROM wubi_source.\"{table}\""
                ))?;
                for index in indexes {
                    transaction.execute_batch(index)?;
                }
                transaction.execute_batch(&format!("ANALYZE main.\"{table}\""))?;
                added = true;
            }
            if mark_replay && added {
                transaction.execute_batch(&format!(
                    "CREATE TABLE IF NOT EXISTS main.\"{WUBI_REPLAY_PENDING}\"(pending INTEGER)"
                ))?;
            }
            transaction.commit()
        })();
        let detach_result = output.execute_batch("DETACH DATABASE wubi_source");
        copy_result.and(detach_result)
    })();
    merged.map_err(|_| {
        EngineError::failed(format!(
            "{}{}",
            diagnostics::RUNTIME_COPY_FAILED,
            source.display()
        ))
    })
}
