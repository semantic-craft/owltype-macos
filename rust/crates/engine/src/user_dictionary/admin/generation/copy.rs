//! Clone or back up SQLite databases and publish private files.

use super::paths::is_real_file;
use super::{
    diagnostics, fs, io, Backup, Connection, EngineError, ErrorKind, OpenFlags, OpenOptions, Path,
    Read, Result, StepResult, Write,
};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn clone_file_no_follow(source: &Path, target: &Path) -> io::Result<()> {
    use std::ffi::{c_char, c_int, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    const CLONE_NOFOLLOW: u32 = 0x0001;
    const CLONE_NOOWNERCOPY: u32 = 0x0002;

    unsafe extern "C" {
        fn clonefile(src: *const c_char, dst: *const c_char, flags: u32) -> c_int;
    }

    let src = CString::new(source.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "source path contains NUL"))?;
    let dst = CString::new(target.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "target path contains NUL"))?;
    let rc = unsafe {
        clonefile(
            src.as_ptr(),
            dst.as_ptr(),
            CLONE_NOFOLLOW | CLONE_NOOWNERCOPY,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // Bundled resources may be read-only (0444); working copies must stay owner-writable.
    let post_check = (|| -> io::Result<()> {
        let metadata = fs::symlink_metadata(target)?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "cloned destination is not a regular file",
            ));
        }
        let mode = metadata.permissions().mode();
        let sanitized = (mode & 0o644) | 0o600;
        if sanitized != (mode & 0o7777) {
            fs::set_permissions(target, fs::Permissions::from_mode(sanitized))?;
        }
        Ok(())
    })();
    if let Err(error) = post_check {
        let _ = fs::remove_file(target);
        return Err(error);
    }
    Ok(())
}

pub(super) fn has_sqlite_sidecar(path: &Path) -> bool {
    ["-wal", "-journal"].into_iter().any(|suffix| {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        fs::symlink_metadata(Path::new(&sidecar)).is_ok()
    })
}

#[cfg(target_os = "macos")]
fn has_valid_sqlite_file_header(path: &Path) -> bool {
    let Ok(mut file) = crate::paths::open_file_no_follow(path) else {
        return false;
    };
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    let file_len = metadata.len();
    let mut header = [0u8; 101];
    if file.read_exact(&mut header).is_err() || &header[..16] != b"SQLite format 3\0" {
        return false;
    }
    let raw_page_size = u16::from_be_bytes([header[16], header[17]]);
    let page_size = if raw_page_size == 1 {
        65_536u64
    } else {
        u64::from(raw_page_size)
    };
    if !(512..=65_536).contains(&page_size)
        || !page_size.is_power_of_two()
        || file_len < page_size
        || file_len % page_size != 0
    {
        return false;
    }
    if !matches!(header[18], 1 | 2) || !matches!(header[19], 1 | 2) {
        return false;
    }
    let db_pages = u32::from_be_bytes([header[28], header[29], header[30], header[31]]);
    if db_pages != 0 && u64::from(db_pages).saturating_mul(page_size) != file_len {
        return false;
    }
    matches!(header[100], 0x05 | 0x0d)
}

// SQLite backup fallback includes committed WAL content when sidecars exist (RP:38-55).
pub(super) fn copy_database(source: &Path, target: &Path) -> Result<()> {
    let copy_error = || {
        EngineError::failed(format!(
            "{}{}",
            diagnostics::RUNTIME_COPY_FAILED,
            source.display()
        ))
    };
    if !is_real_file(source) {
        return Err(copy_error());
    }
    let resolved_source =
        crate::paths::sqlite_read_only_path_no_follow(source).map_err(|_| copy_error())?;
    let resolved_target = crate::paths::sqlite_path_no_follow(target).map_err(|_| copy_error())?;

    #[cfg(target_os = "macos")]
    if !has_sqlite_sidecar(&resolved_source)
        && has_valid_sqlite_file_header(&resolved_source)
        && clone_file_no_follow(&resolved_source, &resolved_target).is_ok()
    {
        return Ok(());
    }

    let copied = (|| -> rusqlite::Result<StepResult> {
        let input = Connection::open_with_flags(
            &resolved_source,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let mut output = Connection::open_with_flags(
            &resolved_target,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // runtime_paths.cpp:43-44 set no busy timeout on either side; rusqlite would otherwise add a 5 s wait the reference never had.
        input.busy_timeout(std::time::Duration::ZERO)?;
        output.busy_timeout(std::time::Duration::ZERO)?;
        let backup = Backup::new(&input, &mut output)?;
        backup.step(-1)
    })();
    if !matches!(copied, Ok(StepResult::Done)) {
        return Err(copy_error());
    }
    Ok(())
}

pub(in crate::user_dictionary) fn copy_private_file(
    source: &Path,
    target: &Path,
) -> io::Result<u64> {
    let mut input = crate::paths::open_file_no_follow(source)?;
    #[cfg(target_os = "macos")]
    if let (Ok(resolved_source), Ok(resolved_target)) = (
        crate::paths::sqlite_read_only_path_no_follow(source),
        crate::paths::sqlite_path_no_follow(target),
    ) {
        if clone_file_no_follow(&resolved_source, &resolved_target).is_ok() {
            if fs::File::open(&resolved_target)
                .and_then(|file| file.sync_all())
                .is_ok()
            {
                return Ok(input.metadata()?.len());
            }
            let _ = fs::remove_file(&resolved_target);
        }
    }
    let mut output = create_private_file(target)?;
    let copied = copy_by_read_write(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(copied)
}

/// 只用 read 和 write 在两个文件之间拷贝。
///
/// `io::copy` 和 `fs::copy` 在 Linux（包括 OpenHarmony）上遇到文件对文件会先用 `copy_file_range`、`sendfile` 交给内核拷贝，系统调用失败时才退回读写。鸿蒙输入法处于基础访问模式时，键盘进程有 seccomp 系统调用白名单，白名单外的调用不返回错误，而是让内核以 SIGSYS 直接杀掉进程，标准库来不及退回，键盘就弹不出来。引擎在键盘进程里建词库代次，所以这里显式读写。
pub(super) fn copy_by_read_write(input: &mut fs::File, output: &mut fs::File) -> io::Result<u64> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut copied: u64 = 0;
    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => return Ok(copied),
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        output.write_all(&buffer[..read])?;
        copied += read as u64;
    }
}

pub(super) fn create_private_file(path: &Path) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

pub(super) fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut output = create_private_file(path)?;
    io::Write::write_all(&mut output, bytes)?;
    sync_marker_file(&output)?;
    Ok(())
}

// On macOS, `File::sync_all()` issues `F_FULLFSYNC` (flushing the entire NVMe write cache for 3-15 ms).
// `.ready` is an idempotent marker rebuilt cleanly on power loss; POSIX `fsync` guarantees crash durability without NVMe barrier stalls.
#[cfg(target_os = "macos")]
fn sync_marker_file(file: &fs::File) -> io::Result<()> {
    rustix::fs::fsync(file).map_err(io::Error::from)
}

#[cfg(not(target_os = "macos"))]
fn sync_marker_file(file: &fs::File) -> io::Result<()> {
    file.sync_all()
}
