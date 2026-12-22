# owl-agent-mcp

## Overview
The `rust/crates/owl-agent-mcp` crate houses Owltype's `owl-agent-mcp` implementation in `src`. It serves as both a stateless stdio MCP server and a multicall `--json` CLI client. Its goal is to forward validated tool calls to Owltype.app over a verified user-private Unix socket.

## Subdirectories & Boundaries
- `src`: [`./src/README.md`](./src/README.md) - `owl-agent-mcp` provides Owltype's stateless stdio MCP server and multicall `--json` CLI client that forward validated tool calls over a verified user-private Unix socket to Owltype.app.
