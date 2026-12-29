//! Expand lazy pages and follow the same candidate after changes.

use super::{Action, InputEngine, Runtime, RuntimeError};

impl<E: InputEngine> Runtime<E> {
    /// The Engine caps a single-letter query at twenty-four candidates so the first page is cheap,
    /// and hands over the rest only when asked. Without this, paging stops at that cap and the rest
    /// of the dictionary is unreachable for those queries.
    ///
    /// Expanding when the next page would be the partial last one keeps that page full the first
    /// time it is shown, rather than showing a short page that silently grows.
    ///
    /// Answers whether the arrivals filled the page the caller is already on, in which case paging
    /// has to stay put: advancing would step over the candidates that just showed up.
    ///
    /// 「留在原地」只在这次展开确实没有长出新页时才成立。展开把隐藏的候选放出来，`len` 变大，
    /// 末页随之后移：原来停的地方可能已经不是末页了。这时如果还返回 `true`，高亮就停在旧页上，
    /// 而候选窗已经换成了新的一帧。数字键选词读的是高亮推出的页码（`ServerSession.cpp` 按槽位取
    /// 当前页），于是按 1 上屏的是翻页前那一页的第一个候选（#9517）。所以只有展开之后页数没变、
    /// 当前页只是从短变满，才留在原地。
    pub(super) fn expand_for_next_page(&mut self) -> Result<bool, RuntimeError> {
        let len = self.visible_len();
        if len == 0 {
            return Ok(false);
        }
        let page = self.highlighted / self.page_size;
        let last_page = (len - 1) / self.page_size;
        let next_is_partial_last = page + 1 == last_page && !len.is_multiple_of(self.page_size);
        if page != last_page && !next_is_partial_last {
            return Ok(false);
        }
        let page_was_full = (page + 1) * self.page_size <= len;
        if !self.expand_cached_candidates()? {
            return Ok(false);
        }
        let grown = self.visible_len();
        let stayed = page == last_page && !page_was_full;
        // 展开长出了新页：候选集已经变了，高亮必须跟着前进，否则页面和内容对不上。
        let grown_last_page = grown.saturating_sub(1) / self.page_size;
        if stayed && grown_last_page > last_page {
            return Ok(false);
        }
        Ok(stayed)
    }

    /// Moving the highlight off the end of the loaded list has to release the withheld candidates
    /// too, not only paging.
    ///
    /// The same cap sits behind both. A host that walks the list one candidate at a time - which is
    /// every arrow key and every mouse wheel notch - would otherwise stop at the twenty-fourth
    /// candidate and be unable to reach the rest of the dictionary, while pressing page-down on the
    /// same query walks straight past it. The second condition mirrors the paging one: stepping into
    /// the partial last page fills it first, so it is never shown short and then grown.
    pub(super) fn expand_for_next_candidate(&mut self) -> Result<(), RuntimeError> {
        let len = self.visible_len();
        if len == 0 {
            return Ok(());
        }
        let page = self.highlighted / self.page_size;
        let last_page = (len - 1) / self.page_size;
        let at_last_candidate = self.highlighted + 1 == len;
        let at_page_end = (self.highlighted + 1).is_multiple_of(self.page_size);
        let next_is_partial_last = page + 1 == last_page && !len.is_multiple_of(self.page_size);
        if !at_last_candidate && !(at_page_end && next_is_partial_last) {
            return Ok(());
        }
        self.expand_cached_candidates()?;
        Ok(())
    }

    /// Ask the Engine for what it held back, and re-apply the orderings the cached page carries:
    /// the arrivals are ranked against the candidates already on screen, not appended raw.
    pub(super) fn expand_cached_candidates(&mut self) -> Result<bool, RuntimeError> {
        if !self.engine.expand_initial_candidates()? {
            return Ok(false);
        }
        let snapshot = self.engine.snapshot()?;
        self.load_snapshot(snapshot);
        self.order_presentation();
        // 派发类调用里的展开重新运行插件，其余（`all_candidates`）只重放。
        self.transform_candidates();
        self.bump_candidates_epoch();
        Ok(true)
    }

    /// 组字没变时，异步改写候选不能把用户已经翻到的页弹回第一页。
    ///
    /// 高亮还停在第一条时留在第一条：云候选插进第二格，空格选中的仍是新的第一条。
    /// 已经翻页或移动过高亮时，按文本和编码找回那一条。它若被排回更前的页，不跟回去，
    /// 停在原来那一页的开头。否则云联想回包一到，`+` 刚翻开的下一页就会弹回第一页。
    pub(super) fn keep_highlight_on_same_candidate(
        &mut self,
        previous_highlight: usize,
        text: &str,
        code: Option<&str>,
    ) {
        let visible = self.visible_len();
        if visible == 0 {
            self.highlighted = 0;
            return;
        }
        let page_size = self.page_size.max(1);
        let page = previous_highlight / page_size;
        let page_start = page * page_size;
        let found = self
            .cached
            .candidates
            .iter()
            .enumerate()
            .filter(|(index, candidate)| {
                *index < visible
                    && *index / page_size >= page
                    && candidate.as_str() == text
                    && code.is_none_or(|expected| {
                        self.cached.candidate_codes.get(*index).map(String::as_str)
                            == Some(expected)
                    })
            })
            .min_by_key(|(index, _)| index.abs_diff(previous_highlight))
            .map(|(index, _)| index);
        self.highlighted = found.unwrap_or(page_start).min(visible - 1);
    }

    /// 维护动作发出前，从用户看到的快照里记下目标行的身份。
    pub(super) fn maintenance_target(
        &self,
        action: &Action,
    ) -> Option<(String, String, Option<u8>, usize, u8)> {
        let (id, position) = match action {
            Action::FixCandidatePosition(id, position) => (id, *position),
            Action::ClearCandidatePosition(id) => (id, 0),
            _ => return None,
        };
        self.cached.candidates.get(id.index).map(|text| {
            (
                text.clone(),
                self.cached
                    .candidate_codes
                    .get(id.index)
                    .cloned()
                    .unwrap_or_default(),
                self.cached.candidate_sources.get(id.index).copied(),
                id.index,
                position,
            )
        })
    }

    /// 固定与取消会立刻重排候选，高亮必须跟着被操作的那一行，否则下一次 Ctrl+0 落在旧座位的别的词上。
    /// 只在这两个维护动作之后调用；异步刷新仍走原来的分页规则，不能在这里一并放开。
    pub(super) fn follow_maintenance_target(
        &mut self,
        target: (String, String, Option<u8>, usize, u8),
    ) {
        let (text, code, source, seat, position) = target;
        let visible = self.visible_len();
        let found = self
            .cached
            .candidates
            .iter()
            .enumerate()
            .filter(|(index, candidate)| {
                *index < visible
                    && candidate.as_str() == text
                    && if position > 0 {
                        // 固定后的目标槽位只有一个主人；文字相同但编码换了行也是同一条。
                        self.cached.candidate_positions.get(*index).copied() == Some(position)
                    } else {
                        self.cached.candidate_codes.get(*index).map(String::as_str)
                            == Some(code.as_str())
                            && source.is_none_or(|expected| {
                                self.cached.candidate_sources.get(*index) == Some(&expected)
                            })
                    }
            })
            .min_by_key(|(index, _)| index.abs_diff(seat))
            .map(|(index, _)| index);
        if let Some(index) = found {
            if index != self.highlighted {
                self.highlighted = index;
                self.bump_candidates_epoch();
            }
        }
    }
}
