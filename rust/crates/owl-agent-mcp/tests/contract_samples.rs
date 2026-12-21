//! Check MCP tool registration against the shared bridge schema.
use owl_agent_mcp::bridge::Method;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn contract_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/contracts/agent-bridge")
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
