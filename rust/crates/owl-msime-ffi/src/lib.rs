#![allow(unsafe_code)]

mod app_rpc;
mod input_ffi;
mod key_routing;
mod pinned_transform;
mod punctuation_menu;
mod rerank;
mod session_actions;
mod session_roots;
mod session_runtime;
mod sessions;
mod smart_punctuation;

#[cfg(test)]
mod ffi_tests;

pub use app_rpc::*;
pub use input_ffi::*;
pub use key_routing::OwlMsimeKeyEvent;
pub use session_runtime::{CandidateDto, OwlMsimeSession, SnapshotResponseDto};

impl OwlMsimeSession {
    pub(crate) fn apply_session_option(&mut self, name: &str, value: bool) -> Result<(), String> {
        use msime_input_runtime::CandidatePreference;
        match name {
            "quick_phrase_candidates" => {
                self.quick_phrase_candidates = value;
                self.apply_quick_phrase_preference_if_idle()?;
            }
            "ascii_punct" => {
                self.options.chinese_punctuation = !value;
                let _ = self.runtime.set_chinese_punctuation_enabled(!value);
            }
            "emoji" | "emoji_suggestion" => {
                self.runtime
                    .set_mixed_emoji_candidates(value)
                    .map_err(|error| error.to_string())?;
                self.options.mixed_emoji = value;
            }
            "traditional" => {
                if let Ok(mut guard) = self.pinned_state.lock() {
                    guard.traditional = value;
                }
            }
            "vertical" => {
                self.runtime
                    .apply_candidate_preference(CandidatePreference::Vertical(value));
            }
            "linear" => {
                self.runtime
                    .apply_candidate_preference(CandidatePreference::Vertical(!value));
            }
            "wubi_auto_commit_unique" => {
                self.runtime
                    .apply_candidate_preference(CandidatePreference::WubiAutoCommitUnique(value));
            }
            "wubi_fifth_code_top_commit" => {
                self.runtime
                    .apply_candidate_preference(CandidatePreference::WubiFifthCodeTopCommit(value));
            }
            "wubi_code_hint" => self.wubi_code_hint = value,
            "wubi_auto_clear" => self.wubi_auto_clear = value,
            "wubi_z_reverse_lookup" => {
                self.wubi_z_reverse_lookup = value;
                let _ = self.runtime.set_wubi_z_pinyin_lookup(value);
            }
            "wubi_english_channel" => self.wubi_english_channel = value,
            _ => {}
        }
        Ok(())
    }
}
