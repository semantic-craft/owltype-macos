//! Prefix and tail inference, attention, and vocabulary projection.

use super::kernels::{
    dot, dot_i8, gelu_in_place, layer_norm_into, linear_into, softmax_in_place,
    split_qkv_with_suffix_into,
};
#[cfg(target_os = "macos")]
use super::{accelerate, ACCELERATE_MIN_ELEMENTS, MAX_VOCAB_BATCH};
use super::{
    Arc, Block, Cow, FeedForwardScratch, HiddenState, OnceLock, Prefix, SentenceModel, TailRun,
    TailStates, Tensor, TerminalState, BOS,
};
#[cfg(test)]
use super::{ATTENTION_POSITIONS, FORWARD_LAYERS, FORWARD_POSITIONS, VOCABULARY_PROJECTIONS};

impl SentenceModel {
    pub(super) fn embed(&self, tokens: &[u32], offset: usize) -> Vec<f32> {
        #[cfg(test)]
        FORWARD_POSITIONS.with(|count| count.set(count.get() + tokens.len()));
        let n_embd = self.config.n_embd;
        let mut x = vec![0.0; tokens.len() * n_embd];
        for (step, &token) in tokens.iter().enumerate() {
            let token = (token as usize).min(self.config.vocab - 1);
            let position = (offset + step).min(self.config.context - 1);
            let row = &mut x[step * n_embd..(step + 1) * n_embd];
            let position_row = &self.position[position * n_embd..(position + 1) * n_embd];
            self.token.embed_row(token, position_row, row);
        }
        x
    }

    /// Runs the prefix and keeps every layer's keys and values.
    pub(super) fn run_prefix(&self, tokens: &[u32]) -> Prefix<'static> {
        self.run_prefix_cancellable(tokens, &|| false)
            .expect("uncancellable prefix")
    }

    pub(super) fn run_prefix_cancellable(
        &self,
        tokens: &[u32],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<Prefix<'static>> {
        let n_embd = self.config.n_embd;
        let mut x = self.embed(tokens, 0);
        let mut feed_forward = FeedForwardScratch::default();
        let mut keys = Vec::with_capacity(self.blocks.len());
        let mut values = Vec::with_capacity(self.blocks.len());
        for (layer, block) in self.blocks.iter().enumerate() {
            if cancelled() {
                return None;
            }
            self.normalize_attention_into(&x, block, &mut feed_forward);
            self.qkv_into(block, &mut feed_forward);
            let (k, v) = split_qkv_with_suffix_into(
                &feed_forward.hidden,
                tokens.len(),
                n_embd,
                &[],
                &[],
                None,
                &mut feed_forward.normalized,
            );
            // 最后一层只消费末位置输出；所有位置的 KV 仍供后续候选使用。
            let first = if layer + 1 == self.blocks.len() {
                tokens.len() - 1
            } else {
                0
            };
            let start = first * n_embd;
            let attended = self.attention(
                &feed_forward.normalized[start..],
                &k,
                &v,
                tokens.len() - first,
                first,
            );
            self.project_attention_into(&attended, block, &mut feed_forward);
            for (slot, &value) in x[start..].iter_mut().zip(&feed_forward.normalized) {
                *slot += value;
            }
            self.feed_forward(&mut x[start..], block, &mut feed_forward);
            keys.push(k);
            values.push(v);
        }
        let last = (tokens.len() - 1) * n_embd;
        feed_forward.normalized.resize(n_embd, 0.0);
        layer_norm_into(
            &x[last..],
            &self.final_weight,
            &self.final_bias,
            n_embd,
            &mut feed_forward.normalized,
        );
        let last_hidden = Arc::new(HiddenState::new(feed_forward.normalized));
        Some(Prefix {
            length: tokens.len(),
            keys: Cow::Owned(keys),
            values: Cow::Owned(values),
            terminal: None,
            last_hidden,
        })
    }

    /// Runs a candidate against a cached prefix and returns its total log-probability.
    pub(super) fn score_tail(&self, prefix: &Prefix<'_>, tail: &[u32]) -> f32 {
        let run = self.run_tail(prefix, tail);
        run.cumulative[run.cumulative.len() - 1]
    }

    /// 完整累计分只需要前 length-1 个隐藏状态；末位置留给真正经过它的续跑。
    ///
    /// 分段累计仍沿用既有分组：carried + rest，不改变 token 的先后顺序。
    pub(super) fn run_tail(&self, prefix: &Prefix<'_>, tail: &[u32]) -> TailRun {
        self.run_tail_cancellable(prefix, tail, &|| false)
            .expect("uncancellable tail")
    }

    fn run_tail_cancellable(
        &self,
        prefix: &Prefix<'_>,
        tail: &[u32],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<TailRun> {
        if cancelled() {
            return None;
        }
        let states = self.run_tail_states_cancellable(
            prefix.length,
            &prefix.keys,
            &prefix.values,
            prefix.terminal,
            &tail[..tail.len() - 1],
            cancelled,
        )?;
        if cancelled() {
            return None;
        }
        let mut running = self.log_probability(&prefix.last_hidden, tail[0]);
        let mut cumulative = Vec::with_capacity(tail.len());
        cumulative.push(running);
        for (state, &next) in states.hidden.iter().zip(&tail[1..]) {
            if cancelled() {
                return None;
            }
            running += self.log_probability(state, next);
            cumulative.push(running);
        }
        Some(TailRun {
            base: prefix.length,
            keys: states.keys,
            values: states.values,
            hidden: states.hidden,
            cumulative,
            pending: *tail.last().expect("候选至少有一个 token"),
            terminal: OnceLock::new(),
        })
    }

    /// 仅计算需要的因果位置；空段只保留上文 KV，单字评分无需前向。
    #[cfg(test)]
    pub(super) fn run_tail_states(
        &self,
        length: usize,
        prefix_keys: &[Vec<f32>],
        prefix_values: &[Vec<f32>],
        terminal: Option<&TerminalState>,
        tokens: &[u32],
    ) -> TailStates {
        self.run_tail_states_cancellable(
            length,
            prefix_keys,
            prefix_values,
            terminal,
            tokens,
            &|| false,
        )
        .expect("uncancellable tail states")
    }

    fn run_tail_states_cancellable(
        &self,
        length: usize,
        prefix_keys: &[Vec<f32>],
        prefix_values: &[Vec<f32>],
        terminal: Option<&TerminalState>,
        tokens: &[u32],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<TailStates> {
        // 借用的旧 KV 可能更长，只复制本次续跑可见的位置。
        let n_embd = self.config.n_embd;
        let prefix_width = (length - usize::from(terminal.is_some())) * n_embd;
        if tokens.is_empty() {
            let copy = |rows: &[Vec<f32>], last: Option<&[Vec<f32>]>| {
                rows.iter()
                    .enumerate()
                    .map(|(layer, row)| {
                        let mut out = Vec::with_capacity(length * n_embd);
                        out.extend_from_slice(&row[..prefix_width]);
                        if let Some(last) = last {
                            out.extend_from_slice(&last[layer]);
                        }
                        out
                    })
                    .collect()
            };
            return Some(TailStates {
                keys: copy(prefix_keys, terminal.map(|last| last.keys.as_slice())),
                values: copy(prefix_values, terminal.map(|last| last.values.as_slice())),
                hidden: Vec::new(),
            });
        }
        let mut x = self.embed(tokens, length);
        let mut feed_forward = FeedForwardScratch::default();
        let mut keys_out = Vec::with_capacity(self.blocks.len());
        let mut values_out = Vec::with_capacity(self.blocks.len());
        for (layer, block) in self.blocks.iter().enumerate() {
            if cancelled() {
                return None;
            }
            self.normalize_attention_into(&x, block, &mut feed_forward);
            self.qkv_into(block, &mut feed_forward);
            let (keys, values) = split_qkv_with_suffix_into(
                &feed_forward.hidden,
                tokens.len(),
                n_embd,
                &prefix_keys[layer][..prefix_width],
                &prefix_values[layer][..prefix_width],
                terminal.map(|last| (last.keys[layer].as_slice(), last.values[layer].as_slice())),
                &mut feed_forward.normalized,
            );
            let attended = self.attention(
                &feed_forward.normalized,
                &keys,
                &values,
                tokens.len(),
                length,
            );
            self.project_attention_into(&attended, block, &mut feed_forward);
            for (slot, &value) in x.iter_mut().zip(&feed_forward.normalized) {
                *slot += value;
            }
            self.feed_forward(&mut x, block, &mut feed_forward);
            keys_out.push(keys);
            values_out.push(values);
        }
        feed_forward.normalized.resize(x.len(), 0.0);
        layer_norm_into(
            &x,
            &self.final_weight,
            &self.final_bias,
            n_embd,
            &mut feed_forward.normalized,
        );

        Some(TailStates {
            keys: keys_out,
            values: values_out,
            hidden: feed_forward
                .normalized
                .chunks_exact(n_embd)
                .map(|row| Arc::new(HiddenState::new(row.to_vec())))
                .collect(),
        })
    }

    pub(super) fn project_attention_into(
        &self,
        attended: &[f32],
        block: &Block,
        scratch: &mut FeedForwardScratch,
    ) {
        scratch.normalized.resize(attended.len(), 0.0);
        linear_into(
            attended,
            &block.proj_weight,
            &block.proj_bias,
            self.config.n_embd,
            self.config.n_embd,
            &mut scratch.normalized,
        );
    }

    pub(super) fn normalize_attention_into(
        &self,
        x: &[f32],
        block: &Block,
        scratch: &mut FeedForwardScratch,
    ) {
        scratch.normalized.resize(x.len(), 0.0);
        layer_norm_into(
            x,
            &block.ln1_weight,
            &block.ln1_bias,
            self.config.n_embd,
            &mut scratch.normalized,
        );
    }

    pub(super) fn qkv_into(&self, block: &Block, scratch: &mut FeedForwardScratch) {
        let normalized = &scratch.normalized;
        scratch.hidden.resize(normalized.len() * 3, 0.0);
        linear_into(
            normalized,
            &block.qkv_weight,
            &block.qkv_bias,
            self.config.n_embd,
            3 * self.config.n_embd,
            &mut scratch.hidden,
        );
    }

    pub(super) fn feed_forward(
        &self,
        x: &mut [f32],
        block: &Block,
        scratch: &mut FeedForwardScratch,
    ) {
        #[cfg(test)]
        FORWARD_LAYERS.with(|count| count.set(count.get() + 1));
        let n_embd = self.config.n_embd;
        scratch.normalized.resize(x.len(), 0.0);
        layer_norm_into(
            x,
            &block.ln2_weight,
            &block.ln2_bias,
            n_embd,
            &mut scratch.normalized,
        );
        scratch.hidden.resize(x.len() * 4, 0.0);
        linear_into(
            &scratch.normalized,
            &block.fc_weight,
            &block.fc_bias,
            n_embd,
            4 * n_embd,
            &mut scratch.hidden,
        );
        gelu_in_place(&mut scratch.hidden);
        // 第一线性层已消费归一化结果，输出投影可以覆盖同一份存储。
        linear_into(
            &scratch.hidden,
            &block.out_weight,
            &block.out_bias,
            4 * n_embd,
            n_embd,
            &mut scratch.normalized,
        );
        for (slot, &value) in x.iter_mut().zip(&scratch.normalized) {
            *slot += value;
        }
    }

    /// 同一隐藏状态的完整词表只投影一次，后续 token 只计算自己的 logit。
    pub(super) fn log_probability(&self, hidden: &HiddenState, token: u32) -> f32 {
        let token = (token as usize).min(self.config.vocab - 1);
        let offset = hidden
            .log_normalizer
            .get_or_init(|| self.project(&hidden.values).1);
        self.token
            .dot_row(&hidden.values, token, self.config.n_embd)
            - offset
    }

    /// 全词表 logits 与归一化常数保持既有的点积、最高值和指数求和顺序。
    pub(super) fn project(&self, hidden: &[f32]) -> (Vec<f32>, f32) {
        #[cfg(test)]
        VOCABULARY_PROJECTIONS.with(|count| count.set(count.get() + 1));
        let n_embd = self.config.n_embd;
        let vocab = self.config.vocab;
        #[cfg(target_os = "macos")]
        if let Tensor::Float(values) = &self.token.inner {
            if vocab.saturating_mul(n_embd) >= ACCELERATE_MIN_ELEMENTS {
                let mut logits = vec![0.0; vocab];
                accelerate::sgemm_nt(hidden, values, 1, n_embd, vocab, &mut logits);
                let offset = accelerate::log_sum_exp_readonly(&logits);
                return (logits, offset);
            }
        }
        let mut logits = Vec::with_capacity(vocab);
        let mut highest = f32::NEG_INFINITY;
        match &self.token.inner {
            Tensor::Float(values) => {
                for row in values.chunks_exact(n_embd).take(vocab) {
                    let logit = dot(hidden, row);
                    highest = highest.max(logit);
                    logits.push(logit);
                }
            }
            Tensor::Quantized { values, scales } => {
                for (row, &scale) in values
                    .chunks_exact(n_embd)
                    .zip(&scales[..vocab])
                    .take(vocab)
                {
                    let logit = dot_i8(hidden, row) * scale;
                    highest = highest.max(logit);
                    logits.push(logit);
                }
            }
        }
        let sum: f32 = logits.iter().map(|logit| (logit - highest).exp()).sum();
        let offset = highest + sum.ln();
        (logits, offset)
    }

    pub(super) fn populate_log_normalizers_cancellable(
        &self,
        states: &[&HiddenState],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<()> {
        if states.is_empty() {
            return Some(());
        }
        #[cfg(target_os = "macos")]
        if states.len() >= 2 {
            let n_embd = self.config.n_embd;
            let vocab = self.config.vocab;
            if let Tensor::Float(values) = &self.token.inner {
                if vocab.saturating_mul(n_embd) >= ACCELERATE_MIN_ELEMENTS {
                    let chunk_cap = states.len().min(MAX_VOCAB_BATCH);
                    let mut x_batch = Vec::with_capacity(chunk_cap * n_embd);
                    let mut logits_batch = vec![0.0; chunk_cap * vocab];
                    for chunk in states.chunks(MAX_VOCAB_BATCH) {
                        if cancelled() {
                            return None;
                        }
                        x_batch.clear();
                        for state in chunk {
                            x_batch.extend_from_slice(&state.values);
                        }
                        let rows = chunk.len();
                        let out_slice = &mut logits_batch[..rows * vocab];
                        accelerate::sgemm_nt(&x_batch, values, rows, n_embd, vocab, out_slice);
                        for (row_idx, state) in chunk.iter().enumerate() {
                            let row = &mut out_slice[row_idx * vocab..(row_idx + 1) * vocab];
                            let offset = accelerate::log_sum_exp_in_place(row);
                            let _ = state.log_normalizer.set(offset);
                            #[cfg(test)]
                            VOCABULARY_PROJECTIONS.with(|count| count.set(count.get() + 1));
                        }
                    }
                    return Some(());
                }
            }
        }
        for state in states {
            if cancelled() {
                return None;
            }
            let _ = state
                .log_normalizer
                .get_or_init(|| self.project(&state.values).1);
        }
        Some(())
    }

    /// 返回每个 token 的对数概率，公开的完整分布入口仍计算所有行。
    pub(super) fn distribution(&self, hidden: &[f32]) -> Vec<f32> {
        let (mut logits, offset) = self.project(hidden);
        for logit in &mut logits {
            *logit -= offset;
        }
        logits
    }

    /// log P(next character | text), over the whole vocabulary.
    ///
    /// This is the primitive a search needs: reranking asks the model to judge finished strings,
    /// while a search asks it what should come next, which is what lets it reach a reading the
    /// engine never proposed.
    pub fn next_log_probabilities(&self, text: &str) -> Vec<f32> {
        let mut tokens = vec![BOS];
        let encoded = self.encode(text);
        let room = self.config.context - 1;
        tokens.extend_from_slice(&encoded[encoded.len().saturating_sub(room)..]);
        let prefix = self.run_prefix(&tokens);
        self.distribution(&prefix.last_hidden.values)
    }

    /// The identifier this model uses for `character`, when it has one.
    pub fn token(&self, character: char) -> Option<u32> {
        self.index.get(&character).copied()
    }

    pub(super) fn attention(
        &self,
        q: &[f32],
        k: &[f32],
        v: &[f32],
        rows: usize,
        offset: usize,
    ) -> Vec<f32> {
        #[cfg(test)]
        ATTENTION_POSITIONS.with(|count| count.set(count.get() + rows));
        let n_embd = self.config.n_embd;
        let heads = self.config.n_head;
        let width = n_embd / heads;
        let scale = 1.0 / (width as f32).sqrt();
        let total = k.len() / n_embd;
        let mut out = vec![0.0; rows * n_embd];
        let mut scores = vec![0.0; total];
        for row in 0..rows {
            // Causal: a query at absolute position `offset + row` may attend to itself and earlier.
            let visible = offset + row + 1;
            for head in 0..heads {
                let base = head * width;
                let query = &q[row * n_embd + base..row * n_embd + base + width];
                let mut highest = f32::NEG_INFINITY;
                for (step, score) in scores[..visible].iter_mut().enumerate() {
                    let key = &k[step * n_embd + base..step * n_embd + base + width];
                    *score = dot(query, key) * scale;
                    highest = highest.max(*score);
                }
                let sum = softmax_in_place(&mut scores[..visible], highest);
                let target = &mut out[row * n_embd + base..row * n_embd + base + width];
                for (step, &score) in scores[..visible].iter().enumerate() {
                    let weight = score / sum;
                    let value = &v[step * n_embd + base..step * n_embd + base + width];
                    for (slot, &item) in target.iter_mut().zip(value) {
                        *slot += weight * item;
                    }
                }
            }
        }
        out
    }
    #[cfg(target_os = "macos")]
    pub(super) fn uses_accelerate(&self) -> bool {
        let n_embd = self.config.n_embd;
        matches!(self.token.inner, Tensor::Float(_))
            && n_embd.saturating_mul(n_embd) >= ACCELERATE_MIN_ELEMENTS
    }
}
