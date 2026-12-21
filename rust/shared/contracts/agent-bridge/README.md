# Owl Agent Bridge contract

`owltype-mcp` (Rust, `rust/crates/owl-agent-mcp`) serves MCP over stdio to an agent client and
forwards each tool call to `OwlAgentBridge` inside Owltype.app (Swift, `sources/Agent`). This
directory is the contract between those two processes.

- **Transport:** a Unix domain socket in a directory only the user can open (0700, socket 0600):
  `~/Library/Application Support/Owltype/AgentBridge/bridge.sock`
  (`OWLTYPE_AGENT_BRIDGE_SOCKET` overrides it for tests and development builds). The helper refuses
  a socket or directory another user owns or can open, and a listener of another user.
  One UTF-8 JSON object per line, at most 1 MiB, JSON-RPC 2.0.
- **Handshake:** `hello` is the first request on every connection. It carries the bridge
  `protocolVersion` (independent of the MCP protocol version the helper negotiates with its
  client) and names the helper and the agent client for the App's call log. Owltype also resolves
  the verified helper's parent process basename via `sysctl` (`KERN_PROC_PID`) + `proc_pidpath`
  for call-log provenance.
- **Methods:** `owltype_status`, `templates_list`, `template_get`, `template_render`,
  `deliver_text`, `owltype_snapshot`, `owltype_query`, and `owltype_act`, named as the MCP tools
  and derived directly from `bridge.schema.json`. Template methods see only templates the user
  exposed to agents; an unexposed template answers `template_not_found`, the same as a missing one.
- **`owltype_snapshot` & `owltype_query`:** read-only redacted views over Owltype status, keyboard
  preferences, exposed templates summary/search, pinned words, provider hosts (never Keychain
  secrets), TIS diagnostics (no home directory paths), call log, and frontmost host capability
  decisions (zero user text).
- **`owltype_act`:** reversible configuration and mode actions (`set_input_mode`,
  `set_keyboard_option`, `set_app_english`, `pin_word`, `unpin_word`, `redeploy_engine`) gated by
  `OwlAgentAllowConfigWrite` (default off; refused with `capability_disabled` / `-32006` before any
  mutation). Parameters are validated against `owl-app-core`'s keyboard catalog whitelist and
  executed through existing single-writers. Zero destructive actions are exposed.
- **`deliver_text`:** the App shows a native preview and writes only after the user confirms. The
  answer is one of four statuses:

  | status | when |
  | --- | --- |
  | `delivered` | written once; `verified: false` when the host accepted it but its field could not be read back (Chrome) |
  | `cancelled` | the user dismissed the preview |
  | `target_changed` | the bound target is gone: `focus_changed`, `target_quit`, `secure_input`, `no_target` or `unverifiable_target` |
  | `expired` | no confirmation within `timeoutMs` |

  The request binds to the focused field of the frontmost application. When that application is
  the agent's own terminal (an ancestor of the helper process), the preview asks the user to switch
  and binds to the next application that comes forward with an input session. Once bound, that
  application losing the front or quitting ends the request as `target_changed`.

  `requestId` is the caller's idempotency key. A repeated `requestId`, also on a new connection,
  returns the stored outcome with `replayed: true` and never writes again. Return is never pressed.

`bridge.schema.json` documents every message. The Rust `owl-agent-contract` crate (shared by
`owl-agent-mcp` and `owl-app-core`) and Swift
`OwlAgentBridgeProtocol` are the enforcement: both reject unknown fields, so no field carrying
input text or secrets can be added on one side only. `samples/` holds one file per message, named
`<method>.request[.variant].json`, `<method>.response[.variant].json` or `error.<code>.json`;
`samples/invalid/` holds messages both sides must reject. Tests on both sides read these files:

```bash
cargo test --manifest-path rust/Cargo.toml -p owl-agent-contract -p owl-agent-mcp
python3 scripts/verify.py swift --test OwlAgentBridgeContractTests
```

Change the schema, the samples and both type sets together, and bump `contractVersion` (and
`protocolVersion` when an existing message changes meaning).
