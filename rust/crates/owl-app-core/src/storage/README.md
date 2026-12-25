# storage

## Overview
This module defines the `Host` JSON-effect abstraction and its Rust-native `FilesystemHost` implementation for `owl-app-core`, along with a storage operation dispatcher (`dispatch_storage`) routing user-data, template import, and template library transaction commands. `FilesystemHost` translates effect requests into local filesystem operations anchored at `data_dir`, enforcing symlink-component checks via `msime_path_trust`, private directory/file permissions, atomic temp-file writes, and fault-injection checkpoints.

## Interface
- [mod.rs:host] Public submodule declaration exposing `host`.
- [dispatch.rs:dispatch_storage] `pub fn dispatch_storage(data_dir: &str, operation: &str, args: Value, fail_checkpoint: Option<String>) -> Result<(Value, bool), String>` routing `user_*` to `user_data::dispatch`, `import_commit` (with optional `nowMs`) to `import::commit`, `template_sync_reconcile` to `template::sync::dispatch_storage`, and `library_mode | library_load | library_save | library_delete` to `transaction::dispatch_storage`, returning the result alongside `host.committed_library()`.
- [host.rs:Result] `pub type Result<T> = std::result::Result<T, String>`.
- [host.rs:Host] `pub trait Host` with `fn effect(&mut self, request: Value) -> Result<Value>`.
- [host.rs:decode] `pub fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T>` deserializing JSON payloads.
- [host.rs:hash] `pub fn hash(bytes: &[u8]) -> String` returning lowercase hexadecimal SHA-256 digests.
- [host.rs:effect] `pub fn effect<H: Host>(host: &mut H, operation: &str, args: Value) -> Result<Value>` wrapping `{"operation": ..., "args": ...}` requests.
- [host.rs:checkpoint] `pub fn checkpoint<H: Host>(host: &mut H, name: &str, channel: &str) -> Result<()>` sending a `"checkpoint"` effect.
- [host.rs:read] `pub fn read<H: Host>(host: &mut H, name: &str) -> Result<Option<Vec<u8>>>` and `[host.rs:text]` `pub fn text<H: Host>(host: &mut H, name: &str) -> Result<Option<String>>` sending `"read"` effects.
- [host.rs:write] `pub fn write<H: Host>(host: &mut H, name: &str, bytes: &[u8], permissions: Option<u32>) -> Result<()>` sending a `"write"` effect.
- [host.rs:remove] `pub fn remove<H: Host>(host: &mut H, name: &str) -> Result<()>` sending a `"remove"` effect.
- [host.rs:locked] `pub fn locked<H: Host, T>(host: &mut H, action: impl FnOnce(&mut H) -> Result<T>) -> Result<T>` bracketing `action` with `"lock"` and `"unlock"` effects.
- [host.rs:next_uuid_v4] `pub fn next_uuid_v4() -> String` returning an uppercase hyphenated RFC 4122 v4 UUID string.
- [host.rs:FilesystemHost] `pub(crate) struct FilesystemHost` with `FilesystemHost::new`, `FilesystemHost::committed_library`, and `impl Host` supporting `"read"`, `"write"`, `"replace"`, `"remove"`, `"permissions"`, `"path"`, `"sibling"`, `"library_committed"`, `"checkpoint"`, `"user_native_checkpoint"`, `"lock"`, `"unlock"`, `"user_native_kind"`, `"user_native_list"`, `"user_native_exists"`, `"user_native_mkdir"`, `"user_native_copy"`, `"user_native_remove"`, and `"user_native_path"`.

## Invariants
- [dispatch.rs:dispatch_storage] Rejects any `operation` not matching `user_*`, `"import_commit"`, `"template_sync_reconcile"`, or `"library_mode" | "library_load" | "library_save" | "library_delete"` with `"invalid_storage_operation"`.
- [host.rs:FilesystemHost::effect] Rejects unrecognized `operation` values with `"unknown_native_effect"` and fails `"checkpoint"` or `"user_native_checkpoint"` with `"checkpoint_failed"` when `fail_checkpoint.as_deref() == Some(name)`.
- [host.rs:decode] Maps JSON deserialization errors to `"invalid_payload"`; [host.rs:text] maps non-UTF-8 byte content to `"invalid_utf8"`.
- [host.rs:locked] Always dispatches `"unlock"` after `action(host)` completes; if `action` fails, returns `Err(e)` without propagating any `"unlock"` error, whereas if `action` succeeds, any `"unlock"` error is propagated.
- [host.rs:FilesystemHost::resolve] Absolute paths (`name.starts_with('/')`) are used directly as `PathBuf::from(name)` instead of joining onto `self.data_dir`.
- [host.rs:prepare_private_directory] Calls `msime_path_trust::reject_symlinked_components` before creating directories and setting `0o700` mode; [host.rs:copy_recursive] also validates both `src` and `dst` via `reject_symlinked_components`.
- [host.rs:FilesystemHost::effect] Validates target paths with `msime_path_trust::reject_symlinked_components` for `"read"`, `"write"`/`"replace"` (via `write_atomic`), `"remove"`, `"user_native_mkdir"`, and `"user_native_copy"`, whereas `"user_native_kind"`, `"user_native_list"`, `"user_native_exists"`, and `"user_native_remove"` do not call `reject_symlinked_components`.
- [host.rs:FilesystemHost::effect] `"read"` returns `Ok(Value::Null)` on `NotFound` and `"read_failed"` if the existing target is not a regular file (`!meta.is_file()`); `"write"`/`"replace"` default `permissions` to `0o600`.
- [host.rs:FilesystemHost::write_atomic] Writes to sibling `.{file_name}.{counter}.owl.tmp`, applies `mode` before and after `fs::rename`, removes the temporary file if `set_mode` or `fs::rename` fails, and normalizes all errors to `"write_failed"`.
- [host.rs:next_uuid_v4] Forces RFC 4122 v4 version bits (`0x40` on byte 6) and variant bits (`0x80` on byte 8), falling back to `COUNTER` in the first 8 bytes if `/dev/urandom` cannot be opened.

## Side Effects
- [host.rs:next_uuid_v4] Opens and reads 16 bytes from `/dev/urandom` when available, or increments global `AtomicU64` `[host.rs:COUNTER]` via `fetch_add` as fallback.
- [host.rs:prepare_private_directory] Creates directory trees on disk (`fs::create_dir_all`) and applies Unix `0o700` permissions via `[host.rs:set_mode]` (`fs::set_permissions`).
- [host.rs:FilesystemHost::write_atomic] Increments global `[host.rs:COUNTER]`, writes temporary files (`fs::write`), mutates Unix permissions (`fs::set_permissions`), atomically renames (`fs::rename`), and deletes temporary files (`fs::remove_file`) on failure.
- [host.rs:FilesystemHost::effect] Reads file bytes (`fs::read`), symlink metadata (`fs::symlink_metadata`), and directory entries (`fs::read_dir`) for `"read"`, `"permissions"`, `"user_native_kind"`, `"user_native_list"`, and `"user_native_exists"`.
- [host.rs:FilesystemHost::effect] Deletes files or entire directory trees (`fs::remove_file`, `fs::remove_dir_all`) on `"remove"` and `"user_native_remove"`.
- [host.rs:copy_recursive] Copies files recursively (`fs::copy`), creates private `0o700` directories, and sets copied file permissions to `0o600` for `"user_native_copy"`.
- [host.rs:FilesystemHost::effect] Mutates `self.committed_library = true` on `"library_committed"`; `"lock"` and `"unlock"` perform no OS locking and return `Ok(Value::Bool(true))`.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-app-core`
