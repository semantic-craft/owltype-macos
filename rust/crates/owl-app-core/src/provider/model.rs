//! Provider profile identity, defaults and catalog policy.
use crate::foundation_text::trim;
use serde_json::{json, Value};

pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

pub fn secret_name(id: &str) -> String {
    format!("owltype.provider.{id}.apiKey")
}
pub fn inferred(p: &Value) -> String {
    if p.is_null() {
        return "deepseek".into();
    }
    if !s(p, "providerID").is_empty() {
        return s(p, "providerID").into();
    }
    let host = url::Url::parse(s(p, "endpoint"))
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
        .to_lowercase();
    let name = s(p, "displayName").to_lowercase();
    for (id, hosts, names) in [
        ("qwen", vec!["dashscope", "aliyuncs"], vec!["百炼", "qwen"]),
        ("doubao", vec!["volces", "volcengine"], vec!["豆包"]),
        ("deepseek", vec!["deepseek"], vec!["deepseek"]),
        ("minimax", vec!["minimax"], vec!["minimax"]),
        ("gemini", vec!["generativelanguage"], vec!["gemini"]),
        ("openai", vec!["api.openai.com"], vec!["openai"]),
    ] {
        if hosts.iter().any(|v| {
            if id == "openai" {
                host == *v
            } else {
                host.contains(v)
            }
        }) || names.iter().any(|v| name.contains(v))
        {
            return id.into();
        }
    }
    "custom".into()
}
pub fn known(id: &str) -> bool {
    matches!(
        id,
        "qwen" | "doubao" | "deepseek" | "minimax" | "gemini" | "openai" | "custom"
    )
}

pub fn normalize(raw: Value) -> Result<Value, String> {
    let mut p = raw.as_object().cloned().ok_or("malformed_profile")?;
    for key in ["id", "endpoint"] {
        if !p.get(key).is_some_and(Value::is_string) {
            return Err("malformed_profile".into());
        }
    }
    let id = p["id"].as_str().unwrap().to_owned();
    for (k, v) in [
        ("displayName", json!("Provider")),
        ("kind", json!("openai_compatible")),
        ("model", json!("")),
        ("secretName", json!(secret_name(&id))),
        ("isDefault", json!(false)),
        ("createdAt", json!(-978307200.0)),
    ] {
        if p.get(k).is_none_or(Value::is_null) {
            p.insert(k.into(), v);
        }
    }
    if p["kind"] != "openai_compatible"
        || !p["isDefault"].is_boolean()
        || !p["createdAt"].is_number()
        || ["displayName", "model", "secretName"]
            .iter()
            .any(|k| !p[*k].is_string())
        || p.get("providerID")
            .is_some_and(|v| !v.is_null() && !v.is_string())
    {
        return Err("malformed_profile".into());
    }
    p.retain(|k, _| {
        [
            "id",
            "endpoint",
            "displayName",
            "kind",
            "model",
            "secretName",
            "isDefault",
            "createdAt",
            "providerID",
        ]
        .contains(&k.as_str())
    });
    Ok(Value::Object(p))
}

pub fn workspace_host(raw: &str) -> Option<String> {
    let t = trim(raw).to_lowercase();
    if t.is_empty() {
        return None;
    }
    let suffix = ".cn-beijing.maas.aliyuncs.com";
    let host = if t.contains("://") {
        if t.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        {
            return None;
        }
        let rest = t.strip_prefix("https://")?;
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        // Foundation URL rejects userinfo/ports differently from url::Url, which strips :443.
        if auth.is_empty() || auth.contains('@') || auth.contains(':') {
            return None;
        }
        let parsed = url::Url::parse(&t).ok()?;
        parsed.host_str()?.to_owned()
    } else {
        if t.contains(['/', '@', ':', '?', '#']) {
            return None;
        }
        if t.contains('.') {
            t
        } else {
            format!("{t}{suffix}")
        }
    };
    if !host.starts_with("ws-") || !host.ends_with(suffix) {
        return None;
    }
    let id = &host[..host.len() - suffix.len()];
    if id.len() > 3
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        Some(host)
    } else {
        None
    }
}

pub fn prepare_workspace(raw: &str) -> Option<String> {
    if trim(raw).is_empty() {
        Some(String::new())
    } else {
        workspace_host(raw)
    }
}

pub fn workspace_endpoint(host: &str) -> String {
    if host.is_empty() {
        "https://dashscope.aliyuncs.com/compatible-mode/v1/responses".into()
    } else {
        format!("https://{host}/compatible-mode/v1/responses")
    }
}

fn catalog() -> Value {
    serde_json::from_str(include_str!("provider_catalog.json")).expect("checked provider catalog")
}

pub(super) fn rule(op: &str, a: Value) -> Value {
    match op {
        "curatedModels" => {
            let catalog: Value = catalog();
            let mut values = match s(&a, "providerID") {
                "deepseek" => vec![json!("deepseek-flash"), json!("deepseek-v4-pro")],
                "qwen" => catalog["qwenModels"].as_array().unwrap().clone(),
                "minimax" => catalog["minimaxModels"].as_array().unwrap().clone(),
                id => catalog["presets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| s(p, "id") == id)
                    .map(|p| vec![p["model"].clone()])
                    .unwrap_or_default(),
            };
            if !s(&a, "current").is_empty() {
                values.retain(|v| v != &a["current"]);
                values.insert(0, a["current"].clone());
            }
            json!(values)
        }

        "routing" => {
            let p = &a["profile"];
            json!({"providerID":inferred(p),"endpoint":if p.is_null(){&a["legacyEndpoint"]}else{&p["endpoint"]},"model":if s(p,"model").is_empty(){&a["legacyModel"]}else{&p["model"]},"secretName":p["secretName"],"authHeaderStyle":"bearer"})
        }
        "catalog" => catalog(),
        "profileDefaults" => normalize(a["profile"].clone()).unwrap_or(Value::Null),
        "secretName" => json!(secret_name(s(&a, "id"))),
        "formProvider" => {
            let id = inferred(&a["profile"]);
            json!(if known(&id) { id } else { "custom".into() })
        }
        "inferred" => json!(inferred(&a["profile"])),
        "workspace" => json!(workspace_host(s(&a, "input"))),
        "workspaceEndpoint" => workspace_host(s(&a, "input"))
            .map(|v| json!(workspace_endpoint(&v)))
            .unwrap_or(Value::Null),
        "storedWorkspaceEndpoint" => json!(workspace_endpoint(
            &workspace_host(s(&a, "input")).unwrap_or_default()
        )),
        "resolvedWorkspace" => prepare_workspace(s(&a, "input"))
            .map(|v| json!(workspace_endpoint(&v)))
            .unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_normalization_and_rules_match_constraints() {
        let host = "ws-abc123.cn-beijing.maas.aliyuncs.com";
        let endpoint =
            "https://ws-abc123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1/responses";
        let default_endpoint = "https://dashscope.aliyuncs.com/compatible-mode/v1/responses";

        assert_eq!(workspace_host("  WS-ABC123  "), Some(host.into()));
        assert_eq!(workspace_host(host), Some(host.into()));
        assert_eq!(
            workspace_host(&format!(
                "https://{host}/compatible-mode/v1/responses?x=1#y"
            )),
            Some(host.into())
        );
        assert_eq!(workspace_host(""), None);
        assert_eq!(workspace_host("ws-"), None);
        assert_eq!(workspace_host(&format!("http://{host}")), None);
        assert_eq!(workspace_host(&format!("https://user@{host}")), None);
        assert_eq!(workspace_host(&format!("https://{host}:443/v1")), None);
        assert_eq!(
            workspace_host("ws-abc123.cn-shanghai.maas.aliyuncs.com"),
            None
        );
        assert_eq!(workspace_host(&format!("https://{host}/a\\b")), None);

        assert_eq!(prepare_workspace("  \t "), Some(String::new()));
        assert_eq!(prepare_workspace("ws-abc123"), Some(host.into()));
        assert_eq!(prepare_workspace("http://ws-abc123"), None);

        assert_eq!(workspace_endpoint(""), default_endpoint);
        assert_eq!(workspace_endpoint(host), endpoint);

        assert_eq!(
            rule("workspace", json!({"input": "ws-abc123"})),
            json!(host)
        );
        assert_eq!(rule("workspace", json!({"input": "   "})), Value::Null);
        assert_eq!(
            rule("workspaceEndpoint", json!({"input": host})),
            json!(endpoint)
        );
        assert_eq!(
            rule(
                "workspaceEndpoint",
                json!({"input": format!("https://{host}:443")})
            ),
            Value::Null
        );
        assert_eq!(
            rule("storedWorkspaceEndpoint", json!({"input": ""})),
            json!(default_endpoint)
        );
        assert_eq!(
            rule("storedWorkspaceEndpoint", json!({"input": host})),
            json!(endpoint)
        );
        assert_eq!(
            rule("resolvedWorkspace", json!({"input": "  "})),
            json!(default_endpoint)
        );
        assert_eq!(
            rule("resolvedWorkspace", json!({"input": host})),
            json!(endpoint)
        );
        assert_eq!(
            rule(
                "resolvedWorkspace",
                json!({"input": format!("http://{host}")})
            ),
            Value::Null
        );
    }
}
