use super::protocol::{ErrorCode, ErrorObject};
use crate::client_capability;
use crate::keyboard;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use url::Url;

pub(super) const PROTOCOL_VERSION: u32 = 1;
pub(super) const CONTRACT_VERSION: u32 = 2;
const MAX_COMPONENT_NAME_CHARS: usize = 128;
const MAX_COMPONENT_VERSION_CHARS: usize = 64;
const MAX_SNAPSHOT_PINS: usize = 100;
const DEFAULT_QUERY_LIMIT: usize = 20;
const MIN_QUERY_LIMIT: usize = 1;
const MAX_QUERY_LIMIT: usize = 50;
const MAX_QUERY_CHARS: usize = 128;
const MAX_PIN_CODE_CHARS: usize = 64;
const MAX_PIN_TEXT_CHARS: usize = 64;
const MAX_BUNDLE_ID_CHARS: usize = 128;

const SNAPSHOT_SECTIONS: [&str; 7] = [
    "status",
    "keyboard",
    "templates_summary",
    "pins",
    "providers",
    "diagnostics",
    "agent",
];
const DEFAULT_SNAPSHOT_SECTIONS: [&str; 3] = ["status", "keyboard", "agent"];
const QUERY_DOMAINS: [&str; 6] = [
    "templates",
    "pins",
    "keyboard_catalog",
    "call_log",
    "tis_diagnostics",
    "host_capability",
];
const ACT_ACTIONS: [&str; 6] = [
    "set_input_mode",
    "set_keyboard_option",
    "set_app_english",
    "pin_word",
    "unpin_word",
    "redeploy_engine",
];
const INPUT_METHODS: [&str; 3] = ["pinyin", "doublePinyin", "wubi"];
const DOUBLE_PINYIN_SCHEMES: [&str; 8] = [
    "flypy", "mspy", "shoudao", "ziranma", "sogou", "abc", "ziguang", "jiajia",
];
const WUBI_SCHEMES: [&str; 4] = ["jidian86", "pinyinMix", "jidian98", "pinyinMix98"];
const WUBI_CANDIDATE_MODES: [&str; 3] = ["normal", "singleFirst", "singleOnly"];

#[derive(Clone, Debug, PartialEq, Eq)]
enum OptionValueSpec {
    Boolean,
    Integer { min: i64, max: i64 },
    Enum(&'static [&'static str]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyboardOptionEntry {
    key: String,
    category: &'static str,
    value_spec: OptionValueSpec,
    reapplies_configuration: bool,
}

fn keyboard_option_entries() -> Vec<KeyboardOptionEntry> {
    let catalog = keyboard::catalog();
    let mut entries = vec![
        KeyboardOptionEntry {
            key: "inputMethod".to_string(),
            category: "selection",
            value_spec: OptionValueSpec::Enum(&INPUT_METHODS),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "doublePinyinScheme".to_string(),
            category: "selection",
            value_spec: OptionValueSpec::Enum(&DOUBLE_PINYIN_SCHEMES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "wubiScheme".to_string(),
            category: "selection",
            value_spec: OptionValueSpec::Enum(&WUBI_SCHEMES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "wubiCandidateMode".to_string(),
            category: "selection",
            value_spec: OptionValueSpec::Enum(&WUBI_CANDIDATE_MODES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "pageSize".to_string(),
            category: "selection",
            value_spec: OptionValueSpec::Integer { min: 3, max: 9 },
            reapplies_configuration: true,
        },
    ];

    if let Some(switches) = catalog.get("switches").and_then(Value::as_array) {
        for row in switches {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                entries.push(KeyboardOptionEntry {
                    key: id.to_string(),
                    category: "switch",
                    value_spec: OptionValueSpec::Boolean,
                    reapplies_configuration: row
                        .get("reappliesConfiguration")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                });
            }
        }
    }

    if let Some(fuzzy) = catalog.get("fuzzy").and_then(Value::as_array) {
        for row in fuzzy {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                entries.push(KeyboardOptionEntry {
                    key: format!("fuzzy.{id}"),
                    category: "fuzzy",
                    value_spec: OptionValueSpec::Boolean,
                    reapplies_configuration: true,
                });
            }
        }
    }

    entries.push(KeyboardOptionEntry {
        key: "keyboardRerankEnabled".to_string(),
        category: "experimental",
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });
    entries.push(KeyboardOptionEntry {
        key: "settledRerankEnabled".to_string(),
        category: "experimental",
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });
    entries.push(KeyboardOptionEntry {
        key: "rememberAppMode".to_string(),
        category: "habit",
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });

    entries
}

fn option_spec_json(entry: &KeyboardOptionEntry) -> Value {
    let mut obj = Map::new();
    obj.insert("key".into(), json!(entry.key));
    obj.insert("category".into(), json!(entry.category));
    match entry.value_spec {
        OptionValueSpec::Boolean => {
            obj.insert("valueType".into(), json!("boolean"));
        }
        OptionValueSpec::Integer { min, max } => {
            obj.insert("valueType".into(), json!("integer"));
            obj.insert("min".into(), json!(min));
            obj.insert("max".into(), json!(max));
        }
        OptionValueSpec::Enum(values) => {
            obj.insert("valueType".into(), json!("enum"));
            obj.insert("allowedValues".into(), json!(values));
        }
    }
    Value::Object(obj)
}

pub(super) fn endpoint_host(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower_prefix = trimmed.get(..8).unwrap_or(trimmed).to_ascii_lowercase();
    if !lower_prefix.starts_with("https://") && !lower_prefix.starts_with("http://") {
        return String::new();
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return String::new();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return String::new();
    }
    let Some(host) = parsed.host_str().filter(|host| !host.is_empty()) else {
        return String::new();
    };
    match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

pub(super) fn hello_validate_params(args: Value) -> Result<Value, String> {
    let check_component = |key: &str, value: &Value| -> Result<(), &'static str> {
        let Some(name) = value.get("name").and_then(Value::as_str) else {
            return Err(if key == "helper" { "helper" } else { "agentClient" });
        };
        let Some(version) = value.get("version").and_then(Value::as_str) else {
            return Err(if key == "helper" { "helper" } else { "agentClient" });
        };
        if name.chars().count() > MAX_COMPONENT_NAME_CHARS
            || version.chars().count() > MAX_COMPONENT_VERSION_CHARS
        {
            return Err(if key == "helper" { "helper" } else { "agentClient" });
        }
        Ok(())
    };
    if let Err(field) = check_component("helper", &args["helper"]) {
        return Ok(json!({ "valid": false, "invalid_field": field }));
    }
    if let Some(agent_client) = args.get("agentClient").filter(|v| !v.is_null()) {
        if let Err(field) = check_component("agentClient", agent_client) {
            return Ok(json!({ "valid": false, "invalid_field": field }));
        }
    }
    Ok(json!({ "valid": true, "invalid_field": Value::Null }))
}

pub(super) fn scrub_home_paths(input: &str) -> String {
    let mac_prefix = ["/", "Users", "/"].concat();
    let linux_prefix = ["/", "home", "/"].concat();
    let mut output = input.to_string();
    for prefix in [mac_prefix, linux_prefix] {
        let mut cursor = 0;
        while let Some(rel) = output[cursor..].find(&prefix) {
            let start = cursor + rel;
            let after_prefix = start + prefix.len();
            let rest = &output[after_prefix..];
            let end_rel = rest
                .find(|ch: char| ch == '/' || ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | ']'))
                .unwrap_or(rest.len());
            if end_rel > 0 && rest.as_bytes().get(end_rel) == Some(&b'/') {
                let replace_end = after_prefix + end_rel + 1;
                output.replace_range(start..replace_end, "~/");
                cursor = start + 2;
            } else if end_rel > 0 {
                let replace_end = after_prefix + end_rel;
                output.replace_range(start..replace_end, "~");
                cursor = start + 1;
            } else {
                cursor = after_prefix;
            }
        }
    }
    output
}

fn resolve_sections_list(raw: Option<&Value>) -> Result<Vec<String>, &'static str> {
    let Some(value) = raw else {
        return Ok(DEFAULT_SNAPSHOT_SECTIONS
            .iter()
            .map(|s| (*s).to_string())
            .collect());
    };
    if value.is_null() {
        return Ok(DEFAULT_SNAPSHOT_SECTIONS
            .iter()
            .map(|s| (*s).to_string())
            .collect());
    }
    let Some(items) = value.as_array() else {
        return Err("sections");
    };
    if items.is_empty() {
        return Ok(DEFAULT_SNAPSHOT_SECTIONS
            .iter()
            .map(|s| (*s).to_string())
            .collect());
    }
    let mut seen = BTreeSet::new();
    let mut resolved = Vec::with_capacity(items.len());
    for item in items {
        let Some(name) = item.as_str() else {
            return Err("sections");
        };
        if !SNAPSHOT_SECTIONS.contains(&name) || !seen.insert(name) {
            return Err("sections");
        }
        resolved.push(name.to_string());
    }
    Ok(resolved)
}

pub(super) fn snapshot_resolve_sections(args: Value) -> Result<Value, String> {
    match resolve_sections_list(args.get("sections")) {
        Ok(sections) => Ok(json!({ "valid": true, "sections": sections, "invalid_field": Value::Null })),
        Err(field) => Ok(json!({ "valid": false, "sections": [], "invalid_field": field })),
    }
}

pub(super) fn snapshot_assemble(args: Value) -> Result<Value, String> {
    let sections = resolve_sections_list(args.get("sections"))
        .map_err(|field| format!("invalid_{field}"))?;
    let mut out = Map::new();
    out.insert("sections".into(), json!(sections));

    for section in &sections {
        match section.as_str() {
            "status" => {
                let s = &args["status"];
                let schema_id = s["schema_id"].as_str().unwrap_or("");
                let schema_name = s["schema_name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| resolve_schema_name(schema_id));
                let input_mode = if s["ascii_mode"].as_bool().unwrap_or(false) {
                    "english"
                } else {
                    "chinese"
                };
                out.insert(
                    "status".into(),
                    json!({
                        "appVersion": s["app_version"].as_str().unwrap_or(""),
                        "appBuild": s["app_build"].as_str().unwrap_or(""),
                        "resourceGeneration": s["resource_generation"].as_str().unwrap_or(""),
                        "inputSchema": { "id": schema_id, "name": schema_name },
                        "inputMode": input_mode,
                        "exposedTemplateCount": s["exposed_template_count"].as_u64().unwrap_or(0),
                        "isSecureInputEnabled": s["is_secure_input_enabled"].as_bool().unwrap_or(false),
                    }),
                );
            }
            "keyboard" => {
                let k = &args["keyboard"];
                let raw_bundles = k["app_english_bundle_ids"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let mut bundles = keyboard::normalized_bundle_ids(&raw_bundles);
                bundles.sort();
                let fuzzy_mask = k["fuzzy_mask"].as_u64().unwrap_or(0);
                let effective = keyboard::effective(&json!({
                    "inputMethod": k["input_method"],
                    "doublePinyin": k["double_pinyin_scheme"],
                    "wubiScheme": k["wubi_scheme"],
                    "pageSize": k["page_size"],
                }));
                out.insert(
                    "keyboard".into(),
                    json!({
                        "inputMethod": effective["inputMethod"],
                        "doublePinyinScheme": effective["doublePinyin"],
                        "wubiScheme": effective["wubiScheme"],
                        "pageSize": effective["pageSize"],
                        "fuzzyPinyinEnabled": fuzzy_mask != 0,
                        "fuzzyMask": fuzzy_mask,
                        "keyboardRerankEnabled": k["keyboard_rerank_enabled"].as_bool().unwrap_or(false),
                        "settledRerankEnabled": k["settled_rerank_enabled"].as_bool().unwrap_or(false),
                        "appEnglishBundleIDs": bundles,
                        "rememberAppMode": k["remember_app_mode"].as_bool().unwrap_or(true),
                    }),
                );
            }
            "templates_summary" => {
                let t = &args["templates_summary"];
                out.insert(
                    "templates_summary".into(),
                    json!({
                        "exposedCount": t["exposed_count"].as_u64().unwrap_or(0),
                        "totalCount": t["total_count"].as_u64().unwrap_or(0),
                        "pendingReviewCount": t["pending_review_count"].as_u64().unwrap_or(0),
                    }),
                );
            }
            "pins" => {
                let p = &args["pins"];
                let raw_items = p["items"].as_array().cloned().unwrap_or_default();
                let count = raw_items.len();
                let truncated = count > MAX_SNAPSHOT_PINS;
                let items: Vec<Value> = raw_items
                    .into_iter()
                    .take(MAX_SNAPSHOT_PINS)
                    .map(|item| {
                        json!({
                            "code": item["code"].as_str().unwrap_or(""),
                            "text": item["text"].as_str().unwrap_or(""),
                            "traditional": item["traditional"].as_bool().unwrap_or(false),
                        })
                    })
                    .collect();
                out.insert(
                    "pins".into(),
                    json!({
                        "count": count,
                        "revision": p["revision"].as_u64().unwrap_or(0),
                        "truncated": truncated,
                        "items": items,
                    }),
                );
            }
            "providers" => {
                let pr = &args["providers"];
                let profiles: Vec<Value> = pr["profiles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| {
                        let mut item = Map::new();
                        item.insert("id".into(), json!(row["id"].as_str().unwrap_or("")));
                        item.insert("name".into(), json!(row["name"].as_str().unwrap_or("")));
                        let host = endpoint_host(row["endpoint"].as_str().unwrap_or(""));
                        item.insert("endpointHost".into(), json!(host));
                        item.insert("model".into(), json!(row["model"].as_str().unwrap_or("")));
                        item.insert(
                            "isDefault".into(),
                            json!(row["is_default"].as_bool().unwrap_or(false)),
                        );
                        if let Some(verified) = row["verified_at"].as_str().filter(|s| !s.is_empty()) {
                            item.insert("verifiedAt".into(), json!(verified));
                        }
                        Value::Object(item)
                    })
                    .collect();
                out.insert(
                    "providers".into(),
                    json!({
                        "cloudEnabled": pr["cloud_enabled"].as_bool().unwrap_or(false),
                        "voiceInputEnabled": pr["voice_input_enabled"].as_bool().unwrap_or(false),
                        "selectionMenuEnabled": pr["selection_menu_enabled"].as_bool().unwrap_or(false),
                        "profiles": profiles,
                    }),
                );
            }
            "diagnostics" => {
                let d = &args["diagnostics"];
                let mut item = Map::new();
                let tis_status = d["tis_status"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("ok");
                item.insert("tisStatus".into(), json!(tis_status));
                if let Some(current) = d["current_input_source_id"].as_str().filter(|s| !s.is_empty()) {
                    item.insert("currentInputSourceId".into(), json!(current));
                }
                item.insert(
                    "isOwltypeSelected".into(),
                    json!(d["is_owltype_selected"].as_bool().unwrap_or(false)),
                );
                out.insert("diagnostics".into(), Value::Object(item));
            }
            "agent" => {
                let a = &args["agent"];
                out.insert(
                    "agent".into(),
                    json!({
                        "accessEnabled": a["access_enabled"].as_bool().unwrap_or(false),
                        "allowConfigWrite": a["allow_config_write"].as_bool().unwrap_or(false),
                        "protocolVersion": PROTOCOL_VERSION,
                        "contractVersion": CONTRACT_VERSION,
                        "callLogCount": a["call_log_count"].as_u64().unwrap_or(0),
                    }),
                );
            }
            _ => {}
        }
    }

    Ok(Value::Object(out))
}

fn resolve_schema_name(schema_id: &str) -> String {
    let cat = keyboard::catalog();
    if let Some(schemas) = cat.get("schemas").and_then(Value::as_array) {
        for s in schemas {
            if s.get("id").and_then(Value::as_str) == Some(schema_id) {
                if let Some(name) = s.get("name").and_then(Value::as_str) {
                    return name.to_string();
                }
            }
        }
    }
    schema_id.to_string()
}

fn validate_query_fields(args: &Value) -> Result<(String, usize, Option<String>), &'static str> {
    let Some(domain) = args.get("domain").and_then(Value::as_str) else {
        return Err("domain");
    };
    if !QUERY_DOMAINS.contains(&domain) {
        return Err("domain");
    }
    let limit = match args.get("limit") {
        None | Some(Value::Null) => DEFAULT_QUERY_LIMIT,
        Some(value) => {
            let Some(n) = value.as_i64() else {
                return Err("limit");
            };
            if !(MIN_QUERY_LIMIT as i64..=MAX_QUERY_LIMIT as i64).contains(&n) {
                return Err("limit");
            }
            n as usize
        }
    };
    let query = match args.get("query") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let Some(text) = value.as_str() else {
                return Err("query");
            };
            if text.chars().count() > MAX_QUERY_CHARS {
                return Err("query");
            }
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_lowercase())
            }
        }
    };
    Ok((domain.to_string(), limit, query))
}

pub(super) fn query_validate_params(args: Value) -> Result<Value, String> {
    match validate_query_fields(&args) {
        Ok((_, limit, _)) => Ok(json!({ "valid": true, "limit": limit, "invalid_field": Value::Null })),
        Err(field) => Ok(json!({ "valid": false, "limit": DEFAULT_QUERY_LIMIT, "invalid_field": field })),
    }
}

pub(super) fn query_execute(args: Value) -> Result<Value, String> {
    let (domain, limit, needle) =
        validate_query_fields(&args).map_err(|field| format!("invalid_{field}"))?;
    let matches_needle = |haystack: &str| match needle.as_deref() {
        None => true,
        Some(q) => haystack.to_lowercase().contains(q),
    };

    match domain.as_str() {
        "templates" => {
            let items: Vec<Value> = args["templates"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    let title = item["title"].as_str().unwrap_or("");
                    let id = item["id"].as_str().unwrap_or("");
                    matches_needle(title) || matches_needle(id)
                })
                .cloned()
                .collect();
            let total = items.len();
            let truncated = total > limit;
            let sliced: Vec<Value> = items.into_iter().take(limit).collect();
            Ok(json!({
                "domain": "templates",
                "totalCount": total,
                "truncated": truncated,
                "templates": sliced,
            }))
        }
        "pins" => {
            let items: Vec<Value> = args["pins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    let code = item["code"].as_str().unwrap_or("");
                    let text = item["text"].as_str().unwrap_or("");
                    matches_needle(code) || matches_needle(text)
                })
                .map(|item| {
                    json!({
                        "code": item["code"].as_str().unwrap_or(""),
                        "text": item["text"].as_str().unwrap_or(""),
                        "traditional": item["traditional"].as_bool().unwrap_or(false),
                    })
                })
                .collect();
            let total = items.len();
            let truncated = total > limit;
            let sliced: Vec<Value> = items.into_iter().take(limit).collect();
            Ok(json!({
                "domain": "pins",
                "totalCount": total,
                "truncated": truncated,
                "revision": args["revision"].as_u64().unwrap_or(0),
                "pins": sliced,
            }))
        }
        "keyboard_catalog" => {
            let all_options: Vec<KeyboardOptionEntry> = keyboard_option_entries()
                .into_iter()
                .filter(|opt| matches_needle(&opt.key) || matches_needle(opt.category))
                .collect();
            let total = all_options.len();
            let truncated = total > limit;
            let options: Vec<Value> = all_options
                .into_iter()
                .take(limit)
                .map(|entry| option_spec_json(&entry))
                .collect();
            let schemas: Vec<Value> = keyboard::catalog()["schemas"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    json!({
                        "id": row["id"].as_str().unwrap_or(""),
                        "name": row["name"].as_str().unwrap_or(""),
                    })
                })
                .collect();
            Ok(json!({
                "domain": "keyboard_catalog",
                "totalCount": total,
                "truncated": truncated,
                "options": options,
                "schemas": schemas,
            }))
        }
        "call_log" => {
            let entries: Vec<Value> = args["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    let client = item["client"].as_str().unwrap_or("");
                    let peer = item["peerProcess"].as_str().unwrap_or("");
                    let method = item["method"].as_str().unwrap_or("");
                    let outcome = item["outcome"].as_str().unwrap_or("");
                    matches_needle(client)
                        || matches_needle(peer)
                        || matches_needle(method)
                        || matches_needle(outcome)
                })
                .map(|item| {
                    let mut obj = Map::new();
                    obj.insert("at".into(), json!(item["at"].as_str().unwrap_or("")));
                    obj.insert("client".into(), json!(item["client"].as_str().unwrap_or("")));
                    if let Some(peer) = item["peerProcess"].as_str().filter(|s| !s.is_empty()) {
                        obj.insert("peerProcess".into(), json!(peer));
                    }
                    obj.insert("method".into(), json!(item["method"].as_str().unwrap_or("")));
                    obj.insert("outcome".into(), json!(item["outcome"].as_str().unwrap_or("")));
                    Value::Object(obj)
                })
                .collect();
            let total = entries.len();
            let truncated = total > limit;
            let sliced: Vec<Value> = entries.into_iter().take(limit).collect();
            Ok(json!({
                "domain": "call_log",
                "totalCount": total,
                "truncated": truncated,
                "entries": sliced,
            }))
        }
        "tis_diagnostics" => {
            let report = &args["report"];
            let mut obj = Map::new();
            obj.insert("domain".into(), json!("tis_diagnostics"));
            let tis_status = report["summary_code"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("ok");
            obj.insert("tisStatus".into(), json!(tis_status));
            if let Some(current) = report["current_source_id"].as_str().filter(|s| !s.is_empty()) {
                obj.insert("currentInputSourceId".into(), json!(current));
            }
            obj.insert(
                "isOwltypeSelected".into(),
                json!(report["is_owltype_selected"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "installed".into(),
                json!(report["installed"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "bundleIdMatches".into(),
                json!(report["bundle_id_matches"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "dataRootExists".into(),
                json!(report["data_root_exists"].as_bool().unwrap_or(false)),
            );
            if let Some(layer) = report["first_failing_layer"].as_str().filter(|s| !s.is_empty()) {
                obj.insert("firstFailingLayer".into(), json!(layer));
            }
            if let Some(msg) = report["user_message"].as_str().filter(|s| !s.is_empty()) {
                obj.insert("userMessage".into(), json!(scrub_home_paths(msg)));
            }
            let actionable = scrub_home_paths(report["actionable"].as_str().unwrap_or(""));
            obj.insert("actionable".into(), json!(actionable));
            let layers: Vec<Value> = report["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    let mut layer_obj = Map::new();
                    layer_obj.insert("layer".into(), json!(row["layer"].as_str().unwrap_or("")));
                    if let Some(ok) = row["ok"].as_bool() {
                        layer_obj.insert("ok".into(), json!(ok));
                    }
                    if let Some(code) = row["code"].as_str().filter(|s| !s.is_empty()) {
                        layer_obj.insert("code".into(), json!(code));
                    }
                    let detail = scrub_home_paths(row["detail"].as_str().unwrap_or(""));
                    layer_obj.insert("detail".into(), json!(detail));
                    Value::Object(layer_obj)
                })
                .collect();
            obj.insert("layers".into(), Value::Array(layers));
            Ok(Value::Object(obj))
        }
        "host_capability" => {
            let host = &args["host"];
            let bundle_id = host["bundle_id"].as_str().filter(|s| !s.is_empty());
            let is_secure = host["is_secure_input"].as_bool().unwrap_or(false);
            let links_electron = host["links_electron_framework"].as_bool().unwrap_or(false);
            let eval_input = json!({
                "host": {
                    "bundleID": bundle_id.unwrap_or(""),
                    "linksElectronFramework": links_electron,
                },
                "privacy": {
                    "isSecureInputEnabled": is_secure,
                }
            });
            let decisions = client_capability::evaluate(&eval_input);
            let mut obj = Map::new();
            obj.insert("domain".into(), json!("host_capability"));
            if let Some(bundle) = bundle_id {
                obj.insert("bundleId".into(), json!(bundle));
            }
            obj.insert("isSecureInput".into(), json!(is_secure));
            obj.insert(
                "allowsSelectedRange".into(),
                json!(decisions["selectedRange"]["allowed"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "allowsSurroundingText".into(),
                json!(decisions["surroundingText"]["allowed"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "allowsReplacementRange".into(),
                json!(decisions["replacementRange"]["allowed"].as_bool().unwrap_or(false)),
            );
            obj.insert(
                "selectedRangeReason".into(),
                json!(decisions["selectedRange"]["reason"].as_str().unwrap_or("denied")),
            );
            obj.insert(
                "surroundingTextReason".into(),
                json!(decisions["surroundingText"]["reason"].as_str().unwrap_or("denied")),
            );
            obj.insert(
                "replacementRangeReason".into(),
                json!(decisions["replacementRange"]["reason"].as_str().unwrap_or("denied")),
            );
            Ok(Value::Object(obj))
        }
        _ => Err("invalid_domain".to_string()),
    }
}

pub(super) fn check_config_write(args: Value) -> Result<Value, String> {
    let allowed = args["allow_config_write"].as_bool().unwrap_or(false);
    if allowed {
        Ok(json!({ "allowed": true, "error": Value::Null }))
    } else {
        let err = ErrorObject {
            code: ErrorCode::CapabilityDisabled,
            message: "Agent config writes are turned off in Owltype settings".to_string(),
            data: None,
        };
        Ok(json!({
            "allowed": false,
            "error": {
                "code": err.code.code(),
                "message": err.message,
            }
        }))
    }
}

fn check_allowed_keys(map: &Map<String, Value>, allowed: &[&str]) -> bool {
    map.keys().all(|key| allowed.contains(&key.as_str()))
}

fn validate_pin_fields(map: &Map<String, Value>) -> Result<(String, String, bool), &'static str> {
    if !check_allowed_keys(map, &["code", "text", "traditional"]) {
        return Err("params");
    }
    let Some(code) = map.get("code").and_then(Value::as_str) else {
        return Err("code");
    };
    let code_ok = (1..=MAX_PIN_CODE_CHARS).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_lowercase());
    if !code_ok {
        return Err("code");
    }
    let Some(text) = map.get("text").and_then(Value::as_str) else {
        return Err("text");
    };
    let text_chars = text.chars().count();
    let text_ok = (1..=MAX_PIN_TEXT_CHARS).contains(&text_chars)
        && !text.trim().is_empty()
        && text.chars().all(|ch| !ch.is_control());
    if !text_ok {
        return Err("text");
    }
    let traditional = match map.get("traditional") {
        None => false,
        Some(value) => match value.as_bool() {
            Some(flag) => flag,
            None => return Err("traditional"),
        },
    };
    Ok((code.to_string(), text.to_string(), traditional))
}

fn build_act_plan(action: &str, params: Option<&Value>) -> Result<Value, &'static str> {
    if !ACT_ACTIONS.contains(&action) {
        return Err("action");
    }
    match action {
        "set_input_mode" => {
            let Some(map) = params.and_then(Value::as_object) else {
                return Err("params");
            };
            if !check_allowed_keys(map, &["mode"]) {
                return Err("params");
            }
            let Some(mode) = map.get("mode").and_then(Value::as_str) else {
                return Err("mode");
            };
            let ascii_mode = match mode {
                "chinese" => false,
                "english" => true,
                _ => return Err("mode"),
            };
            Ok(json!({
                "effect": "set_input_mode",
                "asciiMode": ascii_mode,
                "detail": format!("inputMode={mode}"),
            }))
        }
        "set_keyboard_option" => {
            let Some(map) = params.and_then(Value::as_object) else {
                return Err("params");
            };
            if !check_allowed_keys(map, &["key", "value"]) {
                return Err("params");
            }
            let Some(key) = map.get("key").and_then(Value::as_str) else {
                return Err("key");
            };
            let Some(value) = map.get("value") else {
                return Err("value");
            };
            let entries = keyboard_option_entries();
            let Some(spec) = entries.iter().find(|entry| entry.key == key) else {
                return Err("key");
            };
            match spec.value_spec {
                OptionValueSpec::Boolean => {
                    let Some(flag) = value.as_bool() else {
                        return Err("value");
                    };
                    Ok(json!({
                        "effect": "set_keyboard_option",
                        "key": spec.key,
                        "category": spec.category,
                        "boolValue": flag,
                        "reappliesConfiguration": spec.reapplies_configuration,
                        "detail": format!("{}={flag}", spec.key),
                    }))
                }
                OptionValueSpec::Integer { min, max } => {
                    let Some(number) = value.as_i64() else {
                        return Err("value");
                    };
                    if !(min..=max).contains(&number) {
                        return Err("value");
                    }
                    Ok(json!({
                        "effect": "set_keyboard_option",
                        "key": spec.key,
                        "category": spec.category,
                        "intValue": number,
                        "reappliesConfiguration": spec.reapplies_configuration,
                        "detail": format!("{}={number}", spec.key),
                    }))
                }
                OptionValueSpec::Enum(allowed) => {
                    let Some(text) = value.as_str() else {
                        return Err("value");
                    };
                    if !allowed.contains(&text) {
                        return Err("value");
                    }
                    Ok(json!({
                        "effect": "set_keyboard_option",
                        "key": spec.key,
                        "category": spec.category,
                        "stringValue": text,
                        "reappliesConfiguration": spec.reapplies_configuration,
                        "detail": format!("{}={text}", spec.key),
                    }))
                }
            }
        }
        "set_app_english" => {
            let Some(map) = params.and_then(Value::as_object) else {
                return Err("params");
            };
            if !check_allowed_keys(map, &["bundleId", "enabled"]) {
                return Err("params");
            }
            let Some(bundle_id) = map.get("bundleId").and_then(Value::as_str) else {
                return Err("bundleId");
            };
            let bundle_ok = (1..=MAX_BUNDLE_ID_CHARS).contains(&bundle_id.len())
                && keyboard::normalized_bundle_ids(bundle_id) == vec![bundle_id.to_string()];
            if !bundle_ok {
                return Err("bundleId");
            }
            let Some(enabled) = map.get("enabled").and_then(Value::as_bool) else {
                return Err("enabled");
            };
            Ok(json!({
                "effect": "set_app_english",
                "bundleId": bundle_id,
                "enabled": enabled,
                "detail": format!("appEnglish[{bundle_id}]={enabled}"),
            }))
        }
        "pin_word" | "unpin_word" => {
            let Some(map) = params.and_then(Value::as_object) else {
                return Err("params");
            };
            let (code, text, traditional) = validate_pin_fields(map)?;
            Ok(json!({
                "effect": action,
                "code": code,
                "text": text,
                "traditional": traditional,
                "detail": format!("{action}:{code}"),
            }))
        }
        "redeploy_engine" => {
            match params {
                None | Some(Value::Null) => {}
                Some(Value::Object(map)) if map.is_empty() => {}
                Some(_) => return Err("params"),
            }
            Ok(json!({
                "effect": "redeploy_engine",
                "detail": "redeploy_engine",
            }))
        }
        _ => Err("action"),
    }
}

pub(super) fn act_validate_params(args: Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("");
    match build_act_plan(action, args.get("params")) {
        Ok(_) => Ok(json!({ "valid": true, "invalid_field": Value::Null })),
        Err(field) => Ok(json!({ "valid": false, "invalid_field": field })),
    }
}

pub(super) fn act_plan(args: Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("");
    match build_act_plan(action, args.get("params")) {
        Ok(plan) => Ok(json!({ "valid": true, "plan": plan, "invalid_field": Value::Null })),
        Err(field) => Ok(json!({ "valid": false, "plan": Value::Null, "invalid_field": field })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_host_strips_credentials_path_and_query() {
        assert_eq!(
            endpoint_host(&format!(
                "{}://{}:{}@{}/v1/chat?key=secret#frag",
                "https", "sk-secret", "pass", "API.DeepSeek.com:443"
            )),
            "api.deepseek.com"
        );
        assert_eq!(
            endpoint_host(&format!(
                "{}://{}:{}@{}/v1?key=abc",
                "https", "user", "pass", "api.example.com"
            )),
            "api.example.com"
        );
        assert_eq!(
            endpoint_host(&format!(
                "{}://{}:{}@{}/v1?key=abc",
                "https", "user", "pass", "api.example.com:8443"
            )),
            "api.example.com:8443"
        );
        assert_eq!(endpoint_host("https://api.openai.com/v1"), "api.openai.com");
        assert_eq!(endpoint_host("http://127.0.0.1:11434/api"), "127.0.0.1:11434");
        assert_eq!(endpoint_host("https:sk-secret-token"), "");
        assert_eq!(endpoint_host("ftp://api.example.com/v1"), "");
        assert_eq!(endpoint_host("https://api.deepseek.com\\v1\\secret"), "api.deepseek.com");
        assert!(!endpoint_host("https://api.deepseek.com\\v1\\secret").contains("secret"));
        assert_eq!(endpoint_host(""), "");
    }

    #[test]
    fn hello_validate_params_enforces_component_bounds() {
        let ok = hello_validate_params(json!({
            "helper": {"name": "a".repeat(128), "version": "1".repeat(64)},
            "agentClient": {"name": "b".repeat(128), "version": "2".repeat(64)}
        }))
        .unwrap();
        assert_eq!(ok["valid"], true);

        let long_name = hello_validate_params(json!({
            "helper": {"name": "owltype-mcp", "version": "0.1.0"},
            "agentClient": {"name": "b".repeat(129), "version": "1.0"}
        }))
        .unwrap();
        assert_eq!(long_name["valid"], false);
        assert_eq!(long_name["invalid_field"], "agentClient");

        let long_ver = hello_validate_params(json!({
            "helper": {"name": "owltype-mcp", "version": "v".repeat(65)}
        }))
        .unwrap();
        assert_eq!(long_ver["valid"], false);
        assert_eq!(long_ver["invalid_field"], "helper");
    }

    #[test]
    fn scrub_home_paths_redacts_macos_and_linux_home_dirs() {
        let mac_path = format!(
            "missing {}alice/Library/Application Support/Owltype",
            ["/", "Users", "/"].concat()
        );
        assert_eq!(
            scrub_home_paths(&mac_path),
            "missing ~/Library/Application Support/Owltype"
        );
        let linux_path = format!("at {}bob/.config/owltype", ["/", "home", "/"].concat());
        assert_eq!(scrub_home_paths(&linux_path), "at ~/.config/owltype");
    }

    #[test]
    fn snapshot_defaults_and_redaction_rules() {
        let defaults = snapshot_resolve_sections(json!({})).unwrap();
        assert_eq!(defaults["valid"], true);
        assert_eq!(defaults["sections"], json!(["status", "keyboard", "agent"]));

        let empty = snapshot_resolve_sections(json!({"sections": []})).unwrap();
        assert_eq!(empty["sections"], json!(["status", "keyboard", "agent"]));

        let dup = snapshot_resolve_sections(json!({"sections": ["status", "status"]})).unwrap();
        assert_eq!(dup["valid"], false);

        let many_pins: Vec<Value> = (0..120)
            .map(|i| json!({"code": format!("code{i}"), "text": format!("词{i}"), "traditional": false}))
            .collect();
        let snap = snapshot_assemble(json!({
            "sections": ["pins", "providers", "keyboard"],
            "pins": {"revision": 7, "items": many_pins},
            "providers": {
                "cloud_enabled": true,
                "voice_input_enabled": false,
                "selection_menu_enabled": true,
                "profiles": [{
                    "id": "p1",
                    "name": "DeepSeek",
                    "endpoint": format!(
                        "{}://{}:{}@{}/v1/responses?token=xyz",
                        "https", "user", "secret", "api.deepseek.com"
                    ),
                    "model": "deepseek-chat",
                    "is_default": true,
                    "secret_name": "owltype.provider.p1.apiKey",
                    "verified_at": "2026-12-14T10:00:00Z"
                }]
            },
            "keyboard": {
                "input_method": "pinyin",
                "double_pinyin_scheme": "flypy",
                "wubi_scheme": "jidian86",
                "page_size": 5,
                "fuzzy_mask": 3,
                "keyboard_rerank_enabled": true,
                "settled_rerank_enabled": false,
                "app_english_bundle_ids": ["com.microsoft.VSCode", "com.apple.Terminal"],
                "remember_app_mode": true
            }
        }))
        .unwrap();

        assert_eq!(snap["pins"]["count"], 120);
        assert_eq!(snap["pins"]["truncated"], true);
        assert_eq!(snap["pins"]["items"].as_array().unwrap().len(), 100);
        assert_eq!(snap["providers"]["profiles"][0]["endpointHost"], "api.deepseek.com");
        assert!(snap["providers"]["profiles"][0].get("secret_name").is_none());
        assert_eq!(snap["keyboard"]["fuzzyPinyinEnabled"], true);
        assert_eq!(
            snap["keyboard"]["appEnglishBundleIDs"],
            json!(["com.apple.Terminal", "com.microsoft.VSCode"])
        );
    }

    #[test]
    fn query_domains_filter_redact_and_evaluate_host_capability() {
        let cat = query_execute(json!({
            "domain": "keyboard_catalog",
            "limit": 50,
            "query": "fuzzy"
        }))
        .unwrap();
        assert_eq!(cat["domain"], "keyboard_catalog");
        assert_eq!(cat["totalCount"], 9);
        assert_eq!(cat["truncated"], false);

        let host_cap = query_execute(json!({
            "domain": "host_capability",
            "host": {
                "bundle_id": "com.google.Chrome",
                "is_secure_input": false,
                "links_electron_framework": false
            }
        }))
        .unwrap();
        assert_eq!(host_cap["allowsSelectedRange"], false);
        assert_eq!(host_cap["allowsSurroundingText"], false);
        assert_eq!(host_cap["selectedRangeReason"], "deniedChromiumClient");

        let tis = query_execute(json!({
            "domain": "tis_diagnostics",
            "report": {
                "summary_code": "OWL-DATA-001",
                "current_source_id": "im.owltype.inputmethod.Owltype.Hans",
                "is_owltype_selected": true,
                "installed": true,
                "bundle_id_matches": true,
                "data_root_exists": false,
                "actionable": format!("missing {}alice/Library/Application Support/Owltype", ["/", "Users", "/"].concat()),
                "layers": [{"layer": "register", "ok": true, "detail": "ok"}]
            }
        }))
        .unwrap();
        assert!(!tis["actionable"].as_str().unwrap().contains("alice"));
        assert!(tis["actionable"].as_str().unwrap().contains("~/Library"));
    }

    #[test]
    fn act_gating_and_whitelist_validation() {
        let off = check_config_write(json!({"allow_config_write": false})).unwrap();
        assert_eq!(off["allowed"], false);
        assert_eq!(off["error"]["code"], -32006);

        let on = check_config_write(json!({"allow_config_write": true})).unwrap();
        assert_eq!(on["allowed"], true);

        for forbidden in [
            "reset_user_dict",
            "clear_call_log",
            "clear_clipboard_history",
            "delete_template",
            "delete_provider",
        ] {
            let res = act_validate_params(json!({"action": forbidden})).unwrap();
            assert_eq!(res["valid"], false, "{forbidden} must be rejected");
            assert_eq!(res["invalid_field"], "action");
        }

        let bad_key = act_validate_params(json!({
            "action": "set_keyboard_option",
            "params": {"key": "OwlAgentAllowConfigWrite", "value": true}
        }))
        .unwrap();
        assert_eq!(bad_key["valid"], false);
        assert_eq!(bad_key["invalid_field"], "key");

        let bad_page = act_validate_params(json!({
            "action": "set_keyboard_option",
            "params": {"key": "pageSize", "value": 99}
        }))
        .unwrap();
        assert_eq!(bad_page["valid"], false);
        assert_eq!(bad_page["invalid_field"], "value");

        let ok_fuzzy = act_plan(json!({
            "action": "set_keyboard_option",
            "params": {"key": "fuzzy.zhz", "value": true}
        }))
        .unwrap();
        assert_eq!(ok_fuzzy["valid"], true);
        assert_eq!(ok_fuzzy["plan"]["category"], "fuzzy");

        let bad_pin = act_validate_params(json!({
            "action": "pin_word",
            "params": {"code": "ni\thao", "text": "你好"}
        }))
        .unwrap();
        assert_eq!(bad_pin["valid"], false);
        assert_eq!(bad_pin["invalid_field"], "code");

        let ok_redeploy = act_plan(json!({"action": "redeploy_engine"})).unwrap();
        assert_eq!(ok_redeploy["valid"], true);
        assert_eq!(ok_redeploy["plan"]["effect"], "redeploy_engine");
    }
}
