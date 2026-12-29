//! Shared scoring contracts used at both decode and final ranking time.

/// 引擎拼整句时给句子前缀打分的模型：给上文和一批文字，返回各自的逐字平均自然对数概率，顺序同 `candidates`，打不了分时返回空表。可以从任何线程调用，实现自己加锁。
///
/// 和 [`crate::ordering::CandidateScorer`] 的区别：那个在 runtime 里、最后从引擎给的整句里挑；这个交给引擎，在词网格的束搜索里每一列给假设打分，让模型看着像话的前缀留到后面，正确的整句不至于在半路被剪掉（`lattice::decode` 的 `BeamModel`）。只有挂上的逐键打分器给出它（[`crate::ordering::CandidateScorer::sentence_scorer`]）时引擎才用。
pub trait SentenceScorer: Send + Sync {
    fn log_probabilities(&self, context: &str, candidates: &[&str]) -> Vec<f32>;
}

/// 交给引擎的整句打分器，随每个请求带着（`QueryRequest::sentence_scorer`）。按指针比较：同一个打分器才算没变。
#[derive(Clone, Default)]
pub struct SentenceScorerHandle(pub Option<std::sync::Arc<dyn SentenceScorer>>);

impl PartialEq for SentenceScorerHandle {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for SentenceScorerHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(if self.0.is_some() {
            "SentenceScorerHandle(Some)"
        } else {
            "SentenceScorerHandle(None)"
        })
    }
}

/// 词网格的自然对数总分，去掉共同的音节奖励；保留整数毫 nat 与字数避免快照丢失精度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaticEvidence {
    pub log_prob_milli_nats: i64,
    pub characters: usize,
}

/// `query` 返回自然对数域的搭配强度；词格主分是 log10 口径，装配方乘
/// `f64::consts::LOG10_E`（= 1/ln(10)）换域，weight 才是纯标定系数。
/// 打分参数。默认 = 万象现行（`wanxiang.schema.yaml` 的 6/2/-14/-6/-100/-18），
/// 与旧版出厂模板 `config.default.toml` 的 `[association]` 键一致。octagram
/// 自身默认 `collocation_max_length=4`、`collocation_min_length=3`、
/// `collocation_penalty = non_collocation_penalty = -12`，我们不采用。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GramConfig {
    /// 上下文与词首各取 `collocation_max_length - 1` 个码点，上限 8。
    pub collocation_max_length: i32,
    /// 搭配长度（上下文现存码点数 + 命中键码点数）低于它时吃更狠的 weak 惩罚。
    pub collocation_min_length: i32,
    pub collocation_penalty: f64,
    /// 全部窗口未命中、上下文为空或模型无效时的常数分。
    pub non_collocation_penalty: f64,
    pub weak_collocation_penalty: f64,
    /// 句尾词的「词+$」rear 项惩罚。
    pub rear_penalty: f64,
}

impl Default for GramConfig {
    fn default() -> Self {
        Self {
            collocation_max_length: 6,
            collocation_min_length: 2,
            collocation_penalty: -14.0,
            non_collocation_penalty: -6.0,
            weak_collocation_penalty: -100.0,
            rear_penalty: -18.0,
        }
    }
}

/// 多字词每音节奖励，并扣一份作为每词插入代价。九宫格跨切分比较再扣音节奖励，保留已经计入的每词代价，见 `nine_key::comparable_weight`。
pub const PHRASE_LENGTH_BONUS: f64 = 20.0;

/// 只出现在句尾的语气词：`SENTENCE_FINAL_PARTICLES` 里去掉也常作叹词放在句首的那些（啊、呀、哦、哇）。
pub const SENTENCE_ONLY_FINAL_PARTICLES: &[char] =
    &['吧', '呢', '吗', '啦', '嘛', '呗', '咯', '喽'];

/// 上文为空，或者最后一个字是换行或句末标点：接下来打的是一句话的开头。没有组字时按的回车由 runtime 记成上文里的换行（`Runtime::remember_commit`）。
pub fn opens_sentence(context: &str) -> bool {
    context
        .trim_end_matches([' ', '\t'])
        .chars()
        .last()
        .is_none_or(|last| matches!(last, '\n' | '。' | '！' | '？' | '!' | '?' | '…'))
}

/// 产品路径每次解码留下的整句读法条数（`SentenceNgramTables::options`）。全拼在挂了逐键打分器时可以多解几条（`QuanpinDictionary::set_sentence_pool`）。
pub(crate) const SENTENCE_PATHS: usize = 6;
