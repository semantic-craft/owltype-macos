use crate::common::{deserialize_some, InputMode, InputSchema, PinnedWord};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotSection {
    Status,
    Keyboard,
    TemplatesSummary,
    Pins,
    Providers,
    Diagnostics,
    Agent,
}

impl SnapshotSection {
    pub const ALL: [SnapshotSection; 7] = [
        SnapshotSection::Status,
        SnapshotSection::Keyboard,
        SnapshotSection::TemplatesSummary,
        SnapshotSection::Pins,
        SnapshotSection::Providers,
        SnapshotSection::Diagnostics,
        SnapshotSection::Agent,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotParams {
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub sections: Option<Vec<SnapshotSection>>,
}

impl SnapshotParams {
    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(sections) = &self.sections {
            let mut seen = BTreeSet::new();
            for section in sections {
                if !seen.insert(*section) {
                    return Err("sections");
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotStatus {
    pub app_version: String,
    pub app_build: String,
    pub resource_generation: String,
    pub input_schema: InputSchema,
    pub input_mode: InputMode,
    pub exposed_template_count: u32,
    pub is_secure_input_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotKeyboard {
    pub input_method: String,
    pub double_pinyin_scheme: String,
    pub wubi_scheme: String,
    pub page_size: u32,
    pub fuzzy_pinyin_enabled: bool,
    pub fuzzy_mask: u32,
    pub keyboard_rerank_enabled: bool,
    pub settled_rerank_enabled: bool,
    #[serde(rename = "appEnglishBundleIDs")]
    pub app_english_bundle_ids: Vec<String>,
    pub remember_app_mode: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotTemplatesSummary {
    pub exposed_count: u32,
    pub total_count: u32,
    pub pending_review_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotPins {
    pub count: u32,
    pub revision: u64,
    pub truncated: bool,
    pub items: Vec<PinnedWord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderProfileSummary {
    pub id: String,
    pub name: String,
    pub endpoint_host: String,
    pub model: String,
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotProviders {
    pub cloud_enabled: bool,
    pub voice_input_enabled: bool,
    pub selection_menu_enabled: bool,
    pub profiles: Vec<ProviderProfileSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotDiagnostics {
    pub tis_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_input_source_id: Option<String>,
    pub is_owltype_selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SnapshotAgent {
    pub access_enabled: bool,
    pub allow_config_write: bool,
    pub protocol_version: u32,
    pub contract_version: u32,
    pub call_log_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotResult {
    pub sections: Vec<SnapshotSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SnapshotStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<SnapshotKeyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub templates_summary: Option<SnapshotTemplatesSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<SnapshotPins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<SnapshotProviders>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<SnapshotDiagnostics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<SnapshotAgent>,
}
