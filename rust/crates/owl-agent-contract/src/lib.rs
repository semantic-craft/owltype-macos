//! Owl Agent Bridge protocol (`shared/contracts/agent-bridge/bridge.schema.json`): the JSON-RPC 2.0
//! messages owltype-mcp exchanges with `OwlAgentBridge` in Owltype.app, one JSON object per line over
//! a Unix domain socket. The Swift side decodes the same samples into `OwlAgentBridgeProtocol`.
//!
//! Every object rejects unknown fields, so a field carrying input text or secrets cannot appear
//! without a contract change on both sides.

mod action;
mod common;
mod delivery;
mod query;
mod snapshot;
mod templates;

use crate::common::deserialize_some;
pub use action::*;
pub use common::*;
pub use delivery::*;
pub use query::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
pub use snapshot::*;
pub use templates::*;

/// Wire protocol version negotiated by `hello`.
pub const PROTOCOL_VERSION: u32 = 1;
/// Version of the contract files; bumped with any change to the schema or samples' meaning.
pub const CONTRACT_VERSION: u32 = 2;
/// Longest line either side accepts, newline excluded.
pub const MAX_LINE_BYTES: usize = 1 << 20;
pub const MAX_COMPONENT_NAME_CHARS: usize = 128;
pub const MAX_COMPONENT_VERSION_CHARS: usize = 64;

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
            Err(serde::de::Error::custom(format!(
                "unsupported jsonrpc {value:?}"
            )))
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
        Method::ALL
            .into_iter()
            .find(|method| method.as_str() == name)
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
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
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
        Request {
            jsonrpc: JsonRpc,
            id,
            method: call.method().as_str().to_owned(),
            params,
        }
    }

    pub fn call(&self) -> Result<Call, CallError> {
        let method = Method::parse(&self.method)
            .ok_or_else(|| CallError::UnknownMethod(self.method.clone()))?;
        let params = self.params.clone();
        let call = match method {
            Method::Hello => {
                let params: HelloParams = required(params)?;
                params
                    .validate()
                    .map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::Hello(params)
            }
            Method::OwltypeStatus => none(params, Call::OwltypeStatus)?,
            Method::TemplatesList => none(params, Call::TemplatesList)?,
            Method::TemplateGet => Call::TemplateGet(required(params)?),
            Method::TemplateRender => Call::TemplateRender(required(params)?),
            Method::DeliverText => {
                let params: DeliverParams = required(params)?;
                params
                    .validate()
                    .map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::DeliverText(params)
            }
            Method::OwltypeSnapshot => {
                let params: SnapshotParams = match params {
                    None => SnapshotParams::default(),
                    Some(value) => serde_json::from_value(value)
                        .map_err(|error| CallError::InvalidParams(error.to_string()))?,
                };
                params
                    .validate()
                    .map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::OwltypeSnapshot(params)
            }
            Method::OwltypeQuery => {
                let params: QueryParams = required(params)?;
                params
                    .validate()
                    .map_err(|field| CallError::InvalidParams(field.to_owned()))?;
                Call::OwltypeQuery(params)
            }
            Method::OwltypeAct => {
                let params: ActParams = required(params)?;
                params
                    .validate()
                    .map_err(|field| CallError::InvalidParams(field.to_owned()))?;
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
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_client: Option<Component>,
}

impl Component {
    fn within_limits(&self) -> bool {
        self.name.chars().count() <= MAX_COMPONENT_NAME_CHARS
            && self.version.chars().count() <= MAX_COMPONENT_VERSION_CHARS
    }
}

impl HelloParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.helper.within_limits() {
            return Err("helper");
        }
        if self
            .agent_client
            .as_ref()
            .is_some_and(|client| !client.within_limits())
        {
            return Err("agentClient");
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
        ErrorCode::ALL
            .into_iter()
            .find(|known| known.code() == code)
            .ok_or_else(|| format!("unknown error code {code}"))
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
