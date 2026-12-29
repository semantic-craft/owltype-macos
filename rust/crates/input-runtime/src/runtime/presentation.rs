//! Keep candidate rows, engine indices and online slots in the same order.

use super::{
    apply_order_with, engine_seated_correction, ensure_engine_order, opening_particle_pick,
    rerank_pick_within, rotate_to_front, runner_up_order_pinned, scheme_type, CandidateScorer,
    EngineSnapshot, InputEngine, ParallelOrderRows, Runtime, SchemeType,
};

/// Move the flagged elements to the end, keeping both groups in their existing order.
#[cfg(test)]
pub(crate) fn move_to_back<T>(items: &mut [T], moved: &[bool]) {
    // Stable-partition in place. A rotation moves the next unflagged item ahead of the flagged
    // run without allocating a second vector; candidate arrays are kept in lockstep by calling
    // this once for each array below, and their usual size makes the bounded O(n²) movement cheap.
    let mut head_len = 0;
    for index in 0..items.len() {
        if moved.get(index).copied().unwrap_or(false) {
            continue;
        }
        if head_len != index {
            items[head_len..=index].rotate_right(1);
        }
        head_len += 1;
    }
}

/// 排序决策读取的候选行，借用快照里的并行数组。调用方先确认各数组等长。
pub(super) fn order_rows(snapshot: &EngineSnapshot) -> ParallelOrderRows<'_> {
    ParallelOrderRows::new(
        &snapshot.candidates,
        &snapshot.candidate_sources,
        &snapshot.candidate_answers_key,
        &snapshot.candidate_corrected,
    )
    .with_static_evidence(&snapshot.candidate_static_evidence)
}

impl<E: InputEngine> Runtime<E> {
    /// 一次遍历排列，同步交换候选字段和引擎座位映射，共用循环访问缓冲。
    pub(crate) fn apply_candidate_order(&mut self, order: &[usize]) {
        ensure_engine_order(&mut self.engine_order, order.len());
        let snapshot = &mut self.cached;
        debug_assert_eq!(snapshot.candidates.len(), order.len());
        debug_assert_eq!(snapshot.candidate_codes.len(), order.len());
        debug_assert_eq!(snapshot.candidate_annotations.len(), order.len());
        debug_assert_eq!(snapshot.candidate_sources.len(), order.len());
        debug_assert_eq!(snapshot.candidate_positions.len(), order.len());
        debug_assert_eq!(snapshot.candidate_corrected.len(), order.len());
        debug_assert_eq!(snapshot.candidate_answers_key.len(), order.len());
        let engine_order = &mut self.engine_order;
        apply_order_with(order, |left, right| {
            snapshot.candidates.swap(left, right);
            snapshot.candidate_codes.swap(left, right);
            snapshot.candidate_annotations.swap(left, right);
            snapshot.candidate_sources.swap(left, right);
            snapshot.candidate_positions.swap(left, right);
            snapshot.candidate_corrected.swap(left, right);
            snapshot.candidate_answers_key.swap(left, right);
            if snapshot.candidate_static_evidence.len() == order.len() {
                snapshot.candidate_static_evidence.swap(left, right);
            }
            if snapshot.candidate_contest.len() == order.len() {
                snapshot.candidate_contest.swap(left, right);
            }
            if snapshot.candidate_touch_supported.len() == order.len() {
                snapshot.candidate_touch_supported.swap(left, right);
            }
            if snapshot.candidate_confident_correction.len() == order.len() {
                snapshot.candidate_confident_correction.swap(left, right);
            }
            engine_order.swap(left, right);
        });
    }

    /// 把当前候选座位对应的引擎下标写入可复用缓冲；引擎未建立排列时按座位顺序生成。
    pub(crate) fn copy_seat_order(&self, out: &mut Vec<usize>) {
        out.clear();
        if self.engine_order.len() == self.cached.candidates.len() {
            out.extend_from_slice(&self.engine_order);
        } else {
            out.extend(0..self.cached.candidates.len());
        }
    }

    /// 比较候选座位对应的引擎下标，不为一次落定重排临时建立排列向量。
    pub(crate) fn seat_order_matches(&self, expected: &[usize]) -> bool {
        if expected.len() != self.cached.candidates.len() {
            return false;
        }
        if self.engine_order.len() == expected.len() {
            expected == self.engine_order
        } else {
            expected
                .iter()
                .enumerate()
                .all(|(seat, &index)| seat == index)
        }
    }

    /// Let the model promote a candidate the pinyin decoder assembled, if a host attached one.
    ///
    /// Reordering happens here because this is the one place a candidate list enters the runtime,
    /// so everything downstream — the view, `all_candidates`, the evaluation harness — sees the
    /// same order the user does.
    ///
    /// The candidate arrays run in parallel and every one of them has to move together. Rotating
    /// only the texts would leave each candidate wearing another's code, annotation and source.
    /// Seat the online candidates the way the reference does.
    ///
    /// `candidate_selection_policy.h` writes the arrangement out:
    ///
    /// ```text
    /// no cloud:    Chinese, English, AI, emoji, kaomoji
    /// cloud:       Chinese, cloud, AI, English, emoji, kaomoji
    /// cloud only:  Chinese, cloud, English, emoji, kaomoji
    /// base:        Chinese, English, emoji, kaomoji
    /// ```
    ///
    /// The reference applies it in its Server, on top of what the Engine returned. This client
    /// replaced that Server with this runtime and the step did not come across, so the Engine's own
    /// placement was what the user saw - and the two agree until an online candidate arrives.
    /// Injecting an AI suggestion moved the English candidate from the second seat to the fourth
    /// and put a second Chinese candidate in front of it, which is the last line of the table read
    /// backwards.
    ///
    /// Only the online case is touched: with neither a cloud nor an AI candidate present the
    /// Engine already produces the fourth line, so there is nothing to rearrange and nothing to
    /// risk.
    ///
    /// AI 行不按上表的座位坐（#6888）。其余行先排好：有云候选时按上表分组，没有云候选时保持引擎的次序，和 AI 回答到达之前一模一样。第一条 AI 候选再插进第一页最后一格（下标 `page_size - 1`；每页只有一格时是下标 1，不顶掉首选；第一页排不满时紧跟在其余行之后），同一批多出来的排在整个列表最后。回答到达时第一页前 `page_size - 1` 格一格都不动，原来在最后一格的候选和它后面的行各往后挪一格。`page_size` 在组字中途不会变（`set_page_size` 只在空闲时生效），翻页、展开刷新时这里按同一个值重算，AI 行始终在第一页最后一格，数字键按的就是画出来的那一格。
    pub(super) fn normalize_online_slots(&mut self) -> bool {
        const CLOUD: u8 = 2;
        const CLOUD_PENDING: u8 = 15;
        const AI: u8 = 3;
        const ENGLISH: u8 = 4;
        const EMOJI: u8 = 6;
        const KAOMOJI: u8 = 7;
        const AI_PENDING: u8 = 12;
        const JAPANESE: u8 = 13;
        let is_ai = |source: u8| matches!(source, AI | AI_PENDING);

        let snapshot = &self.cached;
        let count = snapshot.candidates.len();
        if count < 2
            || snapshot.candidate_sources.len() != count
            || snapshot.candidate_codes.len() != count
            || snapshot.candidate_annotations.len() != count
            || snapshot.candidate_positions.len() != count
            || snapshot.candidate_corrected.len() != count
            || snapshot.candidate_answers_key.len() != count
        {
            return false;
        }
        if !snapshot
            .candidate_sources
            .iter()
            .any(|source| *source == CLOUD || is_ai(*source))
        {
            return false;
        }
        let mut order_scratch = std::mem::take(&mut self.online_order_scratch);
        let mut fixed_english_scratch = std::mem::take(&mut self.online_fixed_english_scratch);

        const LOCAL_GROUP: usize = 0;
        const CLOUD_GROUP: usize = 1;
        const AI_GROUP: usize = 2;
        const JAPANESE_GROUP: usize = 3;
        const ENGLISH_GROUP: usize = 4;
        const EMOJI_GROUP: usize = 5;
        const KAOMOJI_GROUP: usize = 6;
        let group_of = |source: u8| match source {
            CLOUD | CLOUD_PENDING => CLOUD_GROUP,
            AI | AI_PENDING => AI_GROUP,
            JAPANESE => JAPANESE_GROUP,
            ENGLISH => ENGLISH_GROUP,
            EMOJI => EMOJI_GROUP,
            KAOMOJI => KAOMOJI_GROUP,
            _ => LOCAL_GROUP,
        };
        let mut counts = [0; 7];
        let mut fixed_english_count = 0;
        for (source, position) in snapshot
            .candidate_sources
            .iter()
            .zip(&snapshot.candidate_positions)
        {
            counts[group_of(*source)] += 1;
            fixed_english_count += usize::from(*source == ENGLISH && *position > 0);
        }
        let has_cloud = counts[CLOUD_GROUP] > 0;
        let ai_count = counts[AI_GROUP];
        let non_ai = count - ai_count;
        // 联系人姓名与组合文本占据开头的连续位置，云与 AI 候选都不能拆开这一组。
        let contact_prefix = snapshot
            .candidate_sources
            .iter()
            .take_while(|source| **source == msime_engine::CandidateSource::Contact as u8)
            .count();
        // 第一条 AI 候选通常坐第一页最后一格；小页数也必须让完整联系人组保持在它前面。
        let ai_seat = self
            .page_size
            .saturating_sub(1)
            .max(1)
            .max(contact_prefix)
            .min(non_ai);

        // 有云候选时其余行每组有优先段和剩余段，组内按引擎原顺序排列。
        let mut head_starts = [0; 7];
        let mut head_counts = [0; 7];
        let mut tail_starts = [0; 7];
        if has_cloud {
            // 引擎把完全匹配或固定在首位的英文保留在首位；领先的日文混输行也不被在线行挤走。
            let promoted_english =
                counts[LOCAL_GROUP] > 0 && snapshot.candidate_sources[0] == ENGLISH;
            let promoted_japanese = counts[LOCAL_GROUP] > 0
                && snapshot.candidate_sources[usize::from(promoted_english)] == JAPANESE;
            let mut reading = snapshot.reading.chars();
            let single_kana = scheme_type(snapshot.scheme) == Some(SchemeType::JapaneseRomaji)
                && matches!((reading.next(), reading.next()), (Some(kana), None) if ('\u{3041}'..='\u{3096}').contains(&kana));
            let local_prefix = (if single_kana { 2 } else { 1 }).max(contact_prefix);

            let mut next_seat = 0;
            let mut head = |group: usize, limit: usize| {
                let limit = if group == ENGLISH_GROUP {
                    // 额外英文只占首页余位，并为 AI 保留一格；原有第一行英文优先位继续保留。
                    let following = if promoted_english {
                        counts[LOCAL_GROUP].min(local_prefix)
                            + counts[CLOUD_GROUP]
                            + counts[JAPANESE_GROUP].min(1)
                    } else {
                        0
                    };
                    limit.min(
                        self.page_size
                            .saturating_sub(next_seat + following + usize::from(ai_count > 0))
                            .max(1),
                    )
                } else {
                    limit
                };
                head_starts[group] = next_seat;
                head_counts[group] = counts[group].min(limit);
                next_seat += head_counts[group];
            };
            if promoted_english {
                head(ENGLISH_GROUP, self.english_first_page_count);
            }
            if promoted_japanese {
                head(JAPANESE_GROUP, 1);
            }
            head(LOCAL_GROUP, local_prefix);
            head(CLOUD_GROUP, counts[CLOUD_GROUP]);
            if !promoted_japanese {
                head(JAPANESE_GROUP, 1);
            }
            if !promoted_english {
                head(ENGLISH_GROUP, self.english_first_page_count);
            }
            head(EMOJI_GROUP, 1);
            head(KAOMOJI_GROUP, 1);
            for group in [
                LOCAL_GROUP,
                ENGLISH_GROUP,
                JAPANESE_GROUP,
                EMOJI_GROUP,
                KAOMOJI_GROUP,
            ] {
                tail_starts[group] = next_seat;
                next_seat += counts[group] - head_counts[group];
            }
            debug_assert_eq!(next_seat, non_ai);
        }

        // 第二次扫描直接计算每行的新座位；全部未变位时不建立索引表。
        let mut order = None;
        let mut seen = [0; 7];
        let mut arranged_without_ai = 0;
        for (index, source) in snapshot.candidate_sources.iter().enumerate() {
            let group = group_of(*source);
            let ordinal = seen[group];
            seen[group] += 1;
            let seat = if group == AI_GROUP {
                if ordinal == 0 {
                    ai_seat
                } else {
                    non_ai + ordinal
                }
            } else {
                // 这一行在不含 AI 行的排列里的座位；第一条 AI 候选插进去后，它和它后面的行各往后挪一格。
                let arranged = if !has_cloud {
                    arranged_without_ai
                } else if ordinal < head_counts[group] {
                    head_starts[group] + ordinal
                } else {
                    tail_starts[group] + ordinal - head_counts[group]
                };
                arranged_without_ai += 1;
                arranged + usize::from(ai_count > 0 && arranged >= ai_seat)
            };
            if seat != index && order.is_none() {
                let mut candidate_order = std::mem::take(&mut order_scratch);
                candidate_order.clear();
                candidate_order.extend(0..count);
                order = Some(candidate_order);
            }
            if let Some(order) = &mut order {
                order[seat] = index;
            }
        }
        // 有云候选时固定英文行在在线座位排好后归位，云候选不能把它挤离指定座位（参考 server/src/ipc/candidate_selection_policy.h 的 NormalizeMixedCandidateOrder）。位置从 1 开始，超出末尾时夹到末尾；来源统计给出实际行数，空缓冲不申请存储。没有云候选时其余行保持引擎的次序，引擎已经按固定位置排好了它们。
        if has_cloud && fixed_english_count > 0 {
            let order = order.get_or_insert_with(|| {
                let mut candidate_order = std::mem::take(&mut order_scratch);
                candidate_order.clear();
                candidate_order.extend(0..count);
                candidate_order
            });
            // 固定英文只在其余行里归位：先把第一条 AI 候选移回其余行之后，归位完再放回它的座位；AI 的尾部始终留在原处。
            if ai_count > 0 {
                order[ai_seat..=non_ai].rotate_left(1);
            }
            fixed_english_scratch.clear();
            fixed_english_scratch.reserve_exact(fixed_english_count);
            let mut write = 0;
            for read in 0..non_ai {
                let index = order[read];
                if snapshot.candidate_sources[index] == ENGLISH
                    && snapshot.candidate_positions[index] > 0
                {
                    fixed_english_scratch.push(index);
                } else {
                    order[write] = index;
                    write += 1;
                }
            }
            fixed_english_scratch.sort_by_key(|index| snapshot.candidate_positions[*index]);
            for &index in &fixed_english_scratch {
                let seat = usize::from(snapshot.candidate_positions[index] - 1)
                    .max(contact_prefix)
                    .min(write);
                order.copy_within(seat..write, seat + 1);
                order[seat] = index;
                write += 1;
            }
            debug_assert_eq!(write, non_ai);
            if ai_count > 0 {
                order[ai_seat..=non_ai].rotate_right(1);
            }
        }
        let Some(order) = order else {
            self.online_order_scratch = order_scratch;
            self.online_fixed_english_scratch = fixed_english_scratch;
            return false;
        };
        // 排列必须包含全部候选，恒等排列不应用到候选数组。
        debug_assert_eq!(order.len(), count);
        if order.len() != count || order.iter().enumerate().all(|(seat, index)| seat == *index) {
            self.online_order_scratch = order;
            self.online_fixed_english_scratch = fixed_english_scratch;
            return false;
        }
        self.apply_candidate_order(&order);
        self.online_order_scratch = order;
        self.online_fixed_english_scratch = fixed_english_scratch;
        true
    }

    /// 内置的呈现排序：逐键重排、整句读法降位、在线候选的座位。refresh、展开和落定重排三处都走这里，免得三处的步骤漂移。返回是否挪动了候选。
    pub(super) fn order_presentation(&mut self) -> bool {
        // 网格辅助码筛过的列表已经按匹配等级分好组，这里任何一步挪行都可能跨组。
        if self.cached.prediction || self.cached.grid_helpcode_constrained {
            return false;
        }
        let mut moved = self.lift_opening_particle();
        moved |= self.rerank(true);
        moved |= self.demote_runner_up_readings();
        moved |= self.normalize_online_slots();
        moved
    }

    /// `contests` 为真时把九宫格标的窄裁决点（`EngineSnapshot::candidate_contest`）交给排序决策，只有逐键模型这样调：裁决点的 margin 是在随包的键盘模型上调出来的，落定模型（`rerank_settled`、`score_settled_rerank`）没有量过，照旧按 `trusted_leader` 不越过可信的词典首选。
    pub(super) fn rerank(&mut self, contests: bool) -> bool {
        // 整句改字的候选是光标处一段的替换，按读音长短排好，不参与整句的重排。光标后编辑的首选接着固定的那段，必须留在首位。
        if !self.cached.conversion.is_empty() || self.cached.caret_edit_suffix {
            return false;
        }
        let promote = {
            let Some(reranker) = self.reranker.as_mut() else {
                return false;
            };
            let snapshot = &self.cached;
            let count = snapshot.candidates.len();
            if count < 2
                || snapshot.candidate_sources.len() != count
                || snapshot.candidate_codes.len() != count
                || snapshot.candidate_annotations.len() != count
                || snapshot.candidate_positions.len() != count
                || snapshot.candidate_corrected.len() != count
                || snapshot.candidate_answers_key.len() != count
            {
                return false;
            }
            // 方案、五笔表码和上文窗口的判断都在 `rerank_pick` 里，这里同步旋转候选元数据和引擎座位映射。
            let rows = order_rows(snapshot);
            let rows = if contests {
                rows.with_contests(&snapshot.candidate_contest)
            } else {
                rows
            };
            // 整池只比较 26 键上引擎多解的读法；键位网格的比较上限独立配置。
            let pool = if snapshot.key_grid.is_none() {
                reranker.sentence_pool()
            } else {
                reranker.grid_comparison_limit()
            };
            rerank_pick_within(
                reranker.as_mut(),
                &self.ai_context,
                snapshot.scheme,
                snapshot.answered_by_pinyin_fallback,
                &rows,
                pool,
            )
        };
        let Some(promote) = promote else {
            return false;
        };
        self.promote_row(promote)
    }

    /// 一句话开头单打一个音节、首选是句尾语气词时把它让开，规则见 `msime_engine::ordering::opening_particle_pick`。
    fn lift_opening_particle(&mut self) -> bool {
        if !self.cached.conversion.is_empty() || self.cached.caret_edit_suffix {
            return false;
        }
        let promote = {
            let snapshot = &self.cached;
            let count = snapshot.candidates.len();
            if count < 2
                || snapshot.candidate_sources.len() != count
                || snapshot.candidate_codes.len() != count
                || snapshot.candidate_answers_key.len() != count
                || snapshot.candidate_corrected.len() != count
            {
                return false;
            }
            opening_particle_pick(
                self.reranker.as_deref_mut(),
                &self.ai_context,
                snapshot.scheme,
                &order_rows(snapshot),
            )
        };
        promote.is_some_and(|promote| self.promote_row(promote))
    }

    /// 把 `promote` 旋到首位，并同步候选元数据和引擎座位映射。下标为 0 或越界时不动。
    pub(super) fn promote_row(&mut self, promote: usize) -> bool {
        let count = self.cached.candidates.len();
        if promote == 0 || promote >= count {
            return false;
        }
        let snapshot = &self.cached;
        if snapshot.candidate_sources.len() != count
            || snapshot.candidate_codes.len() != count
            || snapshot.candidate_annotations.len() != count
            || snapshot.candidate_positions.len() != count
            || snapshot.candidate_corrected.len() != count
            || snapshot.candidate_answers_key.len() != count
        {
            return false;
        }
        ensure_engine_order(&mut self.engine_order, count);
        let snapshot = &mut self.cached;
        rotate_to_front(&mut snapshot.candidates, promote);
        rotate_to_front(&mut snapshot.candidate_codes, promote);
        rotate_to_front(&mut snapshot.candidate_annotations, promote);
        rotate_to_front(&mut snapshot.candidate_sources, promote);
        rotate_to_front(&mut snapshot.candidate_positions, promote);
        rotate_to_front(&mut snapshot.candidate_corrected, promote);
        rotate_to_front(&mut snapshot.candidate_answers_key, promote);
        if snapshot.candidate_static_evidence.len() == count {
            rotate_to_front(&mut snapshot.candidate_static_evidence, promote);
        }
        if snapshot.candidate_contest.len() == count {
            rotate_to_front(&mut snapshot.candidate_contest, promote);
        }
        if snapshot.candidate_touch_supported.len() == count {
            rotate_to_front(&mut snapshot.candidate_touch_supported, promote);
        }
        if snapshot.candidate_confident_correction.len() == count {
            rotate_to_front(&mut snapshot.candidate_confident_correction, promote);
        }
        rotate_to_front(&mut self.engine_order, promote);
        true
    }

    /// 将领先的整句读法保持在顶部附近，其余读法移到列表末尾。
    ///
    /// 规则本身（保留几条整句读法、哪些算整句、为什么挪而不删）见 `msime_engine::ordering::runner_up_order`；这里只把排列同步应用到候选元数据和引擎座位映射上。
    pub(crate) fn demote_runner_up_readings(&mut self) -> bool {
        if !self.cached.conversion.is_empty() {
            return false;
        }
        let snapshot = &self.cached;
        let count = snapshot.candidates.len();
        if count < 2
            || snapshot.candidate_codes.len() != count
            || snapshot.candidate_annotations.len() != count
            || snapshot.candidate_sources.len() != count
            || snapshot.candidate_positions.len() != count
            || snapshot.candidate_corrected.len() != count
            || snapshot.candidate_answers_key.len() != count
        {
            return false;
        }
        // 引擎解码这张表时用的整句池：池让引擎挪过另一种切分的读法，降位才要连它们一起认（#10998）。键位网格的表不经整句池，与 `rerank` 一样给 0。
        let pool = if snapshot.key_grid.is_none() {
            self.sentence_pool()
        } else {
            0
        };
        let rows = order_rows(snapshot);
        // 引擎坐在第二位的纠错整句按引擎座位认：重排器把别的读法提到首位后它不再紧跟当前的第一条读法。表里没有纠错整句时不用看座位。
        let pinned = if snapshot
            .candidate_corrected
            .iter()
            .zip(&snapshot.candidate_sources)
            .any(|(&corrected, &source)| {
                corrected && source == msime_engine::ordering::LATTICE_SOURCE
            }) {
            if self.engine_order.len() == count {
                engine_seated_correction(snapshot.scheme, &rows, &self.engine_order)
            } else {
                let identity: Vec<usize> = (0..count).collect();
                engine_seated_correction(snapshot.scheme, &rows, &identity)
            }
        } else {
            None
        };
        let Some(order) = runner_up_order_pinned(
            snapshot.scheme,
            &rows,
            &snapshot.candidate_touch_supported,
            pool,
            pinned,
        ) else {
            return false;
        };
        self.apply_candidate_order(&order);
        true
    }

    /// 上屏后联想的词库续写交给逐键打分器排序，排序规则和「每次上屏只排一次」都在引擎里（`Session::order_prediction`）；没挂打分器、或打分器不在预算之内（[`Self::orders_prediction`]）时什么都不做。
    ///
    /// 在取快照之前做，引擎的行已经是最终顺序：座位就是引擎下标，选词照常按代次核对，插件的变换看到的也是排好的行。这次上屏的文字要等 [`Self::transition`] 才进 `ai_context`，所以上文只到这次上屏之前，引擎自己接上刚上屏的词；暂存的词段（`phrase_prefix`）会和这次的词一起上屏，接在上文末尾。
    pub(super) fn order_prediction(&mut self) {
        if !self.orders_prediction() {
            return;
        }
        let scorer = match (self.reranker.as_mut(), self.deferred_scorer.as_mut()) {
            (Some(scorer), _) => scorer,
            (None, Some(deferred)) => &mut deferred.scorer,
            (None, None) => return,
        };
        let before = if self.phrase_prefix.is_empty() {
            std::borrow::Cow::Borrowed(self.ai_context.as_str())
        } else {
            std::borrow::Cow::Owned(format!("{}{}", self.ai_context, self.phrase_prefix))
        };
        self.engine.order_prediction(scorer.as_mut(), &before);
    }
}

impl<E: InputEngine> Runtime<E> {
    /// Take a snapshot straight from the Engine, whose seats are still in the Engine's order.
    pub(super) fn load_snapshot(&mut self, snapshot: EngineSnapshot) {
        // An empty mapping means the cached order is the Engine's order; build it lazily only if
        // one of the presentation reorderings below actually moves a candidate.
        self.engine_order.clear();
        self.cached = snapshot;
        self.forget_inserted_rows();
    }
}

impl<E: InputEngine> Runtime<E> {
    /// 挂着的逐键打分器在上屏时同步排一池联想仍在逐键预算之内（[`CandidateScorer::scores_prediction_pool_within_keystroke_budget`]）。引擎的联想候选池按它开关。
    ///
    /// 延后到停顿的打分器（[`Self::set_deferred_scorer`]）也算：它只是不在每个字母键上跑，上屏时排一池联想仍是一次性的开销。不算的话，桌面把模型延后之后上屏后联想就不再按模型排，比挂在按键上时差。手机上延后的那一档只做过挂不挂的自测、不报在预算之内，照旧不排。
    pub(super) fn orders_prediction(&self) -> bool {
        self.prediction_scorer()
            .is_some_and(CandidateScorer::scores_prediction_pool_within_keystroke_budget)
    }

    /// 给上屏后联想排序的打分器：按键上挂着的那一个，没有时是延后到停顿的那一个。
    fn prediction_scorer(&self) -> Option<&dyn CandidateScorer> {
        self.reranker.as_deref().or_else(|| {
            self.deferred_scorer
                .as_ref()
                .map(|deferred| deferred.scorer.as_ref())
        })
    }

    /// 交给引擎拼整句时给前缀打分的模型：挂着的逐键打分器给出的那一份（[`CandidateScorer::sentence_scorer`]），没挂或它不给时为 `None`。
    pub(super) fn sentence_scorer(
        &self,
    ) -> Option<std::sync::Arc<dyn msime_engine::ordering::SentenceScorer>> {
        self.reranker
            .as_deref()
            .and_then(CandidateScorer::sentence_scorer)
    }

    /// 引擎每条切分至少解出的整句读法条数：挂着的逐键打分器报的 [`CandidateScorer::sentence_pool`]；没挂或它报 0 时引擎照默认条数，候选与不挂打分器的宿主逐行相同。
    pub(super) fn sentence_pool(&self) -> usize {
        self.reranker
            .as_deref()
            .map_or(0, CandidateScorer::sentence_pool)
    }
}
