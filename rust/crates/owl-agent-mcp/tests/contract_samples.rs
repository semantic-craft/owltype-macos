//! Every file in `shared/contracts/agent-bridge/samples` decodes into the bridge types and encodes
//! back to the same JSON; every file in `samples/invalid` is rejected. Swift runs the same files in
//! `OwlAgentBridgeContractTests`.

use owl_agent_mcp::bridge::*;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn contract_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/contracts/agent-bridge")
}

fn samples(dir: &Path) -> Vec<(String, Value)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, value)
        })
        .collect()
}

/// `<method>.request[.variant].json`, `<method>.response[.variant].json` or `error.<code>.json`.
fn check(name: &str, value: &Value) -> Result<Value, String> {
    let parts: Vec<&str> = name.trim_end_matches(".json").split('.').collect();
    let text = value.to_string();
    if parts[0] == "error" {
        let response: Response = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let Response::Failure(failure) = &response else { return Err("not an error response".into()) };
        if parts.get(1) != Some(&failure.error.code.name()) {
            return Err(format!("file names {:?}, message carries {}", parts.get(1), failure.error.code.name()));
        }
        return Ok(serde_json::to_value(&response).unwrap());
    }
    let method = Method::parse(parts[0]).ok_or_else(|| format!("unknown method in file name {}", parts[0]))?;
    match parts.get(1) {
        Some(&"request") => {
            let request: Request = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let call = request.call().map_err(|e| format!("{e:?}"))?;
            if call.method() != method {
                return Err("method does not match file name".into());
            }
            Ok(serde_json::to_value(Request::new(request.id.clone(), &call)).unwrap())
        }
        Some(&"response") => {
            let response: Response = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let Response::Success(success) = response else { return Err("not a success response".into()) };
            let outcome = Outcome::decode(method, success.result.clone()).map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(Response::Success(Success { result: outcome.to_value(), ..success })).unwrap())
        }
        other => Err(format!("file name kind {other:?}")),
    }
}

#[test]
fn valid_samples_round_trip() {
    let all = samples(&contract_dir().join("samples"));
    assert!(all.len() >= 30, "expected the full sample set, found {}", all.len());
    for (name, value) in all {
        let encoded = check(&name, &value).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(encoded, value, "{name} does not round-trip");
    }
}

#[test]
fn invalid_samples_are_rejected() {
    let all = samples(&contract_dir().join("samples/invalid"));
    assert!(!all.is_empty());
    for (name, value) in all {
        assert!(check(&name, &value).is_err(), "{name} was accepted");
    }
}

#[test]
fn samples_cover_every_method_outcome_and_error() {
    let names: BTreeSet<String> = samples(&contract_dir().join("samples")).into_iter().map(|(name, _)| name).collect();
    for method in Method::ALL {
        for kind in ["request", "response"] {
            let prefix = format!("{}.{kind}", method.as_str());
            assert!(names.iter().any(|name| name.starts_with(&prefix)), "no {prefix} sample");
        }
    }
    for code in ErrorCode::ALL {
        assert!(names.contains(&format!("error.{}.json", code.name())), "no sample for {}", code.name());
    }
    let mut statuses = BTreeSet::new();
    let mut reasons = BTreeSet::new();
    for (name, value) in samples(&contract_dir().join("samples")) {
        if name.starts_with("deliver_text.response") {
            let result: DeliverResult = serde_json::from_value(value["result"].clone()).unwrap();
            statuses.insert(result.status());
            if let DeliverResult::TargetChanged { reason, .. } = result {
                reasons.insert(reason);
            }
        }
    }
    assert_eq!(statuses, DeliverResult::STATUSES.into_iter().collect());
    assert_eq!(reasons, TargetChangedReason::ALL.into_iter().collect());

    let mut domains = BTreeSet::new();
    let mut actions = BTreeSet::new();
    for (name, value) in samples(&contract_dir().join("samples")) {
        if name.starts_with("owltype_query.request") {
            let params: QueryParams = serde_json::from_value(value["params"].clone()).unwrap();
            domains.insert(params.domain);
        }
        if name.starts_with("owltype_act.request") {
            let params: ActParams = serde_json::from_value(value["params"].clone()).unwrap();
            actions.insert(params.action);
        }
    }
    assert_eq!(domains, QueryDomain::ALL.into_iter().collect());
    assert_eq!(actions, ActAction::ALL.into_iter().collect());
}

#[test]
fn schema_lists_match_the_types() {
    let schema: Value = serde_json::from_str(&fs::read_to_string(contract_dir().join("bridge.schema.json")).unwrap()).unwrap();
    assert_eq!(schema["contractVersion"], CONTRACT_VERSION);
    assert_eq!(schema["protocolVersion"], PROTOCOL_VERSION);
    let methods: Vec<&str> = Method::ALL.iter().map(|m| m.as_str()).collect();
    assert_eq!(schema["methods"], serde_json::json!(methods));
    assert_eq!(schema["$defs"]["request"]["properties"]["method"]["enum"], serde_json::json!(methods));
    for code in ErrorCode::ALL {
        assert_eq!(schema["errorCodes"][code.name()], code.code(), "{}", code.name());
    }
    assert_eq!(schema["errorCodes"].as_object().unwrap().len(), ErrorCode::ALL.len());
    assert_eq!(schema["deliverStatuses"], serde_json::json!(DeliverResult::STATUSES));
    let reasons: Vec<Value> = TargetChangedReason::ALL.iter().map(|r| serde_json::to_value(r).unwrap()).collect();
    assert_eq!(schema["targetChangedReasons"], Value::Array(reasons));
    let sections: Vec<Value> = SnapshotSection::ALL.iter().map(|s| serde_json::to_value(s).unwrap()).collect();
    assert_eq!(schema["snapshotSections"], Value::Array(sections));
    let domains: Vec<Value> = QueryDomain::ALL.iter().map(|d| serde_json::to_value(d).unwrap()).collect();
    assert_eq!(schema["queryDomains"], Value::Array(domains));
    let actions: Vec<Value> = ActAction::ALL.iter().map(|a| serde_json::to_value(a).unwrap()).collect();
    assert_eq!(schema["actActions"], Value::Array(actions));
    let deliver = &schema["$defs"]["deliverParams"]["properties"];
    assert_eq!(deliver["text"]["maxLength"], MAX_DELIVER_CHARS);
    assert_eq!(deliver["timeoutMs"]["minimum"], *DELIVER_TIMEOUT_RANGE_MS.start());
    assert_eq!(deliver["timeoutMs"]["maximum"], *DELIVER_TIMEOUT_RANGE_MS.end());
    assert_eq!(deliver["timeoutMs"]["default"], DEFAULT_DELIVER_TIMEOUT_MS);
    let query = &schema["$defs"]["queryParams"]["properties"];
    assert_eq!(query["limit"]["minimum"], *QUERY_LIMIT_RANGE.start());
    assert_eq!(query["limit"]["maximum"], *QUERY_LIMIT_RANGE.end());
    assert_eq!(query["limit"]["default"], DEFAULT_QUERY_LIMIT);
    assert_eq!(query["query"]["maxLength"], MAX_QUERY_CHARS);
    let component = &schema["$defs"]["component"]["properties"];
    assert_eq!(component["name"]["maxLength"], MAX_COMPONENT_NAME_CHARS);
    assert_eq!(component["version"]["maxLength"], MAX_COMPONENT_VERSION_CHARS);
}

#[test]
fn mcp_tools_match_every_non_hello_bridge_method() {
    let schema: Value = serde_json::from_str(&fs::read_to_string(contract_dir().join("bridge.schema.json")).unwrap()).unwrap();
    let expected: Vec<&str> = schema["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_str().unwrap())
        .filter(|&name| name != Method::Hello.as_str())
        .collect();
    assert_eq!(owl_agent_mcp::server::tool_names(), expected);
}

#[test]
fn mcp_tool_schemas_stay_in_lockstep_with_bridge_schema() {
    let schema: Value = serde_json::from_str(&fs::read_to_string(contract_dir().join("bridge.schema.json")).unwrap()).unwrap();
    let all_of = schema["$defs"]["request"]["allOf"].as_array().unwrap();
    let defs = schema["$defs"].as_object().unwrap();
    let tools = owl_agent_mcp::server::tool_schemas();
    let names: Vec<&str> = tools.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, owl_agent_mcp::server::tool_names());

    for (name, mut actual) in tools {
        let branch = all_of.iter().find(|entry| entry["if"]["properties"]["method"]["const"].as_str() == Some(name));
        let Some(branch) = branch else {
            assert_eq!(
                actual,
                serde_json::json!({ "type": "object", "properties": {}, "additionalProperties": false }),
                "{name} schema should allow no arguments"
            );
            continue;
        };

        let reference = branch["then"]["properties"]["params"]["$ref"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: missing params.$ref"));
        let def_name = reference.strip_prefix("#/$defs/").unwrap_or_else(|| panic!("{name}: unexpected ref {reference}"));
        let mut expected = defs.get(def_name).unwrap_or_else(|| panic!("{name}: missing $defs.{def_name}")).clone();
        expected.as_object_mut().unwrap().remove("description");

        if let Some(properties) = actual.get_mut("properties").and_then(Value::as_object_mut) {
            for prop in properties.values_mut() {
                if let Some(obj) = prop.as_object_mut() {
                    obj.remove("description");
                }
            }
        }
        if name == "template_render" {
            let arguments = actual["properties"]["arguments"].as_object_mut().unwrap();
            assert_eq!(arguments.get("type"), Some(&serde_json::json!(["object", "string"])));
            arguments.insert("type".into(), Value::String("object".into()));
        }
        if name == "owltype_act" {
            let params = actual["properties"]["params"].as_object_mut().unwrap();
            assert_eq!(params.get("type"), Some(&serde_json::json!(["object", "string"])));
            params.insert("type".into(), Value::String("object".into()));
        }

        assert_eq!(actual, expected, "{name} input schema drifted from $defs.{def_name}");
    }
}
