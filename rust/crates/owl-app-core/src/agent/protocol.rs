//! Bridge types used by the App rules and delivery coordinator.
#[cfg(test)]
pub(super) use owl_agent_contract::TemplateDetail;
pub(super) use owl_agent_contract::{
    DeliverResult, DeliverStatus, Diagnostic, ErrorCode, ErrorData, ErrorObject, InputMode,
    InputSchema, Parameter, Render, Requirement, Severity, Status, TargetChangedReason, Template,
    TemplateSummary,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_version_matches_bridge_sample() {
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../shared/contracts/agent-bridge/samples/error.unsupported_protocol_version.json"
        )).unwrap();
        let data = ErrorData {
            supported_protocol_versions: Some(vec![1]),
            ..Default::default()
        };
        assert_eq!(serde_json::to_value(data).unwrap(), sample["error"]["data"]);
    }
}
