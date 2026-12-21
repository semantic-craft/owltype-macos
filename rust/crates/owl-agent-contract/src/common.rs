use serde::{Deserialize, Deserializer, Serialize};

pub(crate) fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputMode {
    Chinese,
    English,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSchema {
    pub id: String,
    pub name: String,
}

/// Redacted App state. It never carries composing, committed, clipboard or host text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Status {
    pub app_version: String,
    pub app_build: String,
    pub resource_generation: String,
    pub input_schema: InputSchema,
    pub input_mode: InputMode,
    pub exposed_template_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedWord {
    pub code: String,
    pub text: String,
    pub traditional: bool,
}
