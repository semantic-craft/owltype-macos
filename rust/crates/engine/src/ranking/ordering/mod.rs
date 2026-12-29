//! 候选排序的唯一实现：句子模型重排、整句次选读法的后移，以及交给重排器的上文窗口。
//!
//! 这里只做决策，不碰候选数组：`rerank_pick` 返回应移到首位的下标，`runner_up_order` 返回一个排列（新座位 -> 旧座位）。`msime-input-runtime` 把结果同步应用到候选元数据和引擎座位映射上，网页引擎（`msime-engine-wasm`）也调用同一组函数，两处的排序因此不会各自漂移。
//!
//! 这是 msime 自己的产品胶水，不在引擎文档化的 API 里：第三方拿到的是引擎的原始顺序（核心 `Session` 的候选），要不要再排、怎么排由它自己决定。

use crate::SchemeType;

pub use chinese_ime_lm::{CandidateFacts, Reranker, SentenceModel, DICTIONARY_SOURCES};

pub use crate::scoring::{SentenceScorer, SentenceScorerHandle, StaticEvidence};

/// 排序决策要的模型能力：按上文给候选打逐字平均自然对数概率，以及模型一次能读多少字。
///
/// `rerank_pick` 只经这个接口用模型，所以随包的纯 Rust 句子模型（[`Reranker`]）和需要原生运行库的模型后端走同一套规则：裁决点、词网格分混合、词典首选的豁免都在这里，后端只管算分。引擎本身仍是纯 Rust，原生后端放在引擎之外的 crate 里实现这个接口。
pub trait CandidateScorer: Send {
    /// 模型一次能读的字数，上文和候选合计；[`rerank_context`] 按它截上文。
    fn context_length(&self) -> usize;

    /// 每个候选在 `context` 之后的逐字平均自然对数概率，顺序同 `candidates`。
    fn log_probabilities(&mut self, context: &str, candidates: &[&str]) -> Vec<f32>;

    /// Backends that can interrupt a batch override this for settled scoring.
    fn log_probabilities_cancellable(
        &mut self,
        context: &str,
        candidates: &[&str],
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<f32>> {
        if cancelled() {
            return None;
        }
        let scores = self.log_probabilities(context, candidates);
        (!cancelled()).then_some(scores)
    }

    fn best_where_cancellable(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: &dyn Fn(usize) -> CandidateFacts,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<usize> {
        if cancelled() {
            return None;
        }
        let best = self.best_where(context, texts, facts);
        best.filter(|_| !cancelled())
    }

    /// 在上屏的那一次派发里同步给一整池联想续写（[`prediction_order`]，最多 32 条）打分，是否仍在逐键 p95 ≤ 10 ms 的预算之内。上屏也是一次按键，守同一条线。是的话 runtime 才打开引擎的联想候选池、让它排上屏后联想；不是的话联想与没挂打分器时逐行相同。
    ///
    /// 默认 `false`，后端要在这台机器上量过才报 `true`。随包的 [`Reranker`]（`model-v1`，纯 Rust 参考实现）不报：Pixel 3 XL 上它让每次上屏多花 p50 约 50 ms、p95 约 100–120 ms。ONNX Runtime 后端只在大模型过了宿主的自测预算时报（见 `OnnxScorer::fits_keystroke_budget`）：Mac 上 8x448 多花 p95 约 5 ms；退到 6x256 的老手机不报，Pixel 3 XL 上 6x256 多花 p95 13–14 ms。见 `.agents/notes/implemented/feature/2026-11-02-next-word-prediction-rerank.md`。
    fn scores_prediction_pool_within_keystroke_budget(&self) -> bool {
        false
    }

    /// 挂着这个打分器时，引擎每条切分至少解出几条整句读法给它比较（`Session::set_sentence_pool`）；0 是引擎的默认条数（6）。
    ///
    /// 默认 0：多比较几条要多花模型的时间，后端要在真实运行时里量过才报。随包的 [`Reranker`]（`model-v1`）不报，它在 Pixel 3 XL 上本来就超出逐键预算。ONNX Runtime 后端报宿主按这台机器的速度定下的池（`OnnxScorer::set_sentence_pool`，默认 [`SENTENCE_POOL`]）。
    fn sentence_pool(&self) -> usize {
        0
    }

    /// 键位网格静态证据分支比较的条数。默认 0，沿用九条；测量时可显式扩大窗口。
    fn grid_comparison_limit(&self) -> usize {
        0
    }

    /// 词网格整句之间比较时（[`rerank_pick`] 的静态证据分支），词网格逐字分在混合里的权重，模型逐字分占其余。默认 0.5，等权，是在随包 `model-v1` 上定的（`.agents/notes/implemented/bug-fix/2026-10-14-rerank-static-evidence.md`）。更准的模型可以让它少一些：ONNX Runtime 后端报 0.3，见 `.agents/notes/implemented/feature/2026-11-02-onnx-static-evidence-weight.md`。
    fn static_evidence_weight(&self) -> f64 {
        0.5
    }

    /// 上屏的文字变了（runtime 每次上屏、或宿主送来上文之后调），`context` 是此后按键时排序所依据的全部上文，尚未按 [`rerank_context`] 截短。按上文缓存模型状态的后端可以趁下一次按键之前在别的线程把它编码好，按键线程就不用等；默认什么都不做。这里不能同步做耗时的事：调用就在上屏那一次按键里。
    fn context_changed(&mut self, _context: &str) {}

    /// 挂着这个逐键打分器时，停顿后的落定重排（`Runtime::rerank_settled`）不再做：它逐键排出的顺序就是最终顺序。默认 `false`，随包的 [`Reranker`] 不报。ONNX Runtime 后端报 `true`：落定模型是随包的 `model-v1` 桌面版，比它弱，停顿后再排一遍只会把它选对的换掉——2026-11-03 在 typing-chat test 上，6x256 配 32 条首选 79.1%，加上落定重排降到 73.6%，与真实 macOS 输入法停顿后按空格量出的 73.2% 吻合（220 段里 192 段首选一字不差）。
    fn supersedes_settled_rerank(&self) -> bool {
        false
    }

    /// 交给引擎、在拼整句时给前缀打分的同一个模型（[`SentenceScorer`]）。默认 `None`：随包的 [`Reranker`] 不给，它跑不进束搜索每一列的预算。ONNX Runtime 后端给，共用同一个模型和前缀缓存。
    fn sentence_scorer(&self) -> Option<std::sync::Arc<dyn SentenceScorer>> {
        None
    }

    /// 模型认为应当提到首位的候选下标，`None` 为不动；规则同 [`Reranker::best_where`]：首行是可信的词典命中或首行不回答按键时不比较，只比较前 [`COMPARED_LIMIT`] 条回答按键的候选，少于两条不比较。
    fn best_where(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: &dyn Fn(usize) -> CandidateFacts,
    ) -> Option<usize> {
        let leader = facts(0);
        if texts.is_empty() || leader.trusted_dictionary_hit || !leader.answers_key {
            return None;
        }
        let mut considered = [0; COMPARED_LIMIT];
        let mut subset = [""; COMPARED_LIMIT];
        let mut count = 0;
        for index in (0..texts.len()).filter(|&index| facts(index).answers_key) {
            if count == COMPARED_LIMIT {
                break;
            }
            considered[count] = index;
            subset[count] = texts[index];
            count += 1;
        }
        if count < 2 {
            return None;
        }
        let scores = self.log_probabilities(context, &subset[..count]);
        if scores.len() != count {
            return None;
        }
        let mut best = 0;
        for slot in 1..count {
            if scores[slot] > scores[best] {
                best = slot;
            }
        }
        (best != 0).then(|| considered[best])
    }
}

/// [`CandidateScorer::best_where`] 最多比较几条回答按键的候选，与 [`Reranker::best_where`] 相同。
pub const COMPARED_LIMIT: usize = 9;

impl CandidateScorer for Reranker {
    fn context_length(&self) -> usize {
        Reranker::context_length(self)
    }

    fn log_probabilities(&mut self, context: &str, candidates: &[&str]) -> Vec<f32> {
        Reranker::log_probabilities(self, context, candidates)
    }

    // 随包模型沿用它自己的实现，行为与引入这个接口之前逐字相同。
    fn best_where(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: &dyn Fn(usize) -> CandidateFacts,
    ) -> Option<usize> {
        Reranker::best_where(self, context, texts, facts)
    }

    fn log_probabilities_cancellable(
        &mut self,
        context: &str,
        candidates: &[&str],
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<f32>> {
        Reranker::log_probabilities_cancellable(self, context, candidates, cancelled)
    }

    fn best_where_cancellable(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: &dyn Fn(usize) -> CandidateFacts,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<usize> {
        Reranker::best_where_cancellable(self, context, texts, facts, cancelled)
    }
}

/// `CandidateSource::Generated`: a whole-sentence path the word lattice assembled. The one source
/// whose members really are alternative readings of the same key.
pub const LATTICE_SOURCE: u8 = 8;

/// `CandidateSource::QuickPhrase`, `Emoji` and `Kaomoji`: entries a keyword finds in a catalog, listed in the catalog's order. They are not readings of the key, so the reranker neither compares them nor promotes them: typing `kiss` in kaomoji mode had the model seat the catalog's 646th entry, `French Kiss!(*￣(￣　*)`, above its first.
const CATALOG_SOURCES: [u8; 3] = [5, 6, 7];

/// `CandidateSource::AiSuggestion` 和已经不再产生的占位行 `AiPending`：在线座位规则（`normalize_online_slots`）总把 AI 行放回第一页最后一格和列表末尾，模型提它们也没用；更要紧的是，若让 AI 候选参与比较，它一到就可能抢走本来要提到首位的本地候选，回答到达时本地候选的次序就变了（#6888）。
const AI_SEAT_SOURCES: [u8; 2] = [3, 12];

/// `CandidateSource::EnglishDictionary`。混输英文只在拼音拆不开、英文完全匹配（或用户固定在第一位）时才由引擎放到首位，那是引擎有意的安排；句子模型读的是中文，不能因为英文行不算词典命中就把中文行转到它前面。这道检查不分方案和模式：只有英文行的列表（比如专用英文模式、临时英文）首行也是英文，同样不重排，这是有意的：模型读的是中文，比较英文行没有意义。
const ENGLISH_SOURCE: u8 = 4;

/// `CandidateSource::MixedJapanese`：日文混输行。它领先时是引擎判定拼音给不出整段的词，和领先的英文一样不重排；它在别的位置时也不让模型拿它比较、把它提到首位，句子模型读的是中文。
const MIXED_JAPANESE_SOURCE: u8 = 13;

/// 候选列表通常不超过一页；短列表的文本引用放在栈上，较大列表继续走堆缓冲。
const SMALL_RERANK_TEXTS: usize = 128;

/// 静态证据分支只比较前九条真正回答按键的候选。
const STATIC_RERANK_LIMIT: usize = 9;

/// 报这个数的逐键打分器（[`CandidateScorer::sentence_pool`]）挂着时，26 键全拼每条切分解出的整句读法条数（`Session::set_sentence_pool`），正好填满模型一次比较的条数。不挂时引擎只解 6 条，长句的比较位常有三条空着，而对的那句往往就排在第 7 到第 9 条：ctx-v1 的 dev 分句上，金标准出现在候选里的比例从 72.1% 到 75.6%，6x256 的首选从 65.7% 到 67.9%。更多的读法还会更准（解 32 条、比较 32 条是 72.3%），但模型的耗时随比较的条数增长，Pixel 3 XL 上 6x256 已经用到逐键预算的九成，所以只填满现有的比较位。见 `.agents/notes/implemented/feature/2026-11-02-sentence-pool-for-reranker.md`。
pub const SENTENCE_POOL: usize = STATIC_RERANK_LIMIT;

/// 打分器报的整句池最多这么大：静态证据分支一次比较的条数取 [`SENTENCE_POOL`]（九条）与池中较大的那个，放在栈上的数组按它开。
pub const MAX_SENTENCE_POOL: usize = 32;

/// 候选行不在任何窄裁决点上。
pub const CONTEST_NONE: u8 = 0;
/// 九宫格里固定在第 1 位的最近选择，和没有它时会领先的那条词典行。
pub const CONTEST_RECENCY: u8 = 1;
/// 九宫格首页里拼满读法、字数相同、权重相近的前两条词典行：同一串数字的另一个读音（监狱/教育），或者同音的另一个词（他/她）。
pub const CONTEST_RUNNER_UP: u8 = 2;

/// 最近选择要让位，模型给另一行的逐字平均自然对数概率得比它高出这么多。最近选择是用户上一次在同一串键上的选择，是不弱的证据，margin 为 0 时 dev 上一词一块聊天集反而变差；dev 上按事先写下的规则在 0、1、2 里选了 1，见 `.agents/notes/implemented/feature/2026-10-29-nine-key-model-contests.md`。
const RECENCY_MARGIN: f32 = 1.0;

/// 拼满读法的第二名要越过词典首选，逐字平均自然对数概率得比它高出这么多。首选的词频是模型没有的证据，dev 上 margin 0 在聊天集上变差；按事先写下的规则在 0、1 里选了 1。
const RUNNER_UP_MARGIN: f32 = 1.0;

/// 每种裁决点上挑战者要比首行高出多少（逐字平均自然对数）才换到首位；`None` 是没有这种裁决点。
fn contest_margin(kind: u8) -> Option<f32> {
    match kind {
        CONTEST_RECENCY => Some(RECENCY_MARGIN),
        CONTEST_RUNNER_UP => Some(RUNNER_UP_MARGIN),
        _ => None,
    }
}

/// The traits of the scheme behind `scheme`, which the Engine reports as its `SchemeType` ordinal. Only the placeholder snapshot of a failed refresh carries an ordinal no scheme has; each caller decides what that placeholder means, the way the ordinal comparisons this replaces did.
fn scheme_type(scheme: u8) -> Option<SchemeType> {
    SchemeType::from_u8(scheme)
}

/// Whether the runtime may reorder the scheme's candidate list (the sentence model and the runner-up demotion). A scheme whose selection goes straight to the document instead of being held as phrase progress (the Korean Hanja list) lists its table in frequency order, not readings of one sentence the model can compare, and that order is the one to keep.
pub fn reorders_candidates(scheme: u8) -> bool {
    scheme_type(scheme).is_none_or(SchemeType::holds_phrase_progress)
}

/// 方案的纠错行能不能被重排器提到首位。双拼的纠错整句不由重排器提到首位（#6034，引擎把它排在整句块之后），所以重排时它既不参与比较，也不让整张表失去词典命中的豁免；双拼触点纠错能不能坐首选只由引擎按 `TouchTuning::lead_margin` 决定（#10185，默认无穷大，即不坐）。全拼整串读不通时，纠错读法就是主读法，重排器照旧允许它领先；输入读得通、引擎另给的纠错整句由引擎按 `typo_lead_margin` 定座位，重排器只有达到 `CORRECTION_RERANK_MARGIN` 才提它（`typo_sentence_beside_literal`）。
fn corrections_may_lead(scheme: u8) -> bool {
    scheme_type(scheme) != Some(SchemeType::Shuangpin)
}

/// 原地应用排列，`order` 将每个新座位映射到旧座位。
///
/// 按循环交换候选所有权，不复制元素。记录已访问座位，让每条循环只遍历一次；
/// 短列表用栈缓冲，大列表才申请辅助缓冲，恒等排列直接返回。
pub fn apply_order<T>(items: &mut [T], order: &[usize]) {
    debug_assert_eq!(items.len(), order.len());
    apply_order_with(order, |left, right| items.swap(left, right));
}

/// 按排列的循环调用交换操作，让调用方同步移动多个并行数组。
///
/// `order` 必须是新座位到旧座位的合法排列；交换操作涉及的数组长度必须与它一致。
/// 每条循环只遍历一次，共用访问标记缓冲，恒等排列不调用交换操作。
pub fn apply_order_with(order: &[usize], mut swap: impl FnMut(usize, usize)) {
    if order.iter().enumerate().all(|(seat, row)| seat == *row) {
        return;
    }
    let mut stack_visited = [false; 128];
    let mut heap_visited;
    let visited = if order.len() <= stack_visited.len() {
        &mut stack_visited[..order.len()]
    } else {
        heap_visited = vec![false; order.len()];
        &mut heap_visited[..]
    };
    for start in 0..order.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut current = start;
        while order[current] != start {
            let next = order[current];
            swap(current, next);
            visited[next] = true;
            current = next;
        }
    }
}

/// Keep the Engine-index mapping empty while the cached candidates are still in Engine order.
/// Reordering paths call this immediately before their first permutation, so ordinary keystrokes
/// avoid rebuilding an identity vector on every snapshot.
pub fn ensure_engine_order(engine_order: &mut Vec<usize>, count: usize) {
    if engine_order.len() == count {
        return;
    }
    engine_order.clear();
    engine_order.extend(0..count);
}

pub fn rotate_to_front<T>(items: &mut [T], index: usize) {
    items[..=index].rotate_right(1);
}

/// How far the context handed to a reranker moves at a time once it no longer fits the model.
pub const RERANK_CONTEXT_STEP: usize = 16;

/// The tail of the committed text a reranker should see, trimmed so the window holds still while a candidate grows.
///
/// The reranker keeps the model state for its prefix across keystrokes, keyed on the prefix tokens, and that cache is what keeps a keystroke inside a frame. It trims the context itself to leave room for the longest candidate, so left to do that, a context longer than the window slides by one character every time a candidate gains one — which is most keystrokes that complete a syllable. Every slide is a different prefix, so it reran the prefix and dropped every resume point with it, and a keystroke cost 20-45ms instead of about 1ms. Nothing showed it in a short test: the context only outgrows the window after a few sentences in one application, which is when "typing falls behind" was reported.
///
/// Trimming here, in steps, keeps the prefix identical until the longest candidate crosses a step, and the reranker then finds nothing further to trim because everything handed over already fits. A context that fits whole is handed over unchanged, so short contexts rank exactly as before.
pub fn rerank_context(context: &str, window: usize, longest: usize) -> &str {
    let room = window.saturating_sub(longest + 1);
    let keep = room / RERANK_CONTEXT_STEP * RERANK_CONTEXT_STEP;
    let count = context.chars().count();
    if count <= room {
        return context;
    }
    let skip = count - keep;
    context
        .char_indices()
        .nth(skip)
        .map_or("", |(start, _)| &context[start..])
}

/// 上屏后联想里词库续写的顺序：按模型给的「这一行接在上文后面」的总对数概率从高到低，返回排列（新座位 -> 旧座位），同分保持原来的词频顺序；少于两行或打不了分时为 `None`。
///
/// `context` 是上屏之前的文字连同刚上屏的词，按 [`rerank_context`] 截到模型读得下。用总分（逐字平均 × 字数）而不是逐字平均：联想要猜的是用户接下来真会打的那一段，总分让更长的续写为多出的每个字付出概率，不会因为每个字都顺就排到前面。离线可行性评测里同样从 32 条里挑，总分比平均分的首位命中高（单字上屏 16.7% 对 18.8%，两字以内 8.6% 对 9.3%），见 `.agents/notes/implemented/feature/2026-11-02-next-word-prediction-rerank.md`。
pub fn prediction_order(
    scorer: &mut dyn CandidateScorer,
    context: &str,
    rows: &[&str],
) -> Option<Vec<usize>> {
    if rows.len() < 2 {
        return None;
    }
    let longest = rows
        .iter()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0);
    let context = rerank_context(context, scorer.context_length(), longest);
    let scores = scorer.log_probabilities(context, rows);
    if scores.len() != rows.len() {
        return None;
    }
    let totals: Vec<f32> = scores
        .iter()
        .zip(rows)
        .map(|(mean, row)| {
            let total = mean * row.chars().count() as f32;
            if total.is_nan() {
                f32::NEG_INFINITY
            } else {
                total
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&left, &right| totals[right].total_cmp(&totals[left]));
    Some(order)
}

/// 排序决策读取的一行候选：文字、来源序号（`CandidateSource`），是否回答整个按键串，是否是纠错后的读法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderRow<'a> {
    pub text: &'a str,
    pub source: u8,
    pub answers_key: bool,
    pub corrected: bool,
}

impl StaticEvidence {
    fn mean(self) -> Option<f64> {
        (self.characters > 0)
            .then(|| self.log_prob_milli_nats as f64 / 1000.0 / self.characters as f64)
    }
}

/// 排序决策读取的候选行来源。连续的 `OrderRow` 数组和快照里的并行数组都可以实现它。
pub trait OrderRowSource<'a> {
    fn len(&self) -> usize;
    fn get(&self, index: usize) -> OrderRow<'a>;

    /// 没有静态证据的调用方继续使用原模型决策，不从来源或行位置猜一个分数。
    fn static_evidence(&self, _index: usize) -> Option<StaticEvidence> {
        None
    }

    /// 这一行所在的窄裁决点（`CONTEST_*`）；不标记的调用方永远是 `CONTEST_NONE`。
    fn contest(&self, _index: usize) -> u8 {
        CONTEST_NONE
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<'a> OrderRowSource<'a> for [OrderRow<'a>] {
    fn len(&self) -> usize {
        <[OrderRow<'a>]>::len(self)
    }

    fn get(&self, index: usize) -> OrderRow<'a> {
        self[index]
    }
}

impl<'a> OrderRowSource<'a> for Vec<OrderRow<'a>> {
    fn len(&self) -> usize {
        self.as_slice().len()
    }

    fn get(&self, index: usize) -> OrderRow<'a> {
        self[index]
    }
}

impl<'a, const N: usize> OrderRowSource<'a> for [OrderRow<'a>; N] {
    fn len(&self) -> usize {
        N
    }

    fn get(&self, index: usize) -> OrderRow<'a> {
        self[index]
    }
}

/// 为已有候选行附上可选的静态证据；长度不一致时整份证据失效。
pub struct ScoredOrderRows<'s, R: ?Sized> {
    rows: &'s R,
    evidence: &'s [Option<StaticEvidence>],
}

impl<'s, R: ?Sized> ScoredOrderRows<'s, R> {
    pub fn new(rows: &'s R, evidence: &'s [Option<StaticEvidence>]) -> Self {
        Self { rows, evidence }
    }
}

impl<'a, R: OrderRowSource<'a> + ?Sized> OrderRowSource<'a> for ScoredOrderRows<'_, R> {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn get(&self, index: usize) -> OrderRow<'a> {
        self.rows.get(index)
    }
    fn static_evidence(&self, index: usize) -> Option<StaticEvidence> {
        if self.evidence.len() != self.rows.len() {
            return None;
        }
        self.evidence.get(index).copied().flatten()
    }
    fn contest(&self, index: usize) -> u8 {
        self.rows.contest(index)
    }
}

/// 借用快照里的并行候选数组，避免排序前复制一份行数组。
pub struct ParallelOrderRows<'a> {
    texts: &'a [String],
    sources: &'a [u8],
    answers_key: &'a [bool],
    corrected: &'a [bool],
    static_evidence: Option<&'a [Option<StaticEvidence>]>,
    contests: Option<&'a [u8]>,
}

/// 找出实际交给模型比较的候选中最长的一行。
///
/// `Reranker::best_where` 只比较前九条回答当前按键的候选；比较集合之后的长候选不能影响上下文窗口，否则会让模型每次无关的长行出现时重建前缀。
fn longest_rerank_candidate<'a, R, F>(rows: &R, answers_key: &F, limit: usize) -> usize
where
    R: OrderRowSource<'a> + ?Sized,
    F: Fn(OrderRow<'a>) -> bool,
{
    (0..rows.len())
        .map(|index| rows.get(index))
        .filter(|row| answers_key(*row))
        .take(limit)
        .map(|row| row.text.chars().count())
        .max()
        .unwrap_or(0)
}

impl<'a> ParallelOrderRows<'a> {
    pub fn new(
        texts: &'a [String],
        sources: &'a [u8],
        answers_key: &'a [bool],
        corrected: &'a [bool],
    ) -> Self {
        Self {
            texts,
            sources,
            answers_key,
            corrected,
            static_evidence: None,
            contests: None,
        }
    }

    pub fn with_static_evidence(mut self, evidence: &'a [Option<StaticEvidence>]) -> Self {
        self.static_evidence = (evidence.len() == self.texts.len()).then_some(evidence);
        self
    }

    /// 附上引擎标的裁决点；长度和候选不一致时当作没有标记。
    pub fn with_contests(mut self, contests: &'a [u8]) -> Self {
        self.contests = (contests.len() == self.texts.len()).then_some(contests);
        self
    }
}

impl<'a> OrderRowSource<'a> for ParallelOrderRows<'a> {
    fn len(&self) -> usize {
        self.texts.len()
    }

    fn static_evidence(&self, index: usize) -> Option<StaticEvidence> {
        self.static_evidence?.get(index).copied().flatten()
    }

    fn contest(&self, index: usize) -> u8 {
        self.contests
            .and_then(|contests| contests.get(index).copied())
            .unwrap_or(CONTEST_NONE)
    }

    fn get(&self, index: usize) -> OrderRow<'a> {
        OrderRow {
            text: &self.texts[index],
            source: self.sources[index],
            answers_key: self.answers_key[index],
            corrected: self.corrected[index],
        }
    }
}

fn row_answers_key(scheme: u8, row: OrderRow<'_>) -> bool {
    row.answers_key
        && !CATALOG_SOURCES.contains(&row.source)
        && !AI_SEAT_SOURCES.contains(&row.source)
        && row.source != MIXED_JAPANESE_SOURCE
        && (corrections_may_lead(scheme) || !row.corrected)
}

/// 输入读得通时（`typo_sentence_beside_literal`），纠错整句在重排器的混合分（逐字自然对数）上要比最好的字面读法高出这么多，才能被提到首位。模型常觉得改出来的句子更通顺：不设门槛时 convert_eval 10396 条原句首选 0.858 → 0.843（「我的班不大」成了「我的办不到」），完全不让重排器提纠错句时打错集（5285 条）首选掉到 0.026，比没有合法拼音纠错的 develop（0.067）还低，因为纠错句多半靠重排器才坐上首位。扫 0、0.3、0.6、1.0、1.5：原句首选 0.843、0.850、0.854、0.857、0.858，打错集首选 0.212、0.210、0.203、0.190、0.169。1.5 时原句相对 develop 丢 5 条、得 9 条，1.0 时丢 16 条、得 9 条。
pub(crate) const CORRECTION_RERANK_MARGIN: f64 = 1.5;

fn any_corrected_key<'a, R: OrderRowSource<'a> + ?Sized>(scheme: u8, rows: &'a R) -> bool {
    corrections_may_lead(scheme)
        && (0..rows.len()).any(|index| rows.get(index).corrected)
        && !typo_sentence_beside_literal(scheme, rows)
}

/// 表里既有字面整句又有纠错整句，说明输入读得通、引擎另外给了改正。引擎先按分差确定座位，重排器只在有静态证据且混合分达到 `CORRECTION_RERANK_MARGIN` 时提升纠错句；纠错句不撤销词典首选的豁免。整串读不通、词网格读法全是纠错读法时不算，那时照旧交给重排器比较。
fn typo_sentence_beside_literal<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &'a R,
) -> bool {
    if !corrections_may_lead(scheme) {
        return false;
    }
    let mut literal = false;
    let mut corrected = false;
    for index in 0..rows.len() {
        let row = rows.get(index);
        if row.source == LATTICE_SOURCE {
            if row.corrected {
                corrected = true;
            } else {
                literal = true;
            }
            if literal && corrected {
                return true;
            }
        }
    }
    false
}

/// 判断 `rerank_pick` 是否需要运行模型，提前拒绝时宿主无需把停顿模型移出会话线程。
///
/// 韩文汉字候选按单音节词频排表，不能用中文模型评分。五笔码表回答的列表先排表码行，
/// 再追加拼音纠错行；若让纠错规则撤销表码首选的豁免，就会把 `dyn` 的「态」挤到
/// `dynn` 的「太快」之后。只有完全由拼音兜底回答的五笔列表才按拼音重排。
pub fn rerank_needs_model<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: &'a R,
) -> bool {
    if !reorders_candidates(scheme) {
        return false;
    }
    if scheme_type(scheme) == Some(SchemeType::Wubi) && !answered_by_pinyin_fallback {
        return false;
    }
    if rows.len() < 2 {
        return false;
    }
    let leader = rows.get(0);
    // 引擎让英文或日文混输行领先的列表原样保留，见 `ENGLISH_SOURCE`、`MIXED_JAPANESE_SOURCE`。
    if matches!(leader.source, ENGLISH_SOURCE | MIXED_JAPANESE_SOURCE) {
        return false;
    }
    // 首行不回答当前按键时，上游同样拒绝比较，无需准备模型输入。
    if !row_answers_key(scheme, leader) {
        return false;
    }
    // 引擎让纠错整句坐了首位（胜过字面整句很多），不再交给模型。
    if leader.corrected && typo_sentence_beside_literal(scheme, rows) {
        return false;
    }
    if contest_rows(scheme, rows, &mut [0; CONTEST_LIMIT]).is_some() {
        return true;
    }
    // 词典命中携带当前按键的词频；全拼出现任何纠错行时，这份依据不再可信，
    // 整表撤销豁免。双拼纠错行不许领先，也不撤销词典首选的豁免。
    let corrected_key = any_corrected_key(scheme, rows);
    let trusted_leader = DICTIONARY_SOURCES.contains(&leader.source) && !corrected_key;
    !trusted_leader
}

/// rerank() 的决策部分：返回应当移到首位的行下标；None 表示不动。
///
/// `scheme` 是 `SchemeType` 序号；不允许重排的方案（韩文汉字表）返回 None，五笔且 `!answered_by_pinyin_fallback` 时返回 None，行数 < 2 时返回 None，首行是英文时返回 None。打分器要续用跨按键的缓存，因此取 `&mut`。
pub fn rerank_pick<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: &'a R,
) -> Option<usize> {
    let pool = reranker.sentence_pool();
    rerank_pick_within(
        reranker,
        context,
        scheme,
        answered_by_pinyin_fallback,
        rows,
        pool,
    )
}

/// Run the settled decision without publishing a partially scored batch.
pub fn rerank_pick_cancellable<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: &'a R,
    cancelled: &dyn Fn() -> bool,
) -> Option<usize> {
    let pool = reranker.sentence_pool();
    rerank_pick_inner(
        reranker,
        context,
        scheme,
        answered_by_pinyin_fallback,
        rows,
        pool,
        Some(cancelled),
    )
}

/// 同 [`rerank_pick`]，但静态证据分支比较几条由调用方给（`pool`，取它与九条中较大的那个，最多 [`MAX_SENTENCE_POOL`]）。引擎只在 26 键全拼上多解读法（`Session::set_sentence_pool`）；键位网格使用打分器单独给出的比较上限。
pub fn rerank_pick_within<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: &'a R,
    pool: usize,
) -> Option<usize> {
    rerank_pick_inner(
        reranker,
        context,
        scheme,
        answered_by_pinyin_fallback,
        rows,
        pool,
        None,
    )
}

fn rerank_pick_inner<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    rows: &'a R,
    pool: usize,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Option<usize> {
    if !rerank_needs_model(scheme, answered_by_pinyin_fallback, rows) {
        return None;
    }
    let mut contested = [0; CONTEST_LIMIT];
    if let Some((count, margin)) = contest_rows(scheme, rows, &mut contested) {
        return pick_contest(
            reranker,
            context,
            rows,
            &contested[..count],
            margin,
            cancelled,
        );
    }
    let beside_literal = typo_sentence_beside_literal(scheme, rows);
    let answers_key = |row: OrderRow<'a>| row_answers_key(scheme, row);
    let literal_answers_key =
        |row: OrderRow<'a>| row_answers_key(scheme, row) && !(beside_literal && row.corrected);
    let corrected_key = any_corrected_key(scheme, rows);
    let limit = pool.clamp(STATIC_RERANK_LIMIT, MAX_SENTENCE_POOL);
    // 只有参与比较的候选需要占用模型上下文窗口。
    let longest = longest_rerank_candidate(rows, &answers_key, limit);
    let context = rerank_context(context, reranker.context_length(), longest);
    if rows.static_evidence(0).is_some() {
        let mut considered = [0; MAX_SENTENCE_POOL];
        let mut statik = [0.0; MAX_SENTENCE_POOL];
        let mut subset = [""; MAX_SENTENCE_POOL];
        if let Some(count) = fill_static_rerank_inputs(
            rows,
            answers_key,
            &mut considered[..limit],
            &mut statik[..limit],
            &mut subset[..limit],
        ) {
            let weight = reranker.static_evidence_weight();
            let neural = score_rerank_batch(reranker, context, &subset[..count], cancelled)?;
            if neural.len() == count {
                // 词网格逐字分与模型逐字分按打分器给的权重混合，两侧均为自然对数。
                let combined = |index: usize| {
                    statik[index] * weight + f64::from(neural[index]) * (1.0 - weight)
                };
                let mut best = 0;
                for index in 1..count {
                    if combined(index) > combined(best) {
                        best = index;
                    }
                }
                // 输入读得通时，纠错整句要比最好的字面读法高出 CORRECTION_RERANK_MARGIN 才能被提上来，见常量说明。
                if beside_literal && rows.get(considered[best]).corrected {
                    let literal = (0..count)
                        .filter(|&index| !rows.get(considered[index]).corrected)
                        .max_by(|&a, &b| combined(a).total_cmp(&combined(b)));
                    if let Some(literal) = literal.filter(|&literal| {
                        combined(best) < combined(literal) + CORRECTION_RERANK_MARGIN
                    }) {
                        best = literal;
                    }
                }
                // Readings that differ from the pick only in 他/她/它 are decided by the model alone; see differs_only_in_third_person.
                let leader = subset[best];
                for index in 0..count {
                    if neural[index] > neural[best]
                        && differs_only_in_third_person(subset[index], leader)
                    {
                        best = index;
                    }
                }
                return (best != 0).then(|| considered[best]);
            }
        }
    }
    with_row_texts(rows, |texts| {
        let facts = |index| CandidateFacts {
            answers_key: literal_answers_key(rows.get(index)),
            trusted_dictionary_hit: DICTIONARY_SOURCES.contains(&rows.get(index).source)
                && !corrected_key,
        };
        match cancelled {
            Some(check) => reranker.best_where_cancellable(context, texts, &facts, check),
            None => reranker.best_where(context, texts, &facts),
        }
    })
}

/// 两条读法是否只在第三人称代词「他」「她」「它」上不同（字数相同，其余逐字相同，至少有一处不同）。
///
/// 这几个字同音，词网格分不出来，只能按词频排，而词频说的是语料里哪个更常见，不是这句话指的是谁；该用哪一个只有上文知道。整句池里两条读法只差代词时，混合分里那 0.3 的词网格分只会把模型的判断往高频的「他」那边拉：2026-11-04 的聊天集里，「你记得跟她说谢谢」「她说上次你修好的那个灯」模型都选对了，混合后分别以 0.002 和 0.004 输给了「他」。所以这种情况下只看模型分。在 366 段带上文、含代词的聊天句（合成聊天开发集加单人聊天集）上，6x256 从 203 到 216（改对 20、改错 7，p = 0.019），8x448 从 226 到 235（改对 13、改错 4，p = 0.049）；整套单人聊天集（330 段）6x256 改对 2、改错 0，8x448 改对 0、改错 1；sentences 四套 1,580 句两个模型都一句没变。
pub fn differs_only_in_third_person(a: &str, b: &str) -> bool {
    let pronoun = |c: char| matches!(c, '他' | '她' | '它');
    let mut differs = false;
    let mut left = a.chars();
    let mut right = b.chars();
    loop {
        match (left.next(), right.next()) {
            (None, None) => return differs,
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) if pronoun(x) && pronoun(y) => differs = true,
            _ => return false,
        }
    }
}

/// 一句话开头单打一个音节、首选却是句尾语气词（`ma` 的「吗」、`ba` 的「吧」）时，该提到首位的那一行；不是这种情形时为 `None`。
///
/// 「吗」的词频是「妈」的 51 倍、「吧」比「爸」高两成，可这些词频几乎全来自句尾，句首单打 `ma` 想要的不会是「吗」。聊天记录（typing-chat-v1）里每段会话开头的「妈」52 次全被打成「吗」，而逐键模型碰不到它：词典首选是可信的，[`rerank_needs_model`] 不交给模型比较。这里只在 `lattice::decode::opens_sentence` 为真时动，首选让给第一页里第一个不是语气词、同样回答按键的单字词典行；挂着打分器时由它在这些单字里挑，每个字后面接上 [`OPENING_PAUSE`] 再比。句中照常（「好 | 吧」先上屏「好」再打 `ba`，要的就是「吧」）。
pub fn opening_particle_pick<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: Option<&mut (dyn CandidateScorer + '_)>,
    context: &str,
    scheme: u8,
    rows: &'a R,
) -> Option<usize> {
    if !reorders_candidates(scheme) || scheme_type(scheme) == Some(SchemeType::Wubi) {
        return None;
    }
    if rows.len() < 2 || !crate::scoring::opens_sentence(context) {
        return None;
    }
    let single = |text: &str| {
        let mut chars = text.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    let leader = rows.get(0);
    let particle = |c: char| crate::scoring::SENTENCE_ONLY_FINAL_PARTICLES.contains(&c);
    if !DICTIONARY_SOURCES.contains(&leader.source)
        || !row_answers_key(scheme, leader)
        || !single(leader.text).is_some_and(particle)
    {
        return None;
    }
    let mut considered = [0; COMPARED_LIMIT];
    let mut texts = [""; COMPARED_LIMIT];
    let mut count = 0;
    for index in 1..rows.len().min(COMPARED_LIMIT + 1) {
        let row = rows.get(index);
        if count < COMPARED_LIMIT
            && DICTIONARY_SOURCES.contains(&row.source)
            && row_answers_key(scheme, row)
            && single(row.text).is_some_and(|c| !particle(c))
        {
            considered[count] = index;
            texts[count] = row.text;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let Some(reranker) = reranker else {
        return Some(considered[0]);
    };
    // Each character is scored followed by a pause (OPENING_PAUSE), as the word it is about to stand for; see OPENING_PAUSE for why.
    let mut buffers = [[0u8; 8]; COMPARED_LIMIT];
    let mut lengths = [0usize; COMPARED_LIMIT];
    for slot in 0..count {
        let text = texts[slot];
        buffers[slot][..text.len()].copy_from_slice(text.as_bytes());
        buffers[slot][text.len()..text.len() + OPENING_PAUSE.len()]
            .copy_from_slice(OPENING_PAUSE.as_bytes());
        lengths[slot] = text.len() + OPENING_PAUSE.len();
    }
    let mut paused = [""; COMPARED_LIMIT];
    for slot in 0..count {
        paused[slot] = std::str::from_utf8(&buffers[slot][..lengths[slot]]).unwrap_or(texts[slot]);
    }
    let context = rerank_context(
        context,
        reranker.context_length(),
        1 + OPENING_PAUSE.chars().count(),
    );
    let scores = reranker.log_probabilities(context, &paused[..count]);
    if scores.len() != count {
        return Some(considered[0]);
    }
    let best = (1..count).fold(0, |best, slot| {
        if scores[slot] > scores[best] {
            slot
        } else {
            best
        }
    });
    Some(considered[best])
}

/// 句首单字交给逐键模型比较时，接在每个字后面的停顿。
///
/// 逐键模型给一个字的分是「下一个字是它」的概率，这个字作为更长的词开头的情形也算在里面：消息开头「马上……」「麻烦你……」很常见，「马」「麻」就沾了这些词的光，可用户单打 `ma` 再按空格，要的是一个单独成词的字。字后面接一个逗号再比，比的就是「这个字单独说完、停一下」的概率，「妈，」远比「麻，」常见。2026-11-04 换上聊天上文训练的 6x256（chinese-ime-lm rerank-v2）后，Mac 自动打字验收里会话开头的「妈」7 次有 3 次成了「麻」或「马」（模型只差 0.09 到 0.44）；离线用同样的上文重放，接上逗号再比，新旧 6x256 都是 7 次全对。只比单字不加停顿时，旧模型也只是险胜（领先 0.12 到 2.01）。
pub const OPENING_PAUSE: &str = "，";

/// 一次窄裁决最多比较几行：首页放得下的行数。
const CONTEST_LIMIT: usize = 9;

/// 首行带裁决标记、这种裁决点开着、同种标记又回答按键的行至少两条时，把它们的下标写进 `out`（首行在最前），返回条数和 margin。
fn contest_rows<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &'a R,
    out: &mut [usize; CONTEST_LIMIT],
) -> Option<(usize, f32)> {
    let kind = rows.contest(0);
    if kind == CONTEST_NONE {
        return None;
    }
    let margin = contest_margin(kind)?;
    let mut count = 0;
    for index in 0..rows.len() {
        if count == CONTEST_LIMIT {
            break;
        }
        if rows.contest(index) == kind && row_answers_key(scheme, rows.get(index)) {
            out[count] = index;
            count += 1;
        }
    }
    (count >= 2 && out[0] == 0).then_some((count, margin))
}

fn score_rerank_batch(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    texts: &[&str],
    cancelled: Option<&dyn Fn() -> bool>,
) -> Option<Vec<f32>> {
    match cancelled {
        Some(check) => reranker.log_probabilities_cancellable(context, texts, check),
        None => Some(reranker.log_probabilities(context, texts)),
    }
}

/// 只在被标记的几行之间让模型挑：挑战者的逐字平均对数概率比首行高出 `margin` 才提到首位。
fn pick_contest<'a, R: OrderRowSource<'a> + ?Sized>(
    reranker: &mut dyn CandidateScorer,
    context: &str,
    rows: &'a R,
    contested: &[usize],
    margin: f32,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Option<usize> {
    let mut texts = [""; CONTEST_LIMIT];
    let mut longest = 0;
    for (slot, &index) in contested.iter().enumerate() {
        texts[slot] = rows.get(index).text;
        longest = longest.max(texts[slot].chars().count());
    }
    let texts = &texts[..contested.len()];
    let context = rerank_context(context, reranker.context_length(), longest);
    let scores = score_rerank_batch(reranker, context, texts, cancelled)?;
    if scores.len() != texts.len() {
        return None;
    }
    let mut best = 0;
    for slot in 1..scores.len() {
        if scores[slot] > scores[best] {
            best = slot;
        }
    }
    (best != 0 && scores[best] - scores[0] > margin).then(|| contested[best])
}

fn fill_static_rerank_inputs<'a, R, F>(
    rows: &'a R,
    answers_key: F,
    considered: &mut [usize],
    statik: &mut [f64],
    subset: &mut [&'a str],
) -> Option<usize>
where
    R: OrderRowSource<'a> + ?Sized,
    F: Fn(OrderRow<'a>) -> bool,
{
    let mut count = 0;
    // 只和首选同样多字的读法比较：全拼整句一个字一个音节，字数不同就是同一串字母的另一种切法（`xian` 切成 `xi'an`）。那种读法要多出一个音节，词网格分已经说明它不像，模型却只看字，常把「要上线」换成「要上西安」。
    // 比较的窗口不变（前 `considered.len()` 条回答按键的行），只在窗口里跳过字数不同的：跳过的不能让窗口外更靠后的读法补进来。
    let mut width = None;
    let mut window = 0;
    for index in 0..rows.len() {
        let row = rows.get(index);
        if !answers_key(row) {
            continue;
        }
        if window == considered.len() {
            break;
        }
        window += 1;
        let characters = row.text.chars().count();
        if *width.get_or_insert(characters) != characters {
            continue;
        }
        considered[count] = index;
        statik[count] = rows.static_evidence(index)?.mean()?;
        subset[count] = row.text;
        count += 1;
    }
    (count >= 2).then_some(count)
}

fn with_row_texts<'a, R, T>(rows: &'a R, operation: impl FnOnce(&[&'a str]) -> T) -> T
where
    R: OrderRowSource<'a> + ?Sized,
{
    if rows.len() <= SMALL_RERANK_TEXTS {
        let mut texts = [""; SMALL_RERANK_TEXTS];
        for (index, text) in texts.iter_mut().enumerate().take(rows.len()) {
            *text = rows.get(index).text;
        }
        operation(&texts[..rows.len()])
    } else {
        let mut texts = Vec::with_capacity(rows.len());
        texts.extend((0..rows.len()).map(|index| rows.get(index).text));
        operation(&texts)
    }
}

/// demote_runner_up_readings() 的决策部分：返回 order（新座位 -> 旧座位）；恒等排列时返回 None。
///
/// Keep the leading sentence readings together near the top and move the rest of them behind the list.
///
/// The lattice searches several readings of the whole key so that something can choose between them. Leaving all of them at the front fills the candidate page with near-duplicate sentences and pushes the short candidates a user actually wants off it, which is why the search used to be pinned to a single path.
///
/// For a sentence of three or more characters the first page keeps three readings, seated together right after the first one, and only the rest are moved back. One reading was too few once the Google fallback stopped holding a second sentence seat: on sentences-neutral-v1 top5 fell to 0.615 and on sentences-v2 to 0.269 with the correct sentence sitting at reading two or three, and keeping three lifts them to 0.839 and 0.763 while quanpin-words-v1 top5 moves only from 0.940 to 0.938. Shorter readings still keep one, because two-syllable keys are where the runner-ups (倪好, 你号, 你毫 after 你好) push dictionary words off the page, and keeping three there costs words top5 two points.
///
/// They are moved rather than removed. Deleting them threw away the model's later choices, so a reading the model ranked fourth was unreachable even when it was right.
///
/// Only lattice readings are touched. An earlier version of this keyed on "any source that is not a dictionary", which is wrong twice over: a source number says which code produced a candidate, not that two candidates are spellings of one answer, and most of the other sources are plural by design — English words, emoji, kaomoji, quick phrases and AI suggestions all arrive as lists, and that version silently dropped all but one of each.
pub fn runner_up_order<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &R,
) -> Option<Vec<usize>> {
    runner_up_order_with(scheme, rows, &[])
}

/// [`runner_up_order`]，`touch_supported[i]` 为真的纠错行不算整句读法、留在引擎给的座位上。
///
/// 26 键双拼带着触点查出的表里，落点支持的纠错整句是按落点计过价的改正，不是同一串按键的又一种读法；把它当次选读法挪到表尾，它就几乎从不出现在第一页（双拼触点评测里能找到原句的纠错整句有九成排在表尾）。按行而不是按整张表判断：同一张表里还可能有别的纠错行（模糊音替代读法按平面表查出的纠错整句），它们没过落点的闸，照旧沉底。`touch_supported` 与 `rows` 等长，或者为空表示没有这样的行；长度对不上时整列作废。没有触点的表（桌面、实体键盘）照旧，结果逐字节不变。
pub fn runner_up_order_with<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &R,
    touch_supported: &[bool],
) -> Option<Vec<usize>> {
    runner_up_order_pooled(scheme, rows, touch_supported, 0)
}

/// [`runner_up_order_with`]，`pool` 是这张表解码时引擎拿到的整句池（`Session::set_sentence_pool`，runtime 按挂着的逐键打分器给，键位网格上是 0）。
///
/// 池超过默认条数时，全拼引擎把另一种切分的整句读法挪进主切分整句的座位，好让模型比较它们（`quanpin::series::defer_pooled_sentences`）；那种切分的音节数不同时（wenjian 的 wen'jian 和 wen'ji'an），读法字数也不同，只按第一条读法的字数认读法就一条也认不出来，模型比完以后它们原地留在词库词前面（#10998）。所以这时字数不同、同样读满整串的词网格行也算读法：排在最前的那一条坐到它后面最后一个读满整串的词库词之后，其余挪到表尾；第一条读法后面留的 `keep - 1` 条仍只从同字数的读法里取。没有池时引擎本来就把另一种切分的读法排在主切分的整串词之后，那里的第一条常常就是用户要的句子（chulia 的「处理啊」在第 6 位），这时照旧只按字数认，结果逐字节不变。取舍和评测见 `.agents/notes/implemented/bug-fix/2026-11-06-pooled-readings-of-other-segmentations.md`。
pub fn runner_up_order_pooled<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &R,
    touch_supported: &[bool],
    pool: usize,
) -> Option<Vec<usize>> {
    runner_up_order_pinned(scheme, rows, touch_supported, pool, None)
}

/// 引擎紧挨着第一条整句读法安放的全拼纠错整句现在在哪一格：胜过字面整句很多的坐在它前面（首位，`lattice::decode::LatticeOptions::typo_lead_margin`），明显胜过的坐在它后面（`quanpin::dictionary::TYPO_SECOND_SEAT_MARGIN`），其余的排在整句块之后。`engine_seats[i]` 是当前第 i 格在引擎原表里的座位；重排器把别的读法提到首位以后，那一行就不再紧跟当前的第一条读法，只能按引擎座位认。双拼的纠错句由引擎排在整句块之后（#6034），没有这个座位。长度对不上时为 `None`。
pub fn engine_seated_correction<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &R,
    engine_seats: &[usize],
) -> Option<usize> {
    let count = rows.len();
    if !corrections_may_lead(scheme) || engine_seats.len() != count {
        return None;
    }
    let first = (0..count)
        .filter(|&index| {
            let row = rows.get(index);
            row.source == LATTICE_SOURCE && !row.corrected
        })
        .map(|index| engine_seats[index])
        .min()?;
    (0..count).find(|&index| {
        let row = rows.get(index);
        row.source == LATTICE_SOURCE
            && row.corrected
            && (engine_seats[index] + 1 == first || engine_seats[index] == first + 1)
    })
}

/// [`runner_up_order_pooled`]，`pinned` 是 [`engine_seated_correction`] 找到的那一行：它不按读法降位，在第一条字面读法之前的坐首位、之后的坐第二位，并占掉一条留下的读法名额；读法按第一条字面读法的字数认。它不是同一串字母的又一种读法，而是对打错的改正；按读法降位会把它和其余读法一起挪走（字数不同时排到留下的读法后面，字数相同又超出名额时挪到表尾），手机候选栏上就看不到了。`pinned` 不是纠错的整句行时不起作用。
pub fn runner_up_order_pinned<'a, R: OrderRowSource<'a> + ?Sized>(
    scheme: u8,
    rows: &R,
    touch_supported: &[bool],
    pool: usize,
    pinned: Option<usize>,
) -> Option<Vec<usize>> {
    // The lattice runs from two syllables (a single syllable is never decoded), so a shorter candidate reached the list some other way and is not a reading of the same sentence. Japanese kana are the case that proves it: あ and ア are both Generated and both one character. Two rather than three because two-syllable keys are where the lattice's runner-up readings otherwise fill the first page ahead of dictionary words: on quanpin-words-v1 this moves two-syllable top5 from 0.883 to 0.924 with top1 unchanged.
    const SENTENCE_SYLLABLES: usize = 2;
    // From this many characters a reading is a sentence rather than a word, and the page keeps `SENTENCE_READINGS` of them.
    const LONG_SENTENCE_CHARACTERS: usize = 3;
    const SENTENCE_READINGS: usize = 3;

    // Korean Hanja rows are not lattice readings, and their table order is the one to keep.
    if !reorders_candidates(scheme) {
        return None;
    }
    let count = rows.len();
    if count < 2 {
        return None;
    }
    let touch_supported = if touch_supported.len() == count {
        touch_supported
    } else {
        &[]
    };
    let lattice = |index: usize, row: &OrderRow<'_>| {
        row.source == LATTICE_SOURCE
            && !(row.corrected && touch_supported.get(index).copied().unwrap_or(false))
    };
    let pinned = pinned.filter(|&index| {
        index < count && {
            let row = rows.get(index);
            row.source == LATTICE_SOURCE && row.corrected && lattice(index, &row)
        }
    });
    // 读法按第一条字面读法的字数认：坐首位的纠错句字数常和字面读法不同，按它认就一条字面读法也认不出来，整页都是不成句的读法。
    let width = (0..rows.len())
        .map(|index| (index, rows.get(index)))
        .find(|(index, row)| Some(*index) != pinned && lattice(*index, row))
        .map(|(_, row)| row.text.chars().count())?;
    if width < SENTENCE_SYLLABLES {
        return None;
    }
    let keep = if width >= LONG_SENTENCE_CHARACTERS {
        SENTENCE_READINGS
    } else {
        1
    };
    // Every lattice reading of the full key, in list order. The first stays where it is, the next `keep - 1` are seated right behind it, and the rest go to the back in their existing order. `keep` is at most three, so rescanning the rows costs less than allocating separate reading and membership arrays.
    let keep = if pinned.is_some() {
        (keep - 1).max(1)
    } else {
        keep
    };
    let seated = |index: usize| {
        let row = rows.get(index);
        Some(index) != pinned && lattice(index, &row) && row.text.chars().count() == width
    };
    // 整句池让引擎挪过座位时（见 [`runner_up_order_pooled`]），字数不同、同样读满整串的词网格行是另一种切分的读法。只有全拼和五笔的拼音回退走全拼引擎的整句池。
    let pooled = pool > crate::scoring::SENTENCE_PATHS
        && matches!(
            scheme_type(scheme),
            Some(SchemeType::Quanpin | SchemeType::Wubi)
        );
    let other_reading = |index: usize| {
        let row = rows.get(index);
        let characters = row.text.chars().count();
        pooled
            && Some(index) != pinned
            && row.answers_key
            && lattice(index, &row)
            && characters >= SENTENCE_SYLLABLES
            && characters != width
    };
    // 另一种切分里排在最前的读法留一条，坐到它后面最后一个读满整串的词库词之后，也就是没有整句池时引擎给它的位置；其余的和多出来的读法一起挪到表尾。
    let first_other = (0..count).find(|&index| other_reading(index));
    let anchor = first_other.and_then(|first| {
        (first + 1..count).rev().find(|&index| {
            let row = rows.get(index);
            row.answers_key && !row.corrected && DICTIONARY_SOURCES.contains(&row.source)
        })
    });
    // 按新顺序逐个交出旧座位。先走一遍只判断是不是恒等排列：常见的整句候选已经连续时直接返回，不为最终排列分配缓冲。
    let walk = |emit: &mut dyn FnMut(usize)| {
        let mut seated_seen = 0;
        for index in 0..count {
            if seated(index) {
                if seated_seen == 0 {
                    // 纠错句在第一条读法之前就坐首位，之后就坐第二位。
                    match pinned {
                        Some(pinned) if pinned < index => {
                            emit(pinned);
                            emit(index);
                        }
                        Some(pinned) => {
                            emit(index);
                            emit(pinned);
                        }
                        None => emit(index),
                    }
                    let mut kept = 1;
                    for next in index + 1..count {
                        if kept == keep {
                            break;
                        }
                        if seated(next) {
                            emit(next);
                            kept += 1;
                        }
                    }
                }
                seated_seen += 1;
                continue;
            }
            if Some(index) == pinned {
                continue;
            }
            if Some(index) == first_other {
                if anchor.is_none() {
                    emit(index);
                }
                continue;
            }
            if other_reading(index) {
                continue;
            }
            emit(index);
            if Some(index) == anchor {
                emit(first_other.expect("an anchor follows the first other reading"));
            }
        }
        let mut seated_seen = 0;
        for index in 0..count {
            if seated(index) {
                if seated_seen >= keep {
                    emit(index);
                }
                seated_seen += 1;
            } else if other_reading(index) && Some(index) != first_other {
                emit(index);
            }
        }
    };
    let mut output = 0;
    let mut identity = true;
    walk(&mut |index| {
        identity &= output == index;
        output += 1;
    });
    debug_assert_eq!(output, count);
    if identity {
        return None;
    }
    let mut order = Vec::with_capacity(count);
    walk(&mut |index| order.push(index));
    debug_assert_eq!(order.len(), count);
    Some(order)
}

#[cfg(test)]
mod tests;
