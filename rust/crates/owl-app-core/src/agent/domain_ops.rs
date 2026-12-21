use crate::client_capability;
use crate::keyboard;
use owl_agent_contract::{
    ActAction, CallLogEntry, ErrorCode, ErrorObject, InputMode, InputSchema,
    KeyboardOptionCategory, KeyboardOptionSpec, KeyboardOptionValueType, PinnedWord,
    ProviderProfileSummary, QueryDomain, QueryResult, SnapshotAgent, SnapshotDiagnostics,
    SnapshotKeyboard, SnapshotPins, SnapshotProviders, SnapshotResult, SnapshotSection,
    SnapshotStatus, SnapshotTemplatesSummary, TisLayer, TisLayerResult, CONTRACT_VERSION,
    DEFAULT_QUERY_LIMIT, MAX_COMPONENT_NAME_CHARS, MAX_COMPONENT_VERSION_CHARS, MAX_QUERY_CHARS,
    PROTOCOL_VERSION, QUERY_LIMIT_RANGE,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use url::Url;

const MAX_SNAPSHOT_PINS: usize = 100;
const MAX_PIN_CODE_CHARS: usize = 64;
const MAX_PIN_TEXT_CHARS: usize = 64;
const MAX_BUNDLE_ID_CHARS: usize = 128;

const DEFAULT_SNAPSHOT_SECTIONS: [SnapshotSection; 3] = [
    SnapshotSection::Status,
    SnapshotSection::Keyboard,
    SnapshotSection::Agent,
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
    category: KeyboardOptionCategory,
    value_spec: OptionValueSpec,
    reapplies_configuration: bool,
}

fn keyboard_option_entries() -> Vec<KeyboardOptionEntry> {
    let catalog = keyboard::catalog();
    let mut entries = vec![
        KeyboardOptionEntry {
            key: "inputMethod".to_string(),
            category: KeyboardOptionCategory::Selection,
            value_spec: OptionValueSpec::Enum(&INPUT_METHODS),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "doublePinyinScheme".to_string(),
            category: KeyboardOptionCategory::Selection,
            value_spec: OptionValueSpec::Enum(&DOUBLE_PINYIN_SCHEMES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "wubiScheme".to_string(),
            category: KeyboardOptionCategory::Selection,
            value_spec: OptionValueSpec::Enum(&WUBI_SCHEMES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "wubiCandidateMode".to_string(),
            category: KeyboardOptionCategory::Selection,
            value_spec: OptionValueSpec::Enum(&WUBI_CANDIDATE_MODES),
            reapplies_configuration: true,
        },
        KeyboardOptionEntry {
            key: "pageSize".to_string(),
            category: KeyboardOptionCategory::Selection,
            value_spec: OptionValueSpec::Integer { min: 3, max: 9 },
            reapplies_configuration: true,
        },
    ];

    if let Some(switches) = catalog.get("switches").and_then(Value::as_array) {
        for row in switches {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                entries.push(KeyboardOptionEntry {
                    key: id.to_string(),
                    category: KeyboardOptionCategory::Switch,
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
                    category: KeyboardOptionCategory::Fuzzy,
                    value_spec: OptionValueSpec::Boolean,
                    reapplies_configuration: true,
                });
            }
        }
    }

    entries.push(KeyboardOptionEntry {
        key: "keyboardRerankEnabled".to_string(),
        category: KeyboardOptionCategory::Experimental,
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });
    entries.push(KeyboardOptionEntry {
        key: "settledRerankEnabled".to_string(),
        category: KeyboardOptionCategory::Experimental,
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });
    entries.push(KeyboardOptionEntry {
        key: "rememberAppMode".to_string(),
        category: KeyboardOptionCategory::Habit,
        value_spec: OptionValueSpec::Boolean,
        reapplies_configuration: false,
    });

    entries
}

fn option_spec(entry: KeyboardOptionEntry) -> KeyboardOptionSpec {
    let (value_type, allowed_values, min, max) = match entry.value_spec {
        OptionValueSpec::Boolean => (KeyboardOptionValueType::Boolean, None, None, None),
        OptionValueSpec::Integer { min, max } => {
            (KeyboardOptionValueType::Integer, None, Some(min), Some(max))
        }
        OptionValueSpec::Enum(values) => (
            KeyboardOptionValueType::Enum,
            Some(values.iter().map(|v| (*v).to_owned()).collect()),
            None,
            None,
        ),
    };
    KeyboardOptionSpec {
        key: entry.key,
        category: entry.category,
        value_type,
        allowed_values,
        min,
        max,
    }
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
            return Err(if key == "helper" {
                "helper"
            } else {
                "agentClient"
            });
        };
        let Some(version) = value.get("version").and_then(Value::as_str) else {
            return Err(if key == "helper" {
                "helper"
            } else {
                "agentClient"
            });
        };
        if name.chars().count() > MAX_COMPONENT_NAME_CHARS
            || version.chars().count() > MAX_COMPONENT_VERSION_CHARS
        {
            return Err(if key == "helper" {
                "helper"
            } else {
                "agentClient"
            });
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
                .find(|ch: char| {
                    ch == '/' || ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | ']')
                })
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

// Serde also accepts a single-key object for unit variants. Bridge names are strings only.
fn wire_name<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name)).ok()
}

fn resolve_sections_list(raw: Option<&Value>) -> Result<Vec<SnapshotSection>, &'static str> {
    let Some(value) = raw.filter(|v| !v.is_null()) else {
        return Ok(DEFAULT_SNAPSHOT_SECTIONS.to_vec());
    };
    let items = value.as_array().ok_or("sections")?;
    if items.is_empty() {
        return Ok(DEFAULT_SNAPSHOT_SECTIONS.to_vec());
    }
    let mut seen = BTreeSet::new();
    items
        .iter()
        .map(|item| {
            let section = item.as_str().and_then(wire_name).ok_or("sections")?;
            seen.insert(section).then_some(section).ok_or("sections")
        })
        .collect()
}

fn nonempty(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn unsigned(value: &Value) -> Result<u32, String> {
    u32::try_from(value.as_u64().unwrap_or_default()).map_err(|_| "value exceeds u32".to_owned())
}

fn count(len: usize) -> Result<u32, String> {
    u32::try_from(len).map_err(|_| "count exceeds u32".to_owned())
}

fn pinned_word(item: &Value) -> PinnedWord {
    PinnedWord {
        code: item["code"].as_str().unwrap_or_default().to_owned(),
        text: item["text"].as_str().unwrap_or_default().to_owned(),
        traditional: item["traditional"].as_bool().unwrap_or(false),
    }
}

pub(super) fn snapshot_resolve_sections(args: Value) -> Result<Value, String> {
    match resolve_sections_list(args.get("sections")) {
        Ok(sections) => {
            Ok(json!({ "valid": true, "sections": sections, "invalid_field": Value::Null }))
        }
        Err(field) => Ok(json!({ "valid": false, "sections": [], "invalid_field": field })),
    }
}

pub(super) fn snapshot_assemble(args: Value) -> Result<Value, String> {
    let sections =
        resolve_sections_list(args.get("sections")).map_err(|field| format!("invalid_{field}"))?;
    let mut out = SnapshotResult {
        sections,
        ..Default::default()
    };
    for section in &out.sections {
        match section {
            SnapshotSection::Status => {
                let s = &args["status"];
                let schema_id = s["schema_id"].as_str().unwrap_or("");
                let schema_name = s["schema_name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| resolve_schema_name(schema_id));
                out.status = Some(SnapshotStatus {
                    app_version: s["app_version"].as_str().unwrap_or_default().to_owned(),
                    app_build: s["app_build"].as_str().unwrap_or_default().to_owned(),
                    resource_generation: s["resource_generation"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    input_schema: InputSchema {
                        id: schema_id.to_owned(),
                        name: schema_name,
                    },
                    input_mode: if s["ascii_mode"].as_bool().unwrap_or(false) {
                        InputMode::English
                    } else {
                        InputMode::Chinese
                    },
                    exposed_template_count: unsigned(&s["exposed_template_count"])?,
                    is_secure_input_enabled: s["is_secure_input_enabled"]
                        .as_bool()
                        .unwrap_or(false),
                });
            }
            SnapshotSection::Keyboard => {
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
                let fuzzy_mask = unsigned(&k["fuzzy_mask"])?;
                let effective = keyboard::effective(&json!({
                    "inputMethod": k["input_method"],
                    "doublePinyin": k["double_pinyin_scheme"],
                    "wubiScheme": k["wubi_scheme"],
                    "pageSize": k["page_size"],
                }));
                out.keyboard = Some(SnapshotKeyboard {
                    input_method: effective["inputMethod"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    double_pinyin_scheme: effective["doublePinyin"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    wubi_scheme: effective["wubiScheme"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    page_size: unsigned(&effective["pageSize"])?,
                    fuzzy_pinyin_enabled: fuzzy_mask != 0,
                    fuzzy_mask,
                    keyboard_rerank_enabled: k["keyboard_rerank_enabled"]
                        .as_bool()
                        .unwrap_or(false),
                    settled_rerank_enabled: k["settled_rerank_enabled"].as_bool().unwrap_or(false),
                    app_english_bundle_ids: bundles,
                    remember_app_mode: k["remember_app_mode"].as_bool().unwrap_or(true),
                });
            }
            SnapshotSection::TemplatesSummary => {
                let t = &args["templates_summary"];
                out.templates_summary = Some(SnapshotTemplatesSummary {
                    exposed_count: unsigned(&t["exposed_count"])?,
                    total_count: unsigned(&t["total_count"])?,
                    pending_review_count: unsigned(&t["pending_review_count"])?,
                });
            }
            SnapshotSection::Pins => {
                let p = &args["pins"];
                let items = p["items"].as_array().map(Vec::as_slice).unwrap_or_default();
                out.pins = Some(SnapshotPins {
                    count: count(items.len())?,
                    revision: p["revision"].as_u64().unwrap_or(0),
                    truncated: items.len() > MAX_SNAPSHOT_PINS,
                    items: items
                        .iter()
                        .take(MAX_SNAPSHOT_PINS)
                        .map(pinned_word)
                        .collect(),
                });
            }
            SnapshotSection::Providers => {
                let pr = &args["providers"];
                let profiles = pr["profiles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| ProviderProfileSummary {
                        id: row["id"].as_str().unwrap_or_default().to_owned(),
                        name: row["name"].as_str().unwrap_or_default().to_owned(),
                        endpoint_host: endpoint_host(row["endpoint"].as_str().unwrap_or_default()),
                        model: row["model"].as_str().unwrap_or_default().to_owned(),
                        is_default: row["is_default"].as_bool().unwrap_or(false),
                        verified_at: nonempty(&row["verified_at"]),
                    })
                    .collect();
                out.providers = Some(SnapshotProviders {
                    cloud_enabled: pr["cloud_enabled"].as_bool().unwrap_or(false),
                    voice_input_enabled: pr["voice_input_enabled"].as_bool().unwrap_or(false),
                    selection_menu_enabled: pr["selection_menu_enabled"].as_bool().unwrap_or(false),
                    profiles,
                });
            }
            SnapshotSection::Diagnostics => {
                let d = &args["diagnostics"];
                out.diagnostics = Some(SnapshotDiagnostics {
                    tis_status: nonempty(&d["tis_status"]).unwrap_or_else(|| "ok".into()),
                    current_input_source_id: nonempty(&d["current_input_source_id"]),
                    is_owltype_selected: d["is_owltype_selected"].as_bool().unwrap_or(false),
                });
            }
            SnapshotSection::Agent => {
                let a = &args["agent"];
                out.agent = Some(SnapshotAgent {
                    access_enabled: a["access_enabled"].as_bool().unwrap_or(false),
                    allow_config_write: a["allow_config_write"].as_bool().unwrap_or(false),
                    protocol_version: PROTOCOL_VERSION,
                    contract_version: CONTRACT_VERSION,
                    call_log_count: unsigned(&a["call_log_count"])?,
                });
            }
        }
    }
    serde_json::to_value(out).map_err(|e| e.to_string())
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

fn validate_query_fields(
    args: &Value,
) -> Result<(QueryDomain, usize, Option<String>), &'static str> {
    let domain = args["domain"]
        .as_str()
        .and_then(wire_name)
        .ok_or("domain")?;
    let limit = match args.get("limit") {
        None | Some(Value::Null) => DEFAULT_QUERY_LIMIT,
        Some(value) => u32::deserialize(value)
            .ok()
            .filter(|n| QUERY_LIMIT_RANGE.contains(n))
            .ok_or("limit")?,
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
    Ok((domain, limit as usize, query))
}

pub(super) fn query_validate_params(args: Value) -> Result<Value, String> {
    match validate_query_fields(&args) {
        Ok((_, limit, _)) => {
            Ok(json!({ "valid": true, "limit": limit, "invalid_field": Value::Null }))
        }
        Err(field) => {
            Ok(json!({ "valid": false, "limit": DEFAULT_QUERY_LIMIT, "invalid_field": field }))
        }
    }
}

pub(super) fn query_execute(args: Value) -> Result<Value, String> {
    let (domain, limit, needle) =
        validate_query_fields(&args).map_err(|field| format!("invalid_{field}"))?;
    let matches_needle = |haystack: &str| match needle.as_deref() {
        None => true,
        Some(q) => haystack.to_lowercase().contains(q),
    };

    let result = match domain {
        QueryDomain::Templates => {
            let items: Vec<_> = args["templates"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    matches_needle(item["title"].as_str().unwrap_or_default())
                        || matches_needle(item["id"].as_str().unwrap_or_default())
                })
                .collect();
            QueryResult::Templates {
                total_count: count(items.len())?,
                truncated: items.len() > limit,
                templates: items
                    .into_iter()
                    .take(limit)
                    .map(owl_agent_contract::TemplateSummary::deserialize)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "invalid_template_summary")?,
            }
        }
        QueryDomain::Pins => {
            let items: Vec<_> = args["pins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    matches_needle(item["code"].as_str().unwrap_or_default())
                        || matches_needle(item["text"].as_str().unwrap_or_default())
                })
                .collect();
            QueryResult::Pins {
                total_count: count(items.len())?,
                truncated: items.len() > limit,
                revision: args["revision"].as_u64().unwrap_or(0),
                pins: items.into_iter().take(limit).map(pinned_word).collect(),
            }
        }
        QueryDomain::KeyboardCatalog => {
            let options: Vec<_> = keyboard_option_entries()
                .into_iter()
                .filter(|opt| matches_needle(&opt.key) || matches_needle(opt.category.as_str()))
                .collect();
            let schemas = keyboard::catalog()["schemas"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| InputSchema {
                    id: row["id"].as_str().unwrap_or_default().to_owned(),
                    name: row["name"].as_str().unwrap_or_default().to_owned(),
                })
                .collect();
            QueryResult::KeyboardCatalog {
                total_count: count(options.len())?,
                truncated: options.len() > limit,
                options: options.into_iter().take(limit).map(option_spec).collect(),
                schemas,
            }
        }
        QueryDomain::CallLog => {
            let entries: Vec<_> = args["entries"]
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
                .collect();
            QueryResult::CallLog {
                total_count: count(entries.len())?,
                truncated: entries.len() > limit,
                entries: entries
                    .into_iter()
                    .take(limit)
                    .map(|item| CallLogEntry {
                        at: item["at"].as_str().unwrap_or_default().to_owned(),
                        client: item["client"].as_str().unwrap_or_default().to_owned(),
                        peer_process: nonempty(&item["peerProcess"]),
                        method: item["method"].as_str().unwrap_or_default().to_owned(),
                        outcome: item["outcome"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect(),
            }
        }
        QueryDomain::TisDiagnostics => {
            let report = &args["report"];
            let parse_layer = |value: &Value| {
                value
                    .as_str()
                    .and_then(wire_name::<TisLayer>)
                    .ok_or("invalid_tis_layer")
            };
            let layers = report["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    Ok(TisLayerResult {
                        layer: parse_layer(&row["layer"])?,
                        ok: row["ok"].as_bool(),
                        code: nonempty(&row["code"]),
                        detail: scrub_home_paths(row["detail"].as_str().unwrap_or_default()),
                    })
                })
                .collect::<Result<_, &str>>()?;
            QueryResult::TisDiagnostics {
                tis_status: nonempty(&report["summary_code"]).unwrap_or_else(|| "ok".into()),
                current_input_source_id: nonempty(&report["current_source_id"]),
                is_owltype_selected: report["is_owltype_selected"].as_bool().unwrap_or(false),
                installed: report["installed"].as_bool().unwrap_or(false),
                bundle_id_matches: report["bundle_id_matches"].as_bool().unwrap_or(false),
                data_root_exists: report["data_root_exists"].as_bool().unwrap_or(false),
                first_failing_layer: report
                    .get("first_failing_layer")
                    .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
                    .map(parse_layer)
                    .transpose()?,
                user_message: report["user_message"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(scrub_home_paths),
                actionable: scrub_home_paths(report["actionable"].as_str().unwrap_or_default()),
                layers,
            }
        }
        QueryDomain::HostCapability => {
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
            let allowed = |key: &str| decisions[key]["allowed"].as_bool().unwrap_or(false);
            let reason = |key: &str| {
                decisions[key]["reason"]
                    .as_str()
                    .unwrap_or("denied")
                    .to_owned()
            };
            QueryResult::HostCapability {
                bundle_id: bundle_id.map(str::to_owned),
                is_secure_input: is_secure,
                allows_selected_range: allowed("selectedRange"),
                allows_surrounding_text: allowed("surroundingText"),
                allows_replacement_range: allowed("replacementRange"),
                selected_range_reason: reason("selectedRange"),
                surrounding_text_reason: reason("surroundingText"),
                replacement_range_reason: reason("replacementRange"),
            }
        }
    };
    serde_json::to_value(result).map_err(|e| e.to_string())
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
            "error": err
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

fn build_act_plan(args: &Value) -> Result<Value, &'static str> {
    let action = args["action"].as_str().ok_or("action")?;
    let params = args.get("params");
    match wire_name(action).ok_or("action")? {
        ActAction::SetInputMode => {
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
        ActAction::SetKeyboardOption => {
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
        ActAction::SetAppEnglish => {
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
        ActAction::PinWord | ActAction::UnpinWord => {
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
        ActAction::RedeployEngine => {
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
    }
}

pub(super) fn act_validate_params(args: Value) -> Result<Value, String> {
    match build_act_plan(&args) {
        Ok(_) => Ok(json!({ "valid": true, "invalid_field": Value::Null })),
        Err(field) => Ok(json!({ "valid": false, "invalid_field": field })),
    }
}

pub(super) fn act_plan(args: Value) -> Result<Value, String> {
    match build_act_plan(&args) {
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
        assert_eq!(
            endpoint_host("http://127.0.0.1:11434/api"),
            "127.0.0.1:11434"
        );
        assert_eq!(endpoint_host("https:sk-secret-token"), "");
        assert_eq!(endpoint_host("ftp://api.example.com/v1"), "");
        assert_eq!(
            endpoint_host("https://api.deepseek.com\\v1\\secret"),
            "api.deepseek.com"
        );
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
        assert_eq!(
            snap["providers"]["profiles"][0]["endpointHost"],
            "api.deepseek.com"
        );
        assert!(snap["providers"]["profiles"][0]
            .get("secret_name")
            .is_none());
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
    fn section_and_domain_names_must_be_strings() {
        let sections = snapshot_resolve_sections(json!({"sections": [{"status": null}]})).unwrap();
        assert_eq!(sections["invalid_field"], "sections");
        let query = query_validate_params(json!({"domain": {"pins": null}})).unwrap();
        assert_eq!(query["invalid_field"], "domain");
    }

    #[test]
    fn app_results_match_bridge_samples() {
        let expected: Value = serde_json::from_str(include_str!(
            "../../../../shared/contracts/agent-bridge/samples/owltype_snapshot.response.json"
        ))
        .unwrap();
        let snapshot = snapshot_assemble(json!({
            "sections": null,
            "status": {
                "app_version": "2.5.13", "app_build": "2026121401",
                "resource_generation": "dict-v2.1.19-6", "schema_id": "rime_ice",
                "schema_name": "雾凇拼音", "exposed_template_count": 2
            },
            "keyboard": {"page_size": 5, "app_english_bundle_ids": ["com.apple.Terminal"]},
            "agent": {"access_enabled": true, "call_log_count": 3}
        }))
        .unwrap();
        assert_eq!(snapshot, expected["result"]);

        let expected: Value = serde_json::from_str(include_str!(
            "../../../../shared/contracts/agent-bridge/samples/owltype_query.response.call_log.json"
        ))
        .unwrap();
        let log = query_execute(json!({
            "domain": "call_log",
            "entries": [
                {"at": "2026-12-14T12:00:00Z", "client": "grok 1.0.70 (node)",
                 "peerProcess": "node", "method": "owltype_snapshot", "outcome": "ok"},
                {"at": "2026-12-14T11:59:00Z", "client": "owltype-mcp 0.1.0",
                 "peerProcess": null, "method": "owltype_status", "outcome": "ok"}
            ]
        }))
        .unwrap();
        assert_eq!(log, expected["result"]);
    }

    #[test]
    fn reject_non_contract_result_fields() {
        assert!(query_execute(json!({
            "domain": "templates",
            "templates": [{"id":"t", "title":"Title", "parameters":[], "requirements":[], "body":"private"}]
        })).is_err());
        assert!(query_execute(json!({
            "domain": "tis_diagnostics", "report": {"layers": [{"layer":"unknown"}]}
        }))
        .is_err());
        assert!(snapshot_assemble(json!({
            "sections": ["keyboard"], "keyboard": {"fuzzy_mask": 4294967296_u64}
        }))
        .is_err());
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
