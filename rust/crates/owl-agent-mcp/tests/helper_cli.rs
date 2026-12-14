use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{mpsc, Arc};
use std::thread;

fn sample(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../shared/contracts/agent-bridge/samples")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn private_directory() -> tempfile::TempDir {
    let directory = tempfile::Builder::new().prefix("owlcli").tempdir_in("/tmp").unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    directory
}

fn fake_bridge<F>(directory: &Path, handler: F) -> (PathBuf, mpsc::Receiver<Value>)
where
    F: Fn(&Value) -> Value + Send + Sync + 'static,
{
    let socket = directory.join("bridge.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let (sender, receiver) = mpsc::channel();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let mut writer = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                let request: Value = serde_json::from_str(&line).unwrap();
                let mut answer = if request["method"].as_str() == Some("hello") {
                    sample("hello.response.json")
                } else {
                    handler(&request)
                };
                answer["id"] = request["id"].clone();
                let _ = sender.send(request);
                let _ = writeln!(writer, "{answer}");
            }
        }
    });
    (socket, receiver)
}

fn default_sample_reply(request: &Value) -> Value {
    match request["method"].as_str().unwrap_or("") {
        "owltype_status" => sample("owltype_status.response.json"),
        "owltype_snapshot" => {
            if request.get("params").is_some() {
                sample("owltype_snapshot.response.json")
            } else {
                sample("owltype_snapshot.response.full.json")
            }
        }
        "owltype_query" => match request["params"]["domain"].as_str().unwrap_or("") {
            "keyboard_catalog" => sample("owltype_query.response.keyboard_catalog.json"),
            "pins" => sample("owltype_query.response.pins.json"),
            "templates" => sample("owltype_query.response.templates.json"),
            "call_log" => sample("owltype_query.response.call_log.json"),
            "tis_diagnostics" => sample("owltype_query.response.tis_diagnostics.json"),
            "host_capability" => sample("owltype_query.response.host_capability.json"),
            _ => sample("error.invalid_params.json"),
        },
        "owltype_act" => sample("owltype_act.response.json"),
        "templates_list" => sample("templates_list.response.json"),
        "template_get" => sample("template_get.response.json"),
        "template_render" => sample("template_render.response.json"),
        "deliver_text" => sample("deliver_text.response.delivered.json"),
        _ => sample("error.method_not_found.json"),
    }
}

fn run_bin(binary: &Path, socket: Option<&Path>, args: &[&str]) -> Output {
    let mut cmd = Command::new(binary);
    cmd.args(args).stdin(Stdio::null());
    if let Some(socket) = socket {
        cmd.env("OWLTYPE_AGENT_BRIDGE_SOCKET", socket);
    }
    cmd.output().unwrap()
}

fn parse_stdout_json(output: &Output) -> Value {
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid JSON stdout ({e}): {text:?}"))
}

#[test]
fn cli_subcommands_cover_status_snapshot_query_act_templates_and_deliver() {
    let directory = private_directory();
    let (socket, seen) = fake_bridge(directory.path(), default_sample_reply);
    let bin = Path::new(env!("CARGO_BIN_EXE_owltype-mcp"));

    let status = run_bin(bin, Some(&socket), &["status", "--json"]);
    assert_eq!(status.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&status), sample("owltype_status.response.json")["result"]);

    let hello = seen.recv().unwrap();
    assert_eq!(hello["method"], "hello");
    assert_eq!(hello["params"]["agentClient"]["name"], "owltype-cli");
    assert_eq!(seen.recv().unwrap()["method"], "owltype_status");

    let snap_default = run_bin(bin, Some(&socket), &["snapshot", "--json"]);
    assert_eq!(snap_default.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&snap_default), sample("owltype_snapshot.response.full.json")["result"]);
    let _ = seen.recv().unwrap();
    let snap_req = seen.recv().unwrap();
    assert_eq!(snap_req["method"], "owltype_snapshot");
    assert!(snap_req.get("params").is_none());

    let snap_sections = run_bin(bin, Some(&socket), &["snapshot", "--sections", "status,agent", "--json"]);
    assert_eq!(snap_sections.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&snap_sections), sample("owltype_snapshot.response.json")["result"]);
    let _ = seen.recv().unwrap();
    let snap_sec_req = seen.recv().unwrap();
    assert_eq!(snap_sec_req["params"], json!({ "sections": ["status", "agent"] }));

    let catalog = run_bin(bin, Some(&socket), &["query", "keyboard_catalog", "--json"]);
    assert_eq!(catalog.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&catalog), sample("owltype_query.response.keyboard_catalog.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["params"], json!({ "domain": "keyboard_catalog" }));

    let pins = run_bin(bin, Some(&socket), &["query", "pins", "--limit", "5", "--query", "foo", "--json"]);
    assert_eq!(pins.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&pins), sample("owltype_query.response.pins.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["params"], json!({ "domain": "pins", "limit": 5, "query": "foo" }));

    let act = run_bin(
        bin,
        Some(&socket),
        &["act", "set_keyboard_option", "--params", r#"{"key":"pageSize","value":7}"#, "--json"],
    );
    assert_eq!(act.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&act), sample("owltype_act.response.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(
        seen.recv().unwrap()["params"],
        json!({ "action": "set_keyboard_option", "params": { "key": "pageSize", "value": 7 } })
    );

    let list = run_bin(bin, Some(&socket), &["templates", "list", "--json"]);
    assert_eq!(list.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&list), sample("templates_list.response.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["method"], "templates_list");

    let id = "6F1C2E0A-2B7D-4C1E-9D3B-1A2B3C4D5E6F";
    let get = run_bin(bin, Some(&socket), &["templates", "get", id, "--json"]);
    assert_eq!(get.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&get), sample("template_get.response.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["params"], json!({ "id": id }));

    let render = run_bin(
        bin,
        Some(&socket),
        &["templates", "render", id, "--args", r#"{"n:议题":"发版"}"#, "--json"],
    );
    assert_eq!(render.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&render), sample("template_render.response.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["params"], json!({ "id": id, "arguments": { "n:议题": "发版" } }));

    let deliver = run_bin(
        bin,
        Some(&socket),
        &["deliver", "--request-id", "r1", "--text", "hi", "--json"],
    );
    assert_eq!(deliver.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&deliver), sample("deliver_text.response.delivered.json")["result"]);
    let _ = seen.recv().unwrap();
    assert_eq!(seen.recv().unwrap()["params"], json!({ "requestId": "r1", "text": "hi" }));
}

#[test]
fn cli_error_and_non_delivered_exit_codes_emit_structured_json() {
    let directory = private_directory();
    let (socket, _seen) = fake_bridge(directory.path(), |request| match request["method"].as_str().unwrap_or("") {
        "owltype_act" => sample("error.capability_disabled.json"),
        "owltype_status" => sample("error.agent_access_disabled.json"),
        "template_get" => sample("error.template_not_found.json"),
        "deliver_text" => match request["params"]["requestId"].as_str().unwrap_or("") {
            "busy" => sample("error.delivery_busy.json"),
            "cancelled" => sample("deliver_text.response.cancelled.json"),
            "expired" => sample("deliver_text.response.expired.json"),
            "target-changed" => sample("deliver_text.response.target_changed.focus_changed.json"),
            _ => sample("deliver_text.response.delivered.json"),
        },
        _ => sample("error.invalid_params.json"),
    });
    let bin = Path::new(env!("CARGO_BIN_EXE_owltype-mcp"));

    let cap_disabled = run_bin(
        bin,
        Some(&socket),
        &["act", "set_keyboard_option", "--params", r#"{"key":"pageSize","value":7}"#, "--json"],
    );
    assert_eq!(cap_disabled.status.code(), Some(4));
    let cap_json = parse_stdout_json(&cap_disabled);
    assert_eq!(cap_json["error"]["code"], "capability_disabled");
    assert_eq!(cap_json["error"]["bridgeCode"], -32006);
    assert_eq!(cap_json["error"]["exitCode"], 4);

    let access_disabled = run_bin(bin, Some(&socket), &["status", "--json"]);
    assert_eq!(access_disabled.status.code(), Some(4));
    let access_json = parse_stdout_json(&access_disabled);
    assert_eq!(access_json["error"]["code"], "agent_access_disabled");
    assert_eq!(access_json["error"]["bridgeCode"], -32003);
    assert_eq!(access_json["error"]["exitCode"], 4);

    let missing_tpl = run_bin(bin, Some(&socket), &["templates", "get", "missing-id", "--json"]);
    assert_eq!(missing_tpl.status.code(), Some(5));
    let tpl_json = parse_stdout_json(&missing_tpl);
    assert_eq!(tpl_json["error"]["code"], "template_not_found");
    assert_eq!(tpl_json["error"]["bridgeCode"], -32004);
    assert_eq!(tpl_json["error"]["exitCode"], 5);

    let busy = run_bin(bin, Some(&socket), &["deliver", "--request-id", "busy", "--text", "hi", "--json"]);
    assert_eq!(busy.status.code(), Some(6));
    let busy_json = parse_stdout_json(&busy);
    assert_eq!(busy_json["error"]["code"], "delivery_busy");
    assert_eq!(busy_json["error"]["bridgeCode"], -32005);
    assert_eq!(busy_json["error"]["exitCode"], 6);

    for (req_id, expected_status) in [
        ("cancelled", "cancelled"),
        ("expired", "expired"),
        ("target-changed", "target_changed"),
    ] {
        let out = run_bin(bin, Some(&socket), &["deliver", "--request-id", req_id, "--text", "hi", "--json"]);
        assert_eq!(out.status.code(), Some(7), "{req_id}");
        let body = parse_stdout_json(&out);
        assert_eq!(body["status"], expected_status, "{req_id}");
    }

    let offline_sock = directory.path().join("missing.sock");
    let offline = run_bin(bin, Some(&offline_sock), &["status", "--json"]);
    assert_eq!(offline.status.code(), Some(3));
    let offline_json = parse_stdout_json(&offline);
    assert_eq!(offline_json["error"]["code"], "bridge_offline");
    assert!(offline_json["error"].get("bridgeCode").is_none());
    assert_eq!(offline_json["error"]["exitCode"], 3);

    let bad_params = run_bin(bin, Some(&socket), &["act", "set_keyboard_option", "--params", "{not-json}", "--json"]);
    assert_eq!(bad_params.status.code(), Some(2));
    assert_eq!(parse_stdout_json(&bad_params)["error"]["exitCode"], 2);

    let bogus = run_bin(bin, Some(&socket), &["--bogus"]);
    assert_eq!(bogus.status.code(), Some(64));

    let bogus_json = run_bin(bin, Some(&socket), &["--bogus", "--json"]);
    assert_eq!(bogus_json.status.code(), Some(64));
    assert_eq!(parse_stdout_json(&bogus_json)["error"]["exitCode"], 64);
}

#[test]
fn symlink_multicall_dispatches_owltype_and_explicit_mcp_subcommand() {
    let directory = private_directory();
    let (socket, _seen) = fake_bridge(directory.path(), default_sample_reply);
    let bin = Path::new(env!("CARGO_BIN_EXE_owltype-mcp"));
    let symlink = directory.path().join("owltype");
    std::os::unix::fs::symlink(bin, &symlink).unwrap();

    let status = run_bin(&symlink, Some(&socket), &["status", "--json"]);
    assert_eq!(status.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&status), sample("owltype_status.response.json")["result"]);

    let zero_args = run_bin(&symlink, Some(&socket), &[]);
    assert_eq!(zero_args.status.code(), Some(64));
    assert!(String::from_utf8(zero_args.stderr).unwrap().contains("usage: owltype"));

    let help = run_bin(&symlink, None, &["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8(help.stdout).unwrap().contains("Commands:"));

    let version = run_bin(&symlink, None, &["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert!(String::from_utf8(version.stdout).unwrap().contains("bridge protocol 1"));

    let mut child = Command::new(&symlink)
        .arg("mcp")
        .env("OWLTYPE_AGENT_BRIDGE_SOCKET", &socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-11-25","capabilities":{{}},"clientInfo":{{"name":"cli-test","version":"1.0"}}}}}}"#
        )
        .unwrap();
        stdin.flush().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("\"owltype-mcp\""), "expected MCP initialize response, got: {stdout}");
}

#[test]
fn install_cli_is_idempotent_and_guards_existing_files() {
    let bin = Path::new(env!("CARGO_BIN_EXE_owltype-mcp"));
    let canonical_bin = std::fs::canonicalize(bin).unwrap();
    let root = tempfile::tempdir().unwrap();
    let target_dir = root.path().join("nested/bin");

    let first = Command::new(bin)
        .args(["install-cli", "--dir", target_dir.to_str().unwrap(), "--json"])
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(first.status.code(), Some(0));
    let first_json = parse_stdout_json(&first);
    assert_eq!(first_json["alreadyLinked"], false);
    assert_eq!(first_json["onPath"], false);
    assert_eq!(first_json["targetPath"], canonical_bin.display().to_string());
    assert_eq!(std::fs::read_link(target_dir.join("owltype")).unwrap(), canonical_bin);

    let second = Command::new(bin)
        .args(["install-cli", "--dir", target_dir.to_str().unwrap(), "--json"])
        .env("PATH", format!("{}:/usr/bin", target_dir.display()))
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(0));
    let second_json = parse_stdout_json(&second);
    assert_eq!(second_json["alreadyLinked"], true);
    assert_eq!(second_json["onPath"], true);

    let conflict_dir = root.path().join("conflict");
    std::fs::create_dir_all(&conflict_dir).unwrap();
    let existing_file = conflict_dir.join("owltype");
    std::fs::write(&existing_file, b"keep-me").unwrap();

    let refused = Command::new(bin)
        .args(["install-cli", "--dir", conflict_dir.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(parse_stdout_json(&refused)["error"]["code"], "install_conflict");
    assert_eq!(std::fs::read(&existing_file).unwrap(), b"keep-me");

    let forced = Command::new(bin)
        .args(["install-cli", "--dir", conflict_dir.to_str().unwrap(), "--force", "--json"])
        .output()
        .unwrap();
    assert_eq!(forced.status.code(), Some(0));
    assert_eq!(parse_stdout_json(&forced)["alreadyLinked"], false);
    assert_eq!(std::fs::read_link(&existing_file).unwrap(), canonical_bin);

    for empty_dir_args in [&["install-cli", "--dir", "", "--json"][..], &["install-cli", "--dir=", "--json"][..]] {
        let out = Command::new(bin).args(empty_dir_args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{empty_dir_args:?}");
        assert!(out.stderr.is_empty(), "expected empty stderr for {empty_dir_args:?}, got: {:?}", String::from_utf8_lossy(&out.stderr));
        let err = parse_stdout_json(&out);
        assert_eq!(err["error"]["code"], "invalid_params");
        assert_eq!(err["error"]["exitCode"], 2);
    }
}
