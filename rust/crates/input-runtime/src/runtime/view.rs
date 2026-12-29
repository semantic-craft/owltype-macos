//! Project the cached snapshot into host views and candidate ranges.

use super::{
    scheme_type, script_conversion, Candidate, CandidateId, CandidateRange, CandidateSnapshot,
    InputEngine, KeyGrid, Runtime, SchemeType, View,
};

/// `View::key_grid` 的取值。
fn key_grid_name(grid: Option<KeyGrid>) -> &'static str {
    match grid {
        None => "none",
        Some(KeyGrid::NineKey) => "nine_key",
        Some(KeyGrid::EighteenKey) => "eighteen_key",
        Some(KeyGrid::FourteenKey | KeyGrid::FourteenKeyShuangpin(_)) => "fourteen_key",
        Some(KeyGrid::NineKeyShuangpin(_)) => "nine_key_shuangpin",
        Some(KeyGrid::EighteenKeyShuangpin(_)) => "eighteen_key",
    }
}

impl<E: InputEngine> Runtime<E> {
    pub fn view(&self) -> View {
        let page = self.highlighted / self.page_size;
        let start = page * self.page_size;
        // 只认可见前缀：被插件隐藏的行在列表末尾，不进视图也不进分页。
        let visible = self.visible_len();
        let page_len = visible.saturating_sub(start).min(self.page_size);
        // 「仅当前高亮」时译文只跟着高亮走：高亮行一直留出译文那一行（回答还没到时也留），竖排窗口移动高亮时才不会一会儿矮一行、一会儿高一行。
        let reserve_translation = self.translation_scope_highlighted
            && page_len > 0
            && !self.cached.prediction
            && self.page_requests_translations();
        let mut candidates = Vec::with_capacity(page_len);
        candidates.extend(
            self.cached
                .candidates
                .iter()
                .enumerate()
                .skip(start)
                .take(page_len)
                .map(|(index, text)| self.candidate_row(index, text, reserve_translation)),
        );
        View {
            requires_candidate_selection: self.engine.requires_candidate_selection(),
            prediction: self.cached.prediction,
            scheme: self.cached.scheme,
            chinese_text: scheme_type(self.cached.scheme).is_some_and(SchemeType::is_chinese),
            script_conversion: script_conversion(self.cached.scheme, &self.cached.local_mode),
            nine_key: self.cached.nine_key,
            key_grid: key_grid_name(self.cached.key_grid),
            grid_composing: self.cached.grid_composing,
            nine_key_spellings: self.cached.nine_key_spellings.clone(),
            nine_key_reading: self.cached.nine_key_reading.clone(),
            nine_key_single_character: self.cached.nine_key_single_character,
            nine_key_strokes: self.cached.nine_key_strokes.clone(),
            grid_helpcode_available: self.cached.grid_helpcode_available,
            grid_helpcode_display: self.cached.grid_helpcode_display.clone(),
            touch_keyboard_layout: self.touch_keyboard_layout,
            character_width: self.character_width,
            punctuation_marks: self.punctuation_marks,
            microsoft_shuangpin: self.cached.microsoft_shuangpin,
            shuangpin_profile: self.cached.shuangpin_profile.clone(),
            answered_by_pinyin_fallback: self.cached.answered_by_pinyin_fallback,
            local_mode: self.cached.local_mode.clone(),
            // 暂存词段后不开放新模式；Tab 仅在剩余拼写能接收末尾辅助码时由引擎公布。
            spelling_symbols: if self.phrase_prefix.is_empty() || self.cached.local_mode != "none" {
                self.cached.spelling_symbols.clone()
            } else if self.cached.spelling_symbols.contains('\t') {
                "\t".to_owned()
            } else {
                String::new()
            },
            dedicated_english: self.cached.dedicated_english,
            session: self.session,
            generation: self.generation,
            focused: self.focused,
            preedit: self.cached.preedit.clone(),
            phrase_prefix: self.phrase_prefix.clone(),
            reading: self.cached.reading.clone(),
            display_reading: self.cached.display_reading.clone(),
            editing_text: self.cached.editing_text.clone(),
            caret_position: self.cached.caret_position,
            helpcode_trigger: self.cached.helpcode_trigger,
            preedit_caret: self.cached.preedit_caret,
            conversion: self.cached.conversion.clone(),
            conversion_focus_start: self.cached.conversion_focus_start,
            conversion_focus_end: self.cached.conversion_focus_end,
            caret_edit_suffix: self.cached.caret_edit_suffix,
            caret_edit_prefix: self.cached.caret_edit_prefix.clone(),
            page,
            page_size: self.page_size,
            page_count: visible.div_ceil(self.page_size),
            candidate_list_open: self.cached.candidate_list_open,
            candidates,
        }
    }

    /// Number of candidates on the currently published page, without building candidate rows.
    /// Hosts that only need the count for a punctuation decision can avoid materializing a full
    /// [`View`].
    pub fn candidate_page_len(&self) -> usize {
        let start = (self.highlighted / self.page_size) * self.page_size;
        self.visible_len().saturating_sub(start).min(self.page_size)
    }

    /// The Engine scheme ordinal of the applied state, without materializing a [`View`].
    pub fn scheme(&self) -> u8 {
        self.cached.scheme
    }

    /// 当前本地模式的名字（`View::local_mode`），不构造 [`View`]。生命周期核心在派发前读它，按键路径上不能为此克隆一份视图。
    pub fn local_mode(&self) -> &str {
        &self.cached.local_mode
    }

    /// Whether punctuation may use the Engine's Chinese route for this applied state.
    /// This mirrors the host-facing mode checks without materializing a [`View`].
    pub fn punctuation_host_context_available(&self, english_mode: bool) -> bool {
        !english_mode
            && !self.cached.dedicated_english
            && self.cached.local_mode == "none"
            && scheme_type(self.cached.scheme).is_some_and(SchemeType::host_smart_punctuation)
    }

    /// Copy the complete candidate generation for an explicitly opened panel.
    ///
    /// The engine holds candidates back behind the initial answer and only releases them when asked
    /// (`expand_initial_candidates`), which until now happened solely on the way into the last page.
    /// A host that pages reaches them; a host that opens the whole list instead -- which the touch
    /// keyboards do, having dropped paging -- never did, so the panel that promises everything was
    /// quietly showing the first tranche. Release them here too: this call is the request for all of
    /// them. A refusal is not fatal; the caller still gets whatever the generation already holds.
    pub fn all_candidates(&mut self) -> CandidateSnapshot {
        self.release_held_candidates();
        self.all_candidates_cached()
    }

    /// 座位 `start` 起最多 `count` 行候选，给每键都要重画的横向候选条用：只序列化这一批，不像 [`Self::all_candidates`] 那样整代复制。
    ///
    /// 引擎暂扣的尾部只在 `start` 已经走到放出来的末尾（宿主把已有的都建完了还要更多）时才放，和翻页宿主翻到最后一页时一样；放出来会重排座位并换一代，宿主看到 `generation` 变了就要按新的一代从头取。首字母打下去时因此不必把整张声母表查出来。
    pub fn candidate_range(&mut self, start: usize, count: usize) -> CandidateRange {
        if count > 0 && start >= self.visible_len() {
            self.release_held_candidates();
        }
        let total = self.visible_len();
        let end = start.saturating_add(count).min(total);
        let candidates = self
            .cached
            .candidates
            .iter()
            .enumerate()
            .take(end)
            .skip(start)
            .map(|(index, text)| self.candidate(index, text))
            .collect();
        CandidateRange {
            session: self.session,
            generation: self.generation,
            preedit: self.cached.preedit.clone(),
            reading: self.cached.reading.clone(),
            total,
            candidates,
        }
    }

    /// 让引擎放出暂扣的候选尾部；放出来了就换一代。
    fn release_held_candidates(&mut self) {
        // Candidate IDs are tied to the generation.  Once that identity space is
        // exhausted we cannot publish a reordered snapshot safely: advancing would
        // fail and retaining the old generation would let an ID from the previous
        // seat select a different candidate.  Keep the currently published view
        // stable; callers can still inspect the candidates already released.
        if self.generation == u64::MAX {
            return;
        }
        // The released tail reorders the list, so the page's IDs must not keep selecting by seat.
        if self.expand_cached_candidates().unwrap_or(false) {
            // 上面已经排除了 `generation == u64::MAX`，所以这里不会失败。推进必须写在断言外面：release 构建不执行 `debug_assert!` 里的表达式。
            let advanced = self.advance();
            debug_assert!(advanced.is_ok());
        }
    }

    /// The generation as it stands, without asking the engine for more.
    pub fn all_candidates_cached(&self) -> CandidateSnapshot {
        let visible = self.visible_len();
        let mut candidates = Vec::with_capacity(visible);
        candidates.extend(
            self.cached
                .candidates
                .iter()
                .take(visible)
                .enumerate()
                .map(|(index, text)| self.candidate(index, text)),
        );
        CandidateSnapshot {
            session: self.session,
            generation: self.generation,
            preedit: self.cached.preedit.clone(),
            reading: self.cached.reading.clone(),
            candidates,
        }
    }

    /// 视图里这一行的文字：光标后编辑的首选前面接上固定的那段（`EngineSnapshot::caret_edit_prefix`），其余照旧。runtime 在本模式里不重排，所以首位就是引擎的首行。
    fn displayed_candidate_text(&self, index: usize, text: &str) -> String {
        let text = self.multilingual_candidate(index, text);
        let text = if self.cached.candidate_sources.get(index)
            == Some(&(msime_engine::CandidateSource::QuickPhrase as u8))
        {
            msime_engine::expand_quick_phrase(&text).text.into_owned()
        } else {
            text
        };
        if index == 0 && !self.cached.caret_edit_prefix.is_empty() {
            let mut shown = self.cached.caret_edit_prefix.clone();
            shown.push_str(&text);
            return shown;
        }
        text
    }

    pub(super) fn candidate(&self, index: usize, text: &str) -> Candidate {
        self.candidate_row(index, text, false)
    }

    /// `reserve_translation` 为真时，高亮那一行标出 [`Candidate::translation_reserved`]，见 [`Self::view`]。
    fn candidate_row(&self, index: usize, text: &str, reserve_translation: bool) -> Candidate {
        let highlighted = index == self.highlighted;
        // 不合格来源不能继承同名普通候选的释义；分段也只来自实际显示的这一份字符串。
        // 「仅当前高亮」时候选词翻译只画在高亮行，其他行只画不受范围限制的离线释义。
        let translation = ((!self.translations.is_empty()
            || !self.highlight_translations.is_empty())
            && !msime_client_core::translation::source_gets_no_gloss(
                self.cached
                    .candidate_sources
                    .get(index)
                    .copied()
                    .unwrap_or_default(),
            ))
        .then(|| {
            highlighted
                .then(|| self.highlight_translations.get(text))
                .flatten()
                .or_else(|| self.translations.get(text))
                .cloned()
        })
        .flatten();
        let translation_runs = translation
            .as_deref()
            .map(msime_client_core::translation::translation_runs)
            .unwrap_or_default();
        Candidate {
            id: CandidateId {
                session: self.session,
                generation: self.generation,
                index,
            },
            text: self.displayed_candidate_text(index, text),
            code: self
                .cached
                .candidate_codes
                .get(index)
                .cloned()
                .unwrap_or_default(),
            annotation: self
                .cached
                .candidate_annotations
                .get(index)
                .cloned()
                .unwrap_or_default(),
            source: self
                .cached
                .candidate_sources
                .get(index)
                .copied()
                .unwrap_or_default(),
            corrected: self
                .cached
                .candidate_corrected
                .get(index)
                .copied()
                .unwrap_or(false),
            // 只标真正坐在第一位的那一行：插件或固定位置把它挪开以后，它只是一条普通的纠错行。
            confident_correction: index == 0
                && self
                    .cached
                    .candidate_confident_correction
                    .first()
                    .copied()
                    .unwrap_or(false),
            fixed_position: self
                .cached
                .candidate_positions
                .get(index)
                .copied()
                .unwrap_or_default(),
            highlighted,
            translation_reserved: reserve_translation && highlighted,
            translation,
            translation_runs,
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                all(target_os = "linux", not(target_env = "ohos"))
            ))]
            script_annotation: self.script_annotation(index),
        }
    }
}
