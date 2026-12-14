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
        "templates_filter_exposed" => templates::filter_exposed(args),
        "template_summary" => templates::summary(args),
        "template_detail" => templates::detail(args),
        "template_render" => templates::render(args),
        "delivery_validate_params" => delivery::validate_params(args),
        "agent_call_log_append" => call_log::CallLogCore::append(args),
        "outcome_title" => call_log::title(args),
        "hello_validate_params" => domain_ops::hello_validate_params(args),
        "snapshot_resolve_sections" => domain_ops::snapshot_resolve_sections(args),
        "snapshot_assemble" => domain_ops::snapshot_assemble(args),
        "query_validate_params" => domain_ops::query_validate_params(args),
        "query_execute" => domain_ops::query_execute(args),
        "check_config_write" => domain_ops::check_config_write(args),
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

        // outcome_title
        let title = rule("outcome_title", json!({"outcome": "delivered"})).unwrap();
        assert_eq!(title["title"], "已写入");

        // check_access
        let acc_ok = rule("check_access", json!({"enabled": true})).unwrap();
        assert_eq!(acc_ok["allowed"], true);
        let acc_err = rule("check_access", json!({"enabled": false})).unwrap();
        assert_eq!(acc_err["allowed"], false);
        assert_eq!(acc_err["error"]["code"], -32003);

        // agent_call_log_append
        let log_res = rule(
            "agent_call_log_append",
            json!({
                "records": [
                    {"at": "2026-10-30T10:00:00Z", "client": "c1", "method": "m1", "outcome": "ok"}
                ],
                "client_name": "grok",
                "client_version": "1.0",
                "method": "deliver_text",
                "reply_status": "delivered",
                "at_iso8601": "2026-10-30T10:01:00Z",
                "limit": 2
            }),
        )
        .unwrap();
        assert_eq!(log_res["records"].as_array().unwrap().len(), 2);
        assert_eq!(log_res["entry"]["client"], "grok 1.0");
        assert_eq!(log_res["entry"]["outcome"], "delivered");
    }
}
