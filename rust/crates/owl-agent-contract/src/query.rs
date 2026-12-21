use crate::common::{deserialize_some, InputSchema, PinnedWord};
use crate::templates::TemplateSummary;
use serde::{Deserialize, Serialize};

/// Bounds for `owltype_query`.
pub const DEFAULT_QUERY_LIMIT: u32 = 20;
pub const QUERY_LIMIT_RANGE: std::ops::RangeInclusive<u32> = 1..=50;
pub const MAX_QUERY_CHARS: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryDomain {
    Templates,
    Pins,
    KeyboardCatalog,
    CallLog,
    TisDiagnostics,
    HostCapability,
}

impl QueryDomain {
    pub const ALL: [QueryDomain; 6] = [
        QueryDomain::Templates,
        QueryDomain::Pins,
        QueryDomain::KeyboardCatalog,
        QueryDomain::CallLog,
        QueryDomain::TisDiagnostics,
        QueryDomain::HostCapability,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryParams {
    pub domain: QueryDomain,
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub limit: Option<u32>,
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub query: Option<String>,
}

impl QueryParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.limit.is_some_and(|n| !QUERY_LIMIT_RANGE.contains(&n)) {
            return Err("limit");
        }
        if self
            .query
            .as_ref()
            .is_some_and(|q| q.chars().count() > MAX_QUERY_CHARS)
        {
            return Err("query");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardOptionValueType {
    Boolean,
    Integer,
    Enum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardOptionCategory {
    Selection,
    Switch,
    Fuzzy,
    Experimental,
    Habit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct KeyboardOptionSpec {
    pub key: String,
    pub value_type: KeyboardOptionValueType,
    pub category: KeyboardOptionCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CallLogEntry {
    pub at: String,
    pub client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_process: Option<String>,
    pub method: String,
    pub outcome: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TisLayer {
    Register,
    Enumerate,
    Enable,
    Select,
    MenuVisible,
    ClientAttach,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TisLayerResult {
    pub layer: TisLayer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "domain", rename_all = "snake_case", deny_unknown_fields)]
pub enum QueryResult {
    #[serde(rename_all = "camelCase")]
    Templates {
        total_count: u32,
        truncated: bool,
        templates: Vec<TemplateSummary>,
    },
    #[serde(rename_all = "camelCase")]
    Pins {
        total_count: u32,
        truncated: bool,
        revision: u64,
        pins: Vec<PinnedWord>,
    },
    #[serde(rename_all = "camelCase")]
    KeyboardCatalog {
        total_count: u32,
        truncated: bool,
        options: Vec<KeyboardOptionSpec>,
        schemas: Vec<InputSchema>,
    },
    #[serde(rename_all = "camelCase")]
    CallLog {
        total_count: u32,
        truncated: bool,
        entries: Vec<CallLogEntry>,
    },
    #[serde(rename_all = "camelCase")]
    TisDiagnostics {
        tis_status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_input_source_id: Option<String>,
        is_owltype_selected: bool,
        installed: bool,
        bundle_id_matches: bool,
        data_root_exists: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        first_failing_layer: Option<TisLayer>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user_message: Option<String>,
        actionable: String,
        layers: Vec<TisLayerResult>,
    },
    #[serde(rename_all = "camelCase")]
    HostCapability {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
        is_secure_input: bool,
        allows_selected_range: bool,
        allows_surrounding_text: bool,
        allows_replacement_range: bool,
        selected_range_reason: String,
        surrounding_text_reason: String,
        replacement_range_reason: String,
    },
}

impl KeyboardOptionCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Selection => "selection",
            Self::Switch => "switch",
            Self::Fuzzy => "fuzzy",
            Self::Experimental => "experimental",
            Self::Habit => "habit",
        }
    }
}
