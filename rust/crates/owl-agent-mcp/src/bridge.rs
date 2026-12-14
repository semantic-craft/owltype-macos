//! Owl Agent Bridge protocol (`shared/contracts/agent-bridge/bridge.schema.json`): the JSON-RPC 2.0
//! messages owltype-mcp exchanges with `OwlAgentBridge` in Owltype.app, one JSON object per line over
//! a Unix domain socket. The Swift side decodes the same samples into `OwlAgentBridgeProtocol`.
//!
//! Every object rejects unknown fields, so a field carrying input text or secrets cannot appear
//! without a contract change on both sides.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// Wire protocol version negotiated by `hello`.
pub const PROTOCOL_VERSION: u32 = 1;
/// Version of the contract files; bumped with any change to the schema or samples' meaning.
pub const CONTRACT_VERSION: u32 = 2;
/// Longest line either side accepts, newline excluded.
pub const MAX_LINE_BYTES: usize = 1 << 20;
/// Longest text `deliver_text` accepts, in Unicode scalar values.
pub const MAX_DELIVER_CHARS: usize = 20_000;
/// `deliver_text` confirmation window when the caller names none, and its bounds.
pub const DEFAULT_DELIVER_TIMEOUT_MS: u64 = 120_000;
pub const DELIVER_TIMEOUT_RANGE_MS: std::ops::RangeInclusive<u64> = 5_000..=600_000;
/// Bounds for `owltype_query`.
pub const DEFAULT_QUERY_LIMIT: u32 = 20;
pub const QUERY_LIMIT_RANGE: std::ops::RangeInclusive<u32> = 1..=50;
pub const MAX_QUERY_CHARS: usize = 128;
pub const MAX_COMPONENT_NAME_CHARS: usize = 128;
pub const MAX_COMPONENT_VERSION_CHARS: usize = 64;

fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

const KEYBOARD_CATALOG_JSON: &str = include_str!("../../owl-app-core/assets/keyboard_catalog.json");
const INPUT_METHODS: [&str; 3] = ["pinyin", "doublePinyin", "wubi"];
const DOUBLE_PINYIN_SCHEMES: [&str; 8] = [
    "flypy", "mspy", "shoudao", "ziranma", "sogou", "abc", "ziguang", "jiajia",
];
const WUBI_SCHEMES: [&str; 4] = ["jidian86", "pinyinMix", "jidian98", "pinyinMix98"];
const WUBI_CANDIDATE_MODES: [&str; 3] = ["normal", "singleFirst", "singleOnly"];

static BOOL_KEYBOARD_OPTION_KEYS: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
    let catalog: Value =
        serde_json::from_str(KEYBOARD_CATALOG_JSON).expect("embedded keyboard_catalog.json is valid JSON");
    let mut keys = BTreeSet::new();
    if let Some(switches) = catalog.get("switches").and_then(Value::as_array) {
        for row in switches {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                keys.insert(id.to_owned());
            }
        }
    }
    if let Some(fuzzy) = catalog.get("fuzzy").and_then(Value::as_array) {
        for row in fuzzy {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                keys.insert(format!("fuzzy.{id}"));
            }
        }
    }
    keys.insert("keyboardRerankEnabled".to_owned());
    keys.insert("settledRerankEnabled".to_owned());
    keys.insert("rememberAppMode".to_owned());
    keys
});

/// The literal `"2.0"`; any other value fails to decode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JsonRpc;

impl Serialize for JsonRpc {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("2.0")
    }
}

impl<'de> Deserialize<'de> for JsonRpc {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        if value == "2.0" {
            Ok(JsonRpc)
        } else {
            Err(serde::de::Error::custom(format!("unsupported jsonrpc {value:?}")))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(u64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    Hello,
    OwltypeStatus,
    TemplatesList,
    TemplateGet,
    TemplateRender,
    DeliverText,
    OwltypeSnapshot,
    OwltypeQuery,
    OwltypeAct,
}

impl Method {
    pub const ALL: [Method; 9] = [
        Method::Hello,
        Method::OwltypeStatus,
        Method::TemplatesList,
        Method::TemplateGet,
        Method::TemplateRender,
        Method::DeliverText,
        Method::OwltypeSnapshot,
        Method::OwltypeQuery,
        Method::OwltypeAct,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Hello => "hello",
            Method::OwltypeStatus => "owltype_status",
            Method::TemplatesList => "templates_list",
            Method::TemplateGet => "template_get",
            Method::TemplateRender => "template_render",
            Method::DeliverText => "deliver_text",
            Method::OwltypeSnapshot => "owltype_snapshot",
            Method::OwltypeQuery => "owltype_query",
            Method::OwltypeAct => "owltype_act",
        }
    }

    pub fn parse(name: &str) -> Option<Method> {
        Method::ALL.into_iter().find(|method| method.as_str() == name)
    }
}

/// A request as it arrives; `call()` checks the method and its parameters, so a server can answer
/// `method_not_found` and `invalid_params` separately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub jsonrpc: JsonRpc,
    pub id: RequestId,
    pub method: String,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Hello(HelloParams),
    OwltypeStatus,
    TemplatesList,
    TemplateGet(TemplateRef),
    TemplateRender(RenderParams),
    DeliverText(DeliverParams),
    OwltypeSnapshot(SnapshotParams),
    OwltypeQuery(QueryParams),
    OwltypeAct(ActParams),
}

/// Why a request could not become a `Call`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    UnknownMethod(String),
    InvalidParams(String),
}

impl Request {
    pub fn new(id: RequestId, call: &Call) -> Request {
        let params = match call {
            Call::Hello(params) => Some(to_value(params)),
            Call::OwltypeStatus | Call::TemplatesList => None,
            Call::TemplateGet(params) => Some(to_value(params)),
            Call::TemplateRender(params) => Some(to_value(params)),
            Call::DeliverText(params) => Some(to_value(params)),
            Call::OwltypeSnapshot(params) => params.sections.as_ref().map(|_| to_value(params)),
            Call::OwltypeQuery(params) => Some(to_value(params)),
            Call::OwltypeAct(params) => Some(to_value(params)),
        };
        Request { jsonrpc: JsonRpc, id, method: call.method().as_str().to_owned(), params }
    }

    pub fn call(&self) -> Result<Call, CallError> {
        let method = Method::parse(&self.method).ok_or_else(|| CallError::UnknownMethod(self.method.clone()))?;
        let params = self.params.clone();
        let call = match method {
            Method::Hello => {
                let params: HelloParams = required(params)?;
                params.validate().map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::Hello(params)
            }
            Method::OwltypeStatus => none(params, Call::OwltypeStatus)?,
            Method::TemplatesList => none(params, Call::TemplatesList)?,
            Method::TemplateGet => Call::TemplateGet(required(params)?),
            Method::TemplateRender => Call::TemplateRender(required(params)?),
            Method::DeliverText => {
                let params: DeliverParams = required(params)?;
                params.validate().map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::DeliverText(params)
            }
            Method::OwltypeSnapshot => {
                let params: SnapshotParams = match params {
                    None => SnapshotParams::default(),
                    Some(value) => serde_json::from_value(value).map_err(|error| CallError::InvalidParams(error.to_string()))?,
                };
                params.validate().map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::OwltypeSnapshot(params)
            }
            Method::OwltypeQuery => {
                let params: QueryParams = required(params)?;
                params.validate().map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::OwltypeQuery(params)
            }
            Method::OwltypeAct => {
                let params: ActParams = required(params)?;
                params.validate().map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::OwltypeAct(params)
            }
        };
        Ok(call)
    }
}

impl Call {
    pub fn method(&self) -> Method {
        match self {
            Call::Hello(_) => Method::Hello,
            Call::OwltypeStatus => Method::OwltypeStatus,
            Call::TemplatesList => Method::TemplatesList,
            Call::TemplateGet(_) => Method::TemplateGet,
            Call::TemplateRender(_) => Method::TemplateRender,
            Call::DeliverText(_) => Method::DeliverText,
            Call::OwltypeSnapshot(_) => Method::OwltypeSnapshot,
            Call::OwltypeQuery(_) => Method::OwltypeQuery,
            Call::OwltypeAct(_) => Method::OwltypeAct,
        }
    }
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("bridge types always serialize")
}

fn required<T: for<'de> Deserialize<'de>>(params: Option<Value>) -> Result<T, CallError> {
    let params = params.ok_or_else(|| CallError::InvalidParams("params".to_owned()))?;
    serde_json::from_value(params).map_err(|error| CallError::InvalidParams(error.to_string()))
}

fn none(params: Option<Value>, call: Call) -> Result<Call, CallError> {
    match params {
        None => Ok(call),
        Some(Value::Object(map)) if map.is_empty() => Ok(call),
        Some(_) => Err(CallError::InvalidParams("params".to_owned())),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HelloParams {
    pub protocol_version: u32,
    pub helper: Component,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub agent_client: Option<Component>,
}

impl HelloParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.helper.name.chars().count() > MAX_COMPONENT_NAME_CHARS
            || self.helper.version.chars().count() > MAX_COMPONENT_VERSION_CHARS
        {
            return Err("helper");
        }
        if let Some(client) = &self.agent_client {
            if client.name.chars().count() > MAX_COMPONENT_NAME_CHARS
                || client.version.chars().count() > MAX_COMPONENT_VERSION_CHARS
            {
                return Err("agentClient");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HelloResult {
    pub protocol_version: u32,
    pub app: AppBuild,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppBuild {
    pub version: String,
    pub build: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    Chinese,
    English,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSchema {
    pub id: String,
    pub name: String,
}

/// Redacted App state. It never carries composing, committed, clipboard or host text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Status {
    pub app_version: String,
    pub app_build: String,
    pub resource_generation: String,
    pub input_schema: InputSchema,
    pub input_mode: InputMode,
    pub exposed_template_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Parameter {
    pub key: String,
    pub name: String,
    pub is_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    pub options: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    Clipboard,
    Date,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateSummary {
    pub id: String,
    pub title: String,
    pub parameters: Vec<Parameter>,
    pub requirements: Vec<Requirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateList {
    pub templates: Vec<TemplateSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateRef {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub title: String,
    pub body: String,
    pub parameters: Vec<Parameter>,
    pub requirements: Vec<Requirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateDetail {
    pub template: Template,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderParams {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub arguments: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
}

/// A preview only; nothing is written to any field. `cursor_offset` counts UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Render {
    pub preview_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_offset: Option<u32>,
    pub missing_keys: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

/// `request_id` is the caller's idempotency key: resubmitting it, also after a reconnect, never
/// writes twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DeliverParams {
    pub request_id: String,
    pub text: String,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl DeliverParams {
    /// The first field that breaks the contract's bounds.
    pub fn validate(&self) -> Result<(), &'static str> {
        let id_ok = (1..=128).contains(&self.request_id.len())
            && self.request_id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b));
        if !id_ok {
            return Err("requestId");
        }
        if self.text.is_empty() || self.text.chars().count() > MAX_DELIVER_CHARS {
            return Err("text");
        }
        if self.timeout_ms.is_some_and(|ms| !DELIVER_TIMEOUT_RANGE_MS.contains(&ms)) {
            return Err("timeoutMs");
        }
        Ok(())
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_DELIVER_TIMEOUT_MS)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetChangedReason {
    FocusChanged,
    TargetQuit,
    SecureInput,
    NoTarget,
    UnverifiableTarget,
}

impl TargetChangedReason {
    pub const ALL: [TargetChangedReason; 5] = [
        TargetChangedReason::FocusChanged,
        TargetChangedReason::TargetQuit,
        TargetChangedReason::SecureInput,
        TargetChangedReason::NoTarget,
        TargetChangedReason::UnverifiableTarget,
    ];
}

/// The closed set of `deliver_text` outcomes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeliverResult {
    #[serde(rename_all = "camelCase")]
    Delivered { request_id: String, verified: bool, replayed: bool },
    #[serde(rename_all = "camelCase")]
    Cancelled { request_id: String, replayed: bool },
    #[serde(rename_all = "camelCase")]
    TargetChanged { request_id: String, reason: TargetChangedReason, replayed: bool },
    #[serde(rename_all = "camelCase")]
    Expired { request_id: String, replayed: bool },
}

impl DeliverResult {
    pub const STATUSES: [&'static str; 4] = ["delivered", "cancelled", "target_changed", "expired"];

    pub fn status(&self) -> &'static str {
        match self {
            DeliverResult::Delivered { .. } => "delivered",
            DeliverResult::Cancelled { .. } => "cancelled",
            DeliverResult::TargetChanged { .. } => "target_changed",
            DeliverResult::Expired { .. } => "expired",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotSection {
    Status,
    Keyboard,
    TemplatesSummary,
    Pins,
    Providers,
    Diagnostics,
    Agent,
}

impl SnapshotSection {
    pub const ALL: [SnapshotSection; 7] = [
        SnapshotSection::Status,
        SnapshotSection::Keyboard,
        SnapshotSection::TemplatesSummary,
        SnapshotSection::Pins,
        SnapshotSection::Providers,
        SnapshotSection::Diagnostics,
        SnapshotSection::Agent,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotParams {
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<SnapshotSection>>,
}

impl SnapshotParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(sections) = &self.sections {
            let mut seen = BTreeSet::new();
            for section in sections {
                if !seen.insert(*section) {
                    return Err("sections");
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotStatus {
    pub app_version: String,
    pub app_build: String,
    pub resource_generation: String,
    pub input_schema: InputSchema,
    pub input_mode: InputMode,
    pub exposed_template_count: u32,
    pub is_secure_input_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotKeyboard {
    pub input_method: String,
    pub double_pinyin_scheme: String,
    pub wubi_scheme: String,
    pub page_size: u32,
    pub fuzzy_pinyin_enabled: bool,
    pub fuzzy_mask: u32,
    pub keyboard_rerank_enabled: bool,
    pub settled_rerank_enabled: bool,
    #[serde(rename = "appEnglishBundleIDs")]
    pub app_english_bundle_ids: Vec<String>,
    pub remember_app_mode: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotTemplatesSummary {
    pub exposed_count: u32,
    pub total_count: u32,
    pub pending_review_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedWord {
    pub code: String,
    pub text: String,
    pub traditional: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotPins {
    pub count: u32,
    pub revision: u64,
    pub truncated: bool,
    pub items: Vec<PinnedWord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderProfileSummary {
    pub id: String,
    pub name: String,
    pub endpoint_host: String,
    pub model: String,
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotProviders {
    pub cloud_enabled: bool,
    pub voice_input_enabled: bool,
    pub selection_menu_enabled: bool,
    pub profiles: Vec<ProviderProfileSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotDiagnostics {
    pub tis_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_input_source_id: Option<String>,
    pub is_owltype_selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotAgent {
    pub access_enabled: bool,
    pub allow_config_write: bool,
    pub protocol_version: u32,
    pub contract_version: u32,
    pub call_log_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotResult {
    pub sections: Vec<SnapshotSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SnapshotStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<SnapshotKeyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub templates_summary: Option<SnapshotTemplatesSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<SnapshotPins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<SnapshotProviders>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<SnapshotDiagnostics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<SnapshotAgent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryDomain {
    Templates,
    Pins,
    KeyboardCatalog,
    CallLog,
    TisDiagnostics,
    HostCapability,
}

impl QueryDomain {
    pub const ALL: [QueryDomain; 6] = [
        QueryDomain::Templates,
        QueryDomain::Pins,
        QueryDomain::KeyboardCatalog,
        QueryDomain::CallLog,
        QueryDomain::TisDiagnostics,
        QueryDomain::HostCapability,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryParams {
    pub domain: QueryDomain,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

impl QueryParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.limit.is_some_and(|n| !QUERY_LIMIT_RANGE.contains(&n)) {
            return Err("limit");
        }
        if self.query.as_ref().is_some_and(|q| q.chars().count() > MAX_QUERY_CHARS) {
            return Err("query");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardOptionValueType {
    Boolean,
    Integer,
    Enum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardOptionCategory {
    Selection,
    Switch,
    Fuzzy,
    Experimental,
    Habit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct KeyboardOptionSpec {
    pub key: String,
    pub value_type: KeyboardOptionValueType,
    pub category: KeyboardOptionCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CallLogEntry {
    pub at: String,
    pub client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_process: Option<String>,
    pub method: String,
    pub outcome: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TisLayer {
    Register,
    Enumerate,
    Enable,
    Select,
    MenuVisible,
    ClientAttach,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TisLayerResult {
    pub layer: TisLayer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "domain", rename_all = "snake_case", deny_unknown_fields)]
pub enum QueryResult {
    #[serde(rename_all = "camelCase")]
    Templates {
        total_count: u32,
        truncated: bool,
        templates: Vec<TemplateSummary>,
    },
    #[serde(rename_all = "camelCase")]
    Pins {
        total_count: u32,
        truncated: bool,
        revision: u64,
        pins: Vec<PinnedWord>,
    },
    #[serde(rename_all = "camelCase")]
    KeyboardCatalog {
        total_count: u32,
        truncated: bool,
        options: Vec<KeyboardOptionSpec>,
        schemas: Vec<InputSchema>,
    },
    #[serde(rename_all = "camelCase")]
    CallLog {
        total_count: u32,
        truncated: bool,
        entries: Vec<CallLogEntry>,
    },
    #[serde(rename_all = "camelCase")]
    TisDiagnostics {
        tis_status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_input_source_id: Option<String>,
        is_owltype_selected: bool,
        installed: bool,
        bundle_id_matches: bool,
        data_root_exists: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_failing_layer: Option<TisLayer>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_message: Option<String>,
        actionable: String,
        layers: Vec<TisLayerResult>,
    },
    #[serde(rename_all = "camelCase")]
    HostCapability {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
        is_secure_input: bool,
        allows_selected_range: bool,
        allows_surrounding_text: bool,
        allows_replacement_range: bool,
        selected_range_reason: String,
        surrounding_text_reason: String,
        replacement_range_reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActAction {
    SetInputMode,
    SetKeyboardOption,
    SetAppEnglish,
    PinWord,
    UnpinWord,
    RedeployEngine,
}

impl ActAction {
    pub const ALL: [ActAction; 6] = [
        ActAction::SetInputMode,
        ActAction::SetKeyboardOption,
        ActAction::SetAppEnglish,
        ActAction::PinWord,
        ActAction::UnpinWord,
        ActAction::RedeployEngine,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActParams {
    pub action: ActAction,
    #[serde(default, deserialize_with = "deserialize_some", skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, Value>>,
}

impl ActParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        let allowed_keys = |map: &BTreeMap<String, Value>, allowed: &[&str]| {
            map.keys().all(|k| allowed.contains(&k.as_str()))
        };
        match self.action {
            ActAction::SetInputMode => {
                let map = self.params.as_ref().ok_or("params")?;
                if !allowed_keys(map, &["mode"]) {
                    return Err("params");
                }
                match map.get("mode").and_then(Value::as_str) {
                    Some("chinese" | "english") => Ok(()),
                    _ => Err("mode"),
                }
            }
            ActAction::SetKeyboardOption => {
                let map = self.params.as_ref().ok_or("params")?;
                if !allowed_keys(map, &["key", "value"]) {
                    return Err("params");
                }
                let key = map.get("key").and_then(Value::as_str).ok_or("key")?;
                let value = map.get("value").ok_or("value")?;
                match key {
                    "inputMethod" => {
                        if value.as_str().is_some_and(|v| INPUT_METHODS.contains(&v)) {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    "doublePinyinScheme" => {
                        if value.as_str().is_some_and(|v| DOUBLE_PINYIN_SCHEMES.contains(&v)) {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    "wubiScheme" => {
                        if value.as_str().is_some_and(|v| WUBI_SCHEMES.contains(&v)) {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    "wubiCandidateMode" => {
                        if value.as_str().is_some_and(|v| WUBI_CANDIDATE_MODES.contains(&v)) {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    "pageSize" => {
                        if value.as_i64().is_some_and(|n| (3..=9).contains(&n)) {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    other if BOOL_KEYBOARD_OPTION_KEYS.contains(other) => {
                        if value.is_boolean() {
                            Ok(())
                        } else {
                            Err("value")
                        }
                    }
                    _ => Err("key"),
                }
            }
            ActAction::SetAppEnglish => {
                let map = self.params.as_ref().ok_or("params")?;
                if !allowed_keys(map, &["bundleId", "enabled"]) {
                    return Err("params");
                }
                let bundle = map.get("bundleId").and_then(Value::as_str).ok_or("bundleId")?;
                let bundle_ok = (1..=128).contains(&bundle.len())
                    && bundle.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
                if !bundle_ok {
                    return Err("bundleId");
                }
                if map.get("enabled").is_some_and(Value::is_boolean) {
                    Ok(())
                } else {
                    Err("enabled")
                }
            }
            ActAction::PinWord | ActAction::UnpinWord => {
                let map = self.params.as_ref().ok_or("params")?;
                if !allowed_keys(map, &["code", "text", "traditional"]) {
                    return Err("params");
                }
                let code = map.get("code").and_then(Value::as_str).ok_or("code")?;
                let code_ok = (1..=64).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase());
                if !code_ok {
                    return Err("code");
                }
                let text = map.get("text").and_then(Value::as_str).ok_or("text")?;
                let text_ok = (1..=64).contains(&text.chars().count())
                    && !text.trim().is_empty()
                    && text.chars().all(|c| !c.is_control());
                if !text_ok {
                    return Err("text");
                }
                if map.get("traditional").is_some_and(|v| !v.is_boolean()) {
                    return Err("traditional");
                }
                Ok(())
            }
            ActAction::RedeployEngine => match &self.params {
                None => Ok(()),
                Some(map) if map.is_empty() => Ok(()),
                Some(_) => Err("params"),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActResult {
    pub action: ActAction,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub enum ErrorCode {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    InternalError,
    UnsupportedProtocolVersion,
    HelloRequired,
    AgentAccessDisabled,
    TemplateNotFound,
    DeliveryBusy,
    CapabilityDisabled,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 11] = [
        ErrorCode::ParseError,
        ErrorCode::InvalidRequest,
        ErrorCode::MethodNotFound,
        ErrorCode::InvalidParams,
        ErrorCode::InternalError,
        ErrorCode::UnsupportedProtocolVersion,
        ErrorCode::HelloRequired,
        ErrorCode::AgentAccessDisabled,
        ErrorCode::TemplateNotFound,
        ErrorCode::DeliveryBusy,
        ErrorCode::CapabilityDisabled,
    ];

    pub fn code(self) -> i32 {
        match self {
            ErrorCode::ParseError => -32700,
            ErrorCode::InvalidRequest => -32600,
            ErrorCode::MethodNotFound => -32601,
            ErrorCode::InvalidParams => -32602,
            ErrorCode::InternalError => -32603,
            ErrorCode::UnsupportedProtocolVersion => -32001,
            ErrorCode::HelloRequired => -32002,
            ErrorCode::AgentAccessDisabled => -32003,
            ErrorCode::TemplateNotFound => -32004,
            ErrorCode::DeliveryBusy => -32005,
            ErrorCode::CapabilityDisabled => -32006,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ErrorCode::ParseError => "parse_error",
            ErrorCode::InvalidRequest => "invalid_request",
            ErrorCode::MethodNotFound => "method_not_found",
            ErrorCode::InvalidParams => "invalid_params",
            ErrorCode::InternalError => "internal_error",
            ErrorCode::UnsupportedProtocolVersion => "unsupported_protocol_version",
            ErrorCode::HelloRequired => "hello_required",
            ErrorCode::AgentAccessDisabled => "agent_access_disabled",
            ErrorCode::TemplateNotFound => "template_not_found",
            ErrorCode::DeliveryBusy => "delivery_busy",
            ErrorCode::CapabilityDisabled => "capability_disabled",
        }
    }
}

impl TryFrom<i32> for ErrorCode {
    type Error = String;
    fn try_from(code: i32) -> Result<Self, Self::Error> {
        ErrorCode::ALL.into_iter().find(|known| known.code() == code).ok_or_else(|| format!("unknown error code {code}"))
    }
}

impl From<ErrorCode> for i32 {
    fn from(code: ErrorCode) -> i32 {
        code.code()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ErrorData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported_protocol_versions: Option<Vec<u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorObject {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<ErrorData>,
}

/// A response line. `result` stays untyped until the caller, who knows which method it asked,
/// decodes it with `Outcome::decode`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Success(Success),
    Failure(Failure),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Success {
    pub jsonrpc: JsonRpc,
    pub id: RequestId,
    pub result: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub jsonrpc: JsonRpc,
    pub id: Option<RequestId>,
    pub error: ErrorObject,
}

/// The typed result of each method.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Hello(HelloResult),
    Status(Status),
    TemplateList(TemplateList),
    TemplateDetail(TemplateDetail),
    Render(Render),
    Deliver(DeliverResult),
    Snapshot(Box<SnapshotResult>),
    Query(Box<QueryResult>),
    Act(ActResult),
}

impl Outcome {
    pub fn decode(method: Method, result: Value) -> Result<Outcome, serde_json::Error> {
        Ok(match method {
            Method::Hello => Outcome::Hello(serde_json::from_value(result)?),
            Method::OwltypeStatus => Outcome::Status(serde_json::from_value(result)?),
            Method::TemplatesList => Outcome::TemplateList(serde_json::from_value(result)?),
            Method::TemplateGet => Outcome::TemplateDetail(serde_json::from_value(result)?),
            Method::TemplateRender => Outcome::Render(serde_json::from_value(result)?),
            Method::DeliverText => Outcome::Deliver(serde_json::from_value(result)?),
            Method::OwltypeSnapshot => Outcome::Snapshot(Box::new(serde_json::from_value(result)?)),
            Method::OwltypeQuery => Outcome::Query(Box::new(serde_json::from_value(result)?)),
            Method::OwltypeAct => Outcome::Act(serde_json::from_value(result)?),
        })
    }

    pub fn to_value(&self) -> Value {
        match self {
            Outcome::Hello(value) => to_value(value),
            Outcome::Status(value) => to_value(value),
            Outcome::TemplateList(value) => to_value(value),
            Outcome::TemplateDetail(value) => to_value(value),
            Outcome::Render(value) => to_value(value),
            Outcome::Deliver(value) => to_value(value),
            Outcome::Snapshot(value) => to_value(value.as_ref()),
            Outcome::Query(value) => to_value(value.as_ref()),
            Outcome::Act(value) => to_value(value),
        }
    }
}
