//! Page-cache advice and the lifetime of the background reader.

use super::PathBuf;
#[cfg(target_os = "macos")]
use super::{assets, OpenOptions, Path};

/// Owned background `F_RDADVISE` handle for freshly APFS-cloned SQLite dictionaries.
/// Dropping the handle cancels remaining chunks and joins the worker thread so no
/// prefetch I/O can outlive a session or race with `TempDir` / Wubi mutations.
pub struct GenerationPrefetch {
    #[cfg(target_os = "macos")]
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(target_os = "macos")]
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for GenerationPrefetch {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.cancelled
                .store(true, std::sync::atomic::Ordering::Release);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Start cancellable background `F_RDADVISE` on freshly APFS-cloned SQLite dictionaries
/// (`msime-pinyin.db` and `msime-english.db`). Callers own the returned [`GenerationPrefetch`]
/// and drop it before mutating or removing the generation directory.
pub fn advise_generation_page_cache(dictionaries: PathBuf) -> GenerationPrefetch {
    #[cfg(target_os = "macos")]
    {
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancel = std::sync::Arc::clone(&cancelled);
        let handle = std::thread::Builder::new()
            .name("owl-gen-prefetch".to_owned())
            .spawn(move || {
                for name in [assets::MAIN_DICTIONARY, assets::ENGLISH_DICTIONARY] {
                    if worker_cancel.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    prefetch_cloned_file(&dictionaries.join(name), &worker_cancel);
                }
            })
            .ok();
        GenerationPrefetch { cancelled, handle }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dictionaries;
        GenerationPrefetch {}
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn prefetch_cloned_file(path: &Path, cancelled: &std::sync::atomic::AtomicBool) {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
    else {
        return;
    };
    let Ok(metadata) = file.metadata() else {
        return;
    };
    if !metadata.is_file() || metadata.len() == 0 {
        return;
    }
    let mut offset: i64 = 0;
    let total = i64::try_from(metadata.len()).unwrap_or(i64::MAX);
    while offset < total {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let chunk = (total - offset).min(i64::from(i32::MAX)) as i32;
        let advice = libc::radvisory {
            ra_offset: offset,
            ra_count: chunk,
        };
        let _ = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_RDADVISE, &advice) };
        offset = offset.saturating_add(i64::from(chunk));
    }
}
