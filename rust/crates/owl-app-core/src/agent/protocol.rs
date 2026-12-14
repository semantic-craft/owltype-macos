//! JSON wire types shared by Agent rules and the delivery coordinator.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub(super) enum ErrorCode {
    ParseError = -32700,
    InvalidRequest = -32600,
    MethodNotFound = -32601,
    InvalidParams = -32602,
    InternalError = -32603,
    UnsupportedProtocolVersion = -32001,
    HelloRequired = -32002,
    AgentAccessDisabled = -32003,
    TemplateNotFound = -32004,
    DeliveryBusy = -32005,
    CapabilityDisabled = -32006,
}

impl ErrorCode {
    pub fn code(self) -> i32 {
        self as i32
    }
}

impl TryFrom<i32> for ErrorCode {
    type Error = String;
    fn try_from(v: i32) -> Result<Self, Self::Error> {
        match v {
            -32700 => Ok(ErrorCode::ParseError),
            -32600 => Ok(ErrorCode::InvalidRequest),
            -32601 => Ok(ErrorCode::MethodNotFound),
            -32602 => Ok(ErrorCode::InvalidParams),
            -32603 => Ok(ErrorCode::InternalError),
            -32001 => Ok(ErrorCode::UnsupportedProtocolVersion),
            -32002 => Ok(ErrorCode::HelloRequired),
            -32003 => Ok(ErrorCode::AgentAccessDisabled),
            -32004 => Ok(ErrorCode::TemplateNotFound),
            -32005 => Ok(ErrorCode::DeliveryBusy),
            -32006 => Ok(ErrorCode::CapabilityDisabled),
            other => Err(format!("unknown error code {other}")),
        }
    }
}

impl From<ErrorCode> for i32 {
    fn from(code: ErrorCode) -> i32 {
        code.code()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ErrorData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supported_protocol_versions: Option<Vec<u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ErrorObject {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<ErrorData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum InputMode {
    Chinese,
    English,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputSchema {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Status {
    pub app_version: String,
    pub app_build: String,
    pub resource_generation: String,
    pub input_schema: InputSchema,
    pub input_mode: InputMode,
    pub exposed_template_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Parameter {
    pub key: String,
    pub name: String,
    pub is_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    pub options: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Requirement {
    Clipboard,
    Date,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateSummary {
    pub id: String,
    pub title: String,
    pub parameters: Vec<Parameter>,
    pub requirements: Vec<Requirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Template {
    pub id: String,
    pub title: String,
    pub body: String,
    pub parameters: Vec<Parameter>,
    pub requirements: Vec<Requirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(test)]
pub(super) struct TemplateDetail {
    pub template: Template,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Diagnostic {
    pub severity: Severity,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Render {
    pub preview_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor_offset: Option<u32>,
    pub missing_keys: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TargetChangedReason {
    FocusChanged,
    TargetQuit,
    SecureInput,
    NoTarget,
    UnverifiableTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum DeliverStatus {
    Delivered { verified: bool },
    Cancelled,
    TargetChanged { reason: TargetChangedReason },
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DeliverResult {
    #[serde(rename_all = "camelCase")]
    Delivered {
        request_id: String,
        verified: bool,
        replayed: bool,
    },
    #[serde(rename_all = "camelCase")]
    Cancelled { request_id: String, replayed: bool },
    #[serde(rename_all = "camelCase")]
    TargetChanged {
        request_id: String,
        reason: TargetChangedReason,
        replayed: bool,
    },
    #[serde(rename_all = "camelCase")]
    Expired { request_id: String, replayed: bool },
}

impl DeliverResult {
    pub fn from_status(request_id: String, status: DeliverStatus, replayed: bool) -> Self {
        match status {
            DeliverStatus::Delivered { verified } => DeliverResult::Delivered {
                request_id,
                verified,
                replayed,
            },
            DeliverStatus::Cancelled => DeliverResult::Cancelled {
                request_id,
                replayed,
            },
            DeliverStatus::TargetChanged { reason } => DeliverResult::TargetChanged {
                request_id,
                reason,
                replayed,
            },
            DeliverStatus::Expired => DeliverResult::Expired {
                request_id,
                replayed,
            },
        }
    }
}
