//! Unified `--json` CLI embedded in `owltype-mcp` (multicall-compatible when symlinked as `owltype`).

use crate::bridge::{
    ActAction, ActParams, Call, Component, DeliverParams, DeliverResult, ErrorCode, Outcome, QueryDomain, QueryParams,
    RenderParams, SnapshotParams, SnapshotSection, TemplateRef, PROTOCOL_VERSION,
};
use crate::client::{call_once, BridgeError, CALL_TIMEOUT, DELIVER_GRACE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const CLI_CLIENT_NAME: &str = "owltype-cli";
const VERSION_LINE: &str = concat!("owltype-mcp ", env!("CARGO_PKG_VERSION"));

static INSTALL_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const USAGE: &str = "\
usage: owltype <command> [options]
       owltype-mcp [--version | --help | mcp | <command> [options]]

Commands:
  mcp                                        Serve MCP over stdio (default for owltype-mcp)
  status [--json]                            Show redacted Owltype status
  snapshot [--sections s1,s2,...] [--json]   Read redacted domain snapshot
  query <domain> [--limit N] [--query TEXT] [--json]
                                             Query templates, pins, keyboard_catalog,
                                             call_log, tis_diagnostics, or host_capability
  act <action> [--params JSON] [--json]      Apply a reversible action (requires write gate)
  templates list [--json]                    List templates exposed to agents
  templates get <id> [--json]                Get one exposed template
  templates render <id> [--args JSON] [--json]
                                             Render a template preview
  deliver --request-id <id> --text <text> [--timeout-ms N] [--json]
                                             Offer text for user confirmation into active field
  install-cli [--dir <path>] [--force] [--json]
                                             Install user-space owltype symlink (default ~/.local/bin)

Options:
  --version                                  Print helper and bridge protocol version
  -h, --help                                 Show this help";

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    ServeMcp,
    Version,
    Help { to_stderr: bool, exit_code: u8 },
    Bridge { call: Call, timeout: Duration, json: bool },
    InstallCli { dir: Option<PathBuf>, force: bool, json: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliError {
    pub code: &'static str,
    pub bridge_code: Option<i32>,
    pub exit_code: u8,
    pub message: String,
    pub json: bool,
}

impl CliError {
    fn usage(message: impl Into<String>, json: bool) -> Self {
        Self { code: "usage_error", bridge_code: None, exit_code: 64, message: message.into(), json }
    }

    fn invalid_params(message: impl Into<String>, json: bool) -> Self {
        Self { code: "invalid_params", bridge_code: None, exit_code: 2, message: message.into(), json }
    }

    fn io(message: impl Into<String>, json: bool) -> Self {
        Self { code: "io_error", bridge_code: None, exit_code: 1, message: message.into(), json }
    }

    fn conflict(message: impl Into<String>, json: bool) -> Self {
        Self { code: "install_conflict", bridge_code: None, exit_code: 1, message: message.into(), json }
    }

    fn from_bridge(error: BridgeError, json: bool) -> Self {
        if let BridgeError::Remote { code, message } = error {
            let exit_code = match code {
                ErrorCode::InvalidParams => 2,
                ErrorCode::AgentAccessDisabled | ErrorCode::CapabilityDisabled => 4,
                ErrorCode::TemplateNotFound => 5,
                ErrorCode::DeliveryBusy => 6,
                _ => 1,
            };
            return Self { code: code.name(), bridge_code: Some(code.code()), exit_code, message, json };
        }
        let message = error.to_string();
        let (code, exit_code) = match error {
            BridgeError::Offline => ("bridge_offline", 3),
            BridgeError::Timeout => ("bridge_timeout", 3),
            BridgeError::Untrusted(_) => ("bridge_untrusted", 3),
            BridgeError::NoHome => ("bridge_unreachable", 3),
            BridgeError::Io(_) => ("io_error", 1),
            BridgeError::Protocol(_) => ("protocol_error", 1),
            BridgeError::Remote { .. } => unreachable!(),
        };
        Self { code, bridge_code: None, exit_code, message, json }
    }

    pub fn format_json(&self) -> String {
        #[derive(Serialize)]
        struct Envelope<'a> {
            error: Body<'a>,
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Body<'a> {
            code: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            bridge_code: Option<i32>,
            exit_code: u8,
            message: &'a str,
        }
        serde_json::to_string(&Envelope {
            error: Body {
                code: self.code,
                bridge_code: self.bridge_code,
                exit_code: self.exit_code,
                message: &self.message,
            },
        })
        .expect("error envelope always serializes")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallCliResult {
    pub installed_path: String,
    pub target_path: String,
    pub already_linked: bool,
    pub on_path: bool,
}

pub fn is_cli_invocation(argv0: Option<&OsStr>) -> bool {
    argv0.and_then(|value| Path::new(value).file_name()).is_some_and(|name| name == "owltype")
}

pub fn version_string() -> String {
    format!("{VERSION_LINE} (bridge protocol {PROTOCOL_VERSION})")
}

pub fn parse_command(argv0: Option<&OsStr>, args: &[String]) -> Result<Command, CliError> {
    if args.is_empty() {
        return if is_cli_invocation(argv0) {
            Ok(Command::Help { to_stderr: true, exit_code: 64 })
        } else {
            Ok(Command::ServeMcp)
        };
    }

    let mut global_json = false;
    let mut index = 0;
    while index < args.len() && args[index] == "--json" {
        global_json = true;
        index += 1;
    }
    if index >= args.len() {
        return Err(CliError::usage("missing subcommand", global_json));
    }

    let subcommand = args[index].as_str();
    let rest = &args[index + 1..];
    match subcommand {
        "--version" => {
            if global_json || !rest.is_empty() {
                return Err(CliError::usage("--version takes no additional arguments", global_json || has_json(rest)));
            }
            Ok(Command::Version)
        }
        "--help" | "-h" => Ok(Command::Help { to_stderr: false, exit_code: 0 }),
        "mcp" => {
            if rest.len() == 1 && matches!(rest[0].as_str(), "--help" | "-h") {
                return Ok(Command::Help { to_stderr: false, exit_code: 0 });
            }
            if global_json || !rest.is_empty() {
                return Err(CliError::usage("mcp takes no additional arguments", global_json || has_json(rest)));
            }
            Ok(Command::ServeMcp)
        }
        "status" => parse_status(rest, global_json),
        "snapshot" => parse_snapshot(rest, global_json),
        "query" => parse_query(rest, global_json),
        "act" => parse_act(rest, global_json),
        "templates" => parse_templates(rest, global_json),
        "deliver" => parse_deliver(rest, global_json),
        "install-cli" => parse_install_cli(rest, global_json),
        other => Err(CliError::usage(
            format!("unknown argument or subcommand {other:?}; run with --help for usage"),
            global_json || has_json(rest),
        )),
    }
}

fn has_json(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--json")
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
        _ => (arg, None),
    }
}

fn take_value<'a>(
    flag: &str,
    inline: Option<&'a str>,
    args: &'a [String],
    cursor: &mut usize,
    json: bool,
) -> Result<&'a str, CliError> {
    if let Some(value) = inline {
        return Ok(value);
    }
    if *cursor >= args.len() {
        return Err(CliError::usage(format!("missing value for {flag}"), json));
    }
    let value = args[*cursor].as_str();
    *cursor += 1;
    Ok(value)
}

fn parse_status(args: &[String], mut json: bool) -> Result<Command, CliError> {
    for (idx, arg) in args.iter().enumerate() {
        match arg.as_str() {
            "--json" => json = true,
            "--help" | "-h" => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            other => return Err(CliError::usage(format!("unexpected argument {other:?} for status"), json || has_json(&args[idx + 1..]))),
        }
    }
    Ok(Command::Bridge { call: Call::OwltypeStatus, timeout: CALL_TIMEOUT, json })
}

fn parse_snapshot(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut raw_sections: Option<String> = None;
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        let (flag, inline) = split_flag(arg);
        match flag {
            "--json" if inline.is_none() => json = true,
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            "--sections" => {
                if raw_sections.is_some() {
                    return Err(CliError::usage("duplicate --sections flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                raw_sections = Some(value.to_owned());
            }
            other => {
                return Err(CliError::usage(
                    format!("unexpected argument {other:?} for snapshot"),
                    json || has_json(&args[cursor..]),
                ));
            }
        }
    }

    let sections = match raw_sections {
        None => None,
        Some(csv) => {
            if csv.is_empty() {
                return Err(CliError::invalid_params("--sections must not be empty", json));
            }
            let mut parsed = Vec::new();
            for item in csv.split(',') {
                if item.is_empty() {
                    return Err(CliError::invalid_params("empty section name in --sections", json));
                }
                let section: SnapshotSection = serde_json::from_value(Value::String(item.to_owned()))
                    .map_err(|_| CliError::invalid_params(format!("unknown snapshot section {item:?}"), json))?;
                parsed.push(section);
            }
            Some(parsed)
        }
    };
    let params = SnapshotParams { sections };
    params
        .validate()
        .map_err(|field| CliError::invalid_params(format!("invalid {field}"), json))?;
    Ok(Command::Bridge { call: Call::OwltypeSnapshot(params), timeout: CALL_TIMEOUT, json })
}

fn parse_query(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut raw_domain: Option<String> = None;
    let mut raw_limit: Option<String> = None;
    let mut query: Option<String> = None;
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        let (flag, inline) = split_flag(arg);
        match flag {
            "--json" if inline.is_none() => json = true,
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            "--limit" => {
                if raw_limit.is_some() {
                    return Err(CliError::usage("duplicate --limit flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                raw_limit = Some(value.to_owned());
            }
            "--query" => {
                if query.is_some() {
                    return Err(CliError::usage("duplicate --query flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                query = Some(value.to_owned());
            }
            other if other.starts_with('-') => {
                return Err(CliError::usage(
                    format!("unknown option {other:?} for query"),
                    json || has_json(&args[cursor..]),
                ));
            }
            positional => {
                if raw_domain.is_some() {
                    return Err(CliError::usage(
                        format!("unexpected positional argument {positional:?} for query"),
                        json || has_json(&args[cursor..]),
                    ));
                }
                raw_domain = Some(positional.to_owned());
            }
        }
    }

    let raw_domain = raw_domain.ok_or_else(|| CliError::usage("query requires <domain>", json))?;
    let domain: QueryDomain = serde_json::from_value(Value::String(raw_domain.clone()))
        .map_err(|_| CliError::invalid_params(format!("unknown query domain {raw_domain:?}"), json))?;
    let limit = match raw_limit {
        None => None,
        Some(text) => Some(
            text.parse::<u32>()
                .map_err(|_| CliError::invalid_params(format!("invalid --limit {text:?}"), json))?,
        ),
    };
    let params = QueryParams { domain, limit, query };
    params
        .validate()
        .map_err(|field| CliError::invalid_params(format!("invalid {field}"), json))?;
    Ok(Command::Bridge { call: Call::OwltypeQuery(params), timeout: CALL_TIMEOUT, json })
}

fn parse_act(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut raw_action: Option<String> = None;
    let mut raw_params: Option<String> = None;
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        let (flag, inline) = split_flag(arg);
        match flag {
            "--json" if inline.is_none() => json = true,
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            "--params" => {
                if raw_params.is_some() {
                    return Err(CliError::usage("duplicate --params flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                raw_params = Some(value.to_owned());
            }
            other if other.starts_with('-') => {
                return Err(CliError::usage(
                    format!("unknown option {other:?} for act"),
                    json || has_json(&args[cursor..]),
                ));
            }
            positional => {
                if raw_action.is_some() {
                    return Err(CliError::usage(
                        format!("unexpected positional argument {positional:?} for act"),
                        json || has_json(&args[cursor..]),
                    ));
                }
                raw_action = Some(positional.to_owned());
            }
        }
    }

    let raw_action = raw_action.ok_or_else(|| CliError::usage("act requires <action>", json))?;
    let action: ActAction = serde_json::from_value(Value::String(raw_action.clone()))
        .map_err(|_| CliError::invalid_params(format!("unknown act action {raw_action:?}"), json))?;
    let params_map = match raw_params {
        None => None,
        Some(text) => {
            let parsed: Value = serde_json::from_str(&text)
                .map_err(|error| CliError::invalid_params(format!("--params is not valid JSON: {error}"), json))?;
            let Value::Object(object) = parsed else {
                return Err(CliError::invalid_params("--params must be a JSON object", json));
            };
            Some(object.into_iter().collect::<BTreeMap<String, Value>>())
        }
    };
    let params = ActParams { action, params: params_map };
    params
        .validate()
        .map_err(|field| CliError::invalid_params(format!("invalid {field}"), json))?;
    Ok(Command::Bridge { call: Call::OwltypeAct(params), timeout: CALL_TIMEOUT, json })
}

fn parse_templates(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut index = 0;
    while index < args.len() && args[index] == "--json" {
        json = true;
        index += 1;
    }
    if index >= args.len() {
        return Err(CliError::usage("templates requires a subcommand: list, get, or render", json));
    }
    let action = args[index].as_str();
    let rest = &args[index + 1..];
    match action {
        "--help" | "-h" => Ok(Command::Help { to_stderr: false, exit_code: 0 }),
        "list" => {
            for (idx, arg) in rest.iter().enumerate() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--help" | "-h" => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
                    other => {
                        return Err(CliError::usage(
                            format!("unexpected argument {other:?} for templates list"),
                            json || has_json(&rest[idx + 1..]),
                        ));
                    }
                }
            }
            Ok(Command::Bridge { call: Call::TemplatesList, timeout: CALL_TIMEOUT, json })
        }
        "get" => {
            let mut id: Option<String> = None;
            for (idx, arg) in rest.iter().enumerate() {
                match arg.as_str() {
                    "--json" => json = true,
                    "--help" | "-h" => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
                    other if other.starts_with('-') => {
                        return Err(CliError::usage(
                            format!("unknown option {other:?} for templates get"),
                            json || has_json(&rest[idx + 1..]),
                        ));
                    }
                    positional => {
                        if id.is_some() {
                            return Err(CliError::usage(
                                format!("unexpected positional argument {positional:?} for templates get"),
                                json || has_json(&rest[idx + 1..]),
                            ));
                        }
                        id = Some(positional.to_owned());
                    }
                }
            }
            let id = id.ok_or_else(|| CliError::usage("templates get requires <id>", json))?;
            if id.is_empty() {
                return Err(CliError::invalid_params("template id must not be empty", json));
            }
            Ok(Command::Bridge { call: Call::TemplateGet(TemplateRef { id }), timeout: CALL_TIMEOUT, json })
        }
        "render" => {
            let mut id: Option<String> = None;
            let mut raw_args: Option<String> = None;
            let mut cursor = 0;
            while cursor < rest.len() {
                let arg = rest[cursor].as_str();
                cursor += 1;
                let (flag, inline) = split_flag(arg);
                match flag {
                    "--json" if inline.is_none() => json = true,
                    "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
                    "--args" => {
                        if raw_args.is_some() {
                            return Err(CliError::usage("duplicate --args flag", json || has_json(&rest[cursor..])));
                        }
                        let value = take_value(flag, inline, rest, &mut cursor, json)?;
                        raw_args = Some(value.to_owned());
                    }
                    other if other.starts_with('-') => {
                        return Err(CliError::usage(
                            format!("unknown option {other:?} for templates render"),
                            json || has_json(&rest[cursor..]),
                        ));
                    }
                    positional => {
                        if id.is_some() {
                            return Err(CliError::usage(
                                format!("unexpected positional argument {positional:?} for templates render"),
                                json || has_json(&rest[cursor..]),
                            ));
                        }
                        id = Some(positional.to_owned());
                    }
                }
            }
            let id = id.ok_or_else(|| CliError::usage("templates render requires <id>", json))?;
            if id.is_empty() {
                return Err(CliError::invalid_params("template id must not be empty", json));
            }
            let arguments = match raw_args {
                None => None,
                Some(text) => {
                    let parsed: Value = serde_json::from_str(&text)
                        .map_err(|error| CliError::invalid_params(format!("--args is not valid JSON: {error}"), json))?;
                    if !parsed.is_object() {
                        return Err(CliError::invalid_params("--args must be a JSON object of string values", json));
                    }
                    let map: BTreeMap<String, String> = serde_json::from_value(parsed)
                        .map_err(|error| CliError::invalid_params(format!("--args values must be strings: {error}"), json))?;
                    Some(map)
                }
            };
            Ok(Command::Bridge { call: Call::TemplateRender(RenderParams { id, arguments }), timeout: CALL_TIMEOUT, json })
        }
        other => Err(CliError::usage(
            format!("unknown templates subcommand {other:?}; expected list, get, or render"),
            json || has_json(rest),
        )),
    }
}

fn parse_deliver(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut request_id: Option<String> = None;
    let mut text: Option<String> = None;
    let mut raw_timeout: Option<String> = None;
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        let (flag, inline) = split_flag(arg);
        match flag {
            "--json" if inline.is_none() => json = true,
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            "--request-id" => {
                if request_id.is_some() {
                    return Err(CliError::usage("duplicate --request-id flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                request_id = Some(value.to_owned());
            }
            "--text" => {
                if text.is_some() {
                    return Err(CliError::usage("duplicate --text flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                text = Some(value.to_owned());
            }
            "--timeout-ms" => {
                if raw_timeout.is_some() {
                    return Err(CliError::usage("duplicate --timeout-ms flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                raw_timeout = Some(value.to_owned());
            }
            other => {
                return Err(CliError::usage(
                    format!("unexpected argument {other:?} for deliver"),
                    json || has_json(&args[cursor..]),
                ));
            }
        }
    }

    let request_id = request_id.ok_or_else(|| CliError::usage("deliver requires --request-id <id>", json))?;
    let text = text.ok_or_else(|| CliError::usage("deliver requires --text <text>", json))?;
    let timeout_ms = match raw_timeout {
        None => None,
        Some(raw) => Some(
            raw.parse::<u64>()
                .map_err(|_| CliError::invalid_params(format!("invalid --timeout-ms {raw:?}"), json))?,
        ),
    };
    let params = DeliverParams { request_id, text, timeout_ms };
    params
        .validate()
        .map_err(|field| CliError::invalid_params(format!("invalid {field}"), json))?;
    let timeout = Duration::from_millis(params.timeout_ms()) + DELIVER_GRACE;
    Ok(Command::Bridge { call: Call::DeliverText(params), timeout, json })
}

fn parse_install_cli(args: &[String], mut json: bool) -> Result<Command, CliError> {
    let mut dir: Option<PathBuf> = None;
    let mut force = false;
    let mut cursor = 0;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        let (flag, inline) = split_flag(arg);
        match flag {
            "--json" if inline.is_none() => json = true,
            "--force" if inline.is_none() => force = true,
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help { to_stderr: false, exit_code: 0 }),
            "--dir" => {
                if dir.is_some() {
                    return Err(CliError::usage("duplicate --dir flag", json || has_json(&args[cursor..])));
                }
                let value = take_value(flag, inline, args, &mut cursor, json)?;
                if value.is_empty() {
                    return Err(CliError::invalid_params("--dir must not be empty", json || has_json(&args[cursor..])));
                }
                dir = Some(PathBuf::from(value));
            }
            other => {
                return Err(CliError::usage(
                    format!("unexpected argument {other:?} for install-cli"),
                    json || has_json(&args[cursor..]),
                ));
            }
        }
    }
    Ok(Command::InstallCli { dir, force, json })
}

pub fn install_cli_to(
    target_exe: &Path,
    bin_dir: &Path,
    force: bool,
    path_env: Option<&OsStr>,
    json: bool,
) -> Result<InstallCliResult, CliError> {
    let target_path = std::fs::canonicalize(target_exe)
        .map_err(|error| CliError::io(format!("cannot resolve helper executable {}: {error}", target_exe.display()), json))?;
    std::fs::create_dir_all(bin_dir)
        .map_err(|error| CliError::io(format!("cannot create directory {}: {error}", bin_dir.display()), json))?;
    let installed_path = bin_dir.join("owltype");
    let mut already_linked = false;
    match std::fs::symlink_metadata(&installed_path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::os::unix::fs::symlink(&target_path, &installed_path)
                .map_err(|error| CliError::io(format!("cannot create symlink {}: {error}", installed_path.display()), json))?;
        }
        Err(error) => {
            return Err(CliError::io(format!("cannot inspect {}: {error}", installed_path.display()), json));
        }
        Ok(metadata) if metadata.is_dir() => {
            return Err(CliError::conflict(format!("refusing to replace directory {}", installed_path.display()), json));
        }
        Ok(metadata) => {
            let same_target = metadata.file_type().is_symlink()
                && (std::fs::read_link(&installed_path).ok().as_deref() == Some(target_path.as_path())
                    || std::fs::canonicalize(&installed_path).ok().as_deref() == Some(target_path.as_path()));
            if same_target {
                already_linked = true;
            } else if !force {
                let kind = if metadata.file_type().is_symlink() { "symlink" } else { "file" };
                return Err(CliError::conflict(
                    format!("refusing to overwrite existing {kind} at {} (pass --force to replace)", installed_path.display()),
                    json,
                ));
            } else {
                replace_symlink_atomically(&target_path, &installed_path, json)?;
            }
        }
    }

    let on_path = is_dir_on_path(bin_dir, path_env);
    Ok(InstallCliResult {
        installed_path: installed_path.display().to_string(),
        target_path: target_path.display().to_string(),
        already_linked,
        on_path,
    })
}

fn replace_symlink_atomically(target: &Path, destination: &Path, json: bool) -> Result<(), CliError> {
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let seq = INSTALL_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let staging = parent.join(format!(".owltype.tmp.{pid}.{seq}"));
    let _ = std::fs::remove_file(&staging);
    std::os::unix::fs::symlink(target, &staging)
        .map_err(|error| CliError::io(format!("cannot stage symlink in {}: {error}", parent.display()), json))?;
    if let Err(error) = std::fs::rename(&staging, destination) {
        let _ = std::fs::remove_file(&staging);
        return Err(CliError::io(format!("cannot replace {}: {error}", destination.display()), json));
    }
    Ok(())
}

fn is_dir_on_path(bin_dir: &Path, path_env: Option<&OsStr>) -> bool {
    let Some(path_env) = path_env else { return false };
    let canonical_bin = std::fs::canonicalize(bin_dir).ok();
    std::env::split_paths(path_env).any(|entry| {
        entry == bin_dir
            || canonical_bin
                .as_deref()
                .is_some_and(|canon| std::fs::canonicalize(&entry).ok().as_deref() == Some(canon))
    })
}

pub fn run_command(command: Command) -> ExitCode {
    match command {
        Command::ServeMcp => unreachable!("ServeMcp is handled by main"),
        Command::Version => {
            println!("{}", version_string());
            ExitCode::SUCCESS
        }
        Command::Help { to_stderr, exit_code } => {
            if to_stderr {
                eprintln!("{USAGE}");
            } else {
                println!("{USAGE}");
            }
            ExitCode::from(exit_code)
        }
        Command::InstallCli { dir, force, json } => {
            let bin_dir = match dir {
                Some(path) => path,
                None => match std::env::var_os("HOME") {
                    Some(home) => PathBuf::from(home).join(".local/bin"),
                    None => return emit_error(&CliError::io("HOME is not set; specify --dir <path>", json)),
                },
            };
            let current_exe = match std::env::current_exe() {
                Ok(path) => path,
                Err(error) => return emit_error(&CliError::io(format!("cannot determine current executable: {error}"), json)),
            };
            match install_cli_to(&current_exe, &bin_dir, force, std::env::var_os("PATH").as_deref(), json) {
                Ok(result) => {
                    if json {
                        println!("{}", serde_json::to_string(&result).expect("install result serializes"));
                    } else if result.already_linked {
                        println!("already linked: {} -> {}", result.installed_path, result.target_path);
                    } else {
                        println!("installed: {} -> {}", result.installed_path, result.target_path);
                    }
                    if !json && !result.on_path {
                        eprintln!("note: {} is not on PATH", bin_dir.display());
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => emit_error(&error),
            }
        }
        Command::Bridge { call, timeout, json } => {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(error) => return emit_error(&CliError::io(format!("failed to initialize async runtime: {error}"), json)),
            };
            let agent_client = Some(Component {
                name: CLI_CLIENT_NAME.into(),
                version: env!("CARGO_PKG_VERSION").into(),
            });
            match runtime.block_on(call_once(&call, agent_client, timeout)) {
                Ok(outcome) => emit_outcome(&outcome, json),
                Err(error) => emit_error(&CliError::from_bridge(error, json)),
            }
        }
    }
}

fn emit_outcome(outcome: &Outcome, json: bool) -> ExitCode {
    let value = outcome.to_value();
    let rendered = if json {
        serde_json::to_string(&value).expect("outcome serializes")
    } else {
        serde_json::to_string_pretty(&value).expect("outcome serializes")
    };
    println!("{rendered}");
    match outcome {
        Outcome::Deliver(DeliverResult::Delivered { .. }) => ExitCode::SUCCESS,
        Outcome::Deliver(_) => ExitCode::from(7),
        _ => ExitCode::SUCCESS,
    }
}

pub fn emit_error(error: &CliError) -> ExitCode {
    if error.json {
        println!("{}", error.format_json());
    } else {
        eprintln!("owltype: {}", error.message);
    }
    ExitCode::from(error.exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_s(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn multicall_zero_args_dispatches_by_argv0_basename() {
        assert_eq!(parse_command(Some(OsStr::new("/App/Contents/Helpers/owltype-mcp")), &[]), Ok(Command::ServeMcp));
        assert_eq!(parse_command(Some(OsStr::new("owltype-mcp")), &[]), Ok(Command::ServeMcp));
        assert_eq!(
            parse_command(Some(OsStr::new("/usr/local/bin/owltype")), &[]),
            Ok(Command::Help { to_stderr: true, exit_code: 64 })
        );
        assert_eq!(
            parse_command(Some(OsStr::new("owltype")), &[]),
            Ok(Command::Help { to_stderr: true, exit_code: 64 })
        );
    }

    #[test]
    fn parses_all_subcommands_and_flags() {
        assert_eq!(parse_command(None, &vec_s(&["--version"])), Ok(Command::Version));
        assert_eq!(parse_command(None, &vec_s(&["--help"])), Ok(Command::Help { to_stderr: false, exit_code: 0 }));
        assert_eq!(parse_command(None, &vec_s(&["-h"])), Ok(Command::Help { to_stderr: false, exit_code: 0 }));
        assert_eq!(parse_command(Some(OsStr::new("owltype")), &vec_s(&["mcp"])), Ok(Command::ServeMcp));
        assert_eq!(
            parse_command(None, &vec_s(&["status", "--json"])),
            Ok(Command::Bridge { call: Call::OwltypeStatus, timeout: CALL_TIMEOUT, json: true })
        );
        assert_eq!(
            parse_command(None, &vec_s(&["snapshot", "--sections", "status,agent", "--json"])),
            Ok(Command::Bridge {
                call: Call::OwltypeSnapshot(SnapshotParams {
                    sections: Some(vec![SnapshotSection::Status, SnapshotSection::Agent])
                }),
                timeout: CALL_TIMEOUT,
                json: true,
            })
        );
        assert_eq!(
            parse_command(None, &vec_s(&["query", "pins", "--limit", "5", "--query", "foo", "--json"])),
            Ok(Command::Bridge {
                call: Call::OwltypeQuery(QueryParams {
                    domain: QueryDomain::Pins,
                    limit: Some(5),
                    query: Some("foo".into()),
                }),
                timeout: CALL_TIMEOUT,
                json: true,
            })
        );
        assert_eq!(
            parse_command(
                None,
                &vec_s(&["act", "set_keyboard_option", "--params", r#"{"key":"pageSize","value":7}"#, "--json"])
            ),
            Ok(Command::Bridge {
                call: Call::OwltypeAct(ActParams {
                    action: ActAction::SetKeyboardOption,
                    params: Some(BTreeMap::from([
                        ("key".into(), Value::String("pageSize".into())),
                        ("value".into(), Value::Number(7.into())),
                    ])),
                }),
                timeout: CALL_TIMEOUT,
                json: true,
            })
        );
        assert_eq!(
            parse_command(None, &vec_s(&["templates", "list", "--json"])),
            Ok(Command::Bridge { call: Call::TemplatesList, timeout: CALL_TIMEOUT, json: true })
        );
        assert_eq!(
            parse_command(None, &vec_s(&["templates", "get", "abc", "--json"])),
            Ok(Command::Bridge { call: Call::TemplateGet(TemplateRef { id: "abc".into() }), timeout: CALL_TIMEOUT, json: true })
        );
        assert_eq!(
            parse_command(None, &vec_s(&["templates", "render", "abc", "--args", r#"{"k":"v"}"#, "--json"])),
            Ok(Command::Bridge {
                call: Call::TemplateRender(RenderParams {
                    id: "abc".into(),
                    arguments: Some(BTreeMap::from([("k".into(), "v".into())])),
                }),
                timeout: CALL_TIMEOUT,
                json: true,
            })
        );
        assert_eq!(
            parse_command(
                None,
                &vec_s(&["deliver", "--request-id", "r1", "--text", "hi", "--timeout-ms", "10000", "--json"])
            ),
            Ok(Command::Bridge {
                call: Call::DeliverText(DeliverParams {
                    request_id: "r1".into(),
                    text: "hi".into(),
                    timeout_ms: Some(10_000),
                }),
                timeout: Duration::from_millis(10_000) + DELIVER_GRACE,
                json: true,
            })
        );
    }

    #[test]
    fn maps_usage_validation_and_bridge_error_exit_codes() {
        assert_eq!(parse_command(None, &vec_s(&["--bogus"])).unwrap_err().exit_code, 64);
        assert_eq!(parse_command(None, &vec_s(&["query"])).unwrap_err().exit_code, 64);
        assert_eq!(parse_command(None, &vec_s(&["query", "unknown", "--json"])).unwrap_err().exit_code, 2);
        assert_eq!(parse_command(None, &vec_s(&["snapshot", "--sections", "status,status"])).unwrap_err().exit_code, 2);
        assert_eq!(parse_command(None, &vec_s(&["act", "set_input_mode", "--params", "[1]"])).unwrap_err().exit_code, 2);
        assert_eq!(parse_command(None, &vec_s(&["deliver", "--request-id", "bad id", "--text", "x"])).unwrap_err().exit_code, 2);

        assert_eq!(CliError::from_bridge(BridgeError::Offline, true).exit_code, 3);
        assert_eq!(CliError::from_bridge(BridgeError::Timeout, true).exit_code, 3);
        assert_eq!(CliError::from_bridge(BridgeError::Untrusted("x".into()), true).exit_code, 3);
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::InvalidParams, message: "bad".into() }, true).exit_code,
            2
        );
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::AgentAccessDisabled, message: "off".into() }, true).exit_code,
            4
        );
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::CapabilityDisabled, message: "off".into() }, true).exit_code,
            4
        );
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::TemplateNotFound, message: "no".into() }, true).exit_code,
            5
        );
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::DeliveryBusy, message: "busy".into() }, true).exit_code,
            6
        );
        assert_eq!(
            CliError::from_bridge(BridgeError::Remote { code: ErrorCode::InternalError, message: "err".into() }, true).exit_code,
            1
        );
    }
}
