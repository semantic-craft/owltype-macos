//! Bounded Agent call history and outcome labels.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const CALL_LOG_LIMIT: usize = 200;
const MAX_CLIENT_NAME_CHARS: usize = 128;
const MAX_CLIENT_VERSION_CHARS: usize = 64;
const MAX_PEER_PROCESS_CHARS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallRecord {
    at: String, // ISO8601 string
    client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peer_process: Option<String>,
    method: String,
    outcome: String,
}

#[derive(Clone, Debug)]
pub(super) struct CallLogCore {
    limit: usize,
    records: Vec<CallRecord>,
}

fn sanitize_label(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        let mapped = if ch.is_ascii_control() || ch.is_control() { ' ' } else { ch };
        if mapped == ' ' {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim().chars().take(max_chars).collect()
}

fn sanitize_peer_process(raw: Option<&str>) -> Option<String> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    let basename = text.rsplit('/').next().unwrap_or(text);
    let cleaned = sanitize_label(basename, MAX_PEER_PROCESS_CHARS);
    if cleaned.is_empty() { None } else { Some(cleaned) }
}

fn format_client_display(client_name: &str, client_version: &str, peer_process: Option<&str>) -> String {
    let name = sanitize_label(client_name, MAX_CLIENT_NAME_CHARS);
    let version = sanitize_label(client_version, MAX_CLIENT_VERSION_CHARS);
    let reported = if name.is_empty() {
        String::new()
    } else if version.is_empty() {
        name.clone()
    } else {
        format!("{name} {version}")
    };
    match peer_process {
        Some(peer) if reported.is_empty() => peer.to_string(),
        Some(peer) if !name.eq_ignore_ascii_case(peer) => format!("{reported} ({peer})"),
        _ => reported,
    }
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
        let peer_process = sanitize_peer_process(args["peer_process"].as_str());
        let method = args["method"].as_str().unwrap_or("");
        let reply_status = args["reply_status"].as_str();
        let reply_error_code = args["reply_error_code"].as_str();
        let at_iso8601 = args["at_iso8601"].as_str().unwrap_or("");

        let outcome = classify_call_outcome(reply_status, reply_error_code);
        let client = format_client_display(client_name, client_version, peer_process.as_deref());

        let entry = CallRecord {
            at: at_iso8601.to_string(),
            client,
            peer_process,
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
        "capability_disabled" => "未授权写入",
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
                peer_process: None,
                method: "owltype_status".to_string(),
                outcome: "ok".to_string(),
            });
        }
        assert_eq!(log.records.len(), 3);
        assert_eq!(log.records[0].at, "2026-10-30T10:05:00Z");
        assert_eq!(log.records[2].at, "2026-10-30T10:03:00Z");
    }

    #[test]
    fn test_peer_process_provenance_and_legacy_records() {
        let legacy = json!([
            {"at": "2026-10-30T10:00:00Z", "client": "grok 1.0", "method": "owltype_status", "outcome": "ok"}
        ]);
        let appended = CallLogCore::append(json!({
            "records": legacy,
            "client_name": "spoofed",
            "client_version": "2.0",
            "peer_process": "/usr/local/bin/node",
            "method": "owltype_act",
            "reply_error_code": "capability_disabled",
            "at_iso8601": "2026-12-14T10:00:00Z",
            "limit": 10
        }))
        .unwrap();
        assert_eq!(appended["entry"]["client"], "spoofed 2.0 (node)");
        assert_eq!(appended["entry"]["peerProcess"], "node");
        assert_eq!(appended["entry"]["outcome"], "capability_disabled");
        assert!(appended["records"][1].get("peerProcess").is_none());

        let matching = CallLogCore::append(json!({
            "records": [],
            "client_name": "grok",
            "client_version": "1.0",
            "peer_process": "Grok",
            "method": "owltype_snapshot",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:01:00Z",
            "limit": 10
        }))
        .unwrap();
        assert_eq!(matching["entry"]["client"], "grok 1.0");
        assert_eq!(matching["entry"]["peerProcess"], "Grok");

        let empty_name = CallLogCore::append(json!({
            "records": [],
            "client_name": "",
            "client_version": "1.0",
            "peer_process": "node",
            "method": "owltype_status",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:02:00Z",
            "limit": 10
        }))
        .unwrap();
        assert_eq!(empty_name["entry"]["client"], "node");

        let control_chars = CallLogCore::append(json!({
            "records": [],
            "client_name": "evil\r\nfake\tclient",
            "client_version": "1.0\x1b\x7f",
            "peer_process": "Terminal\n",
            "method": "owltype_status",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:03:00Z",
            "limit": 10
        }))
        .unwrap();
        assert_eq!(control_chars["entry"]["client"], "evil fake client 1.0 (Terminal)");
        assert_eq!(control_chars["entry"]["peerProcess"], "Terminal");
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
        assert_eq!(outcome_title("capability_disabled"), "未授权写入");
        assert_eq!(outcome_title("custom"), "custom");
    }
}
