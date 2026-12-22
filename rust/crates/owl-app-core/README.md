# owl-app-core

## Overview
The `rust/crates/owl-app-core` directory houses the `owl-app-core` crate, whose `src` subdirectory implements pure-Rust business logic, deterministic state machines, rule engines, and host-effect orchestration. Its architectural goal is to encapsulate Owltype macOS application policy independently of the host environment. By isolating these policies and orchestration flows from Swift, AppKit, and IMK platform effects and I/O, it keeps core application behavior deterministic.

## Subdirectories & Boundaries
- `src`: [`./src/README.md`](./src/README.md) - Implements the pure-Rust business logic, deterministic state machines, rule engines, and host-effect orchestration for `owl-app-core`, isolating Owltype macOS application policy from Swift/AppKit/IMK platform effects and I/O.
