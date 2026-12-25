//! Template grammar, library and workflows.
mod editor;
pub(crate) mod import;
pub mod library;
pub mod parser;
mod picker;
pub mod session;
pub mod sync;
pub(crate) mod transaction;

use crate::storage::host::{decode, Result};
use library::{projection, search_text, sorted, Entry, Library};
use serde_json::{json, Value};

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

pub fn rule(operation: &str, args: Value) -> Result<Value> {
    if operation.starts_with("editor_") {
        editor::dispatch(operation, args)
    } else if operation.starts_with("import_") {
        import::dispatch_rule(operation, args)
    } else {
        stateless_rule(operation, args)
    }
}

fn stateless_rule(operation: &str, args: Value) -> Result<Value> {
    let library = || decode::<Library>(args["library"].clone());
    let entries = || decode::<Vec<Entry>>(args["entries"].clone());
    let entry = || decode::<Entry>(args["entry"].clone());
    match operation {
        "library_duplicate" => Ok(json!(entry()?.duplicated(
            args["new_id"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(crate::storage::host::next_uuid_v4)
        ))),
        "library_encode" => Ok(json!(library::encoded(&library()?)?)),
        "parse" => {
            let body = args["body"].as_str().ok_or("invalid_request")?;
            if body.len() > MAX_BODY_BYTES {
                return Err("invalid_request".into());
            }
            Ok(json!(parser::parse(
                body,
                decode(args["plain"].clone())?,
                decode(args["legacy"].clone())?,
                decode(args["pending"].clone())?,
                decode(args["definitions"].clone())?
            )))
        }
        "render" => render_args(&decode(args["parsed"].clone())?, &args),
        "ready" => Ok(json!(parser::ready(
            &decode::<Vec<String>>(args["severities"].clone())?,
            decode(args["missing_count"].clone())?,
            decode(args["needs_empty"].clone())?
        ))),
        "location" => Ok(json!(parser::location(
            args["body"].as_str().ok_or("invalid_request")?,
            decode(args["location"].clone())?
        ))),
        "date_plans" => date_plans(args),
        "date_patterns" => date_patterns(args),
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
        "sync_merge" => sync::dispatch_rule(args),
        _ => Err("unknown_operation".into()),
    }
}

pub(super) fn render_args(parsed: &parser::Parsed, args: &Value) -> Result<Value> {
    let values: std::collections::BTreeMap<String, String> = decode(args["values"].clone())?;
    let text = args["clipboard_text"].as_str();
    if text
        .into_iter()
        .chain(values.values().map(String::as_str))
        .any(|v| v.len() > 4 * 1024 * 1024)
    {
        return Err("invalid_request".into());
    }
    Ok(json!(parser::render(
        parsed,
        &values,
        args["clipboard"].as_str().unwrap_or("notRequested"),
        text,
        args["allow_empty"] == true,
        &decode(args["temporal"].clone())?
    )))
}

fn date_plans(args: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    struct Item {
        field: parser::TemporalField,
        default_pattern: Option<String>,
        #[serde(default)]
        dates: Vec<Option<f64>>,
    }
    let date = args["date"].as_f64();
    let items: Vec<Item> = decode(args["items"].clone())?;
    let plans: Vec<_> = items
        .into_iter()
        .map(|item| {
            let mut plan = parser::date_plan(&item.field, item.default_pattern.as_deref(), date);
            if plan.error.is_none() {
                let mut current = date;
                for (index, offset) in item.field.offsets.iter().enumerate() {
                    let next = item.dates.get(index).copied().flatten();
                    plan.error = parser::date_offset(current, next, offset.value);
                    if plan.error.is_some() {
                        break;
                    }
                    current = next;
                }
            }
            plan
        })
        .collect();
    Ok(json!(plans))
}

fn date_patterns(args: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    struct Item {
        pattern: String,
        values: Vec<String>,
    }
    let items: Vec<Item> = decode(args["items"].clone())?;
    Ok(json!(items
        .iter()
        .map(|item| parser::date_pattern(&item.pattern, &item.values))
        .collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporal_batch_keeps_failed_offsets_local() {
        let plans=rule("date_plans",json!({"date":0,"items":[
            {"field":{"kind":"date","format":"yyyy","offsets":[]}},
            {"field":{"kind":"time","format":"HH","offsets":[{"component":"hour","value":1}]},"dates":[null]}
        ]})).unwrap();
        assert_eq!(plans[0]["pattern"], "yyyy");
        assert!(plans[1]["error"].is_string());
    }
}
