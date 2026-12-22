# contracts

## Overview
This directory serves as the container for shared contract definitions under `rust/shared`. Its `agent-bridge` subdirectory defines the Owl Agent Bridge JSON-RPC 2.0 wire contract (`contractVersion: 2`, `protocolVersion: 1`, `bridge.schema.json`, and valid/invalid samples), and its `punctuation` subdirectory defines the shared version-5 Chinese punctuation mapping contract in JSON along with its generated constexpr C++ header and lookup helpers.

## Subdirectories & Boundaries
- `agent-bridge`: [`./agent-bridge/README.md`](./agent-bridge/README.md) - Defines the Owl Agent Bridge JSON-RPC 2.0 contract (`contractVersion: 2`, `protocolVersion: 1`, `bridge.schema.json`) and shared request/response sample fixtures.
- `punctuation`: [`./punctuation/README.md`](./punctuation/README.md) - Defines the shared version-5 Chinese punctuation mapping contract in JSON and its generated constexpr C++ header with lookup helpers.
