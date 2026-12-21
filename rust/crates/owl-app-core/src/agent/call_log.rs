//! Redacted Agent call records and outcome labels.
use owl_agent_contract::CallLogEntry;
use serde_json::{json, Value};

const MAX_CLIENT_NAME_CHARS: usize = 128;
const MAX_CLIENT_VERSION_CHARS: usize = 64;
const MAX_PEER_PROCESS_CHARS: usize = 128;

fn sanitize_label(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        let mapped = if ch.is_ascii_control() || ch.is_control() {
            ' '
        } else {
            ch
        };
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
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn format_client_display(
    client_name: &str,
    client_version: &str,
    peer_process: Option<&str>,
) -> String {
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

pub(super) fn record(args: Value) -> Value {
    let peer_process = sanitize_peer_process(args["peer_process"].as_str());
    json!(CallLogEntry {
        at: args["at_iso8601"].as_str().unwrap_or_default().into(),
        client: format_client_display(
            args["client_name"].as_str().unwrap_or_default(),
            args["client_version"].as_str().unwrap_or_default(),
            peer_process.as_deref(),
        ),
        peer_process,
        method: args["method"].as_str().unwrap_or_default().into(),
        outcome: args["reply_error_code"]
            .as_str()
            .or_else(|| args["reply_status"].as_str())
            .unwrap_or("ok")
            .into(),
    })
}

pub(super) fn titles() -> Value {
    json!({
        "ok": "完成",
        "delivered": "已写入",
        "cancelled": "已取消",
        "target_changed": "目标已变",
        "expired": "已过期",
        "agent_access_disabled": "已关闭",
        "template_not_found": "无此模板",
        "delivery_busy": "正忙",
        "capability_disabled": "未授权写入",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_redacts_process_paths_and_sanitizes_labels() {
        let appended = record(json!({
            "client_name": "spoofed",
            "client_version": "2.0",
            "peer_process": "/usr/local/bin/node",
            "method": "owltype_act",
            "reply_error_code": "capability_disabled",
            "at_iso8601": "2026-12-14T10:00:00Z",
        }));
        assert_eq!(appended["client"], "spoofed 2.0 (node)");
        assert_eq!(appended["peerProcess"], "node");
        assert_eq!(appended["outcome"], "capability_disabled");

        let matching = record(json!({
            "client_name": "grok",
            "client_version": "1.0",
            "peer_process": "Grok",
            "method": "owltype_snapshot",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:01:00Z",
        }));
        assert_eq!(matching["client"], "grok 1.0");
        assert_eq!(matching["peerProcess"], "Grok");

        let empty_name = record(json!({
            "client_name": "",
            "client_version": "1.0",
            "peer_process": "node",
            "method": "owltype_status",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:02:00Z",
        }));
        assert_eq!(empty_name["client"], "node");

        let control_chars = record(json!({
            "client_name": "evil\r\nfake\tclient",
            "client_version": "1.0\x1b\x7f",
            "peer_process": "Terminal\n",
            "method": "owltype_status",
            "reply_status": "ok",
            "at_iso8601": "2026-12-14T10:03:00Z",
        }));
        assert_eq!(control_chars["client"], "evil fake client 1.0 (Terminal)");
        assert_eq!(control_chars["peerProcess"], "Terminal");
    }

    #[test]
    fn test_outcome_titles() {
        let labels = titles();
        assert_eq!(labels["ok"], "完成");
        assert_eq!(labels["delivered"], "已写入");
        assert_eq!(labels["cancelled"], "已取消");
        assert_eq!(labels["target_changed"], "目标已变");
        assert_eq!(labels["expired"], "已过期");
        assert_eq!(labels["agent_access_disabled"], "已关闭");
        assert_eq!(labels["template_not_found"], "无此模板");
        assert_eq!(labels["delivery_busy"], "正忙");
        assert_eq!(labels["capability_disabled"], "未授权写入");
        assert!(labels.get("custom").is_none());
    }
}
