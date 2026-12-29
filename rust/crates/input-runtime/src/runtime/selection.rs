//! Record picks, stage partial phrases and assemble commit transitions.

use super::{
    empty_result, local_mode_counts_as_typing, scheme_type, script_conversion, Action,
    CandidateEdge, Command, EngineResult, InputEngine, KeyGrid, OutputContext, PhraseSelection,
    Runtime, RuntimeError, SelectionFact, SelectionHow, SelectionOutcome, SelectionRetraction,
    Transition,
};

impl<E: InputEngine> Runtime<E> {
    /// 将尚未完成的词段暂存在组字区，等整段完成后再上屏。
    ///
    /// 宿主保证在编辑文字前绘制 [`View::phrase_prefix`]；由宿主决定的原因见该字段。
    /// 重复设置同一状态保留组词与撤回历史；关闭时返回暂存文字，避免丢掉已选词段。
    pub fn set_phrase_preedit(&mut self, enabled: bool) -> Option<String> {
        if self.phrase_preedit == enabled {
            return None;
        }
        self.phrase_preedit = enabled;
        if enabled || self.phrase_prefix.is_empty() {
            self.phrase_selections.clear();
            return None;
        }
        self.phrase_selections.clear();
        self.bump_composition_epoch();
        Some(std::mem::take(&mut self.phrase_prefix))
    }

    /// 记下 `seat` 上的选择（见 [`Self::selection_fact`]）和它的文本；对不上时两者都清空。
    pub(super) fn record_selection(
        &mut self,
        how: SelectionHow,
        seat: usize,
        result: &EngineResult,
        edge: Option<CandidateEdge>,
    ) {
        self.facts.selection = self.selection_fact(how, seat, result, edge);
        self.selected_text.clear();
        self.selected_multilingual = None;
        if self.facts.selection.is_some() {
            if let Some(text) = self.cached.candidates.get(seat) {
                self.selected_text.push_str(text);
                self.capture_multilingual_selection(seat, edge);
            }
        }
    }

    /// 一次把候选交给引擎的调用是否真的选中了 `seat` 上的候选，用的是引擎调用之前（refresh 之前）的快照。
    ///
    /// 只有引擎的上屏带着这个候选时才算：常规路径要求上屏以候选文本开头（结束组字、顶字后面还会接上别的），以词定字要求上屏与引擎判定的首个或末个汉字匹配。整句改字里、以及注音打开的列表里，点选、数字或空格选中一段只把这段钉住、不上屏，记为钉住；韩文汉字列表也是打开的列表，但它的选择会上屏，走上面的分支。对不上的一律不记，宁可漏报，也不把别的文本说成用户选中的候选。
    fn selection_fact(
        &self,
        how: SelectionHow,
        seat: usize,
        result: &EngineResult,
        edge: Option<CandidateEdge>,
    ) -> Option<SelectionFact> {
        let text = self.cached.candidates.get(seat)?;
        let outcome = if result.has_commit {
            let matches = if self.cached.caret_edit_suffix {
                // 光标后编辑：上屏是「光标前固定的那段 + 光标后那一行」（固定的那段已经暂存过时只有这一行），所以按结尾对。
                let tail = if how == SelectionHow::Edge {
                    edge.map_or("", |edge| edge.character(text))
                } else {
                    text.as_str()
                };
                !tail.is_empty() && result.commit.ends_with(tail)
            } else if how == SelectionHow::Edge {
                edge.is_some_and(|edge| {
                    let character = edge.character(text);
                    !character.is_empty() && result.commit.starts_with(character)
                })
            } else {
                !text.is_empty() && result.commit.starts_with(text.as_str())
            };
            if !matches {
                return None;
            }
            SelectionOutcome::Committed
        } else if result.handled
            && (!self.cached.conversion.is_empty() || self.cached.candidate_list_open)
            && matches!(
                how,
                SelectionHow::Select
                    | SelectionHow::AnyCandidate
                    | SelectionHow::Digit
                    | SelectionHow::Highlighted
                    | SelectionHow::SpaceOverList
            )
        {
            SelectionOutcome::Pinned
        } else {
            return None;
        };
        Some(SelectionFact {
            seat: u32::try_from(seat).unwrap_or(u32::MAX),
            source: self
                .cached
                .candidate_sources
                .get(seat)
                .copied()
                .unwrap_or_default(),
            visible_position: self.visible_position(seat),
            how,
            outcome,
        })
    }

    /// 用户看到的 1 基编号：跳过宿主不画的占位席位（云候选的「☁」和已退役的 AI 占位），席位本身是占位时不记。
    fn visible_position(&self, seat: usize) -> Option<u32> {
        let placeholder = |source: &u8| {
            msime_engine::CandidateSource::from_u8(*source)
                .is_some_and(msime_engine::CandidateSource::is_placeholder_seat)
        };
        if placeholder(self.cached.candidate_sources.get(seat).unwrap_or(&0)) {
            return None;
        }
        let before = self
            .cached
            .candidate_sources
            .iter()
            .take(seat)
            .filter(|source| !placeholder(source))
            .count();
        Some(u32::try_from(before.saturating_add(1)).unwrap_or(u32::MAX))
    }

    /// Keep the tail of what was committed, cut on a character boundary, and hand it to the Engine.
    ///
    /// Bounded at 1024 bytes because `query_candidates` refuses anything longer outright - an over-long context would silently disable the whole query rather than being trimmed for us.
    pub(crate) fn remember_commit(&mut self, text: &str) {
        if !self.focused {
            self.ai_context.clear();
        } else {
            self.ai_context.push_str(text);
            if self.ai_context.len() > 1024 {
                let mut cut = self.ai_context.len() - 1024;
                while cut < self.ai_context.len() && !self.ai_context.is_char_boundary(cut) {
                    cut += 1;
                }
                self.ai_context.drain(..cut);
            }
        }
        self.engine.set_rescoring_context(&self.ai_context);
        // 下一次按键要按新的上文排序；后端趁用户还没按下一个键先编码好，见 `CandidateScorer::context_changed`。
        if !self.ai_context.is_empty() {
            if let Some(reranker) = self.reranker.as_mut() {
                reranker.context_changed(&self.ai_context);
            }
        }
    }

    /// 回退暂存词段：普通退格在拼写末尾剩零或一个字符时恢复最近一次选词；
    /// `backspace_reverts_selection` 关闭时直接交给引擎删除拼写，删空后由现有收尾逻辑上屏已选文字。
    /// 分段退格在光标前没有拼写时丢掉最近词段，不恢复读音，不受此开关影响。
    /// 只有启用 `phrase_preedit`、宿主能显示暂存词段时才处理；其他动作照常交给引擎。
    pub(super) fn retreat_phrase_selection(
        &mut self,
        action: &Action,
    ) -> Result<Option<Transition>, RuntimeError> {
        if !self.phrase_preedit || self.phrase_selections.is_empty() {
            return Ok(None);
        }
        let reading = self.cached.editing_text.as_str();
        let caret = self.cached.caret_position;
        let restore = match action {
            Action::Command(Command::Backspace) => {
                if !self.backspace_reverts_selection
                    || reading.chars().count() > 1
                    || caret != reading.len()
                {
                    return Ok(None);
                }
                true
            }
            Action::SegmentBackspace => {
                if caret != 0 {
                    return Ok(None);
                }
                false
            }
            _ => return Ok(None),
        };
        let selection = self
            .phrase_selections
            .pop()
            .expect("the stack was checked above");
        self.phrase_prefix = selection.word_before;
        self.bump_composition_epoch();
        self.facts.retracted = Some(if restore {
            SelectionRetraction::Restore
        } else {
            SelectionRetraction::Drop
        });
        if !restore {
            // The segment is gone and its spelling with it. The reading is already empty, so the
            // Engine has nothing to say; the view still changes, because the held phrase is
            // shorter - or gone, which ends the composition with nothing committed.
            self.refresh()?;
            return Ok(Some(self.transition(empty_result(true))));
        }
        // Put the reading back. The reference hands its Engine the spelling directly
        // (`set_pinyin_sequence` then `recompute_candidates`); this Engine is only reachable
        // through the keys that built the composition, so the composition is thrown away and the
        // spelling typed again. The user sees the same thing either way: the pinyin that selection
        // consumed, with its candidates, and the caret at its end.
        self.engine.command(Command::Cancel)?;
        for byte in selection.reading.bytes() {
            // 字母归组键盘的组码只认 `grid_key`；分词键 `'` 和九键的数字本来就从 `character` 进。
            if matches!(
                selection.grid,
                Some(
                    KeyGrid::FourteenKey
                        | KeyGrid::EighteenKey
                        | KeyGrid::FourteenKeyShuangpin(_)
                        | KeyGrid::EighteenKeyShuangpin(_)
                )
            ) && byte != b'\''
            {
                self.engine.grid_key(byte)?;
            } else {
                self.engine.character(byte, byte.is_ascii_uppercase())?;
            }
        }
        self.refresh()?;
        Ok(Some(self.transition(empty_result(true))))
    }

    /// 暂存只消耗部分拼写的选词结果，等整段组字完成后一次上屏。
    /// 仍在组字时把刚选的词放进 `phrase_prefix`；有最终提交时把前缀接在它前面。
    /// 拼写删空而没有提交时，取消丢掉前缀；第一次 Esc 保留已选词时把词段留在组字里；
    /// 分段编辑在仍有可回退历史时保留前缀；其余动作上屏前缀，避免丢掉已选文字。
    /// 普通退格关闭回退时也走这条删空收尾路径。
    /// 只剩暂存词段时，提交或丢弃它都算处理了按键，防止回车、空格再穿透到应用。
    pub(super) fn hold_phrase_progress(
        &mut self,
        picked: bool,
        discard: bool,
        keep_empty: bool,
        keep_for_escape: bool,
        consumed: &str,
        result: &mut EngineResult,
    ) {
        // A Korean syllable that the next key finished is already final text, not a chosen piece of a phrase: it goes to the document even while the next syllable composes. So does anything a scheme that never holds phrase progress commits.
        if !self.phrase_preedit
            || scheme_type(self.cached.scheme).is_some_and(|scheme| !scheme.holds_phrase_progress())
        {
            return;
        }
        let composing = !self.cached.editing_text.is_empty();
        if picked && result.has_commit && composing {
            if !consumed.is_empty() {
                self.phrase_selections.push(PhraseSelection {
                    word_before: self.phrase_prefix.clone(),
                    reading: consumed.to_owned(),
                    grid: self.cached.key_grid.filter(|_| self.cached.grid_composing),
                });
            }
            self.phrase_prefix.push_str(&result.commit);
            result.has_commit = false;
            result.commit = String::new();
            // 暂存分支只说明词段变长了；只有这次确实选中了候选，选择的结果才是"暂存"。上屏被收走，尾巴也就无从谈起。
            self.facts.held_grew = true;
            self.facts.tail_chars = 0;
            if let Some(selection) = self.facts.selection.as_mut() {
                selection.outcome = SelectionOutcome::Held;
            }
            self.bump_composition_epoch();
            return;
        }
        if self.phrase_prefix.is_empty() || composing {
            return;
        }
        // 第一次 Esc 保留已选词：引擎的 Cancel 已经把没选的拼写清掉，词段留在组字里等下一次 Esc 或别的键。
        // 不要求有可回退历史：选择没有消耗拼写时 `phrase_selections` 可以为空，词段仍要留下。
        if keep_for_escape && !discard && !result.has_commit {
            result.handled = true;
            return;
        }
        if keep_empty && !discard && !result.has_commit && !self.phrase_selections.is_empty() {
            result.handled = true;
            return;
        }
        let held = std::mem::take(&mut self.phrase_prefix);
        self.phrase_selections.clear();
        self.bump_composition_epoch();
        self.facts.held_flushed = !discard;
        if result.has_commit {
            if !discard {
                result.commit = held + &result.commit;
            }
            return;
        }
        result.handled = true;
        if !discard {
            result.has_commit = true;
            result.commit = held;
        }
    }

    /// The context of a commit made in the applied state.
    pub(super) fn output_context(&self) -> OutputContext {
        OutputContext {
            scheme: self.cached.scheme,
            local_mode: self.cached.local_mode.clone(),
            script_conversion: script_conversion(self.cached.scheme, &self.cached.local_mode)
                && !self.commits_mixed_japanese()
                && !self.commits_multilingual(),
            // 插件给的行（`/` 指令行、插入普通候选的行）不是用户打的字，不计打字统计。
            typing_statistics: local_mode_counts_as_typing(&self.cached.local_mode)
                && !self.commits_plugin_row(),
            plugin_row: self.commits_plugin_row(),
        }
    }

    /// 这次上屏的是脚本插件给的行（`CandidateSource::Plugin`，`/` 指令里的行或插进普通候选的行）：它不进 AI 上文、不计打字统计，宿主也不把它转成全角。
    fn commits_plugin_row(&self) -> bool {
        const PLUGIN: u8 = msime_engine::CandidateSource::Plugin as u8;
        self.facts.selection.is_some_and(|selection| {
            selection.source == PLUGIN && selection.outcome == SelectionOutcome::Committed
        })
    }

    /// 高亮的是插件指令行（插进普通候选的行不算，见 [`Self::commit_inserted`]）。
    pub(super) fn highlights_plugin_row(&self) -> bool {
        const PLUGIN: u8 = msime_engine::CandidateSource::Plugin as u8;
        self.cached.candidate_sources.get(self.highlighted) == Some(&PLUGIN)
            && !self.is_inserted(self.highlighted)
    }

    /// 上屏插件插进普通候选的那一行：丢掉组字（不经过引擎选词，所以不进词库、不调词频），文本原样上屏。
    fn commit_inserted(&mut self, seat: usize) -> Result<EngineResult, RuntimeError> {
        let text = self
            .cached
            .candidates
            .get(seat)
            .cloned()
            .unwrap_or_default();
        let mut result = self.discard_composition()?;
        result.handled = true;
        result.has_commit = !text.is_empty();
        result.commit = text;
        Ok(result)
    }

    /// 选中 `seat` 上的候选：插入的行由 runtime 上屏，其余交给引擎。
    pub(super) fn select_seat(&mut self, seat: usize) -> Result<EngineResult, RuntimeError> {
        if self.is_inserted(seat) {
            return self.commit_inserted(seat);
        }
        self.engine.select(self.engine_index(seat))
    }

    /// 从 `seat` 上的候选结束组字：插入的行由 runtime 上屏，其余交给引擎。
    pub(super) fn finish_seat(&mut self, seat: usize) -> Result<EngineResult, RuntimeError> {
        if self.is_inserted(seat) {
            return self.commit_inserted(seat);
        }
        self.engine.finish(self.engine_index(seat))
    }

    /// 这次上屏的是日文混输行（`CandidateSource::MixedJapanese`），前面也没有暂存的中文词段：上屏的整段都是日文，不做简繁转换。前面暂存着中文词段时，暂存段和日文一起上屏，宿主只能整段转或整段不转，这时照旧转换，中文不被漏掉。
    fn commits_mixed_japanese(&self) -> bool {
        const MIXED_JAPANESE: u8 = 13;
        self.phrase_prefix.is_empty()
            && self.facts.selection.is_some_and(|selection| {
                selection.source == MIXED_JAPANESE
                    && selection.outcome == SelectionOutcome::Committed
            })
    }

    /// 只展开已确认上屏的快捷短语正文；暂存段和标点尾巴保持各自的来源边界。
    fn expand_quick_phrase_commit(&self, result: &mut EngineResult) -> Option<String> {
        if !result.has_commit
            || self.facts.raw
            || !self.facts.selection.is_some_and(|selection| {
                selection.source == msime_engine::CandidateSource::QuickPhrase as u8
                    && selection.outcome == SelectionOutcome::Committed
                    && selection.how != SelectionHow::Edge
            })
        {
            return None;
        }
        let (body, tail) = self.facts.split_commit(&result.commit);
        let prefix = body.strip_suffix(&self.selected_text)?;
        let expanded = msime_engine::expand_quick_phrase(&self.selected_text);
        if matches!(expanded.text, std::borrow::Cow::Borrowed(_)) {
            return None;
        }
        let suffix = expanded.cursor_byte.map(|index| {
            let mut suffix = expanded.text[index..].to_owned();
            suffix.push_str(tail);
            suffix
        });
        result.commit = format!("{prefix}{}{tail}", expanded.text);
        suffix
    }

    pub(super) fn transition(&mut self, mut result: EngineResult) -> Transition {
        self.convert_multilingual_commit(&mut result);
        let commit_cursor_suffix = self.expand_quick_phrase_commit(&mut result);
        // 每一次上屏都经过这里，所以 AI 上文只在这一处喂；插件给的行不是用户打的字，不进 AI 和重排的上文。
        if result.has_commit && !self.commits_plugin_row() {
            let before_cursor = commit_cursor_suffix
                .as_deref()
                .and_then(|suffix| result.commit.strip_suffix(suffix))
                .unwrap_or(&result.commit);
            self.remember_commit(before_cursor);
        }
        Transition {
            commit_context: result.has_commit.then(|| self.output_context()),
            handled: result.handled,
            commit: result.has_commit.then_some(result.commit),
            commit_cursor_suffix,
            diagnostic: (!result.diagnostic.is_empty()).then_some(result.diagnostic),
            view: self.view(),
        }
    }
}
