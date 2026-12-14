//! The MCP side: tools named after the bridge methods. Each call opens its own bridge connection,
//! so a restarted Owltype or a toggled Agent access switch takes effect on the next call.

use crate::bridge::{
    ActParams, Call, Component, DeliverParams, Method, Outcome, QueryParams, RenderParams, SnapshotParams, TemplateRef,
};
use crate::client::{call_once, BridgeError, CALL_TIMEOUT, DELIVER_GRACE};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::{json, Map, Value};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

const BRIDGE_SCHEMA_JSON: &str = include_str!("../../../shared/contracts/agent-bridge/bridge.schema.json");
static BRIDGE_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(BRIDGE_SCHEMA_JSON).expect("embedded bridge.schema.json is valid JSON")
});

const INSTRUCTIONS: &str = "Owltype is a macOS Chinese input method. These tools read its redacted \
status, domain snapshots, diagnostics, and templates the user chose to expose, preview templates, \
perform reversible configuration actions when OwlAgentAllowConfigWrite is enabled, and offer text \
for the user to confirm into the field they are typing in. They never return what the user is typing \
or expose secrets.";

type BuildCall = fn(Map<String, Value>) -> Result<(Call, Duration), String>;

enum ParamSchema {
    Empty,
    BridgeDef {
        def_name: &'static str,
        requires_params: bool,
        descriptions: &'static [(&'static str, &'static str)],
        string_fallback_props: &'static [&'static str],
    },
}

/// One MCP tool and the bridge call it makes.
struct ToolSpec {
    method: Method,
    title: &'static str,
    description: &'static str,
    read_only: bool,
    params: ParamSchema,
    call: BuildCall,
}

fn request_allof_branch(method_name: &str) -> Option<&'static Value> {
    let branches = BRIDGE_SCHEMA["$defs"]["request"]["allOf"]
        .as_array()
        .expect("bridge.schema.json `$defs.request.allOf` must be an array");
    let mut matched = None;
    for branch in branches {
        if branch["if"]["properties"]["method"]["const"].as_str() == Some(method_name) {
            assert!(matched.is_none(), "duplicate `$defs.request.allOf` branch for `{method_name}`");
            matched = Some(branch);
        }
    }
    matched
}

fn branch_requires_params(branch: &Value) -> bool {
    branch["then"]["required"]
        .as_array()
        .is_some_and(|required| required.iter().any(|item| item.as_str() == Some("params")))
}

fn derive_input_schema(method: Method, schema: &ParamSchema) -> Value {
    assert_ne!(method, Method::Hello, "bridge handshake `hello` must not be exposed as an MCP tool");
    let method_name = method.as_str();
    let declared = BRIDGE_SCHEMA["methods"]
        .as_array()
        .expect("bridge.schema.json `methods` must be an array")
        .iter()
        .any(|entry| entry.as_str() == Some(method_name));
    assert!(declared, "bridge.schema.json `methods` missing `{method_name}`");

    let branch = request_allof_branch(method_name);
    match schema {
        ParamSchema::Empty => {
            assert!(
                !branch.is_some_and(branch_requires_params),
                "bridge.schema.json requires `params` for `{method_name}`, cannot use ParamSchema::Empty"
            );
            json!({ "type": "object", "properties": {}, "additionalProperties": false })
        }
        ParamSchema::BridgeDef { def_name, requires_params, descriptions, string_fallback_props } => {
            let branch = branch.unwrap_or_else(|| {
                panic!("bridge.schema.json `$defs.request.allOf` missing branch for `{method_name}`")
            });
            assert_eq!(
                branch_requires_params(branch),
                *requires_params,
                "bridge.schema.json `$defs.request.allOf` `required: [\"params\"]` mismatch for `{method_name}`"
            );
            let expected_ref = format!("#/$defs/{def_name}");
            let actual_ref = branch["then"]["properties"]["params"]["$ref"].as_str();
            assert_eq!(
                actual_ref,
                Some(expected_ref.as_str()),
                "`$defs.request.allOf` for `{method_name}` points to {actual_ref:?}, expected {expected_ref:?}"
            );

            let mut derived = BRIDGE_SCHEMA["$defs"]
                .get(*def_name)
                .unwrap_or_else(|| panic!("bridge.schema.json missing `$defs.{def_name}`"))
                .clone();
            let root = derived
                .as_object_mut()
                .unwrap_or_else(|| panic!("`$defs.{def_name}` must be a JSON object"));
            root.remove("description");
            let properties = root
                .get_mut("properties")
                .and_then(Value::as_object_mut)
                .unwrap_or_else(|| panic!("`$defs.{def_name}.properties` must be a JSON object"));

            for &(prop, description) in *descriptions {
                let entry = properties
                    .get_mut(prop)
                    .and_then(Value::as_object_mut)
                    .unwrap_or_else(|| panic!("`$defs.{def_name}.properties` missing `{prop}`"));
                entry.insert("description".into(), Value::String((*description).into()));
            }
            for &prop in *string_fallback_props {
                let entry = properties
                    .get_mut(prop)
                    .and_then(Value::as_object_mut)
                    .unwrap_or_else(|| panic!("`$defs.{def_name}.properties` missing `{prop}`"));
                assert_eq!(
                    entry.get("type").and_then(Value::as_str),
                    Some("object"),
                    "`$defs.{def_name}.properties.{prop}.type` must be \"object\" for string fallback"
                );
                entry.insert("type".into(), json!(["object", "string"]));
            }
            derived
        }
    }
}

fn expect_no_arguments(arguments: Map<String, Value>, call: Call) -> Result<(Call, Duration), String> {
    if arguments.is_empty() {
        Ok((call, CALL_TIMEOUT))
    } else {
        Err("this tool takes no arguments".into())
    }
}

fn deliver_call(arguments: Map<String, Value>) -> Result<(Call, Duration), String> {
    let params: DeliverParams = decode(arguments)?;
    params.validate().map_err(|field| format!("invalid {field}"))?;
    let timeout = Duration::from_millis(params.timeout_ms()) + DELIVER_GRACE;
    Ok((Call::DeliverText(params), timeout))
}

fn snapshot_call(arguments: Map<String, Value>) -> Result<(Call, Duration), String> {
    let params: SnapshotParams = decode(arguments)?;
    params.validate().map_err(|field| format!("invalid {field}"))?;
    Ok((Call::OwltypeSnapshot(params), CALL_TIMEOUT))
}

fn query_call(arguments: Map<String, Value>) -> Result<(Call, Duration), String> {
    let params: QueryParams = decode(arguments)?;
    params.validate().map_err(|field| format!("invalid {field}"))?;
    Ok((Call::OwltypeQuery(params), CALL_TIMEOUT))
}

/// Antigravity CLI sends tool arguments as flat primitives only, so `arguments` may arrive as the
/// JSON text of the map.
fn render_params(mut arguments: Map<String, Value>) -> Result<RenderParams, String> {
    if let Some(Value::String(text)) = arguments.get("arguments") {
        let map: Value = serde_json::from_str(text).map_err(|error| format!("invalid arguments: `arguments` is not a JSON object: {error}"))?;
        arguments.insert("arguments".into(), map);
    }
    decode(arguments)
}

fn act_call(mut arguments: Map<String, Value>) -> Result<(Call, Duration), String> {
    if let Some(Value::String(text)) = arguments.get("params") {
        let map: Value = serde_json::from_str(text)
            .map_err(|error| format!("invalid arguments: `params` is not a JSON object: {error}"))?;
        if !map.is_object() {
            return Err("invalid arguments: `params` must be a JSON object".into());
        }
        arguments.insert("params".into(), map);
    }
    let params: ActParams = decode(arguments)?;
    params.validate().map_err(|field| format!("invalid {field}"))?;
    Ok((Call::OwltypeAct(params), CALL_TIMEOUT))
}

fn decode<T: serde::de::DeserializeOwned>(arguments: Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(arguments)).map_err(|error| format!("invalid arguments: {error}"))
}

const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        method: Method::OwltypeStatus,
        title: "Owltype status",
        description: "Owltype's version, dictionary resource generation, current input schema, Chinese or \
English mode and how many templates are exposed to agents. Contains no typed text.",
        read_only: true,
        params: ParamSchema::Empty,
        call: |arguments| expect_no_arguments(arguments, Call::OwltypeStatus),
    },
    ToolSpec {
        method: Method::TemplatesList,
        title: "List Owltype templates",
        description: "The templates the user exposed to agents in Owltype settings, with their parameters. \
Templates the user did not expose are never listed.",
        read_only: true,
        params: ParamSchema::Empty,
        call: |arguments| expect_no_arguments(arguments, Call::TemplatesList),
    },
    ToolSpec {
        method: Method::TemplateGet,
        title: "Get an Owltype template",
        description: "One exposed template with its body and parameters.",
        read_only: true,
        params: ParamSchema::BridgeDef {
            def_name: "templateRef",
            requires_params: true,
            descriptions: &[("id", "Template id from templates_list")],
            string_fallback_props: &[],
        },
        call: |arguments| Ok((Call::TemplateGet(decode::<TemplateRef>(arguments)?), CALL_TIMEOUT)),
    },
    ToolSpec {
        method: Method::TemplateRender,
        title: "Preview an Owltype template",
        description: "Fill an exposed template with arguments and return the preview text, any missing \
parameters and diagnostics. Writes nothing anywhere; clipboard fields preview empty.",
        read_only: true,
        params: ParamSchema::BridgeDef {
            def_name: "renderParams",
            requires_params: true,
            descriptions: &[
                ("id", "Template id from templates_list"),
                (
                    "arguments",
                    "Parameter values by key (the parameters' `key` from templates_list); omitted ones use their defaults. \
A client that cannot send nested objects may pass the same map as a JSON string.",
                ),
            ],
            string_fallback_props: &["arguments"],
        },
        call: |arguments| Ok((Call::TemplateRender(render_params(arguments)?), CALL_TIMEOUT)),
    },
    ToolSpec {
        method: Method::DeliverText,
        title: "Write text where the user is typing",
        description: "Offer text to the field the user is typing in. Owltype shows it in a native preview \
and writes it only if the user confirms; Return is never pressed. Answers delivered (verified false when \
the field could not be read back), cancelled, target_changed (with a reason) or expired. If the user is \
in this agent's own terminal, the preview asks them to switch to the target field first.",
        read_only: false,
        params: ParamSchema::BridgeDef {
            def_name: "deliverParams",
            requires_params: true,
            descriptions: &[
                (
                    "requestId",
                    "Your id for this delivery. Reuse it to retry: a delivery with the same id is written at most once and a retry returns its outcome.",
                ),
                ("text", "The text to write"),
                ("timeoutMs", "How long to wait for the user's confirmation; 120000 when omitted"),
            ],
            string_fallback_props: &[],
        },
        call: deliver_call,
    },
    ToolSpec {
        method: Method::OwltypeSnapshot,
        title: "Owltype domain snapshot",
        description: "Redacted snapshot of Owltype state across selected sections (status, keyboard, \
templates_summary, pins, providers, diagnostics, agent). Defaults to status, keyboard and agent when \
sections is omitted or empty. Never reads Keychain secrets or returns typed text.",
        read_only: true,
        params: ParamSchema::BridgeDef {
            def_name: "snapshotParams",
            requires_params: false,
            descriptions: &[("sections", "Sections to include; defaults to [\"status\", \"keyboard\", \"agent\"] when omitted or empty")],
            string_fallback_props: &[],
        },
        call: snapshot_call,
    },
    ToolSpec {
        method: Method::OwltypeQuery,
        title: "Query an Owltype domain",
        description: "Bounded read-only query over exposed templates, pinned words, writable keyboard catalog, \
redacted call log, TIS diagnostics (no home paths) or frontmost host capability decisions (zero text).",
        read_only: true,
        params: ParamSchema::BridgeDef {
            def_name: "queryParams",
            requires_params: true,
            descriptions: &[
                ("domain", "Domain to query: templates, pins, keyboard_catalog, call_log, tis_diagnostics, or host_capability"),
                ("limit", "Maximum items to return (1..=50; defaults to 20)"),
                ("query", "Optional case-insensitive filter string (at most 128 characters)"),
            ],
            string_fallback_props: &[],
        },
        call: query_call,
    },
    ToolSpec {
        method: Method::OwltypeAct,
        title: "Apply a reversible Owltype action",
        description: "Apply a reversible configuration or input-mode action (set_input_mode, \
set_keyboard_option, set_app_english, pin_word, unpin_word, redeploy_engine). Requires \
OwlAgentAllowConfigWrite to be enabled in Owltype settings; otherwise refused with capability_disabled (-32006).",
        read_only: false,
        params: ParamSchema::BridgeDef {
            def_name: "actParams",
            requires_params: true,
            descriptions: &[
                ("action", "Reversible action to execute"),
                (
                    "params",
                    "Action parameters object validated against Owltype's keyboard catalog whitelist. \
A client that cannot send nested objects may pass the same JSON object as a string.",
                ),
            ],
            string_fallback_props: &["params"],
        },
        call: act_call,
    },
];

/// Names of the tools this build offers, in listing order.
pub fn tool_names() -> Vec<&'static str> {
    TOOLS.iter().map(|tool| tool.method.as_str()).collect()
}

/// Advertised MCP input schemas for each tool, in listing order.
pub fn tool_schemas() -> Vec<(&'static str, Value)> {
    TOOLS
        .iter()
        .map(|spec| {
            let tool = OwltypeMcp::tool(spec);
            (spec.method.as_str(), Value::Object(tool.input_schema.as_ref().clone()))
        })
        .collect()
}

#[derive(Clone, Default)]
pub struct OwltypeMcp;

impl OwltypeMcp {
    fn tool(spec: &ToolSpec) -> Tool {
        let Value::Object(schema) = derive_input_schema(spec.method, &spec.params) else {
            unreachable!("tool schemas are objects")
        };
        let mut tool = Tool::new(spec.method.as_str(), spec.description, Arc::new(schema));
        tool.title = Some(spec.title.into());
        tool.annotations = Some(ToolAnnotations::with_title(spec.title).read_only(spec.read_only).destructive(false));
        tool
    }

    /// Runs one tool against the bridge. Bridge failures are tool errors the agent can read, not
    /// protocol errors, so the client keeps the session.
    pub async fn run(name: &str, arguments: Map<String, Value>, agent_client: Option<Component>) -> CallToolResult {
        let Some(spec) = TOOLS.iter().find(|tool| tool.method.as_str() == name) else {
            return CallToolResult::error(vec![ContentBlock::text(format!("unknown tool {name}"))]);
        };
        let (call, timeout) = match (spec.call)(arguments) {
            Ok(call) => call,
            Err(why) => return CallToolResult::error(vec![ContentBlock::text(why)]),
        };
        match call_once(&call, agent_client, timeout).await {
            Ok(outcome) => Self::success(outcome),
            Err(error) => Self::failure(&error),
        }
    }

    fn success(outcome: Outcome) -> CallToolResult {
        let value = outcome.to_value();
        let mut result = CallToolResult::success(vec![ContentBlock::text(value.to_string())]);
        result.structured_content = Some(value);
        result
    }

    fn failure(error: &BridgeError) -> CallToolResult {
        CallToolResult::error(vec![ContentBlock::text(error.to_string())])
    }
}

impl ServerHandler for OwltypeMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("owltype-mcp", env!("CARGO_PKG_VERSION")).with_title("Owltype"))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(TOOLS.iter().map(Self::tool).collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        // A 2026-07-28 client (Antigravity CLI) never sends initialize: it names itself in each
        // request's _meta instead.
        let agent_client = context
            .peer
            .peer_info()
            .map(|info| info.client_info.clone())
            .or_else(|| context.meta.client_info())
            .map(|info| Component { name: info.name, version: info.version });
        let arguments = request.arguments.unwrap_or_default();
        Ok(Self::run(&request.name, arguments, agent_client).await.into())
    }
}
