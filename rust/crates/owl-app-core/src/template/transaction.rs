//! Atomic single-file template library persistence (`owl_templates.json`).
use super::library::{encoded, same, validate, Library};
use crate::storage::host::{checkpoint, decode, effect, locked, read, write, Host, Result};

const FILE: &str = "owl_templates.json";
use serde_json::{json, Value};

pub fn decode_valid_library(bytes: &[u8]) -> Result<Library> {
    let library: Library = serde_json::from_slice(bytes)
        .map_err(|_| "已保存的快捷模板库无法读取，为避免覆盖，已停止写入。")?;
    validate(&library)?;
    Ok(library)
}

pub fn mode<H: Host>(host: &mut H) -> Value {
    match read(host, FILE) {
        Ok(None) => json!({"kind": "empty"}),
        Ok(Some(bytes)) => match decode_valid_library(&bytes) {
            Ok(_) => json!({"kind": "unified"}),
            Err(message) => json!({"kind": "unavailable", "message": message}),
        },
        Err(message) => json!({"kind": "unavailable", "message": message}),
    }
}

pub(crate) fn load_unlocked<H: Host>(host: &mut H) -> Result<Library> {
    match read(host, FILE)? {
        None => Ok(Library::default()),
        Some(bytes) => decode_valid_library(&bytes),
    }
}

pub fn load<H: Host>(host: &mut H) -> Result<Library> {
    locked(host, load_unlocked)
}

pub(crate) fn save_unlocked<H: Host>(
    host: &mut H,
    library: &Library,
    expected: Option<&Library>,
    now_ms: Option<u64>,
) -> Result<()> {
    validate(library)?;
    let existing = load_unlocked(host)?;
    if let Some(expected) = expected {
        if !same(&existing, expected) {
            return Err("changed_on_disk".into());
        }
    }
    let mut bytes = encoded(library)?;
    bytes.push(b'\n');
    checkpoint(host, FILE, "transaction")?;
    write(host, FILE, &bytes, None)?;
    super::sync::record_local_mutation_if_present(host, library, now_ms);
    effect(host, "library_committed", json!({}))?;
    Ok(())
}

pub fn save<H: Host>(
    host: &mut H,
    library: &Library,
    expected: Option<&Library>,
    now_ms: Option<u64>,
) -> Result<()> {
    locked(host, |host| save_unlocked(host, library, expected, now_ms))
}

pub fn delete<H: Host>(
    host: &mut H,
    id: &str,
    expected: &Library,
    now_ms: Option<u64>,
) -> Result<Library> {
    locked(host, |host| {
        let existing = load_unlocked(host)?;
        if !same(&existing, expected) {
            return Err("changed_on_disk".into());
        }
        let mut next = existing;
        let before = next.entries.len();
        next.entries.retain(|e| !e.id.eq_ignore_ascii_case(id));
        if next.entries.len() == before {
            return Err("missing_entry".into());
        }
        save_unlocked(host, &next, None, now_ms)?;
        Ok(next)
    })
}

pub fn dispatch_storage<H: Host>(host: &mut H, operation: &str, args: Value) -> Result<Value> {
    let library = || decode::<Library>(args["library"].clone());
    match operation {
        "library_mode" => Ok(mode(host)),
        "library_load" => Ok(json!(load(host)?)),
        "library_save" => {
            let expected: Option<Library> = decode(args["expected"].clone())?;
            let now_ms: Option<u64> = decode(args["nowMs"].clone())?;
            save(host, &library()?, expected.as_ref(), now_ms)?;
            Ok(json!(true))
        }
        "library_delete" => {
            let id = args["id"].as_str().ok_or("invalid_payload")?;
            let expected: Library = decode(args["expected"].clone())?;
            let now_ms: Option<u64> = decode(args["nowMs"].clone())?;
            Ok(json!(delete(host, id, &expected, now_ms)?))
        }
        _ => Err("unknown_operation".into()),
    }
}
