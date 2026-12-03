//! Provider rules and credential-backed profile transactions.
mod model;
pub(crate) mod search;
pub mod store;
pub(crate) mod wire;

use serde_json::Value;

pub fn rule(op: &str, args: Value) -> Value {
    match op {
        "curatedModels"
        | "routing"
        | "catalog"
        | "profileDefaults"
        | "secretName"
        | "formProvider"
        | "inferred"
        | "workspace"
        | "workspaceEndpoint"
        | "storedWorkspaceEndpoint"
        | "resolvedWorkspace" => model::rule(op, args),
        "searchPath" | "searchChannel" | "searchBody" | "searchParse" | "groundingPrompt"
        | "footer" => search::rule(op, &args),
        _ => wire::rule(op, args),
    }
}
