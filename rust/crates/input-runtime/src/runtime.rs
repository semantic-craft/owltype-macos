//! `Runtime`: the orchestration between keystrokes, the engine, and everything the
//! providers return asynchronously.

use super::*;
use msime_engine::ordering::{
    apply_order_with, engine_seated_correction, ensure_engine_order, opening_particle_pick,
    rerank_needs_model, rerank_pick, rerank_pick_cancellable, rerank_pick_within, rotate_to_front,
    runner_up_order_pinned, CandidateScorer, ParallelOrderRows, SentenceScorer, StaticEvidence,
};
use msime_engine::touch::{KeyGeometry, KeyTouch};
// 排序决策搬进了 `msime_engine::ordering`；`tests.rs` 仍按原来的 crate 内名字引用这几项，这里为它们重新导出。
#[cfg(test)]
pub(crate) use msime_engine::ordering::{
    reorders_candidates as runtime_reorders_candidates, LATTICE_SOURCE,
};
use msime_engine::SchemeType;
use std::collections::HashSet;
use std::sync::Arc;

mod glide_selection;
mod jianpin_slash;
#[path = "runtime/providers/multilingual.rs"]
mod multilingual;
pub(crate) mod transform;

/// Host preferences that affect candidate movement and automatic selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidatePreference {
    Vertical(bool),
    WubiAutoCommitUnique(bool),
    WubiFifthCodeTopCommit(bool),
}

pub enum Action {
    ResetCache,
    Character {
        value: u8,
        shift: bool,
    },
    Punctuation(u8),
    /// Finish the highlighted composition and append the literal ASCII mark.
    /// Linux uses this when IBus surrounding text says smart punctuation
    /// should stay ASCII; the Engine's normal punctuation table remains
    /// authoritative for every other punctuation action.
    PunctuationAscii(u8),
    Command(Command),
    SegmentBackspace,
    SegmentMoveLeft,
    SegmentMoveRight,
    Select(CandidateId),
    /// Select any candidate in the current Engine generation. This is reserved
    /// for hosts that explicitly requested [`Runtime::all_candidates`].
    SelectAnyCandidate(CandidateId),
    SelectEdge(CandidateId, CandidateEdge),
    PinCandidate(CandidateId),
    RemoveCandidate(CandidateId),
    FixCandidatePosition(CandidateId, u8),
    ClearCandidatePosition(CandidateId),
    ChooseNineKeySpelling(NineKeySpellingId),
    /// 14 键的一键，`a`–`z` 里这一组的任一字母（宿主约定送首字母）。不在 14 键下时不处理。
    GridKey(u8),
    /// 十四／十八键网格辅助码：放下分隔符、追加整组或确定字母、清除（`msime_engine::Session::grid_helpcode`）。放下分隔符后 [`Action::GridKey`] 一律不处理，字母键改送 `GridHelpcodeOp::Group`（十八键双拼的横滑送 `Exact`）；整串解释仍走 [`Action::ChooseNineKeySpelling`]。
    GridHelpcode(GridHelpcodeOp),
    /// 九宫格候选的筛选：只留单字，以及首字笔顺的前缀（`hspnz`，空表示不按笔画）。没有九宫格组字时不处理。
    SetNineKeyFilter {
        single_character: bool,
        strokes: String,
    },
    /// 滑过字母键的一笔，用宿主自己的坐标。
    Glide {
        keyboard: Box<GlideKeyboard>,
        points: Vec<GlidePoint>,
        bilingual: bool,
    },
    SelectHighlighted,
    Finish,
    /// 焦点即将离开，宿主替用户结束组字（命令 20）。同 [`Action::Finish`]，只有一处不同：高亮行是插件指令行（来源 14）时原样上屏预编辑串（`/uuid`），因为这一次用户没在看候选窗。按键结束（`Finish`、标点）照旧上屏高亮行，和 `/rq` 一致。
    FinishOnFocusLoss,
    NextPage,
    PreviousPage,
    NextCandidate,
    PreviousCandidate,
    FirstCandidate,
    LastCandidate,
    /// Home 键（命令 106）：高亮不在首选时回到首选，已经在首选、输入串可以编辑（没有打开的候选列表、不在整句改字）时把光标移到开头。由 [`Runtime::home_key_action`] 换成 [`Action::FirstCandidate`] 或 `MoveHome`，不会走到别处。
    FirstCandidateOrHome,
}

/// What one selection of a phrase-in-progress can be taken back to.
///
/// `word_before` is the whole held phrase as it stood before the selection, not just the piece it
/// added: the reference restores its accumulated word wholesale for the same reason - a selection
/// that recorded nothing sits between two that did, and only the whole word puts them all back.
pub(crate) struct PhraseSelection {
    pub(crate) word_before: String,
    pub(crate) reading: String,
    /// 选词时正在组字的网格；`None` 是 26 键组字。退格收回这次选词时按它把读音打回去：14 键的读音是组码字母，要从 `grid_key` 进，从 `character` 进会变成全拼 26 键的字母。
    pub(crate) grid: Option<KeyGrid>,
}

/// 延后到停顿的逐键打分器（[`Runtime::set_deferred_scorer`]），连同交给引擎束搜索的那一份包了预算的整句打分器。包装在挂上时只建一次：引擎按指针认打分器，换了指针就清掉模型分备忘，分片重解就接不上了。
struct DeferredScorer {
    scorer: Box<dyn CandidateScorer>,
    budgeted: Option<Arc<BudgetedSentenceScorer>>,
}

/// 一片停顿重解（[`Runtime::settle_deferred_scorer`]）里给束搜索打分的模型：到了这一片的时限就不再算，回一个空表。束搜索见分数个数不对就不给这一列加模型分、也不记备忘（`lattice::decode` 的 `BeamModel`），所以超时只让这一片的结果作废，打过的分都留着。
struct BudgetedSentenceScorer {
    now: Arc<dyn Fn() -> std::time::Instant + Send + Sync>,
    inner: Arc<dyn SentenceScorer>,
    deadline: std::sync::Mutex<Option<std::time::Instant>>,
    exhausted: std::sync::atomic::AtomicBool,
    scored_once: std::sync::atomic::AtomicBool,
    failed: std::sync::atomic::AtomicBool,
}

pub struct Runtime<E: InputEngine = Session> {
    pub(crate) engine: E,
    pub(crate) session: u64,
    pub(crate) generation: u64,
    pub(crate) focused: bool,
    pub(crate) page_size: usize,
    pub(crate) highlighted: usize,
    /// 双拼组字末尾按 `/` 转成超级简拼时，转换前的组字和宿主高亮的那一行（#10860，`jianpin_slash`）：退格撤回时高亮回到这一行，`//` 也从这一行上屏。
    pub(crate) jianpin_slash: Option<jianpin_slash::SlashHighlight>,
    /// 画在候选下面的释义，按候选文字记。「仅当前高亮」生效时这里只放不受范围限制的离线释义（宿主标了 `gloss` 的回答，以及不是高亮那一行的回答），候选词翻译放在 [`Self::highlight_translations`]。
    pub(crate) translations: HashMap<String, String>,
    /// 「仅当前高亮」生效时，高亮那一行收到的候选词翻译，按候选文字记，只画在高亮的那一行。高亮移开时保留，同一次组字里移回来不用再等回答；组字变化时和 [`Self::translations`] 一起清掉。
    pub(crate) highlight_translations: HashMap<String, String>,
    /// 候选词翻译开着且范围是「仅当前高亮」，由 host-api 按偏好设置，见 [`Self::set_translation_scope_highlighted`]。
    pub(crate) translation_scope_highlighted: bool,
    /// 宿主实际显示的一组候选（按宽度自适应排版的宿主，一行未必等于固定的一页）：设置时那一代和各座位的序号。
    /// 只对那一代有效；没设置或已过期时，选词快捷键和翻译查询仍按高亮所在的固定页。
    pub(crate) display_page: Option<(u64, Vec<usize>)>,
    pub(crate) cached: EngineSnapshot,
    /// The Engine's own index for each seat of `cached`.
    ///
    /// `rerank`, `demote_runner_up_readings` and `normalize_online_slots` reorder the cached list, but the Engine knows nothing of that and selects by its own order. Every call that names a candidate to the Engine goes through [`Self::engine_index`]; without it, an AI candidate seated in slot 1 committed whatever the Engine held at 1.
    pub(crate) engine_order: Vec<usize>,
    /// 在线候选座位整理的排列与固定英文临时缓冲，跨次刷新保留容量。
    pub(crate) online_order_scratch: Vec<usize>,
    pub(crate) online_fixed_english_scratch: Vec<usize>,
    /// 落定重排重放插件操作时的座位顺序比较缓冲，跨次调用保留容量。
    pub(crate) settled_order_scratch: Vec<usize>,
    pub(crate) snapshot_valid: bool,
    pub(crate) character_width: CharacterWidth,
    pub(crate) punctuation_marks: PunctuationMarks,
    pub(crate) touch_keyboard_layout: TouchKeyboardLayout,
    /// 触屏宿主注册的字母键几何（`msime_client_set_key_geometry`）。由 runtime 持有而不是只交给引擎：宿主空闲时会重建引擎（`replace_engine`），新引擎要重新拿到它，否则触点会悄悄失效。
    pub(crate) key_geometry: Option<Arc<KeyGeometry>>,
    /// 整个候选列表只给出一个词的完整五笔码，是否在第四键提交。
    ///
    /// *什么*算这种码由 Engine 判定（[`EngineSnapshot::wubi_unique_four_code`]）；提交它是宿主的事，因为提交要跨过平台自己的组字边界。只有用户要求时才关：关了以后词和其他候选一样留在候选列表里，由空格或数字键选走。
    pub(crate) wubi_auto_commit_unique: bool,
    /// 完整四码后再敲字母时，是否把首选顶上去、并把这个字母留作下一组开头。
    ///
    /// 默认开，与来源出厂一致，也是接入这个开关之前唯一可能的行为。关掉只在混输打开时生效：那个字母并进混输串；混输关掉时它无处容纳，仍按顶字上屏，一个键都不丢。
    pub(crate) wubi_fifth_code_top_commit: bool,
    pub(crate) wubi_candidate_selection:
        msime_client_core::preferences::WubiCandidateSelectionPreferences,
    /// 通用「二三候选」键（`second_third_candidate`）：组字时 `;` 选当前页第二个、`'` 选第三个。
    /// 宿主编排状态，与 `wubi_candidate_selection` 同在 `candidate_shortcut` 拦截。
    pub(crate) second_third_candidate:
        msime_client_core::preferences::SecondThirdCandidatePreferences,
    /// Whether the host draws a half-composed phrase itself instead of having it committed.
    ///
    /// Picking a candidate that consumes only part of the input leaves the Engine composing the
    /// rest, and it hands back the piece that was chosen. The reference keeps that piece inside its
    /// composition - `word_for_creating_word` is prepended to the reading and the caret is shifted
    /// past it - and commits the phrase as one piece when the composition ends. This runtime sent
    /// it to the document immediately, so half a phrase landed in the application while the user
    /// was still typing the rest of it.
    ///
    /// Off by default because a host that does not draw [`View::phrase_prefix`] would show nothing
    /// at all for that piece. Each host turns it on as it learns to draw it.
    pub(crate) phrase_preedit: bool,
    /// 普通退格在拼写末尾是否回退已选词段；分段删除不受此开关影响。
    pub(crate) backspace_reverts_selection: bool,
    /// 造词时按 Esc 是否只丢掉还没选的拼写、保留已经选好的词（Windows `input.escape_keeps_selected_word`）。默认关：Esc 连已选词一起丢掉，与旧行为一致。
    pub(crate) escape_keeps_selected_word: bool,
    /// 左右方向键在光标已经停在输入串端点、编辑器动不了它时改成移动候选高亮（偏好 `navigation.left_right`）。和 `backspace_reverts_selection` 一样是宿主状态：判断在 runtime 里做，宿主只照常发光标命令。
    pub(crate) left_right_navigation: bool,
    /// 候选窗是竖排：左右键与候选的排列方向垂直，只编辑输入串，`left_right_navigation` 不接管。由 host-api 按偏好 `candidate_layout` 设，只有桌面宿主会是竖排，触屏的候选栏总是横排。
    pub(crate) vertical_candidates: bool,
    /// 中文状态下首页最多展示几个英文候选（`mixed_input.first_page_count`，1–3）：在线座位整理时英文组在头段的留位数，第一行总能留位。
    pub(crate) english_first_page_count: usize,
    /// The piece already chosen for the phrase being composed, held back from the document.
    ///
    /// Non-empty while the Engine is still composing, and in one case after its reading is gone: a segment Backspace (Ctrl+Backspace) that empties a reading whose phrase still has a selection to take back leaves the phrase in the composition, as the reference's `keep_creating_word_after_empty_raw` does. A host must therefore count a non-empty [`View::phrase_prefix`] as a composition, alongside the reading and the candidates.
    pub(crate) phrase_prefix: String,
    /// One entry per selection that grew the held phrase, newest last.
    ///
    /// This is what lets the user go back: Backspace on the last of the reading puts the selection
    /// that consumed it back the way it was, instead of deleting a letter and ending the
    /// composition. The reference keeps the same stack in its Server
    /// (`CompositionState::selection_history`) and its two rules read exactly these fields.
    ///
    /// A selection that consumed no reading is not recorded, because there is nothing for it to
    /// restore - the same reason the reference refuses an empty `consumed_raw_input_with_cases`.
    pub(crate) phrase_selections: Vec<PhraseSelection>,
    /// Recently committed text, sent to the AI provider as context and pushed to the Engine as its rescoring context.
    ///
    /// The reference sends what the user has just written so a suggestion fits the sentence in progress. Every host but Linux left this empty, which made AI suggestions guess from the pinyin alone. The Engine's neural sentence association conditions on the same text, so every change here is mirrored with [`InputEngine::set_rescoring_context`]; without it the engine-side models ranked every sentence as if nothing had been written before it.
    pub(crate) ai_context: String,
    /// Reorders candidates the pinyin decoder assembled, when a host supplied a model.
    ///
    /// Absent unless a host calls [`Runtime::set_reranker`], and absent is the only state the
    /// hosts that ship no model ever see.
    pub(crate) reranker: Option<Box<dyn CandidateScorer>>,
    /// A second, larger model run once the user stops typing, when one is attached.
    ///
    /// Capacity is the most effective lever the model has — the 24M preset beats the 6.8M one by
    /// 49 points of top-1 on the harvested failure set — and it is also the one the keystroke path
    /// cannot afford: the same model measures p95 153ms against a 16ms frame, with the slowest
    /// keystroke at 342ms. Both numbers are real and they do not have to be reconciled, because
    /// they are answers to different questions. While the user is typing, the first row has to be
    /// plausible now; when the user stops to read the candidates, it has to be right. The fast
    /// model owns the first job and this one owns the second.
    pub(crate) settled_reranker: Option<Box<dyn CandidateScorer>>,
    /// 跑不进逐键预算的设备上，逐键打分器不挂在按键上，停在这里，等宿主停顿时由 [`Runtime::settle_deferred_scorer`] 拿去重解。与 `reranker` 不会同时有。
    deferred_scorer: Option<DeferredScorer>,
    /// 停顿重解解完以后，延后的打分器留在按键的位置上（`reranker`），直到下一次打字或上屏的 [`Runtime::dispatch`] 才放回 `deferred_scorer`（选读音、移动高亮这类派发不摘，见 `keeps_settled_deferred_scorer`），见 [`Runtime::settle_deferred_scorer`]。这时它的包装（每片的时间预算）也放在这里。
    deferred_mounted: Option<Option<Arc<BudgetedSentenceScorer>>>,
    /// Whether [`Runtime::rerank_settled`] runs the settled model: the product's desktop sentence model switch. On unless a host turns it off, so a caller that attaches a model and says nothing else gets it.
    pub(crate) settled_rerank_enabled: bool,
    // 开关和模型分别拥有不复用的身份，防止在途评分跨配置发布或恢复旧模型。
    settled_settings_epoch: Arc<()>,
    settled_model_epoch: Arc<()>,
    /// 最近一次 `dispatch` 或 `focus` 的旁路事实，见 [`DispatchFacts`]。
    pub(crate) facts: DispatchFacts,
    /// `facts.selection` 那个座位上候选的文本，用引擎调用之前的快照记下；没有选择时为空。`DispatchFacts` 要保持 `Copy`，文本单独放在这里，缓冲区在调用之间复用。
    pub(crate) selected_text: String,
    /// 混合行按语言段输出的简繁偏好与本次选择；普通候选保持原有宿主转换路径。
    pub(crate) multilingual_output: (
        bool,
        msime_client_core::chinese_conversion::TraditionalVariant,
    ),
    pub(crate) selected_multilingual: Option<multilingual::SelectedMultilingual>,
    /// 组字（预编辑、读音、光标、整句改字、暂存词段）每变一次加一。宿主在一次调用前后各读一次，不同就说明组字变了；只看 refresh 里的比较不够，暂存词段不经过引擎快照。
    pub(crate) composition_epoch: u64,
    /// 候选视图（列表、注释、来源、高亮、页、释义）每变一次加一。高亮移动和翻页在 refresh 之前就返回，所以单独计数。
    pub(crate) candidates_epoch: u64,
    /// 脚本插件的候选变换，见 `transform` 模块。只在桌面编译。
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        all(target_os = "linux", not(target_env = "ohos"))
    ))]
    pub(crate) plugins: transform::PluginState,
}

/// `SchemeType::Korean`: Hangul syllables that compose in the preedit, with no Chinese punctuation; the only candidates are the composing syllable's Hanja, in the Engine's table order, once the host asks for them.
pub const KOREAN_SCHEME: u8 = SchemeType::Korean as u8;

/// The traits of the scheme behind `scheme`, which the Engine reports as its `SchemeType` ordinal. Only the placeholder snapshot of a failed refresh carries an ordinal no scheme has; each caller decides what that placeholder means, the way the ordinal comparisons this replaces did.
fn scheme_type(scheme: u8) -> Option<SchemeType> {
    SchemeType::from_u8(scheme)
}

/// [`View::script_conversion`] for a scheme ordinal and local mode name.
pub(crate) fn script_conversion(scheme: u8, local_mode: &str) -> bool {
    scheme_type(scheme).is_some_and(SchemeType::script_conversion_applies)
        && !matches!(local_mode, "unicode" | "temporary_japanese")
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
}

mod dispatch;
#[path = "runtime/providers/online.rs"]
mod online;
mod paging;
mod preferences;
mod presentation;
mod punctuation;
mod refresh;
mod scoring;
mod selection;
mod shortcuts;
#[path = "runtime/providers/translations.rs"]
mod translations;
mod view;

#[cfg(test)]
pub(crate) use dispatch::{
    wubi_auto_commit_on_fourth_key, wubi_top_commit_on_next_key, WubiAutoCommitRequest,
    WubiTopCommitRequest,
};
#[cfg(test)]
pub(crate) use presentation::move_to_back;

pub use scoring::{
    score_settled_rerank, score_settled_rerank_cancellable, DeferredSettle, SettledRerankApplied,
    SettledRerankRequest, SettledRerankScore,
};

pub(crate) fn empty_result(handled: bool) -> EngineResult {
    EngineResult {
        handled,
        has_commit: false,
        commit: String::new(),
        diagnostic: String::new(),
    }
}

impl<E: InputEngine> Runtime<E> {
    /// `page_size` 既是分页，也作为首屏门槛交给引擎（`InputEngine::set_first_page_rows`），见 [`Self::set_page_size`]。
    pub fn new(engine: E, page_size: u8) -> Result<Self, RuntimeError> {
        Self::new_with_touch_layout(engine, page_size, TouchKeyboardLayout::default())
    }

    pub fn new_with_touch_layout(
        mut engine: E,
        page_size: u8,
        touch_keyboard_layout: TouchKeyboardLayout,
    ) -> Result<Self, RuntimeError> {
        if !(1..=MAX_CANDIDATE_PAGE_SIZE).contains(&page_size) {
            return Err(RuntimeError::InvalidPageSize);
        }
        // 引擎的首屏门槛和分页同源，建立时就交给它，不靠调用方在引擎选项里另设一份：只在 `set_page_size` 下发时，直接 `Runtime::new` 的示例、测试和评测工具分页是 9，引擎却停在 `prepare_options` 的默认 6 行，有 6 到 8 个精确同音词的输入首页和任何宿主都不一样。
        engine.set_first_page_rows(page_size.into());
        let session = NEXT_SESSION
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| RuntimeError::IdentityExhausted)?;
        let cached = engine.snapshot()?;
        Ok(Self {
            engine,
            session,
            generation: 0,
            ai_context: String::new(),
            reranker: None,
            settled_reranker: None,
            deferred_scorer: None,
            deferred_mounted: None,
            settled_rerank_enabled: true,
            settled_settings_epoch: Arc::new(()),
            settled_model_epoch: Arc::new(()),
            focused: false,
            page_size: page_size.into(),
            highlighted: 0,
            jianpin_slash: None,
            translations: HashMap::new(),
            highlight_translations: HashMap::new(),
            translation_scope_highlighted: false,
            display_page: None,
            // The initial snapshot is already in Engine order. Keep the mapping empty until a
            // presentation reorder actually needs it; engine_index falls back to the seat while
            // the list remains untouched.
            engine_order: Vec::new(),
            online_order_scratch: Vec::new(),
            online_fixed_english_scratch: Vec::new(),
            settled_order_scratch: Vec::new(),
            cached,
            snapshot_valid: true,
            character_width: CharacterWidth::Halfwidth,
            punctuation_marks: PunctuationMarks::default(),
            touch_keyboard_layout,
            key_geometry: None,
            wubi_auto_commit_unique: true,
            wubi_fifth_code_top_commit: true,
            wubi_candidate_selection: Default::default(),
            second_third_candidate: Default::default(),
            phrase_preedit: false,
            backspace_reverts_selection: true,
            escape_keeps_selected_word: false,
            left_right_navigation: false,
            english_first_page_count: 1,
            vertical_candidates: false,
            phrase_prefix: String::new(),
            phrase_selections: Vec::new(),
            facts: DispatchFacts::default(),
            selected_text: String::new(),
            multilingual_output: (false, Default::default()),
            selected_multilingual: None,
            composition_epoch: 0,
            candidates_epoch: 0,
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                all(target_os = "linux", not(target_env = "ohos"))
            ))]
            plugins: Default::default(),
        })
    }

    /// Put text into the committed context without typing it.
    ///
    /// The context a candidate is ranked against is whatever the user just committed, and it is
    /// what lets the model tell 会议 from 回忆. An evaluation harness has to be able to establish
    /// that context: replaying it as keystrokes would make each case depend on how well the
    /// *previous* sentence converted, which is precisely the confound a per-case measurement is
    /// supposed to remove. Bounded and focus-gated exactly as a real commit is, so a seeded
    /// session is indistinguishable from one that typed its way there.
    pub fn seed_context(&mut self, text: &str) {
        self.remember_commit(text);
    }

    /// Forget the committed text that candidates are ranked against, which [`Runtime::seed_context`] fills.
    ///
    /// [`Runtime::seed_context`] appends, exactly as a commit does, and cancelling a composition keeps what was committed before it. A harness that seeds a different context per case therefore has to clear it first, or every case is ranked against the tail of all the cases before it. The Engine's rescoring context is cleared with it, so both rankers start from the same empty sentence. The Engine's committed-word context is left alone: seeding never adds to it, so there is nothing of the seed's there to forget, unlike [`Runtime::focus`], which also ends real commits.
    pub fn clear_context(&mut self) {
        self.ai_context.clear();
        self.engine.set_rescoring_context("");
    }

    /// 注册或清除触屏宿主的字母键几何（`None` 清除），见 [`msime_engine::touch::KeyGeometry`]。只在布局变化时调用；引擎被替换后由 runtime 重新下发。不刷新候选。
    pub fn set_key_geometry(&mut self, geometry: Option<KeyGeometry>) {
        self.key_geometry = geometry.map(Arc::new);
        self.engine.set_key_geometry(self.key_geometry.clone());
    }

    /// 当前注册的几何代次，没有几何时为 `None`。只有测试用来核对注册和清除。
    #[cfg(test)]
    pub(crate) fn key_geometry_id(&self) -> Option<u32> {
        self.key_geometry.as_ref().map(|geometry| geometry.id())
    }

    /// 宿主按下点 (x, y) 落在 `key` 上的触点。代次 `geometry_id` 与当前注册的不符、坐标不是有限数、`key` 不在几何里时为 `None`，这一键就按没有触点打，与 `msime_client_character` 逐字节相同。
    pub fn key_touch(&self, key: u8, geometry_id: u32, x: f32, y: f32) -> Option<KeyTouch> {
        self.key_geometry
            .as_ref()
            .filter(|geometry| geometry.id() == geometry_id)?
            .touch(key, x, y)
    }

    /// 下一次派发的 `Action::Character` 的触点；派发完不论结果如何都要 `set_key_touch(None)`。引擎只把它交给 26 键双拼的小写字母和 `;`，其余入口一开头就丢掉它。
    pub fn set_key_touch(&mut self, touch: Option<KeyTouch>) {
        self.engine.set_key_touch(touch);
    }

    /// 移动引擎前缀解码的光标；`None` 恢复到组字末尾。候选可能随前缀改变，旧候选 ID 必须失效。
    pub fn set_caret(&mut self, caret: Option<usize>) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_caret(caret);
        self.refresh()
            .map_err(|error| RuntimeError::Engine(error.to_string()))
    }

    /// Raw offset consumed by the candidate decoder, floored to a complete pinyin unit.
    pub fn prefix_end(&self) -> usize {
        self.engine.prefix_end()
    }

    /// Original-cased raw input after the decoded prefix.
    pub fn pending_suffix(&self) -> String {
        self.engine.pending_suffix()
    }

    /// 换触屏的组码网格。九键要求全拼或注音，14 键要求全拼或五笔，十八键和九键双拼要求全拼，双拼 14 键和 18 键要求双拼；方案不符报 `InvalidNineKeyScheme`，组字中切换报 `CompositionActive`。
    pub fn set_key_grid(&mut self, grid: Option<KeyGrid>) -> Result<(), RuntimeError> {
        let scheme = scheme_type(self.cached.scheme);
        let supported = match grid {
            None => true,
            Some(KeyGrid::NineKey) => scheme.is_some_and(SchemeType::nine_key),
            // 五笔 14 键与全拼共用键面和组码，由引擎按方案分别解码。
            Some(KeyGrid::FourteenKey) => {
                matches!(scheme, Some(SchemeType::Quanpin | SchemeType::Wubi))
            }
            Some(KeyGrid::EighteenKey | KeyGrid::NineKeyShuangpin(_)) => {
                scheme == Some(SchemeType::Quanpin)
            }
            Some(KeyGrid::FourteenKeyShuangpin(_) | KeyGrid::EighteenKeyShuangpin(_)) => {
                scheme == Some(SchemeType::Shuangpin)
            }
        };
        if !supported {
            return Err(RuntimeError::InvalidNineKeyScheme);
        }
        if !self.is_idle() {
            return Err(RuntimeError::CompositionActive);
        }
        if self.cached.key_grid == grid {
            return Ok(());
        }
        self.advance()?;
        self.engine.set_key_grid(grid)?;
        self.refresh()
    }

    pub fn set_nine_key_enabled(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        if enabled && !scheme_type(self.cached.scheme).is_some_and(SchemeType::nine_key) {
            return Err(RuntimeError::InvalidNineKeyScheme);
        }
        if !self.is_idle() {
            return Err(RuntimeError::CompositionActive);
        }
        // 比的是网格而不只是九键：14 键开着时关九键也要真的关掉网格。
        if self.cached.key_grid == enabled.then_some(KeyGrid::NineKey) {
            return Ok(());
        }
        self.advance()?;
        self.engine.set_nine_key_enabled(enabled)?;
        self.refresh()
    }

    /// A held phrase counts as a composition even when its reading is empty.
    pub fn is_idle(&self) -> bool {
        self.snapshot_valid
            && self.phrase_prefix.is_empty()
            && self.cached.preedit.is_empty()
            && self.cached.editing_text.is_empty()
            && (self.cached.prediction || self.cached.candidates.is_empty())
    }

    /// 是否正显示上屏后联想。联想没有组字，[`Self::is_idle`] 照样为真；要等联想结束再做的事（例如重建 Engine）看这一项。
    pub fn shows_prediction(&self) -> bool {
        self.cached.prediction
    }

    /// 是否有组字：暂存词段、预编辑、读音或候选任一非空。
    ///
    /// 与 [`Self::is_idle`] 的区别是不看 `snapshot_valid`：一次失败的 refresh 让快照失效，但用户眼里并没有多出一段组字，生命周期核心据此判断组字开始和结束时不能把它算进去。
    pub fn has_composition(&self) -> bool {
        !self.phrase_prefix.is_empty()
            || !self.cached.preedit.is_empty()
            || !self.cached.editing_text.is_empty()
            || (!self.cached.prediction && !self.cached.candidates.is_empty())
    }

    /// 最近一次 `dispatch` 或 `focus` 里发生了什么，见 [`DispatchFacts`]。
    pub fn facts(&self) -> DispatchFacts {
        self.facts
    }

    /// 最近一次调用选中的候选的文本，和 [`DispatchFacts::selection`] 同生同灭；没有选择时为 `None`。脚本插件经 `read_commit` 读它。
    pub fn selected_text(&self) -> Option<&str> {
        self.facts
            .selection
            .is_some()
            .then_some(self.selected_text.as_str())
    }

    /// 组字的单调计数器，见字段说明。只比较相等与否，不解释数值。
    pub fn composition_epoch(&self) -> u64 {
        self.composition_epoch
    }

    /// 候选视图的单调计数器，见字段说明。
    pub fn candidates_epoch(&self) -> u64 {
        self.candidates_epoch
    }

    /// The host uses the generation to detect whether a deferred preference
    /// update changed the view after an input action.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Presentation-only resize; a live composition keeps its numeric key map.
    pub fn set_page_size(&mut self, page_size: u8) -> Result<(), RuntimeError> {
        if !(1..=MAX_CANDIDATE_PAGE_SIZE).contains(&page_size) {
            return Err(RuntimeError::InvalidPageSize);
        }
        if self.page_size == usize::from(page_size) {
            return Ok(());
        }
        if !self.is_idle() {
            return Err(RuntimeError::CompositionActive);
        }
        self.advance()?;
        self.page_size = page_size.into();
        // 引擎的首屏门槛问的是「首页放得下几行」，和分页同源。建立和换引擎时都下发过，这里改了分页不跟着下发，它就停在旧的那一份：每页从 6 改成 9 时，有 6 到 8 个精确同音词的输入整组补全词都被丢掉，而窗口其实有 9 个座位。
        self.engine.set_first_page_rows(page_size.into());
        Ok(())
    }

    /// Preserve the host handle/focus while invalidating every old candidate ID.
    /// Validate the replacement before changing any live state.
    ///
    /// `page_size` 同 [`Self::new`]：既是分页，也是交给新引擎的首屏门槛。
    pub fn replace_engine(&mut self, engine: E, page_size: u8) -> Result<(), RuntimeError> {
        self.replace_engine_with_touch_layout(engine, page_size, self.touch_keyboard_layout)
    }

    pub fn replace_engine_with_touch_layout(
        &mut self,
        mut engine: E,
        page_size: u8,
        touch_keyboard_layout: TouchKeyboardLayout,
    ) -> Result<(), RuntimeError> {
        if !(1..=MAX_CANDIDATE_PAGE_SIZE).contains(&page_size) {
            return Err(RuntimeError::InvalidPageSize);
        }
        if !self.is_idle() {
            return Err(RuntimeError::CompositionActive);
        }
        // 新引擎的首屏门槛同样跟着这一次的分页，理由见 `new_with_touch_layout`。
        engine.set_first_page_rows(page_size.into());
        let cached = engine.snapshot()?;
        self.advance()?;
        self.engine = engine;
        // The committed text belongs to the client, not the engine, so the replacement ranks against it as its predecessor did.
        self.engine.set_rescoring_context(&self.ai_context);
        // 键位几何同样属于宿主：布局没变，宿主不会重发。
        self.engine.set_key_geometry(self.key_geometry.clone());
        // 打分器挂在 runtime 上，新引擎同样要按它的速度决定多不多取联想的候选池。
        self.engine.set_prediction_pool(self.orders_prediction());
        self.engine.set_sentence_pool(self.sentence_pool());
        self.engine.set_sentence_scorer(self.sentence_scorer());
        self.load_snapshot(cached);
        self.snapshot_valid = true;
        self.page_size = page_size.into();
        self.highlighted = 0;
        self.touch_keyboard_layout = touch_keyboard_layout;
        Ok(())
    }

    /// The Engine's index for the candidate sitting at `seat` of the cached list. A seat past the end is passed through unchanged, so the Engine keeps answering for an empty page exactly as it did.
    fn engine_index(&self, seat: usize) -> usize {
        self.engine_order.get(seat).copied().unwrap_or(seat)
    }

    fn advance(&mut self) -> Result<(), RuntimeError> {
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or(RuntimeError::IdentityExhausted)?;
        Ok(())
    }

    fn bump_composition_epoch(&mut self) {
        self.composition_epoch = self.composition_epoch.wrapping_add(1);
    }

    fn bump_candidates_epoch(&mut self) {
        self.candidates_epoch = self.candidates_epoch.wrapping_add(1);
    }

    pub fn focus(&mut self, focused: bool) -> Result<Transition, RuntimeError> {
        self.facts = DispatchFacts::default();
        self.selected_text.clear();
        self.selected_multilingual = None;
        self.advance()?;
        // Invalidate the client before cancellation, including on engine failure.
        self.focused = false;
        // 获得焦点只重置组字，不送出旧词段；先清掉暂存和撤回记录，取消或刷新失败也不能在下一次聚焦时补交。
        if focused {
            self.phrase_selections.clear();
            if !self.phrase_prefix.is_empty() {
                self.phrase_prefix.clear();
                self.bump_composition_epoch();
            }
        }
        // A Korean syllable is text the user already wrote, not a reading still to be converted, so leaving the client commits it, as it does for every scheme that commits on blur; every other composition is cancelled. Attaching a client (`focused`) stays a pure reset: a syllable typed in the previous client must never be written into the new one.
        let commits_on_blur = !focused
            && scheme_type(self.cached.scheme).is_some_and(SchemeType::commits_on_blur)
            && !self.cached.dedicated_english
            && self.cached.local_mode == "none"
            && !self.cached.editing_text.is_empty();
        let commit_context = self.output_context();
        let result = if commits_on_blur {
            self.engine.finish(0)
        } else {
            self.discard_composition()
        };
        let may_commit = result
            .as_ref()
            .is_ok_and(|result| result.has_commit || (!focused && !self.phrase_prefix.is_empty()));
        let refresh_error = match self.refresh() {
            Ok(()) => None,
            Err(error) if may_commit => Some(error),
            Err(error) => return Err(error),
        };
        let mut result = result?;
        if let Some(error) = refresh_error {
            result.diagnostic = format!("Candidate refresh failed: {error}");
        }
        // 失焦时送出用户已经选好的暂存段；获得焦点时旧词段已丢弃，不会产生提交。
        self.hold_phrase_progress(false, false, false, false, "", &mut result);
        self.focused = focused;
        // A different client is a different sentence, so context never leaks
        // from one application into another. The Engine's committed-word context follows the same rule: the next word
        // no longer follows the last one, and no later pick may take back what a commit in the other client taught.
        self.ai_context.clear();
        self.engine.set_rescoring_context("");
        self.engine.reset_context();
        let mut transition = self.transition(result);
        if transition.commit.is_some() {
            transition.commit_context = Some(commit_context);
        }
        Ok(transition)
    }

    /// 丢弃组字。Cancel 对应用户按 Esc，有些方案里第一次 Cancel 会保留组字：开着可打开的候选列表（韩文汉字列表）时只关闭列表，越南文单词和藏文音节则退回原始按键。这时再发一次 Cancel 才把组字也丢掉。
    fn discard_composition(&mut self) -> Result<EngineResult, RuntimeError> {
        let result = self.engine.command(Command::Cancel)?;
        if scheme_type(self.cached.scheme).is_some_and(SchemeType::cancel_keeps_composition)
            && !self.engine.snapshot()?.editing_text.is_empty()
        {
            return self.engine.command(Command::Cancel);
        }
        Ok(result)
    }
}
