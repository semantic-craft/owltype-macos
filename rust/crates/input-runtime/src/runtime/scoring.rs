//! Own scorer lifetimes, deferred budgets and settled rerank transactions.

use super::presentation::order_rows;
use super::{
    rerank_needs_model, rerank_pick, rerank_pick_cancellable, Action, Arc, BudgetedSentenceScorer,
    CandidateScorer, DeferredScorer, EngineSnapshot, InputEngine, ParallelOrderRows, Reranker,
    Runtime, RuntimeError, SentenceScorer, Session, StaticEvidence,
};

/// 复制候选行，供停顿模型在会话线程之外评分。
struct SettledRerankRows {
    texts: Vec<String>,
    sources: Vec<u8>,
    answers_key: Vec<bool>,
    corrected: Vec<bool>,
    static_evidence: Vec<Option<StaticEvidence>>,
}

/// 脱离会话借用的停顿评分请求；模型随请求转移，必须经
/// [`Runtime::apply_settled_rerank`] 或 [`Runtime::discard_settled_rerank`] 归还。
pub struct SettledRerankRequest {
    generation: u64,
    settings_epoch: Arc<()>,
    model_epoch: Arc<()>,
    context: String,
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: SettledRerankRows,
    reranker: Box<dyn CandidateScorer>,
}

impl DeferredScorer {
    fn new(
        scorer: Box<dyn CandidateScorer>,
        now: impl Fn() -> std::time::Instant + Send + Sync + 'static,
    ) -> Self {
        let budgeted = scorer.sentence_scorer().map(|inner| {
            Arc::new(BudgetedSentenceScorer {
                now: Arc::new(now),
                inner,
                deadline: std::sync::Mutex::new(None),
                exhausted: std::sync::atomic::AtomicBool::new(false),
                scored_once: std::sync::atomic::AtomicBool::new(false),
                failed: std::sync::atomic::AtomicBool::new(false),
            })
        });
        Self { scorer, budgeted }
    }
}

impl BudgetedSentenceScorer {
    fn start(&self, slice: std::time::Duration) {
        *self
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (self.now)().checked_add(slice);
        self.exhausted
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.scored_once
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.failed
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// 去掉时限：解完后打分器留在按键位置上时用。
    fn unlimit(&self) {
        *self
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    fn exhausted(&self) -> bool {
        self.exhausted.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn failed(&self) -> bool {
        self.failed.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl SentenceScorer for BudgetedSentenceScorer {
    fn log_probabilities(&self, context: &str, candidates: &[&str]) -> Vec<f32> {
        if self.failed() {
            return Vec::new();
        }
        let deadline = *self
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // 解码前半段也占用墙钟；即使走到首个模型调用时已经超时，每片仍须至少算一次才能推进。
        let scored_once = self
            .scored_once
            .swap(true, std::sync::atomic::Ordering::Relaxed);
        if scored_once && deadline.is_some_and(|deadline| (self.now)() >= deadline) {
            self.exhausted
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return Vec::new();
        }
        let scores = self.inner.log_probabilities(context, candidates);
        if scores.len() != candidates.len() {
            self.failed
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        scores
    }
}

/// 一片停顿重解的结果，见 [`Runtime::settle_deferred_scorer`]。`moved` 是候选变了没有，变了宿主要重画。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredSettle {
    /// 解完了，或者不用解。
    Done { moved: bool },
    /// 这一片的模型时间用完了，候选还是停顿前的；没有新按键就再调一次。
    Continue { moved: bool },
}

/// 停顿重解解完后留在按键位置上的模型（[`Runtime::settle_deferred_scorer`]），这一派发是否留着它。
///
/// 留着的是不改输入串、不上屏、只在当前组字上操作的派发：九键和 14 键选读音、九宫格筛选、移动高亮和翻页、置顶、删词、固定位置。它们要么不重解，要么重解的还是同一串输入，打过的分都在引擎的备忘里；摘下模型会清掉引擎里按模型解出的整句缓存，接下来的解码按没有模型的顺序排，用户看到首选和次选来回换，下一次停顿才换回来。
///
/// 打字、删改、移动光标、滑行和上屏都摘：按键上不跑模型是挂延后模型的原因，上屏后剩下的组字和下一段输入一样要重新打分。
pub(super) fn keeps_settled_deferred_scorer(action: &Action) -> bool {
    matches!(
        action,
        Action::ChooseNineKeySpelling(_)
            | Action::SetNineKeyFilter { .. }
            | Action::NextPage
            | Action::PreviousPage
            | Action::NextCandidate
            | Action::PreviousCandidate
            | Action::FirstCandidate
            | Action::LastCandidate
            | Action::PinCandidate(_)
            | Action::RemoveCandidate(_)
            | Action::FixCandidatePosition(..)
            | Action::ClearCandidatePosition(_)
    )
}

/// 停顿重解开始前的候选视图，见 [`Runtime::publish_settled_view`]。
struct SettleBaseline {
    snapshot: EngineSnapshot,
    candidates_epoch: u64,
    composition_epoch: u64,
}

/// [`score_settled_rerank`] 产生的模型和待提升的候选行。
pub struct SettledRerankScore {
    generation: u64,
    cancelled: bool,
    settings_epoch: Arc<()>,
    model_epoch: Arc<()>,
    promote: Option<usize>,
    reranker: Box<dyn CandidateScorer>,
}

/// [`Runtime::apply_settled_rerank`] 对评分的发布结果。
pub struct SettledRerankApplied {
    /// 评分仍属于当前组字和配置；按键、开关或模型改变后为假且不重排。
    /// 为真表示本次组字已评分，无论顺序是否变化。
    pub current: bool,
    /// 已发布的候选顺序发生变化。
    pub moved: bool,
}

/// 计算 [`Runtime::begin_settled_rerank`] 取出的请求；拥有模型及候选副本，
/// 不访问会话，可以在任意线程调用。
pub fn score_settled_rerank(request: SettledRerankRequest) -> SettledRerankScore {
    score_settled_rerank_inner(request, None)
}

/// Stop stale scoring cooperatively, returning the model without a publishable result.
/// Once `cancelled` returns true it must stay true for this request.
pub fn score_settled_rerank_cancellable(
    request: SettledRerankRequest,
    cancelled: &dyn Fn() -> bool,
) -> SettledRerankScore {
    score_settled_rerank_inner(request, Some(cancelled))
}

fn score_settled_rerank_inner(
    mut request: SettledRerankRequest,
    cancelled: Option<&dyn Fn() -> bool>,
) -> SettledRerankScore {
    let promote = if !cancelled.is_some_and(|check| check()) {
        let rows = ParallelOrderRows::new(
            &request.rows.texts,
            &request.rows.sources,
            &request.rows.answers_key,
            &request.rows.corrected,
        )
        .with_static_evidence(&request.rows.static_evidence);
        match cancelled {
            Some(check) => rerank_pick_cancellable(
                request.reranker.as_mut(),
                &request.context,
                request.scheme,
                request.answered_by_pinyin_fallback,
                &rows,
                check,
            ),
            None => rerank_pick(
                request.reranker.as_mut(),
                &request.context,
                request.scheme,
                request.answered_by_pinyin_fallback,
                &rows,
            ),
        }
    } else {
        None
    };
    let cancelled = cancelled.is_some_and(|check| check());
    SettledRerankScore {
        generation: request.generation,
        cancelled,
        settings_epoch: request.settings_epoch,
        model_epoch: request.model_epoch,
        promote: if cancelled { None } else { promote },
        reranker: request.reranker,
    }
}

impl Runtime<Session> {
    /// Replace the keyboard scorer and publish a fresh candidate generation.
    pub fn set_live_reranker(&mut self, reranker: Option<Reranker>) -> Result<(), RuntimeError> {
        self.advance()?;
        self.set_reranker(reranker);
        self.refresh()
    }
}

impl<E: InputEngine> Runtime<E> {
    /// Attach a candidate reranker. Hosts load the model themselves, because where a model file
    /// lives is a packaging question that differs per platform and the runtime has no business
    /// guessing at it.
    pub fn set_reranker(&mut self, reranker: Option<Reranker>) {
        self.set_candidate_scorer(reranker.map(|r| Box::new(r) as Box<dyn CandidateScorer>));
    }

    /// 同 [`Runtime::set_reranker`]，挂任意实现了 [`CandidateScorer`] 的逐键打分器，比如需要原生运行库的模型后端。
    ///
    /// 挂上的打分器报 [`CandidateScorer::scores_prediction_pool_within_keystroke_budget`] 时，上屏后联想的词库续写也交给它排序（见 [`Self::order_prediction`]），引擎为此多取一池续写；拿掉打分器或它不报时，引擎只取 8 条，联想与没挂打分器时逐行相同。
    ///
    /// 同时拿掉延后的打分器（[`Self::set_deferred_scorer`]）：宿主关掉「增强」时调它传 `None`，停顿时也不能再跑模型。
    pub fn set_candidate_scorer(&mut self, scorer: Option<Box<dyn CandidateScorer>>) {
        self.deferred_scorer = None;
        self.deferred_mounted = None;
        self.mount_keystroke_scorer(scorer);
    }

    fn mount_keystroke_scorer(&mut self, scorer: Option<Box<dyn CandidateScorer>>) {
        self.reranker = scorer;
        self.engine.set_prediction_pool(self.orders_prediction());
        self.engine.set_sentence_pool(self.sentence_pool());
        self.engine.set_sentence_scorer(self.sentence_scorer());
    }

    /// 是否挂着逐键重排器，宿主据此在开关变化时挂上或移除。延后到停顿的模型（[`Self::set_deferred_scorer`]）也算：模型相同，只是改在停顿时运行。
    pub fn has_reranker(&self) -> bool {
        self.reranker.is_some() || self.deferred_scorer.is_some()
    }

    /// 挂一个只在停顿时用的逐键打分器，同时拿掉按键上的那一个。
    ///
    /// 逐键打分器每按一个键都要跑，还替引擎的束搜索给整句前缀打分（[`CandidateScorer::sentence_scorer`]），所以它决定的不只是顺序，还有哪些整句进得了候选。跑不进逐键预算的设备上（2026-11-04 华为畅享 90 Plus 上 6x256 整键 p95 19.5 ms，预算 10 ms），按键上不挂它，引擎照没有模型时那样解码；宿主停顿后调 [`Self::settle_deferred_scorer`]，它才挂上去、带着它把当前组字重解一遍。只在停顿时给候选换序（落定重排）不够：typing-chat-v1 整句打，换序只有 77.4%，重解与逐键一样是 85.2%。
    pub fn set_deferred_scorer(&mut self, scorer: Option<Box<dyn CandidateScorer>>) {
        self.set_deferred_scorer_with_clock(scorer, std::time::Instant::now);
    }

    pub(crate) fn set_deferred_scorer_with_clock(
        &mut self,
        scorer: Option<Box<dyn CandidateScorer>>,
        now: impl Fn() -> std::time::Instant + Send + Sync + 'static,
    ) {
        if self.reranker.is_some() {
            self.mount_keystroke_scorer(None);
        }
        self.deferred_mounted = None;
        self.deferred_scorer = scorer.map(|scorer| DeferredScorer::new(scorer, now));
        // 联想候选池跟着给联想排序的打分器走，延后的那一个也算（`orders_prediction`）。
        self.engine.set_prediction_pool(self.orders_prediction());
    }

    /// 是否挂着延后到停顿的打分器（[`Self::set_deferred_scorer`]），宿主的停顿调用据此走 [`Self::settle_deferred_scorer`]。
    pub fn has_deferred_scorer(&self) -> bool {
        self.deferred_scorer.is_some() || self.deferred_mounted.is_some()
    }

    /// 停顿重解解完后留在按键位置上的打分器放回延后的位置：下一次派发之前调，按键照旧不带模型。换打分器会清掉引擎的整句缓存，这时组字马上要变，本来也要重查。
    pub(super) fn unmount_deferred_scorer(&mut self) {
        let Some(budgeted) = self.deferred_mounted.take() else {
            return;
        };
        if let Some(scorer) = self.reranker.take() {
            self.deferred_scorer = Some(DeferredScorer { scorer, budgeted });
        }
        self.mount_keystroke_scorer(None);
    }

    /// 停顿时把延后的打分器（[`Self::set_deferred_scorer`]）挂上，带着它重解当前组字、照逐键时那样排好。一次只花大约 `slice` 的模型时间：
    ///
    /// - 解完了：候选换成模型排出的样子，返回 [`DeferredSettle::Done`]。打分器留在按键的位置上，到下一次打字或上屏的 [`Self::dispatch`] 才放回去（选读音、移动高亮、翻页这类不改输入串的派发不摘，候选照模型的顺序）：现在摘下会清掉引擎里这个组字的整句缓存，之后才到的云、AI 候选就插不进完整的列表。
    /// - 模型时间用完还没解完：这次解出的候选不完整，不用；摘下打分器、不带模型再解一遍，候选与停顿前相同，返回 [`DeferredSettle::Continue`]，宿主让排队的输入先走，没有新按键就再调一次。已经打过分的前缀记在引擎的备忘里（同一个包了预算的打分器，见 [`DeferredScorer`]），下一片不再算，每一片都往前推进，停顿之后再停顿也接着用。
    /// - 模型打不了分：同样丢弃未完成的结果，不带模型重解并返回 [`DeferredSettle::Done`]，结束本次停顿；下次停顿可以重试，空分不写入备忘。
    ///
    /// 整段组字的模型计算都挤到停顿时做：Mac（M1 Max）上 typing-chat-v1 整句一次解完 p50 24 ms，畅享 90 Plus 要慢五倍以上，一次做完会让停顿后紧接着的按键等上一两百毫秒。分片之后按键最多等一片。
    ///
    /// 没有延后的打分器、没有组字、正显示上屏后联想、整句改字、光标后编辑或用户已经移动了高亮时什么都不做：最后一条是因为重解会把高亮放回首选。
    ///
    /// 候选代次只在这一片改变了候选视图时推进（[`Self::publish_settled_view`]）：文字、来源、编码、注释等任何一项变了，停顿之前取到的候选身份都不能再选到新的座位上；什么都没变时代次不动，宿主手上的身份照旧有效，不必换视图（#11819）。
    pub fn settle_deferred_scorer(
        &mut self,
        slice: std::time::Duration,
    ) -> Result<DeferredSettle, RuntimeError> {
        if self.reranker.is_some()
            || self.is_idle()
            || self.cached.prediction
            || self.cached.dedicated_english
            || !self.cached.conversion.is_empty()
            || self.cached.caret_edit_suffix
            || self.highlighted != 0
        {
            return Ok(DeferredSettle::Done { moved: false });
        }
        if self.deferred_scorer.is_none() {
            return Ok(DeferredSettle::Done { moved: false });
        }
        // 代次耗尽时不能发布换过的视图：推进会失败，不推进又会让旧身份选到新座位。与落定重排一样不做（`settled_rerank_blocked`）。
        if self.generation == u64::MAX {
            return Err(RuntimeError::IdentityExhausted);
        }
        let Some(DeferredScorer { scorer, budgeted }) = self.deferred_scorer.take() else {
            return Ok(DeferredSettle::Done { moved: false });
        };
        let before = self.settle_baseline();
        // 换整句打分器时引擎清掉了缓存里的在线行（云、AI），宿主又不会为同一个查询再取一次：先从视图里记下，重解之后放回。
        let online: Vec<(String, u8)> = self
            .cached
            .candidates
            .iter()
            .zip(&self.cached.candidate_sources)
            .filter(|(_, &source)| {
                msime_engine::CandidateSource::from_u8(source)
                    .is_some_and(msime_engine::CandidateSource::is_online)
            })
            .map(|(text, &source)| (text.clone(), source))
            .collect();
        if let Some(budgeted) = &budgeted {
            budgeted.start(slice);
        }
        self.reranker = Some(scorer);
        self.engine.set_sentence_pool(self.sentence_pool());
        self.engine.set_sentence_scorer(
            budgeted
                .clone()
                .map(|budgeted| budgeted as Arc<dyn SentenceScorer>),
        );
        let decoded = self.engine.recompute_candidates();
        let failed = budgeted.as_ref().is_some_and(|budgeted| budgeted.failed());
        let complete = !failed
            && budgeted
                .as_ref()
                .is_none_or(|budgeted| !budgeted.exhausted());
        if decoded.is_ok() && complete {
            // 解完了：打分器留在按键的位置上，直到下一次打字或上屏的派发（`unmount_deferred_scorer`、`keeps_settled_deferred_scorer`）。现在摘下会清掉引擎里这个组字的整句缓存，之后才到的在线行就插不进完整的列表，自成一张只有在线行的表；留着时它插进模型排好的这一张，刷新也照模型的顺序。预算放开，这时再解码（在线行到了要刷新）不该半途停下。
            self.engine.restore_online_rows(&online);
            if let Some(budgeted) = &budgeted {
                budgeted.unlimit();
            }
            self.deferred_mounted = Some(budgeted);
            self.publish_settled_view(&before)?;
            return Ok(DeferredSettle::Done {
                moved: self.cached.candidates != before.snapshot.candidates,
            });
        }
        if let Some(scorer) = self.reranker.take() {
            self.deferred_scorer = Some(DeferredScorer { scorer, budgeted });
        }
        self.mount_keystroke_scorer(None);
        decoded?;
        // 引擎里现在是解了一半的候选，屏幕上还是停顿前的：不带模型再解一遍，让两边一致。
        self.engine.recompute_candidates()?;
        self.engine.restore_online_rows(&online);
        self.publish_settled_view(&before)?;
        let moved = self.cached.candidates != before.snapshot.candidates;
        Ok(if failed {
            DeferredSettle::Done { moved }
        } else {
            DeferredSettle::Continue { moved }
        })
    }

    /// 停顿重解的一片之后取新快照，候选视图变了才推进代次（[`Self::settle_deferred_scorer`]）。
    ///
    /// 「没变」比 `refresh` 里决定换不换视图的比较更严：整份引擎快照（包括评分证据、裁决点这些不画出来的列）逐项相同，候选视图计数（释义、插件标记、高亮）和组字计数都没动。这时每个座位上还是同一个词、同一个来源，旧身份选到的就是用户看到的那一个。
    fn publish_settled_view(&mut self, before: &SettleBaseline) -> Result<(), RuntimeError> {
        self.refresh()?;
        let held = self.cached == before.snapshot
            && self.candidates_epoch == before.candidates_epoch
            && self.composition_epoch == before.composition_epoch;
        if !held {
            self.advance()?;
        }
        Ok(())
    }

    /// 安装或移除停顿模型；替换后不得恢复在途评分携带的旧模型。
    pub fn set_settled_reranker(&mut self, reranker: Option<Reranker>) {
        self.set_settled_candidate_scorer(
            reranker.map(|r| Box::new(r) as Box<dyn CandidateScorer>),
        );
    }

    /// 同 [`Runtime::set_settled_reranker`]，挂任意实现了 [`CandidateScorer`] 的停顿打分器。
    pub fn set_settled_candidate_scorer(&mut self, scorer: Option<Box<dyn CandidateScorer>>) {
        self.settled_model_epoch = Arc::new(());
        self.settled_reranker = scorer;
    }

    /// 开关改变时作废在途评分，但保留模型，重新开启时不必加载。
    pub fn set_settled_rerank_enabled(&mut self, enabled: bool) {
        if self.settled_rerank_enabled != enabled {
            self.settled_settings_epoch = Arc::new(());
            self.settled_rerank_enabled = enabled;
        }
    }

    pub fn settled_rerank_enabled(&self) -> bool {
        self.settled_rerank_enabled
    }

    /// Re-rank the current candidates with the settled model, reporting whether the order moved. Nothing happens without an attached model or while the settled rerank is switched off.
    ///
    /// The host decides when this is: it owns the clock and already runs a settle timer for cloud candidates. The runtime has no timer of its own and should not grow one — a keystroke that arrives while this is deciding makes the whole answer stale, and only the host knows that a keystroke arrived.
    ///
    /// Returns false when nothing changed, so a host can skip redrawing the candidate window. A window that repaints identically on every pause is a flicker the user cannot explain.
    ///
    /// 本方法在调用线程运行模型；输入线程应使用 [`Runtime::begin_settled_rerank`] 和
    /// [`score_settled_rerank`] 异步计算，再经 [`Runtime::apply_settled_rerank`] 归还模型。
    pub fn rerank_settled(&mut self) -> bool {
        if self.settled_rerank_blocked() {
            return false;
        }
        self.snapshot_settled_seats();
        let marked = self.settled_highlight();
        std::mem::swap(&mut self.reranker, &mut self.settled_reranker);
        // 使用快速重排相同的后处理，保留固定席位。九宫格的裁决标记不交给落定模型，见 `rerank`。
        let moved = self.rerank(false);
        std::mem::swap(&mut self.reranker, &mut self.settled_reranker);
        self.finish_settled_presentation(moved, marked)
    }

    /// 后台评分可能改变顺序时取出停顿模型。
    ///
    /// `None` 保留模型，调用方可运行 [`Runtime::rerank_settled`] 完成无需模型的呈现整理。
    /// `Some` 转移模型所有权，但按键仍使用快速模型；调用方必须经
    /// [`Runtime::apply_settled_rerank`] 或 [`Runtime::discard_settled_rerank`] 归还。
    pub fn begin_settled_rerank(&mut self) -> Option<SettledRerankRequest> {
        if self.settled_rerank_blocked() || !self.settled_model_would_score() {
            return None;
        }
        self.snapshot_settled_seats();
        let generation = self.generation;
        let context = self.ai_context.clone();
        let scheme = self.cached.scheme;
        let answered_by_pinyin_fallback = self.cached.answered_by_pinyin_fallback;
        let texts = self.cached.candidates.clone();
        let sources = self.cached.candidate_sources.clone();
        let answers_key = self.cached.candidate_answers_key.clone();
        let corrected = self.cached.candidate_corrected.clone();
        let static_evidence = if self.cached.candidate_static_evidence.len() == texts.len() {
            self.cached.candidate_static_evidence.clone()
        } else {
            Vec::new()
        };
        let reranker = self.settled_reranker.take()?;
        Some(SettledRerankRequest {
            generation,
            settings_epoch: self.settled_settings_epoch.clone(),
            model_epoch: self.settled_model_epoch.clone(),
            context,
            scheme,
            answered_by_pinyin_fallback,
            rows: SettledRerankRows {
                texts,
                sources,
                answers_key,
                corrected,
                static_evidence,
            },
            reranker,
        })
    }

    /// 仅发布同一组字、开关与模型版本的评分；开关变化不推进可见候选的身份。
    pub fn apply_settled_rerank(&mut self, score: SettledRerankScore) -> SettledRerankApplied {
        let SettledRerankScore {
            generation,
            cancelled,
            settings_epoch,
            model_epoch,
            promote,
            reranker,
        } = score;
        let current = !cancelled
            && generation == self.generation
            && self.settled_rerank_enabled
            && Arc::ptr_eq(&settings_epoch, &self.settled_settings_epoch)
            && Arc::ptr_eq(&model_epoch, &self.settled_model_epoch);
        self.restore_settled_reranker(reranker, &model_epoch);
        if !current {
            return SettledRerankApplied {
                current: false,
                moved: false,
            };
        }
        // 评分期间用户仍可移动高亮，按发布前的实际选择恢复。
        let marked = self.settled_highlight();
        let moved = promote.is_some_and(|index| self.promote_row(index));
        SettledRerankApplied {
            current: true,
            moved: self.finish_settled_presentation(moved, marked),
        }
    }

    /// 放弃发布；模型未被替换或移除时才归还，关闭开关仍保留模型供下次使用。
    pub fn discard_settled_rerank(&mut self, score: SettledRerankScore) {
        self.restore_settled_reranker(score.reranker, &score.model_epoch);
    }

    fn settled_rerank_blocked(&self) -> bool {
        // 重排必须推进候选代次，避免旧身份选到新座位；代次耗尽时不得重排。
        !self.settled_rerank_enabled
            || self.settled_reranker.is_none()
            // 逐键打分器比落定模型强时，它排出的就是最终顺序，见 `CandidateScorer::supersedes_settled_rerank`。
            || self
                .reranker
                .as_deref()
                .is_some_and(CandidateScorer::supersedes_settled_rerank)
            || self.is_idle()
            || self.generation.checked_add(1).is_none()
            // 落定重排按座位挪行，插件插入的行没有引擎下标，会被当成引擎的候选挪走；有插入的行时不做。
            || self.has_inserted_rows()
            // 网格辅助码筛过的列表按匹配等级分组，落定模型不能跨组挪行。
            || self.cached.grid_helpcode_constrained
    }

    /// 判断是否需要模型前向计算；提前退出的情况可留在会话线程处理。
    fn settled_model_would_score(&self) -> bool {
        if !self.cached.conversion.is_empty() || self.cached.caret_edit_suffix {
            return false;
        }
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
        rerank_needs_model(
            snapshot.scheme,
            snapshot.answered_by_pinyin_fallback,
            &order_rows(snapshot),
        )
    }

    fn snapshot_settled_seats(&mut self) {
        // 脚本插件的操作只按候选身份重放，不运行脚本：停顿的时机不能透露给脚本。是否挪动按重放之后的座位比较。
        if !self.has_candidate_ops() {
            return;
        }
        let mut order = std::mem::take(&mut self.settled_order_scratch);
        self.copy_seat_order(&mut order);
        self.settled_order_scratch = order;
    }

    fn restore_settled_reranker(
        &mut self,
        reranker: Box<dyn CandidateScorer>,
        model_epoch: &Arc<()>,
    ) {
        if Arc::ptr_eq(model_epoch, &self.settled_model_epoch) && self.settled_reranker.is_none() {
            self.settled_reranker = Some(reranker);
        }
    }

    fn settled_highlight(&self) -> Option<(usize, String, Option<String>)> {
        if self.highlighted == 0 {
            return None;
        }
        Some((
            self.highlighted,
            self.cached.candidates.get(self.highlighted)?.clone(),
            self.cached.candidate_codes.get(self.highlighted).cloned(),
        ))
    }

    fn finish_settled_presentation(
        &mut self,
        rerank_moved: bool,
        marked: Option<(usize, String, Option<String>)>,
    ) -> bool {
        let mut moved = rerank_moved;
        moved |= self.demote_runner_up_readings();
        moved |= self.normalize_online_slots();
        if self.has_candidate_ops() {
            let marks_changed = self.transform_candidates();
            moved = marks_changed || !self.seat_order_matches(&self.settled_order_scratch);
        }
        if moved {
            self.snapshot_valid = true;
            // 用户还停在第一条时，落定重排换上来的词就是新的第一条。已经翻页或移动过高亮时，
            // 停在原来那一条上，不能弹回第一页。
            if let Some((previous_highlight, text, code)) = &marked {
                self.keep_highlight_on_same_candidate(*previous_highlight, text, code.as_deref());
            } else {
                self.highlighted = 0;
            }
            let _ = self.advance();
            self.bump_candidates_epoch();
        }
        moved
    }
}
impl<E: InputEngine> Runtime<E> {
    fn settle_baseline(&self) -> SettleBaseline {
        SettleBaseline {
            snapshot: self.cached.clone(),
            candidates_epoch: self.candidates_epoch,
            composition_epoch: self.composition_epoch,
        }
    }
}
