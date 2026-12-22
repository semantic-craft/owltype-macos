# src

## Overview
`owl-agent-mcp` implements the `owltype-mcp` binary, serving both as a stateless stdio MCP server (`OwltypeMcp` via `rmcp`) and as a multicall `--json` CLI (`owltype`) for Owltype's Agent Bridge. It opens a fresh, user-private Unix domain socket connection per command or tool call (`BridgeConnection`), verifies socket/directory ownership and peer credentials, performs the `hello` protocol handshake, and forwards JSON-RPC requests defined in `owl-agent-contract` to Owltype.app. MCP tool input schemas are derived and checked at runtime against the embedded `bridge.schema.json` contract.

## Interface
- [lib.rs:bridge], [lib.rs:cli], [lib.rs:client], [lib.rs:server] Public crate modules exported from `lib.rs`; [bridge.rs:owl_agent_contract] re-exports all bridge contract types via `pub use owl_agent_contract::*`.
- [main.rs:main] Binary entry `owltype-mcp` parses UTF-8 OS arguments via [cli.rs:parse_command], dispatches non-MCP subcommands to [cli.rs:run_command], or serves [server.rs:OwltypeMcp] over `rmcp::transport::stdio()`.
- [cli.rs:Command] Enum variants ServeMcp, Version, Help, Bridge, and InstallCli; [cli.rs:CliError] and [cli.rs:InstallCliResult] represent CLI errors (with `format_json`) and symlink installation outcomes.
- [cli.rs:parse_command] Parses multicall invocation and subcommands/flags: `--json`, `--version`, `--help`/`-h`, `mcp`, `status`, `snapshot [--sections s1,s2,...]`, `query <domain> [--limit N] [--query TEXT]`, `act <action> [--params JSON]`, `templates (list | get <id> | render <id> [--args JSON])`, `deliver --request-id <id> --text <text> [--timeout-ms N]`, and `install-cli [--dir <path>] [--force]`.
- [cli.rs:is_cli_invocation] Checks whether `argv0` basename equals `"owltype"`; [cli.rs:version_string] formats helper and `PROTOCOL_VERSION`; [cli.rs:install_cli_to], [cli.rs:run_command], and [cli.rs:emit_error] execute CLI actions and render outputs.
- [client.rs:SOCKET_ENV] Exports env var `"OWLTYPE_AGENT_BRIDGE_SOCKET"`, [client.rs:CALL_TIMEOUT] (5s), [client.rs:DELIVER_GRACE] (5s), [client.rs:socket_path], and [client.rs:BridgeError] (NoHome, Offline, Untrusted, Timeout, Io, Protocol, Remote).
- [client.rs:BridgeConnection] Provides `open(path, agent_client)` and `call(&mut self, call, timeout)`; [client.rs:call_once] opens a single-use connection and executes one `Call`.
- [server.rs:OwltypeMcp] Implements `rmcp::ServerHandler` (`get_info`, `list_tools`, `call_tool`) and `OwltypeMcp::run`, exposing 8 tools mapped to `Method::{OwltypeStatus, TemplatesList, TemplateGet, TemplateRender, DeliverText, OwltypeSnapshot, OwltypeQuery, OwltypeAct}` in [server.rs:TOOLS].
- [server.rs:tool_names] Returns advertised tool names in listing order; [server.rs:tool_schemas] returns each tool's derived JSON input schema from `rust/shared/contracts/agent-bridge/bridge.schema.json`.

## Invariants
- Multicall dispatch on empty args returns `Command::Help { to_stderr: true, exit_code: 64 }` when `argv0` basename is `"owltype"`, otherwise `Command::ServeMcp` ([cli.rs:parse_command], [cli.rs:is_cli_invocation]).
- CLI subcommands validate bridge parameters via `.validate()` and reject malformed flags/values with exit code 2 (`invalid_params`) or 64 (`usage_error`); bridge errors map to exit codes 2 (`Remote` with `ErrorCode::InvalidParams`), 3 (Offline/Timeout/Untrusted/NoHome), 4 (AgentAccessDisabled/CapabilityDisabled), 5 (TemplateNotFound), 6 (DeliveryBusy), or 1 (Io/Protocol/other Remote), and non-`Delivered` `DeliverResult` outcomes exit 7 ([cli.rs:CliError::from_bridge], [cli.rs:emit_outcome]).
- CLI parsers forbid duplicate flags, empty `--dir`/`--sections`/template `<id>`, non-object `--params` JSON, and non-string-map `--args` JSON ([cli.rs:parse_snapshot], [cli.rs:parse_query], [cli.rs:parse_act], [cli.rs:parse_templates], [cli.rs:parse_deliver], [cli.rs:parse_install_cli]).
- `install_cli_to` refuses to replace directories and refuses to overwrite non-matching files or symlinks unless `force` is set ([cli.rs:install_cli_to]).
- `verify_private` enforces socket path length `<= 103` bytes (`MAX_SOCKET_PATH`), verifies `symlink_metadata` is a Unix socket owned by current `getuid()`, and verifies its parent directory is owned by current `getuid()` with `mode & 0o077 == 0` ([client.rs:verify_private]).
- `BridgeConnection::open` verifies `stream.peer_cred().uid() == getuid()`, sends `Call::Hello` with `CALL_TIMEOUT`, and requires an `Outcome::Hello` response matching `PROTOCOL_VERSION` ([client.rs:BridgeConnection::open]).
- `BridgeConnection::call` assigns sequential numeric `RequestId`s, enforces `timeout` across write and read, caps response lines at `MAX_LINE_BYTES`, rejects EOF before `\n`, and requires matching response `id` (or `None` on failure) ([client.rs:BridgeConnection::call], [client.rs:read_line], [client.rs:decode_answer]).
- Delivery calls set the bridge timeout to `Duration::from_millis(params.timeout_ms()) + DELIVER_GRACE` in both CLI and MCP paths ([cli.rs:parse_deliver], [server.rs:deliver_call]).
- `derive_input_schema` asserts `method != Method::Hello`, checks presence in embedded `BRIDGE_SCHEMA["methods"]`, verifies unique `$defs.request.allOf` branch, `requires_params`, and `$ref` consistency, and asserts `string_fallback_props` start as `"type": "object"` before expanding to `["object", "string"]` ([server.rs:derive_input_schema], [server.rs:request_allof_branch]).
- `render_params` and `act_call` accept stringified JSON for `arguments`/`params` (requiring `params` to decode as a JSON object); `OwltypeMcp::run` surfaces argument and bridge errors as `CallToolResult::error` rather than MCP protocol errors ([server.rs:render_params], [server.rs:act_call], [server.rs:OwltypeMcp::run]).

## Side Effects
- [main.rs:main] Reads OS arguments, writes UTF-8/serve errors to stderr, and runs an `rmcp::transport::stdio()` server on a single-threaded Tokio runtime.
- [cli.rs:run_command], [cli.rs:emit_outcome], and [cli.rs:emit_error] write CLI results, usage/version text, or JSON error envelopes to stdout/stderr.
- [cli.rs:install_cli_to] and [cli.rs:replace_symlink_atomically] read `HOME`, `PATH`, and `current_exe()`, create directories (`create_dir_all`), create symlinks, and atomically stage/rename `.owltype.tmp.<pid>.<seq>` symlinks while incrementing global atomic [cli.rs:INSTALL_TEMP_COUNTER].
- [client.rs:socket_path] reads `OWLTYPE_AGENT_BRIDGE_SOCKET` or `HOME` environment variables.
- [client.rs:BridgeConnection::open], [client.rs:BridgeConnection::call], and [client.rs:call_once] stat socket/directory metadata, connect to the Unix domain socket, query `peer_cred()`, and perform newline-delimited JSON-RPC socket I/O.
- [cli.rs:run_command] (`Command::Bridge`) spawns a single-threaded Tokio runtime to execute `call_once`; [server.rs:OwltypeMcp::run] invokes `call_once` for each incoming MCP tool call.

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-agent-mcp`
