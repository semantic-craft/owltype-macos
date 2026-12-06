//! Template grammar, library and workflows.
mod editor;
pub(crate) mod import;
pub mod library;
pub mod parser;
mod picker;
pub mod session;
pub(crate) mod transaction;

use crate::storage::host::{decode, Result};
use library::{projection, search_text, sorted, Entry, Library};
use serde_json::{json, Value};

pub fn rule(operation: &str, args: Value) -> Result<Value> {
    if operation.starts_with("picker_") {
        picker::dispatch(operation, args)
    } else if operation.starts_with("editor_") {
        editor::dispatch(operation, args)
    } else if operation.starts_with("import_") {
        import::dispatch_rule(operation, args)
    } else {
        library_rule(operation, args)
    }
}

fn library_rule(operation: &str, args: Value) -> Result<Value> {
    let library = || decode::<Library>(args["library"].clone());
    let entries = || decode::<Vec<Entry>>(args["entries"].clone());
    let entry = || decode::<Entry>(args["entry"].clone());
    match operation {
        "library_sorted" => Ok(json!(sorted(&entries()?))),
        "library_filtered" => Ok(json!(library::filtered(
            &entries()?,
            args["query"].as_str().unwrap_or(""),
            args["tag"].as_str(),
            args["promptOnly"].as_bool().unwrap_or(false),
        ))),
        "library_tags" => Ok(json!(library::tags(&entries()?))),
        "library_search_text" => Ok(json!(search_text(&entry()?))),
        "library_candidate_id" => {
            let text = args["text"].as_str().unwrap_or("");
            Ok(json!({"id":library::candidate_id(text)}))
        }
        "library_resolve" => {
            let text = args["text"].as_str().unwrap_or("");
            let code = args["code"].as_str().unwrap_or("");
            Ok(json!({"entry":library::resolve(&library()?, text, code)}))
        }
        "library_projection" => Ok(json!(projection(&library()?))),
        "library_automatic_valid" => {
            let text = args["text"].as_str().unwrap_or("");
            Ok(json!(library::automatic_valid(text)))
        }
        _ => Err("unknown_operation".into()),
    }
}
