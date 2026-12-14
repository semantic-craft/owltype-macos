//! Agent status, access policy and CLI configuration.
use super::protocol::{ErrorCode, ErrorObject, InputMode, InputSchema, Status};
use serde_json::{json, Value};

const TOOL_TIMEOUT_SECONDS: u32 = 610;

fn check_access(enabled: bool) -> Result<(), ErrorObject> {
    if enabled {
        Ok(())
    } else {
        Err(ErrorObject {
            code: ErrorCode::AgentAccessDisabled,
            message: "Agent access is turned off in Owltype settings".to_string(),
            data: None,
        })
    }
}

fn resolve_schema_name(schema_id: &str) -> String {
    let cat = crate::keyboard::catalog();
    if let Some(schemas) = cat.get("schemas").and_then(|s| s.as_array()) {
        for s in schemas {
            if s.get("id").and_then(|id| id.as_str()) == Some(schema_id) {
                if let Some(name) = s.get("name").and_then(|n| n.as_str()) {
                    return name.to_string();
                }
            }
        }
    }
    schema_id.to_string()
}

fn assemble_status(
    app_version: &str,
    app_build: &str,
    resource_generation: &str,
    schema_id: &str,
    schema_name: Option<&str>,
    ascii_mode: bool,
    exposed_template_count: u32,
) -> Status {
    let name = schema_name
        .map(|s| s.to_string())
        .unwrap_or_else(|| resolve_schema_name(schema_id));
    Status {
        app_version: app_version.to_string(),
        app_build: app_build.to_string(),
        resource_generation: resource_generation.to_string(),
        input_schema: InputSchema {
            id: schema_id.to_string(),
            name,
        },
        input_mode: if ascii_mode {
            InputMode::English
        } else {
            InputMode::Chinese
        },
        exposed_template_count,
    }
}

fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn agy_command(helper_path: &str) -> String {
    format!("agy mcp add owltype {}", shell_quoted(helper_path))
}

fn grok_command(helper_path: &str) -> String {
    format!("grok mcp add owltype {}", shell_quoted(helper_path))
}

fn grok_config(helper_path: &str) -> String {
    let escaped = helper_path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[mcp_servers.owltype]\ncommand = \"{}\"\ntool_timeout_sec = {}",
        escaped, TOOL_TIMEOUT_SECONDS
    )
}

fn cli_install_user_command(helper_path: &str) -> String {
    format!("{} install-cli", shell_quoted(helper_path))
}

fn cli_install_system_command(helper_path: &str) -> String {
    format!("sudo ln -sf {} /usr/local/bin/owltype", shell_quoted(helper_path))
}

pub(super) fn status(args: Value) -> Result<Value, String> {
    let app_version = args["app_version"].as_str().unwrap_or("");
    let app_build = args["app_build"].as_str().unwrap_or("");
    let resource_generation = args["resource_generation"].as_str().unwrap_or("");
    let schema_id = args["schema_id"].as_str().unwrap_or("");
    let schema_name = args["schema_name"].as_str();
    let ascii_mode = args["ascii_mode"].as_bool().unwrap_or(false);
    let exposed_template_count = args["exposed_template_count"].as_u64().unwrap_or(0) as u32;

    let status = assemble_status(
        app_version,
        app_build,
        resource_generation,
        schema_id,
        schema_name,
        ascii_mode,
        exposed_template_count,
    );
    serde_json::to_value(&status).map_err(|e| e.to_string())
}

pub(super) fn cli_config(args: Value) -> Result<Value, String> {
    let helper_path = args["helper_path"].as_str().unwrap_or("");
    Ok(json!({
        "agy_command": agy_command(helper_path),
        "grok_command": grok_command(helper_path),
        "grok_config": grok_config(helper_path),
        "cli_install_user_command": cli_install_user_command(helper_path),
        "cli_install_system_command": cli_install_system_command(helper_path)
    }))
}

pub(super) fn access(args: Value) -> Result<Value, String> {
    let enabled = args["enabled"].as_bool().unwrap_or(false);
    match check_access(enabled) {
        Ok(()) => Ok(json!({ "allowed": true, "error": Value::Null })),
        Err(err) => Ok(json!({
            "allowed": false,
            "error": {
                "code": err.code.code(),
                "message": err.message
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_access_disabled_guard() {
        assert_eq!(check_access(true), Ok(()));
        let err = check_access(false).unwrap_err();
        assert_eq!(err.code, ErrorCode::AgentAccessDisabled);
        assert_eq!(
            err.message,
            "Agent access is turned off in Owltype settings"
        );
    }

    #[test]
    fn test_status_assembly_and_schema_resolution() {
        let status_cn = assemble_status("1.0.0", "100", "gen-42", "rime_ice", None, false, 5);
        assert_eq!(status_cn.app_version, "1.0.0");
        assert_eq!(status_cn.input_mode, InputMode::Chinese);
        assert_eq!(status_cn.exposed_template_count, 5);
        assert_eq!(status_cn.input_schema.name, "雾凇拼音");

        let status_en = assemble_status("1.0.0", "100", "gen-42", "unknown_schema", None, true, 0);
        assert_eq!(status_en.input_mode, InputMode::English);
        assert_eq!(status_en.input_schema.name, "unknown_schema");

        let serialized = serde_json::to_string(&status_cn).unwrap();
        assert!(serialized.contains("\"appVersion\":\"1.0.0\""));
        assert!(serialized.contains("\"inputMode\":\"chinese\""));
        assert!(serialized.contains("\"exposedTemplateCount\":5"));
    }

    #[test]
    fn test_cli_commands_and_toml() {
        let path = "/Applications/Owltype.app/Contents/Helpers/owltype-mcp";
        assert_eq!(
            agy_command(path),
            "agy mcp add owltype '/Applications/Owltype.app/Contents/Helpers/owltype-mcp'"
        );
        assert_eq!(
            grok_command(path),
            "grok mcp add owltype '/Applications/Owltype.app/Contents/Helpers/owltype-mcp'"
        );
        assert_eq!(
            grok_config(path),
            "[mcp_servers.owltype]\ncommand = \"/Applications/Owltype.app/Contents/Helpers/owltype-mcp\"\ntool_timeout_sec = 610"
        );
        assert_eq!(
            cli_install_user_command(path),
            "'/Applications/Owltype.app/Contents/Helpers/owltype-mcp' install-cli"
        );
        assert_eq!(
            cli_install_system_command(path),
            "sudo ln -sf '/Applications/Owltype.app/Contents/Helpers/owltype-mcp' /usr/local/bin/owltype"
        );
        let config_json = cli_config(json!({ "helper_path": "/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp" })).unwrap();
        assert_eq!(
            config_json["cli_install_user_command"],
            "'/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp' install-cli"
        );
        assert_eq!(
            config_json["cli_install_system_command"],
            "sudo ln -sf '/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp' /usr/local/bin/owltype"
        );
        assert_eq!(shell_quoted("it's a test"), "'it'\\''s a test'");
    }
}
