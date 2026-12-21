pub mod app_input_memory;
pub mod commit_transform;
pub mod dollar_fragment;
pub mod emoji;
pub mod forced_finalize;
pub mod hotkey;
pub mod input_source_diag;
pub mod logout_prompt;
pub mod onboarding_practice;
pub mod user_action;

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(
    tag = "rule",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum PureRule {
    CommitTransformApply {
        text: String,
        cjk_english_spacing: bool,
        cjk_number_spacing: bool,
        previous: Option<String>,
    },
    ForcedFinalizeCommitText {
        preview: Option<String>,
        input: String,
    },
    UserActionClassify {
        event: user_action::RawKeyEvent,
    },
    AppInputMemoryInitialMode {
        app: String,
        fallback: bool,
        enabled: bool,
        modes: HashMap<String, bool>,
    },
    AppInputMemoryShouldRemember {
        app: String,
        ascii: bool,
        enabled: bool,
        modes: HashMap<String, bool>,
    },
    OnboardingPracticeIsComplete {
        text: String,
        target: String,
        has_owl_commit: bool,
        has_other_source: bool,
        has_marked_text: bool,
    },
    OnboardingPracticeHint {
        has_other_source: bool,
    },
    EmojiCategoryItems {
        category: String,
    },
    EmojiSearch {
        query: String,
    },
    EmojiPushRecent {
        list: Vec<String>,
        char: String,
        cap: usize,
    },
    HotkeyValidate {
        key_code: u32,
        modifiers: u32,
    },
    HotkeyEncode {
        key_code: u32,
        modifiers: u32,
    },
    HotkeyDecode {
        raw: String,
        legacy_presets: HashMap<String, (u32, u32)>,
    },
    HotkeyMatches {
        combo_key_code: u32,
        combo_modifiers: u32,
        key_code: u16,
        flags: u64,
    },
    InputSourceDiagClassify {
        sources: Vec<input_source_diag::TisSourceState>,
        current_source_id: Option<String>,
        expected_ids: Vec<String>,
        primary_id: String,
    },
    InputSourceDiagClassifyClaims {
        bundle_id: String,
        claims: Vec<input_source_diag::LsBundleClaim>,
    },
    LogoutPromptShouldSuggest {
        failed_version: Option<String>,
        current: String,
    },
    LogoutPromptRecheckDecision {
        unmet: Option<Vec<String>>,
        error: Option<String>,
    },
    LogoutPromptSafeVerdict {
        snapshot_id: Option<u64>,
        idle_seconds: Option<f64>,
        is_login_window: bool,
        blocked_ticks: usize,
        stale_composition_ticks: usize,
        idle_threshold: f64,
    },
    LogoutPromptActivationVerdict {
        is_active: bool,
        awaiting_ticks: usize,
        activation_confirm_ticks: usize,
    },
    LogoutPromptClassify {
        error_number: Option<i32>,
    },
}

impl PureRule {
    pub fn dispatch(self) -> Result<Value, String> {
        Ok(match self {
            Self::CommitTransformApply {
                text,
                cjk_english_spacing,
                cjk_number_spacing,
                previous,
            } => json!(commit_transform::apply_commit_transform(
                &text,
                cjk_english_spacing,
                cjk_number_spacing,
                previous.and_then(|s| s.chars().next())
            )),
            Self::ForcedFinalizeCommitText { preview, input } => {
                json!(forced_finalize::commit_text(preview.as_deref(), &input))
            }
            Self::UserActionClassify { event } => json!(user_action::classify_user_action(&event)),
            Self::AppInputMemoryInitialMode {
                app,
                fallback,
                enabled,
                modes,
            } => json!(app_input_memory::initial_mode(
                &app, fallback, enabled, &modes
            )),
            Self::AppInputMemoryShouldRemember {
                app,
                ascii,
                enabled,
                modes,
            } => json!(app_input_memory::should_remember(
                &app,
                ascii,
                enabled,
                modes.get(&app).copied()
            )),
            Self::OnboardingPracticeIsComplete {
                text,
                target,
                has_owl_commit,
                has_other_source,
                has_marked_text,
            } => json!(onboarding_practice::is_complete(
                &text,
                &target,
                has_owl_commit,
                has_other_source,
                has_marked_text
            )),
            Self::OnboardingPracticeHint { has_other_source } => {
                json!(onboarding_practice::hint(has_other_source))
            }
            Self::EmojiCategoryItems { category } => json!(emoji::emoji_catalog(&category)),
            Self::EmojiSearch { query } => json!(emoji::emoji_search(&query)),
            Self::EmojiPushRecent { list, char, cap } => {
                json!(emoji::recents_push(&list, &char, cap))
            }
            Self::HotkeyValidate {
                key_code,
                modifiers,
            } => json!(hotkey::validate_hotkey(key_code, modifiers).is_some()),
            Self::HotkeyEncode {
                key_code,
                modifiers,
            } => {
                let key = hotkey::validate_hotkey(key_code, modifiers).ok_or("invalid_hotkey")?;
                json!(hotkey::encode_hotkey(&key))
            }
            Self::HotkeyDecode {
                raw,
                legacy_presets,
            } => json!(hotkey::decode_hotkey(&raw, &legacy_presets)),
            Self::HotkeyMatches {
                combo_key_code,
                combo_modifiers,
                key_code,
                flags,
            } => json!(hotkey::hotkey_matches(
                (combo_key_code, combo_modifiers),
                key_code,
                flags
            )),
            Self::InputSourceDiagClassify {
                sources,
                current_source_id,
                expected_ids,
                primary_id,
            } => json!(input_source_diag::classify_tis_diagnosis(
                &sources,
                current_source_id.as_deref(),
                &expected_ids,
                &primary_id
            )),
            Self::InputSourceDiagClassifyClaims { bundle_id, claims } => {
                json!(input_source_diag::classify_ls_claims(&bundle_id, &claims))
            }
            Self::LogoutPromptShouldSuggest {
                failed_version,
                current,
            } => json!(logout_prompt::should_suggest(
                failed_version.as_deref(),
                &current
            )),
            Self::LogoutPromptRecheckDecision { unmet, error } => json!(
                logout_prompt::recheck_decision(unmet.as_deref(), error.as_deref())
            ),
            Self::LogoutPromptSafeVerdict {
                snapshot_id,
                idle_seconds,
                is_login_window,
                blocked_ticks,
                stale_composition_ticks,
                idle_threshold,
            } => logout_prompt::safe_verdict(
                snapshot_id,
                idle_seconds,
                is_login_window,
                blocked_ticks,
                stale_composition_ticks,
                idle_threshold,
            ),
            Self::LogoutPromptActivationVerdict {
                is_active,
                awaiting_ticks,
                activation_confirm_ticks,
            } => logout_prompt::activation_verdict(
                is_active,
                awaiting_ticks,
                activation_confirm_ticks,
            ),
            Self::LogoutPromptClassify { error_number } => {
                json!(logout_prompt::classify_logout_error(error_number))
            }
        })
    }
}
