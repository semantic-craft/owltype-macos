//! 代次准备（core-session.md §12、data-formats.md §3、`runtime_paths.cpp:116-182`）：`user_data/dictionaries/<content id>` 里是经 backup API 复制的 `msime-pinyin.db` 与 `msime-english.db`（资源单独发布的 `msime-wubi.db` 五笔码表并回前者），回放过用户日志，旁边还有 n-gram 表。不读 `msime-pinyin.db` 的方案集合（见 `SchemeSet::reads_main_dictionary`）准备的代次没有它；不要求 `msime-english.db` 的集合（见 `SchemeSet::requires_english_dictionary`）在资源目录没带它时，代次里也没有它。

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use lru::LruCache;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};

use crate::assets;
use crate::diagnostics;
use crate::error::{EngineError, Result};
use crate::paths::RuntimePaths;
use crate::types::SchemeSet;
use crate::user_dictionary::journal::{open_database, quarantine_corrupt_journal};
use crate::user_dictionary::replay::{replay, replay_english};
use crate::user_dictionary::reset::restore_interrupted_reset;
use crate::wubi::provider::{ensure_reverse_indexes, needs_reverse_indexes};

pub const MAX_CONTENT_ID_LENGTH: usize = 128;

mod copy;
mod inspection;
mod paths;
mod prefetch;
mod staging;
mod wubi;

use copy::{copy_database, write_private_file};
pub(crate) use inspection::{check_dictionary_format, check_read_only_layout};
use inspection::{
    inspect_main_dictionary, record_untouched_main_inspection, MainDictionaryInspection,
};
use paths::is_real_file;
pub use paths::{reject_redirected_directory, roots_overlap, weakly_canonical};
pub use prefetch::{advise_generation_page_cache, GenerationPrefetch};
#[cfg(test)]
use staging::sweep_abandoned_copies;
use staging::GENERATION_COPIES;
#[cfg(test)]
use wubi::WUBI_REPLAY_PENDING;
pub(crate) use wubi::{
    downloaded_wubi_pending, lacks_split_wubi_tables, merge_downloaded_wubi, merge_split_wubi,
};

pub(super) use copy::copy_private_file;
pub(super) use staging::stage_generation_copies;

/// 暂存目录名的后缀，见 [`prepare_runtime_paths_for`]。
const STAGE_SUFFIX: &str = ".incoming";

/// 清理时先把被丢下的暂存目录改名成这个后缀认领，再删。
const CLAIMED_STAGE_SUFFIX: &str = ".removing";

/// 暂存目录多久没有任何写入才算被丢下。真在准备的进程一直在写：复制约 200 MB 的词库、回放日志、建索引，最慢的设备上两次写入之间也只隔几十秒，一次完整准备在几分钟以内；一小时留出几十倍余量。代价是被杀留下的半截目录要等下一次在一小时后的准备才被删，期间只占空间，不再挡住准备。
const ABANDONED_STAGE_AGE: Duration = Duration::from_secs(60 * 60);

/// 校验代次 id（1 到 128 个 `[0-9A-Za-z_-]`）和三个互不重叠的绝对路径根，建好 `user_data` 和 `cache`，清掉被丢下的暂存目录，然后要么对已就绪的代次重新回放日志（补上它缺的 n-gram 表），要么在这次尝试独有的 `<id>.<随机串>.incoming` 里暂存、回放、写 `.ready` 再改名就位。暂存失败只删自己的目录；同一个代次被别的进程抢先发布时用那一份。
pub fn prepare_runtime_paths(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
) -> Result<RuntimePaths> {
    prepare_runtime_paths_for(resources, user_data, cache, content_id, SchemeSet::ALL)
}

/// 按会话允许的方案准备代次，资源目录只要有这些方案读的词库。`schemes` 读 `msime-pinyin.db`（[`SchemeSet::reads_main_dictionary`]，即含全拼、双拼或五笔）时与 [`prepare_runtime_paths`] 完全相同：`msime-pinyin.db` 和 `msime-english.db` 都必须在资源目录里，都复制进代次。不读它时（只有日文、韩语、越南语、藏文、粤语、注音、笔画这类方案）资源目录不必有它，代次里也没有它；这样的集合也不要求 `msime-english.db`（[`SchemeSet::requires_english_dictionary`]），资源目录带了它就复制进代次、日志只回放英文行（`replay_english`），没带就连它也没有、日志一行也不回放（记录留在日志里，以后带英文库的代次照样回放）。粤语、注音、笔画的语言库和日文模型不经过代次，会话从 `SessionOptions` 给的路径或资源目录直接读。
pub(crate) struct PreparedGeneration {
    pub(crate) paths: RuntimePaths,
    pub(crate) probed_table_exists: bool,
    pub(crate) freshly_staged: bool,
}

pub fn prepare_runtime_paths_for(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
    schemes: SchemeSet,
) -> Result<RuntimePaths> {
    Ok(prepare_runtime_paths_for_impl(
        resources, user_data, cache, content_id, schemes, false, None,
    )?
    .paths)
}

/// 与 [`prepare_runtime_paths_for`] 相同，但延迟合并拆分发布的 `msime-wubi.db`：
/// 拼音冷启动不必先复制 135 MB 五笔码表，待宿主真正启用五笔时再调用 [`ensure_wubi_merged`]。
pub fn prepare_runtime_paths_deferred_wubi(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
    schemes: SchemeSet,
) -> Result<RuntimePaths> {
    Ok(prepare_runtime_paths_for_impl(
        resources, user_data, cache, content_id, schemes, true, None,
    )?
    .paths)
}

pub(crate) fn prepare_runtime_paths_deferred_wubi_probing_table(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
    schemes: SchemeSet,
    probe_table: Option<&str>,
) -> Result<PreparedGeneration> {
    prepare_runtime_paths_for_impl(
        resources,
        user_data,
        cache,
        content_id,
        schemes,
        true,
        probe_table,
    )
}

/// 公开延迟并表入口：宿主在首次启用五笔时把 `wubi`（`msime-wubi.db`）并入工作主词库并回放日志、补反查索引。
pub fn ensure_wubi_merged(paths: &RuntimePaths, wubi: &Path) -> Result<bool> {
    merge_downloaded_wubi(paths, wubi)
}

fn prepare_runtime_paths_for_impl(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
    schemes: SchemeSet,
    defer_wubi: bool,
    probe_table: Option<&str>,
) -> Result<PreparedGeneration> {
    let main_dictionary = schemes.reads_main_dictionary();
    let english_required = main_dictionary || schemes.requires_english_dictionary();
    if !valid_content_id(content_id) {
        return Err(EngineError::invalid(
            diagnostics::INVALID_RUNTIME_CONTENT_ID,
        ));
    }
    let result = RuntimePaths {
        resources: resources.to_owned(),
        user_data: user_data.to_owned(),
        cache: cache.to_owned(),
        dictionaries: user_data.join("dictionaries").join(content_id),
    };
    result.validate()?;
    // Each root has a different lifetime, so validate before creating anything: clearing the cache must not delete durable data, and preparation must not write inside immutable resources (RP:126-128).
    let resource_root = weakly_canonical(resources)?;
    let user_root = weakly_canonical(user_data)?;
    let cache_root = weakly_canonical(cache)?;
    if roots_overlap(&resource_root, &user_root)
        || roots_overlap(&resource_root, &cache_root)
        || roots_overlap(&user_root, &cache_root)
    {
        return Err(EngineError::invalid(diagnostics::RUNTIME_ROOTS_OVERLAP));
    }
    reject_redirected_directory(user_data)?;
    reject_redirected_directory(cache)?;
    fs::create_dir_all(user_data)?;
    fs::create_dir_all(cache)?;
    reject_redirected_directory(user_data)?;
    reject_redirected_directory(cache)?;
    // 重置途中被杀时日志可能还挪在备份里，先放回来，否则下面会当作没有日志、从空日志开始。
    restore_interrupted_reset(&result.user(assets::USER_JOURNAL));
    // 不是数据库的日志会在下面的回放中每次启动都失败，让宿主永远无法启动；先把它挪开，从空日志开始。宿主 API 会在进入这里之前上报挪动结果；这里覆盖其余调用方。
    if let Some(moved) = quarantine_corrupt_journal(&result.user(assets::USER_JOURNAL))? {
        crate::logging::warn(format_args!(
            "user dictionary journal is not a database, moved aside to {}",
            moved.display()
        ));
    }

    let parent = user_data.join("dictionaries");
    sweep_abandoned_stages(&parent, SystemTime::now());

    let marker = result.dictionaries.join(assets::GENERATION_READY);
    if generation_ready(&marker)? {
        return open_ready_generation(
            result,
            resources,
            main_dictionary,
            english_required,
            defer_wubi,
            probe_table,
        );
    }
    // 旧版本曾经把代次目录直接建成最终名字，进程在写入词库或 n-gram 表时被杀会留下一个没有 `.ready` 的半成品。当前流程只写独有的 `.incoming`，所以这种目录不可能是当前准备中的目标；只在目录内容完全由已知代次文件组成时回收，避免误删用户放入的未知文件。
    remove_obviously_incomplete_generation(&result.dictionaries)?;
    // 回收后仍有同名目录（例如含未知文件）时不要让后面的 `rename` 把底层的“目录非空”错误泄露给宿主；重新检查一次，若另一方已经发布就绪代次则直接打开它。
    if fs::symlink_metadata(&result.dictionaries).is_ok() {
        if generation_ready(&marker)? {
            return open_ready_generation(
                result,
                resources,
                main_dictionary,
                english_required,
                defer_wubi,
                probe_table,
            );
        }
        return Err(EngineError::failed(
            diagnostics::INCOMPLETE_RUNTIME_GENERATION,
        ));
    }
    // 不要求英文库的集合有没有它，看资源目录里有没有这一项：符号链接之类也算有，交给下面的复制按原来的方式拒绝。
    let dictionaries = GenerationDictionaries {
        main: main_dictionary,
        english: english_required
            || fs::symlink_metadata(resources.join(assets::ENGLISH_DICTIONARY)).is_ok(),
    };

    fs::create_dir_all(&parent)?;
    // 每次尝试在 `<id>.<随机串>.incoming` 里暂存，目录由 `tempdir_in` 独占新建（同名已存在就换一个名字），两次准备绝不共用一个暂存目录，这是 RP:155-157 独占新建要保证的；名字每次不同，进程在中途被杀留下的暂存目录也就挡不住下一次准备，由 [`sweep_abandoned_stages`] 收拾。出错时 `TempDir` 被丢弃，只删这次自己的目录（RP:174-179）。
    let stage = tempfile::Builder::new()
        .prefix(&format!("{content_id}."))
        .suffix(STAGE_SUFFIX)
        .tempdir_in(&parent)?;
    let staged = (|| -> Result<(bool, bool)> {
        let mut main_inspection = MainDictionaryInspection::default();
        if main_dictionary {
            main_inspection = inspect_main_dictionary(
                &resources.join(assets::MAIN_DICTIONARY),
                assets::MAIN_DICTIONARY,
                probe_table,
            )?;
        }
        for name in dictionaries.names() {
            copy_database(&resources.join(name), &stage.path().join(name))?;
        }
        let mut needs_reverse_index = main_inspection.needs_reverse_indexes;
        let mut main_mutated = false;
        if main_dictionary && !defer_wubi {
            merge_split_wubi(resources, &stage.path().join(assets::MAIN_DICTIONARY))?;
            needs_reverse_index = true;
            main_mutated = true;
        }
        stage_generation_copies(resources, stage.path(), true)?;
        let journal_present = result.user(assets::USER_JOURNAL).exists();
        replay_into(&result, stage.path(), dictionaries)?;
        if journal_present {
            main_mutated = true;
        }
        if main_dictionary && needs_reverse_index {
            index_reverse_lookup_database(&stage.path().join(assets::MAIN_DICTIONARY));
            main_mutated = true;
        }
        write_private_file(
            &stage.path().join(assets::GENERATION_READY),
            format!("{content_id}\n").as_bytes(),
        )
        .map_err(|_| EngineError::failed(diagnostics::RUNTIME_FINALIZE_FAILED))?;
        // 只把整套做完的目录改名成代次，读的一方要么看不到代次，要么看到带 `.ready` 的完整代次。代次已经存在且非空时改名一定失败（Unix 报 `ENOTEMPTY`/`EEXIST`，Windows 报 `ERROR_DIR_NOT_EMPTY` 或拒绝访问），不会顶掉别人发布的代次。
        fs::rename(stage.path(), &result.dictionaries)?;
        Ok((main_inspection.probed_table_exists, !main_mutated))
    })();
    match staged {
        Ok((probed_table_exists, untouched_clone)) => {
            // 目录已经改名成代次，不能再让 `TempDir` 按原路径去删。
            let _ = stage.keep();
            if main_dictionary && untouched_clone {
                record_untouched_main_inspection(
                    &result.dictionary(assets::MAIN_DICTIONARY),
                    probe_table,
                    MainDictionaryInspection {
                        needs_reverse_indexes: false,
                        probed_table_exists,
                    },
                );
            }
            Ok(PreparedGeneration {
                paths: result,
                probed_table_exists,
                freshly_staged: true,
            })
        }
        Err(error) => {
            drop(stage);
            // 另一个进程同时在准备同一个代次并抢先发布了它（这次的改名因此失败），或者这次停顿太久、暂存目录被当作丢下的清掉了：用已经就绪的那一份，和一开始就看到它一样再回放一遍日志。
            if generation_ready(&marker).unwrap_or(false) {
                return open_ready_generation(
                    result,
                    resources,
                    main_dictionary,
                    english_required,
                    defer_wubi,
                    probe_table,
                );
            }
            Err(error)
        }
    }
}

/// 只读地打开别的进程已经准备好的代次：对 `user_data` 和代次目录没有写权限的宿主用（iOS 键盘没有完全访问时，App Group 只读）。校验与 [`prepare_runtime_paths_for`] 相同，只建可写的 `cache`；`user_data` 和代次一个字节也不写：不清暂存目录、不放回重置途中挪开的词库、不并五笔表、不补 n-gram 表、不建反查索引、不回放日志。
///
/// 代次还没准备、缺了这些步骤要补的东西（重置途中被杀挪开的主库、还没并进来的五笔表、资源目录带着而代次里没有的 n-gram 表），或者主库格式比这个引擎新，都报 `INCOMPLETE_RUNTIME_GENERATION`（格式报格式错误），调用方改用别的布局，而不是带着缺东西的代次建会话。日志不回放：准备这个代次的一方（App、有完全访问的键盘）已经回放过，学习本来也只经能写的一方落进代次。
pub fn open_prepared_runtime_paths_for(
    resources: &Path,
    user_data: &Path,
    cache: &Path,
    content_id: &str,
    schemes: SchemeSet,
) -> Result<RuntimePaths> {
    let main_dictionary = schemes.reads_main_dictionary();
    let english_required = main_dictionary || schemes.requires_english_dictionary();
    if !valid_content_id(content_id) {
        return Err(EngineError::invalid(
            diagnostics::INVALID_RUNTIME_CONTENT_ID,
        ));
    }
    let result = RuntimePaths {
        resources: resources.to_owned(),
        user_data: user_data.to_owned(),
        cache: cache.to_owned(),
        dictionaries: user_data.join("dictionaries").join(content_id),
    };
    result.validate()?;
    let resource_root = weakly_canonical(resources)?;
    let user_root = weakly_canonical(user_data)?;
    let cache_root = weakly_canonical(cache)?;
    if roots_overlap(&resource_root, &user_root)
        || roots_overlap(&resource_root, &cache_root)
        || roots_overlap(&user_root, &cache_root)
    {
        return Err(EngineError::invalid(diagnostics::RUNTIME_ROOTS_OVERLAP));
    }
    reject_redirected_directory(user_data)?;
    reject_redirected_directory(&result.dictionaries)?;
    reject_redirected_directory(cache)?;
    fs::create_dir_all(cache)?;
    reject_redirected_directory(cache)?;
    let incomplete = || EngineError::failed(diagnostics::INCOMPLETE_RUNTIME_GENERATION);
    if !generation_ready(&result.dictionaries.join(assets::GENERATION_READY))? {
        return Err(incomplete());
    }
    if main_dictionary {
        let main_db = result.dictionary(assets::MAIN_DICTIONARY);
        if !is_real_file(&main_db) {
            return Err(incomplete());
        }
        check_dictionary_format(&main_db, assets::MAIN_DICTIONARY)?;
        let wubi = resources.join(assets::WUBI_DICTIONARY);
        // 随包码表里有、工作主词库里还没并进来的五笔表（例如升级后新加的新世纪表）要等能写的一方准备代次时并入，只读的这边不能当它就绪。
        if is_real_file(&wubi) && lacks_split_wubi_tables(&main_db, &wubi)? {
            return Err(incomplete());
        }
    }
    if english_required && !is_real_file(&result.dictionary(assets::ENGLISH_DICTIONARY)) {
        return Err(incomplete());
    }
    if GENERATION_COPIES
        .iter()
        .any(|name| is_real_file(&resources.join(name)) && !is_real_file(&result.dictionary(name)))
    {
        return Err(incomplete());
    }
    Ok(result)
}

/// 代次目录里是不是一个普通文件的 `.ready`。目录、设备或符号链接不算完成的代次，也不跟随、不去替换它所在的代次。
fn generation_ready(marker: &Path) -> Result<bool> {
    match fs::symlink_metadata(marker) {
        Ok(metadata) if metadata.file_type().is_file() => Ok(true),
        Ok(_) => Err(EngineError::failed(
            diagnostics::INCOMPLETE_RUNTIME_GENERATION,
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// 打开已经就绪的代次：放回重置途中被杀时挪开的词库，检查要求的词库副本都在，补上五笔表、反查索引和后来才随资源发布的 n-gram 表，再把当前日志回放一遍。不要求的英文库在不在，以代次准备时有没有复制它为准。
fn open_ready_generation(
    result: RuntimePaths,
    resources: &Path,
    main_dictionary: bool,
    english_required: bool,
    defer_wubi: bool,
    probe_table: Option<&str>,
) -> Result<PreparedGeneration> {
    // 重置途中被杀时词库可能还挪在备份里，先放回来再看在不在，见 `restore_interrupted_reset`。
    if main_dictionary {
        restore_interrupted_reset(&result.dictionary(assets::MAIN_DICTIONARY));
        if !is_real_file(&result.dictionary(assets::MAIN_DICTIONARY)) {
            return Err(EngineError::failed(
                diagnostics::INCOMPLETE_RUNTIME_GENERATION,
            ));
        }
    }
    restore_interrupted_reset(&result.dictionary(assets::ENGLISH_DICTIONARY));
    let english = is_real_file(&result.dictionary(assets::ENGLISH_DICTIONARY));
    if english_required && !english {
        return Err(EngineError::failed(
            diagnostics::INCOMPLETE_RUNTIME_GENERATION,
        ));
    }
    let dictionaries = GenerationDictionaries {
        main: main_dictionary,
        english,
    };
    let mut main_inspection = MainDictionaryInspection::default();
    let mut needs_reverse_index = false;
    // 拆分五笔码表之后准备的代次也要有五笔表；表已在时这一步只读不写。没有工作主词库的代次没有地方放五笔表。
    if main_dictionary {
        let main_db = result.dictionary(assets::MAIN_DICTIONARY);
        // 代次里的主库副本带着来源文件的 `metadata`。就绪的代次可能是更新的引擎用更新格式的词库准备的（宿主降级后仍选着那份下载的词库更新），这里不查，会话就会照旧格式去读它。
        main_inspection = inspect_main_dictionary(&main_db, assets::MAIN_DICTIONARY, probe_table)?;
        needs_reverse_index = main_inspection.needs_reverse_indexes;
        if !defer_wubi {
            merge_split_wubi(resources, &main_db)?;
            needs_reverse_index = true;
        }
    }
    // A host can switch back to a previously prepared generation. Replay the current journal again so changes learned on a newer generation survive that switch (RP:143-144).
    replay_into(&result, &result.dictionaries, dictionaries)?;
    if main_dictionary && needs_reverse_index {
        index_reverse_lookup_database(&result.dictionary(assets::MAIN_DICTIONARY));
    }
    stage_generation_copies(resources, &result.dictionaries, false)?;
    Ok(PreparedGeneration {
        paths: result,
        probed_table_exists: main_inspection.probed_table_exists,
        freshly_staged: false,
    })
}

/// 清掉 `dictionaries` 下被丢下的暂存目录：准备途中被杀的进程留下的 `<id>.<随机串>.incoming`、旧版本固定名字的 `<id>.incoming`，以及上一次清理没删完的 `.removing`。每次准备都先做一遍，出什么错都不影响准备本身。
///
/// 暂存目录本身和里面每一项最近一次修改都早于 [`ABANDONED_STAGE_AGE`] 才算被丢下。不是自己的暂存目录无从判断主人是否还活着：引擎不能用文件锁（只有 client-base 知道 Android 上怎么锁，引擎不依赖它），进程号在 Linux 的不同 PID 命名空间之间、iOS 沙盒的 App 与扩展之间都不可靠，只剩“多久没写”这一条。被丢下的目录先改名成 `.removing` 认领再删：万一主人只是停顿太久（iOS 把 App 挂起在准备中途），它之后的写入和改名找不到原路径，只会让那次准备失败，不会把删到一半的目录发布成代次。
fn sweep_abandoned_stages(parent: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        if is_stage_name(name, CLAIMED_STAGE_SUFFIX) {
            // 已经认领的目录不会再被谁发布，不必等它变旧。
            if is_real_directory(&path) {
                let _ = fs::remove_dir_all(&path);
            }
            continue;
        }
        if !is_stage_name(name, STAGE_SUFFIX) || !abandoned(&path, now) {
            continue;
        }
        let mut claimed = name[..name.len() - STAGE_SUFFIX.len()].to_owned();
        claimed.push_str(CLAIMED_STAGE_SUFFIX);
        let claimed = parent.join(claimed);
        // Windows 上目录里还有打开的文件时改名失败，跳过即可。
        if fs::rename(&path, &claimed).is_ok() {
            let _ = fs::remove_dir_all(&claimed);
        }
    }
}

/// `<id><suffix>` 或 `<id>.<字母数字><suffix>`，`<id>` 是合法的代次 id。
fn is_stage_name(name: &str, suffix: &str) -> bool {
    let Some(stem) = name.strip_suffix(suffix) else {
        return false;
    };
    let (content_id, attempt) = match stem.split_once('.') {
        Some((content_id, attempt)) => (content_id, Some(attempt)),
        None => (stem, None),
    };
    valid_content_id(content_id)
        && attempt.is_none_or(|attempt| {
            !attempt.is_empty() && attempt.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

/// 暂存目录（不是符号链接）和里面每一项的修改时间都早于 `now - ABANDONED_STAGE_AGE`。读不到时间、时间在将来、或者读的同时有项目消失，都当作还有人在写。
fn abandoned(stage: &Path, now: SystemTime) -> bool {
    let Some(cutoff) = now.checked_sub(ABANDONED_STAGE_AGE) else {
        return false;
    };
    let untouched = |path: &Path| {
        fs::symlink_metadata(path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| modified < cutoff)
    };
    if !is_real_directory(stage) || !untouched(stage) {
        return false;
    }
    let Ok(entries) = fs::read_dir(stage) else {
        return false;
    };
    entries
        .into_iter()
        .all(|entry| entry.is_ok_and(|entry| untouched(&entry.path())))
}

fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_dir())
        .unwrap_or(false)
}

/// 回收旧版本留下的最终名字半成品。当前准备流程先写独有的 `.incoming`，再一次性改名并且先写 `.ready`，因此没有 `.ready` 的目录只可能来自旧流程或异常退出。未知文件一律保留并让调用方报告不完整，避免把用户文件当作词库删除。
fn remove_obviously_incomplete_generation(path: &Path) -> io::Result<()> {
    if !is_real_directory(path) {
        return Ok(());
    }
    let entries: Vec<_> = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
    if entries.is_empty()
        || entries.iter().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name == assets::GENERATION_READY
                || !entry.file_type().is_ok_and(|kind| kind.is_file())
                || ![
                    assets::MAIN_DICTIONARY,
                    assets::ENGLISH_DICTIONARY,
                    assets::BIGRAM_TABLE,
                    assets::TRIGRAM_TABLE,
                ]
                .contains(&name.as_ref())
        })
    {
        return Ok(());
    }
    fs::remove_dir_all(path)
}

fn valid_content_id(content_id: &str) -> bool {
    !content_id.is_empty()
        && content_id.len() <= MAX_CONTENT_ID_LENGTH
        && content_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// 代次里有哪些词库工作副本。有 `msime-pinyin.db` 时一定有 `msime-english.db`（读主库的方案集合也要求英文库）；只有不要求英文库、资源目录又没带它的集合，两者都没有。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GenerationDictionaries {
    main: bool,
    english: bool,
}

impl GenerationDictionaries {
    fn names(self) -> impl Iterator<Item = &'static str> {
        [
            (self.main, assets::MAIN_DICTIONARY),
            (self.english, assets::ENGLISH_DICTIONARY),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
    }
}

/// Replay the journal of `paths` into the dictionaries in `generation`; any failed row or error refuses the generation. 没有 `msime-pinyin.db` 的代次只回放英文行，两个库都没有的代次什么也不回放。
fn replay_into(
    paths: &RuntimePaths,
    generation: &Path,
    dictionaries: GenerationDictionaries,
) -> Result<()> {
    let journal = paths.user(assets::USER_JOURNAL);
    let english = generation.join(assets::ENGLISH_DICTIONARY);
    let replayed = if dictionaries.main {
        replay(
            &journal,
            &generation.join(assets::MAIN_DICTIONARY),
            &english,
        )
    } else if dictionaries.english {
        replay_english(&journal, &english)
    } else {
        return Ok(());
    };
    if replayed.failed != 0 || !replayed.error.is_empty() {
        return Err(EngineError::failed(format!(
            "{}{}",
            diagnostics::RUNTIME_REPLAY_FAILED,
            replayed.error
        )));
    }
    Ok(())
}

/// 给代次里每个词库副本（没有主库时只有英文词库，或者一个也没有）补上五笔反查索引（见 `wubi::provider::ensure_reverse_indexes`）。代次是用户可写的副本，资源目录保持只读、原样；索引不进日志，也不影响词库状态的摘要。
///
/// 只是提速，从不失败：建索引要写盘（约 1.3 MB 加回滚日志），磁盘满、文件只读或被别的进程长时间锁住时记一条日志、照常用没有索引的副本，反查仍然正确，只是慢。这里报错会让宿主起不来。新词库在 dict-builder 里就带着同名索引，这里只为旧词库和旧代次补建。
fn index_reverse_lookup(generation: &Path, dictionaries: GenerationDictionaries) {
    if dictionaries.main {
        index_reverse_lookup_database(&generation.join(assets::MAIN_DICTIONARY));
    }
}

fn index_reverse_lookup_database(database: &Path) {
    let needs_index = open_database(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|connection| needs_reverse_indexes(&connection).map_err(Into::into));
    match needs_index {
        Ok(false) => return,
        Ok(true) => {}
        Err(error) => {
            crate::logging::warn(format_args!(
                "wubi reverse lookup index unavailable in {}, lookups stay unindexed: {error}",
                database.display()
            ));
            return;
        }
    }
    let indexed = open_database(database, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|connection| ensure_reverse_indexes(&connection).map_err(Into::into));
    if let Err(error) = indexed {
        crate::logging::warn(format_args!(
            "wubi reverse lookup index unavailable in {}, lookups stay unindexed: {error}",
            database.display()
        ));
    }
}

#[cfg(test)]
mod tests;
