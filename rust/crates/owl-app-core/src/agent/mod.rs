//! Agent rules exposed through the App ABI.
mod call_log;
mod config;
pub(crate) mod delivery;
mod domain_ops;
mod protocol;
mod templates;

use serde_json::Value;

pub fn rule(rule: &str, args: Value) -> Result<Value, String> {
    match rule {
        "status" => config::status(args),
        "check_access" => config::access(args),
        "cli_config" => config::cli_config(args),
        "templates" => templates::execute(args),
        "delivery_validate_params" => delivery::validate_params(args),
        "call_record" => Ok(call_log::record(args)),
        "outcome_titles" => Ok(call_log::titles()),
        "hello_validate_params" => domain_ops::hello_validate_params(args),
        "snapshot_resolve_sections" => domain_ops::snapshot_resolve_sections(args),
        "snapshot_assemble" => domain_ops::snapshot_assemble(args),
        "query_validate_params" => domain_ops::query_validate_params(args),
        "query_execute" => domain_ops::query_execute(args),
        "act_validate_params" => domain_ops::act_validate_params(args),
        "act_plan" => domain_ops::act_plan(args),
        _ => Err(format!("unknown_agent_rule:{rule}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_rule_dispatcher() {
        // status
        let res = rule(
            "status",
            json!({
                "app_version": "1.0",
                "app_build": "1",
                "resource_generation": "gen-1",
                "schema_id": "rime_ice",
                "schema_name": "雾凇",
                "ascii_mode": true,
                "exposed_template_count": 3
            }),
        )
        .unwrap();
        assert_eq!(res["inputMode"], "english");
        assert_eq!(res["exposedTemplateCount"], 3);

        // cli_config
        let cfg = rule(
            "cli_config",
            json!({
                "helper_path": "/tmp/helper"
            }),
        )
        .unwrap();
        assert_eq!(cfg["agy_command"], "agy mcp add owltype '/tmp/helper'");

        let titles = rule("outcome_titles", json!({})).unwrap();
        assert_eq!(titles["delivered"], "已写入");

        // check_access
        let acc_ok = rule("check_access", json!({"enabled": true})).unwrap();
        assert_eq!(acc_ok["allowed"], true);
        let acc_err = rule("check_access", json!({"enabled": false})).unwrap();
        assert_eq!(acc_err["allowed"], false);
        assert_eq!(acc_err["error"]["code"], -32003);
    }

    #[test]
    fn log_record_has_no_history_payload() {
        let record = rule(
            "call_record",
            json!({
                "client_name": "grok", "client_version": "1.0",
                "method": "deliver_text", "reply_status": "delivered",
                "at_iso8601": "2026-10-30T10:01:00Z"
            }),
        )
        .unwrap();
        assert_eq!(record["client"], "grok 1.0");
        assert_eq!(record["outcome"], "delivered");
        assert!(record.get("records").is_none());
    }
}
