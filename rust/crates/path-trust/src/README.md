# src

## Overview
`msime-path-trust` (`rust/crates/path-trust/src/lib.rs`) centralizes platform-specific system symlink allowlists and Unix filesystem trust checks used by storage-path validators across crates. It ensures storage paths pass through at most one legitimate OS alias before the leaf component, and verifies whether read-only hard-linked files reside in root- or current-user-owned directories closed to group and world writes. It also exposes feature-gated (`test-support`) filesystem helpers for downstream negative/positive trust tests.

## Interface
- [lib.rs:trusted_system_alias_target] `pub fn trusted_system_alias_target(path: &Path, target: &Path) -> bool` — checks whether `path` matches a platform entry in `SYSTEM_ALIASES` and resolves `target` to the exact expected destination.
- [lib.rs:is_trusted_system_alias] `pub fn is_trusted_system_alias(path: &Path) -> bool` — checks whether `path` is a platform-trusted system symlink (delegates to `is_root_only_link` on `target_os = "linux"`, or reads symlink target and checks `trusted_system_alias_target`).
- [lib.rs:is_root_only_link] `pub fn is_root_only_link(path: &Path) -> bool` — returns `true` on Unix when `path` is a root-owned symlink inside a root-owned, non-group/world-writable directory (`false` on non-Unix).
- [lib.rs:reject_symlinked_components] `pub fn reject_symlinked_components(path: &Path) -> std::io::Result<()>` — walks `path` components and fails with `ErrorKind::InvalidInput` if any symlink is encountered except at most one trusted system alias above the final component.
- [lib.rs:multi_link_is_trusted] `pub fn multi_link_is_trusted(file: &File, path: &Path) -> std::io::Result<bool>` — verifies (for an already-open `file`, intended by caller contract for read-only handles) that `file` resides at `path` inside a trusted directory (`uid == 0` or `geteuid()`, mode `0o022` clear) with matching `(dev, ino)`.
- [lib.rs:multi_link_in_directory_is_trusted] `pub fn multi_link_in_directory_is_trusted(directory: &File) -> std::io::Result<bool>` — checks `directory_is_trusted` on an already-open directory handle (`openat` callers).
- [lib.rs:multi_link_path_is_trusted] `pub fn multi_link_path_is_trusted(path: &Path) -> std::io::Result<bool>` — checks that `path` refers to a non-symlink regular file inside a trusted parent directory (`Ok(false)` on non-Unix).
- [lib.rs:untrusted_symlink] `pub fn untrusted_symlink(original: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()>` (`#[cfg(all(unix, any(test, feature = "test-support")))]`) — creates a symlink and transfers ownership to UID/GID `65534` if created as root.
- [lib.rs:open_to_other_users] `pub fn open_to_other_users(directory: impl AsRef<Path>) -> std::io::Result<()>` (`#[cfg(all(unix, any(test, feature = "test-support")))]`) — sets directory mode to `0o777`.
- [lib.rs:close_to_other_users] `pub fn close_to_other_users(directory: impl AsRef<Path>) -> std::io::Result<()>` (`#[cfg(all(unix, any(test, feature = "test-support")))]`) — sets directory mode to `0o700`.

## Invariants
- [lib.rs:SYSTEM_ALIASES] Platform allowlist is restricted to `("/tmp", "/private/tmp")` and `("/var", "/private/var")` on macOS/iOS, `("/data/user/0", "/data/data")` on Android, and `&[]` on all other targets.
- [lib.rs:trusted_system_alias_target] Joins `target` onto `path.parent()` (defaulting to `"/"`) and normalizes lexically via `normalize_lexical` (dropping `Component::CurDir`, popping on `Component::ParentDir`); the normalized path must exactly match the allowlisted target.
- [lib.rs:is_trusted_system_alias] On `target_os = "linux"`, bypasses `SYSTEM_ALIASES` and delegates exclusively to `is_root_only_link`; on other platforms, returns `false` if `SYSTEM_ALIASES` is empty or `read_link` fails.
- [lib.rs:is_root_only_link] On Unix, requires `path` to have a `parent()`, `symlink_metadata(path)` to be a symlink with `uid() == 0`, and `metadata(parent)` to be a directory with `uid() == 0` and `mode() & 0o022 == 0`; always returns `false` on non-Unix.
- [lib.rs:reject_symlinked_components] Walks components sequentially (skipping `CurDir`) and rejects with `ErrorKind::InvalidInput` if any symlink is the final component, appears in a relative path (`!path.is_absolute()`), fails `is_trusted_system_alias`, or is a second trusted alias (`saw_system_alias == true`); missing components (`NotFound`) are permitted while all other I/O errors propagate.
- [lib.rs:directory_is_trusted] On Unix, a directory is trusted only if `is_dir()`, `uid() == 0 || uid() == effective_uid()`, and `mode() & 0o022 == 0`.
- [lib.rs:multi_link_is_trusted] On Unix, requires `path.parent()` (defaulting empty to `"."`) and `path.file_name()`, opens the parent with `O_DIRECTORY | O_CLOEXEC`, checks `directory_is_trusted`, and confirms via `entry_identity` that the directory entry is a non-symlink regular file matching `file.metadata()` on both `dev()` and `ino()`; returns `Ok(false)` on non-Unix.
- [lib.rs:multi_link_in_directory_is_trusted] On Unix, checks `directory_is_trusted` on the provided directory descriptor; returns `Ok(false)` on non-Unix.
- [lib.rs:multi_link_path_is_trusted] On Unix, requires `path.parent()` (defaulting empty to `"."`) and `path.file_name()`, opens the parent with `O_DIRECTORY | O_CLOEXEC`, and requires both `directory_is_trusted` and `entry_identity(&directory, name)?.is_some()`; returns `Ok(false)` on non-Unix.
- [lib.rs:entry_identity] Returns `Ok(None)` if `name` contains interior NUL bytes, if `fstatat(..., AT_SYMLINK_NOFOLLOW)` fails with `NotFound`, or if `(st_mode & S_IFMT) != S_IFREG`; propagates other `fstatat` OS errors.

## Side Effects
- [lib.rs:is_trusted_system_alias] Issues filesystem `readlink` (`std::fs::read_link`) on `path` on non-Linux targets when `SYSTEM_ALIASES` is non-empty, or `lstat`/`stat` via `is_root_only_link` on Linux.
- [lib.rs:is_root_only_link] Issues `lstat` (`std::fs::symlink_metadata`) on `path` and `stat` (`std::fs::metadata`) on `path.parent()` on Unix.
- [lib.rs:reject_symlinked_components] Issues incremental `lstat` (`std::fs::symlink_metadata`) calls for every `Normal` component prefix of `path`, short-circuiting disqualifying symlinks (`last`, relative path, or second alias) and otherwise invoking `is_trusted_system_alias` (`readlink` on non-Linux; `lstat`/`stat` on Linux).
- [lib.rs:open_directory] Opens directory file descriptors read-only via `OpenOptions` with `O_DIRECTORY | O_CLOEXEC` (invoked by `multi_link_is_trusted` and `multi_link_path_is_trusted`).
- [lib.rs:effective_uid] Calls `libc::geteuid()` (unsafe FFI) via `directory_is_trusted` during `multi_link_is_trusted`, `multi_link_in_directory_is_trusted`, and `multi_link_path_is_trusted`.
- [lib.rs:entry_identity] Calls `libc::fstatat` with `AT_SYMLINK_NOFOLLOW` on an open directory descriptor (invoked by `multi_link_is_trusted` and `multi_link_path_is_trusted`); `multi_link_is_trusted`, `multi_link_in_directory_is_trusted`, and `multi_link_path_is_trusted` also issue `fstat` (`File::metadata`).
- [lib.rs:untrusted_symlink] Under `cfg(all(unix, any(test, feature = "test-support")))`, creates a symlink on disk (`std::os::unix::fs::symlink`) and calls `std::os::unix::fs::lchown(..., Some(65534), Some(65534))` if owned by `uid == 0`.
- [lib.rs:open_to_other_users] Under `cfg(all(unix, any(test, feature = "test-support")))`, mutates directory permissions on disk to `0o777` via `std::fs::set_permissions`.
- [lib.rs:close_to_other_users] Under `cfg(all(unix, any(test, feature = "test-support")))`, mutates directory permissions on disk to `0o700` via `std::fs::set_permissions`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-path-trust`
