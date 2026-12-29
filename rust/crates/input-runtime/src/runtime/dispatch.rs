//! Validate actions, resolve navigation and dispatch edits to the engine.

use super::punctuation::char_count;
use super::scoring::keeps_settled_deferred_scorer;
use super::shortcuts::candidate_digit_slot;
use super::{
    empty_result, scheme_type, Action, Command, DispatchFacts, EngineResult, EngineSnapshot,
    InputEngine, KeyGrid, Runtime, RuntimeError, SchemeType, SegmentCommand, SelectionHow,
    SelectionOutcome, Transition,
};

/// 先选掉首选、再把同一键交给引擎时，两步合成一个结果：选中的词在前，这一键若也上屏了什么就接在后面。这一键本身已经算处理过了。
fn join_after_pick(mut picked: EngineResult, next: EngineResult) -> EngineResult {
    if next.has_commit {
        picked.commit.push_str(&next.commit);
        picked.has_commit = true;
    }
    picked.handled = true;
    if picked.diagnostic.is_empty() {
        picked.diagnostic = next.diagnostic;
    }
    picked
}

/// 四码唯一自动上屏的五项输入。
pub(crate) struct WubiAutoCommitRequest {
    /// 用户开着「五码…四码唯一候选自动上屏」。
    pub auto_commit_enabled: bool,
    /// 这一键是字符键：退格、方向键和恢复组字都不该触发上屏。
    pub character_action: bool,
    /// 快照还没失效，`unique_four_code` 是这一代的答案。
    pub snapshot_valid: bool,
    /// 引擎答过的完整四码，且整个候选列表只有这一个词。
    pub unique_four_code: bool,
    /// 没有暂存的词段：造词时 raw 还是正在拼的前缀，提交它会提前结束这个词。
    pub phrase_prefix_empty: bool,
}

/// 第四键是否把唯一候选自动上屏。
///
/// 五项全是用户或引擎给出的事实，判定本身不再问任何状态，宿主重排、插件和平台适配都不参与。
pub(crate) fn wubi_auto_commit_on_fourth_key(request: &WubiAutoCommitRequest) -> bool {
    request.auto_commit_enabled
        && request.character_action
        && request.snapshot_valid
        && request.unique_four_code
        && request.phrase_prefix_empty
}

/// 顶字判定的五项输入，每一项都由调用方先问出来，函数本身只看布尔值。
pub(crate) struct WubiTopCommitRequest {
    /// 用户开着「第五码将首选上屏」。
    pub top_commit_enabled: bool,
    /// 五笔拼音混输开着。
    pub mixed_pinyin: bool,
    /// 当前组字是码表答过的完整四码（[`wubi_four_code_is_complete`]），且快照没有失效、没有暂存词段。
    pub four_code_is_complete: bool,
    /// 没有暂存的词段：造词时 raw 还是正在拼的前缀，提交它会提前结束这个词。
    pub phrase_prefix_empty: bool,
    /// 引擎说这个字母还能继续当前混输拼音的读音。
    pub pinyin_continues: bool,
}

/// 完整四码之后再敲一个字母时，是否先顶字上屏首选、再把这个字母留作下一组开头。
///
/// 关掉只在混输打开时生效：那时字母并进混输串，用户想继续打拼音。混输关掉时引擎会把码裁回四位，
/// 字母无处容纳，宿主已经按下的键不能丢，所以仍按顶字上屏——与来源 `ShouldCommitCompleteWubiCodeOnNextKey`
/// 的 `(top_commit_enabled || !mixed_pinyin_enabled)` 是同一个条件。`!pinyin_continues` 是水杉自己加的（#8619）：字母能继续混输拼音的读音时，无论开关如何都保留组字，否则 `guiyi` 这类首四码碰上五笔整码的拼音打不出来。
pub(crate) fn wubi_top_commit_on_next_key(request: &WubiTopCommitRequest) -> bool {
    (request.top_commit_enabled || !request.mixed_pinyin)
        && request.four_code_is_complete
        && request.phrase_prefix_empty
        && !request.pinyin_continues
}

/// 完整四码之后再敲一个字母、顶字开关关着时，这个字母是否并进混输串：混输开着、四码完整、没有暂存词段。读音能续写时引擎自己会放开长度，不必再问。
pub(crate) fn wubi_mixed_grows_on_next_key(request: &WubiTopCommitRequest) -> bool {
    !request.top_commit_enabled
        && request.mixed_pinyin
        && request.four_code_is_complete
        && request.phrase_prefix_empty
        && !request.pinyin_continues
}

/// 从引擎快照判断本码表是否答过完整四码：非英文或快捷模式、非拼音回退，光标在末尾且有候选。
/// 带 `z` 的猜码仍需用户确认，不能把它当成完整编码自动顶字。
pub(crate) fn wubi_four_code_is_complete(snapshot: &EngineSnapshot) -> bool {
    const WUBI_COMPLETE_CODE_LENGTH: usize = 4;
    scheme_type(snapshot.scheme) == Some(SchemeType::Wubi)
        && !snapshot.dedicated_english
        && snapshot.local_mode == "none"
        && !snapshot.nine_key
        && !snapshot.answered_by_pinyin_fallback
        && snapshot.editing_text.len() == WUBI_COMPLETE_CODE_LENGTH
        && !snapshot.editing_text.contains('z')
        && msime_client_core::is_ascii_alphabetic(&snapshot.editing_text)
        && snapshot.caret_position == WUBI_COMPLETE_CODE_LENGTH
        && !snapshot.candidates.is_empty()
}

impl<E: InputEngine> Runtime<E> {
    pub fn dispatch(&mut self, action: Action) -> Result<Transition, RuntimeError> {
        // 桌面上只有派发类调用运行脚本插件的候选变换，旁路调用只重放，见 `transform` 模块。
        #[cfg(any(
            target_os = "macos",
            target_os = "windows",
            all(target_os = "linux", not(target_env = "ohos"))
        ))]
        {
            self.with_live_transform(|runtime| runtime.dispatch_action(action))
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "windows",
            all(target_os = "linux", not(target_env = "ohos"))
        )))]
        {
            self.dispatch_action(action)
        }
    }

    pub(crate) fn dispatch_action(&mut self, action: Action) -> Result<Transition, RuntimeError> {
        // 每次调用都从空白开始，提前返回的路径（报错、失焦）也不会留下上一键的事实。
        self.facts = DispatchFacts::default();
        self.selected_text.clear();
        self.selected_multilingual = None;
        if matches!(&action, Action::Punctuation(value) | Action::PunctuationAscii(value) if !value.is_ascii_punctuation())
        {
            return Err(RuntimeError::InvalidPunctuation);
        }
        // Cache maintenance belongs to the session, including while its host
        // has no focus. Ordinary input must still pass through unchanged.
        if !self.focused && !matches!(&action, Action::ResetCache) {
            return Ok(self.transition(empty_result(false)));
        }
        if self.engine.requires_candidate_selection()
            && super::glide_selection::is_implicit_commit(&action)
        {
            return Ok(self.transition(empty_result(true)));
        }
        // 空闲联想没有可编辑的组字；导航键清掉建议后交还编辑器，不能沿用普通候选的高亮导航。
        if self.cached.prediction
            && matches!(
                &action,
                Action::NextCandidate
                    | Action::PreviousCandidate
                    | Action::NextPage
                    | Action::PreviousPage
                    | Action::FirstCandidate
                    | Action::FirstCandidateOrHome
                    | Action::LastCandidate
                    | Action::Command(
                        Command::MoveLeft
                            | Command::MoveRight
                            | Command::MoveHome
                            | Command::MoveEnd
                            | Command::ConversionLeft
                            | Command::ConversionRight
                    )
                    | Action::SegmentMoveLeft
                    | Action::SegmentMoveRight
            )
        {
            self.advance()?;
            self.engine.command(Command::Cancel)?;
            self.refresh()?;
            return Ok(self.transition(empty_result(false)));
        }
        // 只在当前页有目标候选时接管；否则继续原标点路径，不能像越界数字键那样吞掉。
        let action = self.candidate_shortcut(action);
        // 横排候选里，首选上左右键编辑输入串（→ 到末尾为止），其余候选上左右键移动候选（偏好 `navigation.left_right`）；竖排时左右键只编辑。
        let action = self.caret_edge_candidate_shortcut(action);
        let action = self.home_key_action(action);
        // 停顿重解解完后留在按键位置上的模型，打字和上屏前放回去：按键照旧不带模型。换读音、筛选、移动高亮和维护候选不改输入串，留着它，候选照模型的顺序（#11819）。要在上面几步把快捷键换成真正的动作之后再判断：横排首选上的 → 是下一候选，不是编辑。
        if !keeps_settled_deferred_scorer(&action) {
            self.unmount_deferred_scorer();
        }
        if let Action::SelectAnyCandidate(id) = &action {
            if id.session != self.session
                || id.generation != self.generation
                || id.index >= self.visible_len()
            {
                return Err(RuntimeError::StaleCandidate);
            }
        }
        if let Action::Select(id)
        | Action::SelectEdge(id, _)
        | Action::PinCandidate(id)
        | Action::RemoveCandidate(id)
        | Action::FixCandidatePosition(id, _)
        | Action::ClearCandidatePosition(id) = &action
        {
            let start = (self.highlighted / self.page_size) * self.page_size;
            if id.session != self.session
                || id.generation != self.generation
                || id.index < start
                || id.index >= (start + self.page_size).min(self.visible_len())
            {
                return Err(RuntimeError::StaleCandidate);
            }
        }
        if let Action::ChooseNineKeySpelling(id) = &action {
            if id.session != self.session
                || id.generation != self.generation
                // 九键和 14 键共用这一列拼写。
                || self.cached.key_grid.is_none()
                || id.index >= self.cached.nine_key_spellings.len()
            {
                return Err(RuntimeError::StaleNineKeySpelling);
            }
        }
        if let Action::FixCandidatePosition(_, position) = &action {
            if !(1..=5).contains(position) {
                return Err(RuntimeError::Engine(
                    "Candidate position must be between 1 and 5".into(),
                ));
            }
        }
        // 快照在 refresh 之前还是用户看到的那一份，先记下被维护的那一行。
        let maintenance_target = self.maintenance_target(&action);
        self.advance()?;
        let filled_current_page =
            matches!(action, Action::NextPage) && self.expand_for_next_page()?;
        if matches!(action, Action::NextCandidate) {
            self.expand_for_next_candidate()?;
        }
        // The last candidate means the last one there is. The Engine caps what it returns to a
        // single-letter query and hands the rest over on request, so without this End would stop at
        // the end of what happened to be cached and move again the next time it was pressed.
        if matches!(action, Action::LastCandidate) {
            self.expand_cached_candidates()?;
        }
        // 高亮、数字、空格和点选都只落在可见前缀里，被隐藏的行选不到。
        let len = self.visible_len();
        let next_highlight = match &action {
            // Staying keeps the highlight exactly where it was: the page did not change, it only
            // stopped being short.
            Action::NextPage if filled_current_page => Some(self.highlighted),
            Action::NextPage if len > 0 => Some(
                (self.highlighted / self.page_size + 1).min((len - 1) / self.page_size)
                    * self.page_size,
            ),
            Action::PreviousPage if len > 0 => {
                Some((self.highlighted / self.page_size).saturating_sub(1) * self.page_size)
            }
            Action::NextCandidate if len > 0 => Some((self.highlighted + 1).min(len - 1)),
            Action::PreviousCandidate if len > 0 => Some(self.highlighted.saturating_sub(1)),
            // The ends of the list, not the ends of the page. The reference's Home and End are
            // FUNCTION_MOVE_PAGE_TOP and FUNCTION_MOVE_PAGE_BOTTOM, and its presenter answers both
            // with SetSelection - index 0, or -1 read as Count() - 1 - which then pulls the page
            // along to wherever that candidate sits. Every host here routes its own Home and End to
            // this action, so all four used to stop at the edges of the page the user was already
            // looking at, which is a keystroke that does almost nothing.
            Action::FirstCandidate if len > 0 => Some(0),
            Action::LastCandidate if len > 0 => Some(len - 1),
            _ => None,
        };
        if let Some(index) = next_highlight {
            // 这里不经过 refresh，候选视图的变化只能在这里记。
            if index != self.highlighted {
                self.bump_candidates_epoch();
            }
            self.highlighted = index;
            return Ok(self.transition(empty_result(true)));
        }
        // Going back into the phrase, before the Engine sees the key: both rules replace what the
        // key would otherwise do.
        if let Some(transition) = self.retreat_phrase_selection(&action)? {
            return Ok(transition);
        }
        // 选词前保留读音，消耗的前缀才可用于撤回。数字键可能选词，CommitCandidate 命令
        // 也可能消费引擎首行；标点和导航不在这里记录读音。
        let selection_action = matches!(
            &action,
            Action::Character { .. }
                | Action::Select(_)
                | Action::SelectAnyCandidate(_)
                | Action::SelectEdge(..)
                | Action::SelectHighlighted
                | Action::Command(Command::CommitCandidate)
        );
        let reading_before =
            (self.phrase_preedit && selection_action).then(|| self.cached.editing_text.clone());
        // A digit on the candidate page picks a candidate; the Engine is asked the same question as
        // for Select, so it can begin a phrase the same way.
        let mut selected_by_digit = false;
        // 五笔 14 键的一键与字母键一样可能凑满四码。
        let character_action = matches!(action, Action::Character { .. } | Action::GridKey(_));
        // 四码已有五笔候选时，后续字母通常顶字上屏并开始下一组编码。混输拼音能继续当前候选的读音时，
        // 由引擎保留组字，避免把五字母拼音截成四码。判定本身是纯函数（`wubi_top_commit_on_next_key`），
        // 开关、混输、四码完整性与读音续输四项都在那里，方便单测覆盖。
        let letter_request = match action {
            Action::Character { value, shift } if value.is_ascii_alphabetic() => {
                Some(WubiTopCommitRequest {
                    top_commit_enabled: self.wubi_fifth_code_top_commit,
                    mixed_pinyin: self.engine.wubi_mixed_pinyin(),
                    four_code_is_complete: self.snapshot_valid
                        && wubi_four_code_is_complete(&self.cached),
                    phrase_prefix_empty: self.phrase_prefix.is_empty(),
                    pinyin_continues: self.engine.wubi_pinyin_continues(value, shift),
                })
            }
            _ => None,
        };
        // 顶字关掉、混输开着：这个小写字母并进混输串（#10696）。引擎平时只在码表答不出或读音能续写时放开四码上限，不先放开的话这一键会被挡掉。
        if let (Action::Character { shift: false, .. }, Some(request)) = (&action, &letter_request)
        {
            if wubi_mixed_grows_on_next_key(request) {
                self.engine.allow_wubi_mixed_extension();
            }
        }
        let wubi_top_commit = match action {
            Action::Character { .. } if letter_request.is_some() => letter_request
                .as_ref()
                .is_some_and(wubi_top_commit_on_next_key),
            // 五笔 14 键：组码不进混输拼音，四码之后的一键只能顶字，不看混输开关。
            Action::GridKey(_) => wubi_top_commit_on_next_key(&WubiTopCommitRequest {
                top_commit_enabled: self.wubi_fifth_code_top_commit,
                mixed_pinyin: false,
                four_code_is_complete: self.snapshot_valid
                    && self.cached.grid_composing
                    && wubi_four_code_is_complete(&self.cached),
                phrase_prefix_empty: self.phrase_prefix.is_empty(),
                pinyin_continues: false,
            }),
            _ => false,
        };
        // 九宫格组码已经到上限（`DIGIT_LIMIT`）时再按一键：先替用户选掉首选腾出位置，再把这一键接着打，和顶字一样不丢键。引擎只在光标在末尾、首选确实占用组码时说可以；否则这一键照旧被拦下并给出提示。
        let grid_limit_pick = match action {
            Action::Character { value, .. } => self.engine.grid_limit_pick_ready(value, false),
            Action::GridKey(letter) => self.engine.grid_limit_pick_ready(letter, true),
            _ => false,
        };
        // 这次把哪个座位的候选交给了引擎、经由哪条路径，引擎调用之后再与它的上屏核对（`selection_fact`）。标点结束组字的两条路由在 `punctuation`、`punctuation_ascii` 里自己记。
        let mut pick: Option<(SelectionHow, usize)> = None;
        // 原样上屏读音的路由：bare 前缀上的 Finish 和 `CommitRaw` 命令。
        let mut raw_route = false;
        // 顶字时接在首选后面的那段文本的字符数。
        let mut top_tail = 0;
        // Windows `input.escape_keeps_selected_word`（出厂关）：造词时第一次 Esc 只丢掉还没选的拼写、
        // 留下已经选好的词，再按一次才整体取消（小狼毫的 ClearNonConfirmedComposition）。判据与
        // `ShouldEscapeKeepSelectedWord` 相同：开关开着、还有没选的拼写、不在临时日文（R 模式只能整段重置）。
        // 词段由 runtime 暂存，引擎的 Cancel 正好清掉拼写而留下它。
        let escape_keeps_word = self.escape_keeps_selected_word
            && matches!(action, Action::Command(Command::Cancel))
            && !self.cached.editing_text.is_empty()
            && !self.phrase_prefix.is_empty()
            && self.cached.local_mode != "temporary_japanese";
        // `/` 可能把组字转成超级简拼、退格可能撤回这次转换：先记下此刻的高亮，刷新之后核对（`jianpin_slash`）。
        let slash_from = self.jianpin_slash_from(&action);
        let slash_undo =
            matches!(action, Action::Command(Command::Backspace)) && self.jianpin_slash_escapes();
        let result = match action {
            Action::ResetCache => {
                self.engine.reset_cache()?;
                Ok(EngineResult {
                    handled: true,
                    has_commit: false,
                    commit: String::new(),
                    diagnostic: String::new(),
                })
            }
            // `/` 转出来的超级简拼还没改过码时的第二个 `/`（三条路由都算）：撤回转换，从转换前高亮的那一行上屏再出 `/`。
            Action::Punctuation(b'/')
            | Action::PunctuationAscii(b'/')
            | Action::Character { value: b'/', .. }
                if self.jianpin_slash_escapes() =>
            {
                self.escape_jianpin_slash()
            }
            Action::Punctuation(value) => self.punctuation(value),
            Action::PunctuationAscii(value) => self.punctuation_ascii(value),
            // A bare `/` or `@` flushes as the literal prefix, as on the punctuation routes; finishing would commit the list's first row.
            Action::Finish | Action::FinishOnFocusLoss if self.bare_mode_prefix() => {
                raw_route = true;
                self.engine.command(Command::CommitRaw)
            }
            // 失焦时用户没在看候选窗：插件给的行不替用户上屏，写进文档的是用户自己打的 `/xxx`。
            Action::FinishOnFocusLoss if self.highlights_plugin_row() => {
                raw_route = true;
                self.engine.command(Command::CommitRaw)
            }
            // 失焦时插件插进普通候选的行也不替用户上屏：结束在引擎的首行上，和没有插件时一样。
            Action::FinishOnFocusLoss if self.is_inserted(self.highlighted) => {
                let seat = self.first_engine_seat();
                pick = Some((SelectionHow::Finish, seat));
                self.engine.finish(self.engine_index(seat))
            }
            Action::Finish | Action::FinishOnFocusLoss => {
                pick = Some((SelectionHow::Finish, self.highlighted));
                self.finish_seat(self.highlighted)
            }
            // 顶字键不能丢：引擎提交的候选先上屏，再把这一键交给下一组组字；引擎放开的字母则按字面接在候选后面。
            Action::Character { value, shift } if wubi_top_commit => {
                let first = self.first_engine_seat();
                pick = Some((SelectionHow::WubiTop, first));
                self.engine
                    .select(self.engine_index(first))
                    .and_then(|mut committed| {
                        let next = self.engine.character(value, shift)?;
                        let tail = if next.has_commit {
                            next.commit
                        } else if !next.handled {
                            char::from(value).to_string()
                        } else {
                            String::new()
                        };
                        if !tail.is_empty() {
                            top_tail = char_count(&tail);
                            committed.commit.push_str(&tail);
                            committed.handled = true;
                            committed.has_commit = true;
                        }
                        Ok(committed)
                    })
            }
            // 五笔 14 键四码之后的一键：先顶首选上屏，这一键再开始下一组编码，与 26 键的第五码相同。
            Action::GridKey(letter) if wubi_top_commit => {
                let first = self.first_engine_seat();
                pick = Some((SelectionHow::WubiTop, first));
                self.engine
                    .select(self.engine_index(first))
                    .and_then(|picked| Ok(join_after_pick(picked, self.engine.grid_key(letter)?)))
            }
            Action::Character { value, shift } if grid_limit_pick => {
                let first = self.first_engine_seat();
                pick = Some((SelectionHow::GridLimit, first));
                self.engine
                    .select(self.engine_index(first))
                    .and_then(|picked| {
                        Ok(join_after_pick(
                            picked,
                            self.engine.character(value, shift)?,
                        ))
                    })
            }
            Action::GridKey(letter) if grid_limit_pick => {
                let first = self.first_engine_seat();
                pick = Some((SelectionHow::GridLimit, first));
                self.engine
                    .select(self.engine_index(first))
                    .and_then(|picked| Ok(join_after_pick(picked, self.engine.grid_key(letter)?)))
            }
            // 暂存词段后的模式入口按标点结束；Tab 属于剩余拼写的辅助码，仍走字符接口。
            Action::Character { value, .. }
                if value != b'\t'
                    && !self.phrase_prefix.is_empty()
                    && self.cached.local_mode == "none"
                    && self.cached.spelling_symbols.as_bytes().contains(&value) =>
            {
                self.punctuation(value)
            }
            // 上屏后联想和普通候选一样选：空格选高亮的一条，数字键选当前页对应的一条。要在交给引擎之前接管，引擎收到任何按键都会先清掉联想。九键、字母网格和拿数字拼写的方案里数字是输入，越过本页的数字照常输入，都交给引擎。
            Action::Character { value: b' ', .. } if self.cached.prediction && len > 0 => {
                pick = Some((SelectionHow::Highlighted, self.highlighted));
                self.select_seat(self.highlighted)
            }
            Action::Character { value, .. }
                if self.cached.prediction
                    && !self.cached.nine_key
                    && !self.cached.key_grid.is_some_and(KeyGrid::uses_digits)
                    && !self.cached.spelling_symbols.as_bytes().contains(&value)
                    && candidate_digit_slot(value, self.page_size).is_some_and(|slot| {
                        let page_start = (self.highlighted / self.page_size) * self.page_size;
                        slot < self.page_size && page_start + slot < len
                    }) =>
            {
                let page_start = (self.highlighted / self.page_size) * self.page_size;
                let seat = page_start + candidate_digit_slot(value, self.page_size).unwrap_or(0);
                selected_by_digit = true;
                pick = Some((SelectionHow::Digit, seat));
                self.select_seat(seat)
            }
            Action::Character { value, shift } => {
                self.engine.character(value, shift).and_then(|result| {
                    // 九键和 14 键的分词键 `'` 是键面上的切分动作，不是中文引号标点。
                    if !result.handled && self.cached.key_grid.is_some() && value == b'\'' {
                        return Ok(result);
                    }
                    // 已有提交文本时直接交还结果，再跑标点路由会丢掉快捷模式刚提交的原文。
                    if !result.handled && !result.has_commit && value.is_ascii_punctuation() {
                        return self.punctuation(value);
                    }
                    // Space the Engine let go over an open list, with nothing committed, is a pick of the highlighted row, as the Space command is (Zhuyin leaves it to the runtime; Korean commits its syllable first and so is not a pick).
                    if !result.handled
                        && !result.has_commit
                        && value == b' '
                        && self.cached.candidate_list_open
                        && len > 0
                    {
                        pick = Some((SelectionHow::SpaceOverList, self.highlighted));
                        return self.select_seat(self.highlighted);
                    }
                    // Let Engine consume numeric input (Unicode mode, nine-key, etc.) first. A result that already committed (a Korean syllable the digit ended) is final: selecting now would replace that commit and lose the text. A digit the scheme spells with (a Zhuyin tone or phonetic key) is never a pick, even one the Engine let go: Zhuyin leaves 1-9 to selection only while its list is open, when they are not spelling symbols, so `0` there stays ㄢ.
                    let Some(slot) = candidate_digit_slot(value, self.page_size) else {
                        return Ok(result);
                    };
                    if result.handled
                        || result.has_commit
                        || (self.cached.local_mode == "none"
                            && self.cached.spelling_symbols.as_bytes().contains(&value))
                        || self.cached.nine_key
                        || self.cached.key_grid.is_some_and(KeyGrid::uses_digits)
                        || self.cached.prediction
                        || len == 0
                    {
                        return Ok(result);
                    }
                    let page_start = (self.highlighted / self.page_size) * self.page_size;
                    if slot >= self.page_size || page_start + slot >= len {
                        return Ok(empty_result(true));
                    }
                    selected_by_digit = true;
                    pick = Some((SelectionHow::Digit, page_start + slot));
                    self.select_seat(page_start + slot)
                })
            }
            // 进入整句改字时改的是用户高亮着的那一句，它可能被重排过，不在引擎的首位。
            // 高亮在插件插入的行上时从引擎的首行进入。
            Action::Command(Command::EnterQuickPhrase) if !self.phrase_prefix.is_empty() => {
                Ok(empty_result(false))
            }
            Action::Command(Command::ConversionLeft) if self.cached.conversion.is_empty() => {
                let seat = if self.is_inserted(self.highlighted) {
                    self.first_engine_seat()
                } else {
                    self.highlighted
                };
                self.engine.conversion_left_from(self.engine_index(seat))
            }
            // 14 键的组码不是可上屏的字母，两种原样提交都与 `Finish` 一样从宿主高亮行结束组字；它们在这里都不涉及英文原文学词。
            Action::Command(Command::CommitRaw | Command::CommitRawWithoutLearning)
                if self.cached.grid_composing
                    && self
                        .cached
                        .key_grid
                        .is_some_and(|grid| !grid.offers_raw_key())
                    && len > 0 =>
            {
                pick = Some((SelectionHow::GridRaw, self.highlighted));
                self.finish_seat(self.highlighted)
            }
            Action::Command(Command::CommitCandidate) => {
                // 命令由引擎选择原始首行，展示可能已经重排；不能把它记成高亮行。
                let seat = if self.engine_order.is_empty() {
                    (!self.cached.candidates.is_empty()).then_some(0)
                } else {
                    self.engine_order.iter().position(|index| *index == 0)
                };
                pick = seat.map(|seat| (SelectionHow::FirstCandidateCommand, seat));
                self.engine.command(Command::CommitCandidate)
            }
            Action::Command(command) => {
                raw_route = matches!(
                    command,
                    Command::CommitRaw | Command::CommitRawWithoutLearning
                );
                self.engine.command(command)
            }
            Action::SegmentBackspace => self.engine.segment_command(SegmentCommand::Backspace),
            Action::SegmentMoveLeft => self.engine.segment_command(SegmentCommand::MoveLeft),
            Action::SegmentMoveRight => self.engine.segment_command(SegmentCommand::MoveRight),
            Action::Select(id) => {
                pick = Some((SelectionHow::Select, id.index));
                self.select_seat(id.index)
            }
            Action::SelectAnyCandidate(id) => {
                pick = Some((SelectionHow::AnyCandidate, id.index));
                self.select_seat(id.index)
            }
            // 插件插入的行不是词库里的词：以词定字、置顶、删除、固定位置对它什么都不做。
            Action::SelectEdge(id, _)
            | Action::PinCandidate(id)
            | Action::RemoveCandidate(id)
            | Action::FixCandidatePosition(id, _)
            | Action::ClearCandidatePosition(id)
                if self.is_inserted(id.index) =>
            {
                Ok(empty_result(true))
            }
            Action::SelectEdge(id, edge) => {
                pick = Some((SelectionHow::Edge, id.index));
                self.engine.select_edge(self.engine_index(id.index), edge)
            }
            Action::PinCandidate(id) => self.engine.pin_candidate(self.engine_index(id.index)),
            Action::RemoveCandidate(id) => {
                self.engine.remove_candidate(self.engine_index(id.index))
            }
            Action::FixCandidatePosition(id, position) => self
                .engine
                .fix_candidate_position(self.engine_index(id.index), position),
            Action::ClearCandidatePosition(id) => self
                .engine
                .clear_candidate_position(self.engine_index(id.index)),
            Action::ChooseNineKeySpelling(id) => self.engine.choose_nine_key_spelling(id.index),
            Action::GridKey(letter) => self.engine.grid_key(letter),
            Action::GridHelpcode(op) => self.engine.grid_helpcode(op),
            Action::SetNineKeyFilter {
                single_character,
                ref strokes,
            } => self.engine.set_nine_key_filter(single_character, strokes),
            Action::Glide {
                ref keyboard,
                ref points,
                bilingual,
            } => {
                if bilingual {
                    self.engine.bilingual_glide(keyboard, points)
                } else {
                    self.engine.glide(keyboard, points)
                }
            }
            // A scheme that spells with Space lists it among its spelling symbols (Zhuyin's first tone, or opening its list with no syllable pending), and then the Space command is that key rather than a pick of the highlighted row.
            Action::SelectHighlighted
                if self.cached.spelling_symbols.as_bytes().contains(&b' ') =>
            {
                self.engine.character(b' ', false)
            }
            Action::SelectHighlighted if len > 0 => {
                pick = Some((SelectionHow::Highlighted, self.highlighted));
                self.select_seat(self.highlighted)
            }
            Action::SelectHighlighted => self.engine.command(Command::CommitCandidate),
            _ => return Ok(self.transition(empty_result(false))),
        };
        // 快照还是引擎调用之前的那份，座位和候选文本都按用户当时看到的核对。
        if let Ok(result) = &result {
            if let Some((how, seat)) = pick {
                self.record_selection(
                    how,
                    seat,
                    result,
                    match action {
                        Action::SelectEdge(_, edge) => Some(edge),
                        _ => None,
                    },
                );
            }
            if raw_route {
                self.facts.raw = result.has_commit;
                // 没有组字时按的回车交给了应用：聊天里是发出一条消息，编辑器里是换行。记成上文里的换行，下一次打字就知道是一句话的开头（`msime_engine::lattice::decode::opens_sentence`），开头的「吗」「吧」不再排在「妈」「爸」前面。
                if len == 0
                    && self.phrase_prefix.is_empty()
                    && !result.has_commit
                    && !result.handled
                {
                    self.remember_commit("\n");
                }
            }
            if top_tail > 0 {
                self.facts.tail_chars = top_tail;
            }
        }
        // Keep the pre-refresh mode only when this action can produce a commit. Most keystrokes
        // leave the composition open, so copying local_mode for them is wasted work. A held phrase
        // and the automatic Wubi top-commit can produce a commit after the Engine result itself
        // says otherwise.
        let needs_commit_context = result.as_ref().is_ok_and(|result| result.has_commit)
            || !self.phrase_prefix.is_empty()
            || self.wubi_should_auto_commit(character_action);
        let commit_context = needs_commit_context.then(|| self.output_context());
        let refresh = self.refresh();
        if let Some(target) = maintenance_target {
            self.follow_maintenance_target(target);
        }
        self.settle_jianpin_slash(slash_from, slash_undo);
        let mut result = result?;
        if let Err(error) = refresh {
            // A successful engine commit must survive a presentation refresh failure.
            result.diagnostic = format!("Candidate refresh failed: {error}");
        }
        // The Engine owns the definition of a complete, native, unique Wubi code. Every host gets
        // the same fourth-key behavior here; platform adapters only decide how that commit crosses
        // their native composition boundary. A held phrase is still being assembled and must stay
        // open, matching the reference's creating-word guard.
        if self.wubi_should_auto_commit(character_action) {
            let first = self.first_engine_seat();
            result = self.engine.select(self.engine_index(first))?;
            // 这次的结果整个换成了自动上屏，之前记下的事实随之作废。
            self.record_selection(SelectionHow::WubiAuto, first, &result, None);
            self.facts.tail_chars = 0;
            if let Err(error) = self.refresh() {
                result.diagnostic = format!("Candidate refresh failed: {error}");
            }
        }
        // The Engine takes what it used off the front of the reading, so what is gone from the
        // front is what the selection consumed. A reading that did not simply shrink - a special
        // mode rewriting it, a fallback replacing it - leaves nothing to restore, and that
        // selection is recorded as unretractable rather than guessed at.
        let consumed = reading_before
            .as_deref()
            .and_then(|reading| reading.strip_suffix(self.cached.editing_text.as_str()))
            .unwrap_or("");
        // 五笔顶字不是造词中途的选词：第五码只是开始下一组编码，顶下来的首选已经是用户定下的字，与 14 键顶字（`GridKey` 不算选择动作）一样立即上屏，不进暂存词段。暂存会让它挡住之后每一次顶字和四码唯一自动上屏（两者都要求没有暂存词段），续打的字母被引擎截在四码外丢掉，Esc 还会连已顶的字一起丢。
        let picked = (selected_by_digit || selection_action || grid_limit_pick) && !wubi_top_commit;
        // Esc 默认丢弃整段组字和已选词，与参考实现的 _HandleCancel 一致。
        // 开启保留已选词时，第一次只丢掉未选拼写，词段留下。
        let discarded = matches!(action, Action::Command(Command::Cancel)) && !escape_keeps_word;
        // Segment editing on an emptied reading leaves the held phrase for the next segment key or Backspace, instead of sending it to the document (the reference's `keep_creating_word_after_empty_raw`).
        let keep_empty = matches!(
            action,
            Action::SegmentBackspace | Action::SegmentMoveLeft | Action::SegmentMoveRight
        );
        self.hold_phrase_progress(
            picked,
            discarded,
            keep_empty,
            escape_keeps_word,
            consumed,
            &mut result,
        );
        // 选中的文本上屏了，读音却还在：这次选择只用掉了一部分读音。顶字时剩下的是新打的那一键，不算。
        if let Some(selection) = self.facts.selection.as_mut() {
            if selection.outcome == SelectionOutcome::Committed
                && selection.how != SelectionHow::WubiTop
                && !(selection.how == SelectionHow::GridLimit
                    && self.cached.editing_text.chars().count() <= 1)
                && !self.cached.editing_text.is_empty()
            {
                selection.outcome = SelectionOutcome::Partial;
            }
        }
        let mut transition = self.transition(result);
        if let Some(commit_context) = commit_context {
            if transition.commit.is_some() {
                transition.commit_context = Some(commit_context);
            }
        }
        Ok(transition)
    }

    /// 本次按键是否以唯一五笔候选被提交收尾。读缓存快照，所以 refresh 前后的两处调用会故意看到不同代。
    fn wubi_should_auto_commit(&self, character_action: bool) -> bool {
        wubi_auto_commit_on_fourth_key(&WubiAutoCommitRequest {
            auto_commit_enabled: self.wubi_auto_commit_unique,
            character_action,
            snapshot_valid: self.snapshot_valid,
            unique_four_code: self.cached.wubi_unique_four_code,
            phrase_prefix_empty: self.phrase_prefix.is_empty(),
        })
    }
}
