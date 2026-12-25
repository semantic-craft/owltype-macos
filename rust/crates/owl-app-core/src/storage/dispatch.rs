//! Storage operation routing over the filesystem host.
use crate::storage::host::{decode, FilesystemHost};
use crate::{
    template::{import, sync, transaction},
    user_data,
};
use serde_json::Value;
use std::path::PathBuf;

pub fn dispatch_storage(
    data_dir: &str,
    operation: &str,
    args: Value,
    fail_checkpoint: Option<String>,
) -> std::result::Result<(Value, bool), String> {
    let mut host = FilesystemHost::new(PathBuf::from(data_dir), fail_checkpoint);
    let result = if operation.starts_with("user_") {
        user_data::dispatch(&mut host, operation, args)
    } else if operation == "import_commit" {
        let now_ms: Option<u64> = decode(args["nowMs"].clone())?;
        import::commit(&mut host, &args["plan"], now_ms)
    } else if operation == "template_sync_reconcile" {
        sync::dispatch_storage(&mut host, operation, args)
    } else if matches!(
        operation,
        "library_mode" | "library_load" | "library_save" | "library_delete"
    ) {
        transaction::dispatch_storage(&mut host, operation, args)
    } else {
        Err("invalid_storage_operation".into())
    };
    result.map(|v| (v, host.committed_library()))
}
