//! Publish engine snapshots and maintain candidate generations.

use super::{EngineSnapshot, HashMap, HashSet, InputEngine, Runtime, RuntimeError};

impl<E: InputEngine> Runtime<E> {
    pub(crate) fn refresh_online_candidates(&mut self) -> Result<(), RuntimeError> {
        // 在线结果不改变组字，只保留前后都存在的词条释义；代次校验照旧。
        let mut translations = std::mem::take(&mut self.translations);
        let mut highlight_translations = std::mem::take(&mut self.highlight_translations);
        retain_candidate_translations(&mut translations, &self.cached.candidates);
        retain_candidate_translations(&mut highlight_translations, &self.cached.candidates);
        self.refresh()?;
        retain_candidate_translations(&mut translations, &self.cached.candidates);
        retain_candidate_translations(&mut highlight_translations, &self.cached.candidates);
        self.translations = translations;
        self.highlight_translations = highlight_translations;
        Ok(())
    }

    pub(crate) fn refresh(&mut self) -> Result<(), RuntimeError> {
        // 派发类调用里先问插件指令，行在取快照之前写进引擎：同一次派发，代次不变。
        self.run_command_provider();
        self.snapshot_valid = false;
        let had_translations =
            !self.translations.is_empty() || !self.highlight_translations.is_empty();
        self.translations.clear();
        self.highlight_translations.clear();
        self.engine_order.clear();
        let previous_highlight = self.highlighted;
        self.highlighted = 0;
        self.order_prediction();
        // Drop cached candidate identities even if fetching the replacement fails.
        let snapshot = match self.engine.snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.forget_inserted_rows();
                self.cached = EngineSnapshot {
                    prediction: false,
                    scheme: 255,
                    nine_key: false,
                    key_grid: None,
                    nine_key_spellings: Vec::new(),
                    nine_key_reading: String::new(),
                    nine_key_single_character: false,
                    nine_key_strokes: String::new(),
                    grid_helpcode_available: false,
                    grid_helpcode_display: String::new(),
                    grid_helpcode_constrained: false,
                    grid_composing: false,
                    candidate_annotations: Vec::new(),
                    candidate_codes: Vec::new(),
                    candidate_sources: Vec::new(),
                    multilingual_conversion: None,
                    candidate_positions: Vec::new(),
                    candidate_corrected: Vec::new(),
                    candidate_answers_key: Vec::new(),
                    candidate_static_evidence: Vec::new(),
                    candidate_contest: Vec::new(),
                    candidate_touch_supported: Vec::new(),
                    candidate_confident_correction: Vec::new(),
                    candidate_list_open: false,
                    microsoft_shuangpin: false,
                    shuangpin_profile: String::new(),
                    answered_by_pinyin_fallback: true,
                    wubi_unique_four_code: false,
                    local_mode: "unknown".into(),
                    spelling_symbols: String::new(),
                    dedicated_english: false,
                    preedit: String::new(),
                    reading: String::new(),
                    display_reading: String::new(),
                    editing_text: String::new(),
                    caret_position: 0,
                    helpcode_trigger: None,
                    preedit_caret: 0,
                    segment_raw_boundaries: vec![],
                    candidates: Vec::new(),
                    conversion: String::new(),
                    conversion_focus_start: 0,
                    conversion_focus_end: 0,
                    caret_edit_suffix: false,
                    caret_edit_prefix: String::new(),
                };
                // 失败占位快照已经没有候选，旧插件操作不能在下一次旁路刷新时复活。
                self.transform_candidates();
                // 占位快照替换了整个视图，两边都按变了算。
                self.bump_composition_epoch();
                self.bump_candidates_epoch();
                return Err(error);
            }
        };
        let previous = std::mem::replace(&mut self.cached, snapshot);
        self.forget_inserted_rows();
        self.order_presentation();
        // 派发类调用里的 refresh 重新运行插件，其余只重放；隐藏的行数和插件注释的变化也算候选视图的变化。
        let plugin_marks_changed = self.transform_candidates();
        self.snapshot_valid = true;
        let composition_held = self.cached.editing_text == previous.editing_text
            && self.cached.scheme == previous.scheme
            && self.cached.local_mode == previous.local_mode
            && self.cached.reading == previous.reading
            && self.cached.dedicated_english == previous.dedicated_english
            && self.cached.conversion == previous.conversion
            && self.cached.conversion_focus_start == previous.conversion_focus_start;
        if composition_held {
            let candidates_held = self.cached.candidates == previous.candidates
                && self.cached.candidate_codes == previous.candidate_codes
                && self.cached.candidate_annotations == previous.candidate_annotations
                && self.cached.candidate_sources == previous.candidate_sources
                && self.cached.multilingual_conversion == previous.multilingual_conversion
                && self.cached.candidate_positions == previous.candidate_positions
                && self.cached.candidate_corrected == previous.candidate_corrected
                && self.cached.candidate_answers_key == previous.candidate_answers_key
                && self.cached.candidate_static_evidence == previous.candidate_static_evidence
                && self.cached.candidate_contest == previous.candidate_contest
                && self.cached.candidate_touch_supported == previous.candidate_touch_supported
                && self.cached.candidate_confident_correction
                    == previous.candidate_confident_correction;
            if candidates_held {
                self.highlighted = previous_highlight.min(self.visible_len().saturating_sub(1));
            } else if previous_highlight > 0 {
                if let Some(text) = previous.candidates.get(previous_highlight) {
                    let code = previous
                        .candidate_codes
                        .get(previous_highlight)
                        .map(String::as_str);
                    self.keep_highlight_on_same_candidate(previous_highlight, text, code);
                }
            }
        }
        let cached = &self.cached;
        if cached.preedit != previous.preedit
            || cached.editing_text != previous.editing_text
            || cached.caret_position != previous.caret_position
            || cached.helpcode_trigger != previous.helpcode_trigger
            || cached.reading != previous.reading
            || cached.display_reading != previous.display_reading
            || cached.conversion != previous.conversion
            || cached.conversion_focus_start != previous.conversion_focus_start
            || cached.conversion_focus_end != previous.conversion_focus_end
            || cached.caret_edit_suffix != previous.caret_edit_suffix
            || cached.caret_edit_prefix != previous.caret_edit_prefix
        {
            self.bump_composition_epoch();
        }
        let cached = &self.cached;
        if had_translations
            || plugin_marks_changed
            || self.highlighted != previous_highlight
            || cached.candidates != previous.candidates
            || cached.candidate_codes != previous.candidate_codes
            || cached.candidate_annotations != previous.candidate_annotations
            || cached.candidate_sources != previous.candidate_sources
            || cached.multilingual_conversion != previous.multilingual_conversion
            || cached.candidate_positions != previous.candidate_positions
            || cached.candidate_corrected != previous.candidate_corrected
            || cached.candidate_confident_correction != previous.candidate_confident_correction
            || cached.candidate_list_open != previous.candidate_list_open
            || cached.prediction != previous.prediction
        {
            self.bump_candidates_epoch();
        }
        Ok(())
    }
}

/// 稀疏释义不为全候选列表建集合；任一侧最多 8 条时，比较次数仍受小侧上限约束。
pub(super) fn retain_candidate_translations(
    translations: &mut HashMap<String, String>,
    candidates: &[String],
) {
    if translations.is_empty() {
        return;
    }
    if candidates.is_empty() {
        translations.clear();
    } else if translations.len() <= 8 || candidates.len() <= 8 {
        translations.retain(|text, _| candidates.contains(text));
    } else {
        let candidates: HashSet<&str> = candidates.iter().map(String::as_str).collect();
        translations.retain(|text, _| candidates.contains(text.as_str()));
    }
}
