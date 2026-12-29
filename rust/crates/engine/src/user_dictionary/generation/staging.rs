//! Stage and recover the generation’s companion n-gram files.

#[cfg(target_os = "macos")]
use super::copy::clone_file_no_follow;
use super::copy::{copy_by_read_write, create_private_file};
use super::paths::is_real_file;
use super::{assets, fs, Path, Result, SystemTime, ABANDONED_STAGE_AGE, STAGE_SUFFIX};

/// Tables the lattice reads through `RuntimePaths::dictionary`. They are built from one generation's vocabulary, so they live beside it, and a resource set without them simply leaves the decoder without them (RP:56-59).
pub(super) const GENERATION_COPIES: [&str; 2] = [assets::BIGRAM_TABLE, assets::TRIGRAM_TABLE];

/// 把资源带的可选 n-gram 表复制进代次。已就绪的代次也会以 `replace_existing` 为假调用它：后来的版本才开始发布的表不用换代次就能补上，会话可能已经映射着的那张保持不动（RP:76-90）。
///
/// 每张表先写进这次尝试独有的 `<表名>.<随机串>.incoming`（独占新建，重名就换一个），落盘后再改名就位：会话可能映射着旧文件，映射下面的表写到一半就是崩溃而不是查不到（RP:62-63）。以前用固定的 `<表名>.incoming`，两个进程同时补同一张表时，一方会删掉另一方正在写的文件，再把对方写到一半的副本改名就位。几方同时补同一张表时，后改名的一方在 Unix 上以同样的字节替换前一方的文件（映射着前一份的会话不受影响）；Windows 上目标被映射时改名失败，这时目标已经是完整的表，丢掉自己的副本即可。
pub(in crate::user_dictionary) fn stage_generation_copies(
    resources: &Path,
    generation: &Path,
    replace_existing: bool,
) -> Result<()> {
    sweep_abandoned_copies(generation, SystemTime::now());
    for name in GENERATION_COPIES {
        let source = resources.join(name);
        if !is_real_file(&source) {
            continue;
        }
        let target = generation.join(name);
        if !replace_existing && is_real_file(&target) {
            continue;
        }
        let mut input = crate::paths::open_file_no_follow(&source)?;
        // 出错时丢弃 `TempPath` 会删掉这次自己的临时文件。写入句柄在块结束时关闭，Windows 不能改名打开着的文件。
        #[cfg(target_os = "macos")]
        let cloned = tempfile::Builder::new()
            .prefix(&format!("{name}."))
            .suffix(STAGE_SUFFIX)
            .make_in(generation, |path| clone_file_no_follow(&source, path))
            .ok()
            .map(|file| file.into_parts().1);
        #[cfg(not(target_os = "macos"))]
        let cloned: Option<tempfile::TempPath> = None;

        let incoming = match cloned {
            Some(incoming) => incoming,
            None => {
                let (mut output, incoming) = tempfile::Builder::new()
                    .prefix(&format!("{name}."))
                    .suffix(STAGE_SUFFIX)
                    .make_in(generation, create_private_file)?
                    .into_parts();
                copy_by_read_write(&mut input, &mut output)?;
                output.sync_all()?;
                incoming
            }
        };
        match fs::rename(&incoming, &target) {
            Ok(()) => {
                // 文件已经改名就位，不能再让 `TempPath` 按原路径去删。
                let _ = incoming.keep();
            }
            Err(_) if !replace_existing && is_real_file(&target) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// 删掉代次目录里一小时没被写过的 n-gram 临时副本：准备途中被杀的进程留下的 `<表名>.<随机串>.incoming`，以及旧版本固定名字的 `<表名>.incoming`。判据与 [`sweep_abandoned_stages`] 相同；文件按路径删除，主人若其实还活着，之后的改名找不到原路径，只会让那次准备失败，已就位的表不受影响。出什么错都不影响准备本身。
pub(super) fn sweep_abandoned_copies(generation: &Path, now: SystemTime) {
    let Some(cutoff) = now.checked_sub(ABANDONED_STAGE_AGE) else {
        return;
    };
    let Ok(entries) = fs::read_dir(generation) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_str().is_some_and(is_copy_name) {
            continue;
        }
        let path = entry.path();
        let stale = fs::symlink_metadata(&path).is_ok_and(|metadata| {
            metadata.file_type().is_file()
                && metadata.modified().is_ok_and(|modified| modified < cutoff)
        });
        if stale {
            let _ = fs::remove_file(&path);
        }
    }
}

/// `<表名>.incoming` 或 `<表名>.<字母数字>.incoming`，表名是 [`GENERATION_COPIES`] 之一。
fn is_copy_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(STAGE_SUFFIX) else {
        return false;
    };
    GENERATION_COPIES.iter().any(|copy| {
        stem == *copy
            || stem
                .strip_prefix(copy)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|attempt| {
                    !attempt.is_empty() && attempt.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
    })
}
