//! Bounded Agent call history and outcome labels.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const CALL_LOG_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CallRecord {
    at: String, // ISO8601 string
    client: String,
    method: String,
    outcome: String,
}

#[derive(Clone, Debug)]
pub(super) struct CallLogCore {
    limit: usize,
    records: Vec<CallRecord>,
}

impl CallLogCore {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            records: Vec::new(),
        }
    }

    fn record(&mut self, entry: CallRecord) {
        self.records.insert(0, entry);
        if self.records.len() > self.limit {
            self.records.truncate(self.limit);
        }
    }

    pub(super) fn append(args: Value) -> Result<Value, String> {
        let limit = args["limit"].as_u64().unwrap_or(CALL_LOG_LIMIT as u64) as usize;
        let mut core = CallLogCore::new(limit);
        if let Some(records_val) = args.get("records").and_then(|v| v.as_array()) {
            core.records =
                serde_json::from_value(Value::Array(records_val.clone())).unwrap_or_default();
        }
        let client_name = args["client_name"].as_str().unwrap_or("");
        let client_version = args["client_version"].as_str().unwrap_or("");
        let method = args["method"].as_str().unwrap_or("");
        let reply_status = args["reply_status"].as_str();
        let reply_error_code = args["reply_error_code"].as_str();
        let at_iso8601 = args["at_iso8601"].as_str().unwrap_or("");

        let outcome = classify_call_outcome(reply_status, reply_error_code);
        let client = if client_name.is_empty() {
            "".to_string()
        } else if client_version.is_empty() {
            client_name.to_string()
        } else {
            format!("{client_name} {client_version}")
        };

        let entry = CallRecord {
            at: at_iso8601.to_string(),
            client,
            method: method.to_string(),
            outcome,
        };
        core.record(entry.clone());

        Ok(json!({
            "records": core.records,
            "entry": entry,
        }))
    }
}

fn classify_call_outcome(status: Option<&str>, error_code_name: Option<&str>) -> String {
    if let Some(err) = error_code_name {
        err.to_string()
    } else if let Some(st) = status {
        st.to_string()
    } else {
        "ok".to_string()
    }
}

fn outcome_title(outcome: &str) -> &str {
    match outcome {
        "ok" => "完成",
        "delivered" => "已写入",
        "cancelled" => "已取消",
        "target_changed" => "目标已变",
        "expired" => "已过期",
        "agent_access_disabled" => "已关闭",
        "template_not_found" => "无此模板",
        "delivery_busy" => "正忙",
        _ => outcome,
    }
}

pub(super) fn title(args: Value) -> Result<Value, String> {
    let outcome = args["outcome"].as_str().unwrap_or("");
    Ok(json!({
        "title": outcome_title(outcome)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_call_log_capacity_and_trim() {
        let mut log = CallLogCore::new(3);
        for i in 1..=5 {
            log.record(CallRecord {
                at: format!("2026-10-30T10:0{i}:00Z"),
                client: "owltype-mcp 0.1.0".to_string(),
                method: "owltype_status".to_string(),
                outcome: "ok".to_string(),
            });
        }
        assert_eq!(log.records.len(), 3);
        assert_eq!(log.records[0].at, "2026-10-30T10:05:00Z");
        assert_eq!(log.records[2].at, "2026-10-30T10:03:00Z");
    }

    #[test]
    fn test_outcome_titles() {
        assert_eq!(outcome_title("ok"), "完成");
        assert_eq!(outcome_title("delivered"), "已写入");
        assert_eq!(outcome_title("cancelled"), "已取消");
        assert_eq!(outcome_title("target_changed"), "目标已变");
        assert_eq!(outcome_title("expired"), "已过期");
        assert_eq!(outcome_title("agent_access_disabled"), "已关闭");
        assert_eq!(outcome_title("template_not_found"), "无此模板");
        assert_eq!(outcome_title("delivery_busy"), "正忙");
        assert_eq!(outcome_title("custom"), "custom");
    }
}
