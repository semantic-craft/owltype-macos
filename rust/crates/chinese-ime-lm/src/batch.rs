//! Build and evaluate the shared candidate trie and reuse completed tails.

use super::kernels::{dot, layer_norm_into, softmax_in_place};
use super::{
    Arc, Cow, FeedForwardScratch, HashMap, HiddenState, OnceLock, Prefix, SentenceModel, TailRun,
    TerminalState,
};
#[cfg(test)]
use super::{ATTENTION_POSITIONS, FORWARD_POSITIONS};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TrieBase {
    Prefix,
    Reusable { run_idx: usize, taken: usize },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TrieParent {
    Base(TrieBase),
    Node(usize),
}

struct TrieNode {
    parent: TrieParent,
    base: TrieBase,
    pos: usize,
    token: u32,
    fills_terminal: Option<usize>,
}

struct TrieStates {
    keys: Vec<Vec<f32>>,
    values: Vec<Vec<f32>>,
    hidden: Vec<Arc<HiddenState>>,
}

enum CandidatePlan {
    Empty,
    ExactReusable(usize),
    DuplicateOf(usize),
    Trie {
        base: TrieBase,
        reusable_match: Option<(usize, usize)>,
        nodes: Vec<usize>,
        terminal_node: Option<usize>,
    },
}

fn trie_base_length(
    base: TrieBase,
    prefix: &Prefix<'_>,
    reusable: &[(Vec<u32>, Arc<TailRun>)],
) -> usize {
    match base {
        TrieBase::Prefix => prefix.length,
        TrieBase::Reusable { run_idx, taken } => reusable[run_idx].1.base + taken,
    }
}

type KvSlicePair<'a> = (&'a [f32], &'a [f32]);
type BaseKvSlices<'a> = (&'a [f32], &'a [f32], Option<KvSlicePair<'a>>);

fn trie_base_kv<'a>(
    base: TrieBase,
    layer: usize,
    n_embd: usize,
    prefix: &'a Prefix<'_>,
    reusable: &'a [(Vec<u32>, Arc<TailRun>)],
) -> BaseKvSlices<'a> {
    match base {
        TrieBase::Prefix => {
            let prefix_width = (prefix.length - usize::from(prefix.terminal.is_some())) * n_embd;
            (
                &prefix.keys[layer][..prefix_width],
                &prefix.values[layer][..prefix_width],
                prefix
                    .terminal
                    .map(|last| (last.keys[layer].as_slice(), last.values[layer].as_slice())),
            )
        }
        TrieBase::Reusable { run_idx, taken } => {
            let run = &reusable[run_idx].1;
            if taken > run.hidden.len() {
                let term = run
                    .terminal
                    .get()
                    .expect("terminal state materialized before trie reference");
                let width = (run.base + run.hidden.len()) * n_embd;
                (
                    &run.keys[layer][..width],
                    &run.values[layer][..width],
                    Some((term.keys[layer].as_slice(), term.values[layer].as_slice())),
                )
            } else {
                let width = (run.base + taken) * n_embd;
                (&run.keys[layer][..width], &run.values[layer][..width], None)
            }
        }
    }
}

fn push_uncached_state<'a>(
    state: &'a HiddenState,
    pending: &mut Vec<&'a HiddenState>,
    seen: &mut Vec<*const HiddenState>,
) {
    if state.log_normalizer.get().is_none() {
        let ptr = state as *const HiddenState;
        if !seen.contains(&ptr) {
            seen.push(ptr);
            pending.push(state);
        }
    }
}

fn trie_base_last_hidden<'a>(
    base: TrieBase,
    prefix: &'a Prefix<'_>,
    reusable: &'a [(Vec<u32>, Arc<TailRun>)],
) -> &'a HiddenState {
    match base {
        TrieBase::Prefix => &prefix.last_hidden,
        TrieBase::Reusable { run_idx, taken } => {
            let run = &reusable[run_idx].1;
            if taken > run.hidden.len() {
                &run.terminal
                    .get()
                    .expect("terminal state materialized before scoring")
                    .hidden
            } else {
                &run.hidden[taken - 1]
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn score_fused_cold_into(
    model: &SentenceModel,
    prefix_tokens: &[u32],
    resume_out: &mut Vec<(Vec<u32>, Arc<TailRun>)>,
    candidates: &[&str],
    indices: impl Iterator<Item = usize>,
    scores: &mut Vec<f32>,
    cancelled: &(impl Fn() -> bool + ?Sized),
) -> Option<Prefix<'static>> {
    let prefix_len = prefix_tokens.len();
    let limit = model.continuation_budget(prefix_len);
    let mut tails = Vec::with_capacity(indices.size_hint().0);
    for index in indices {
        if cancelled() {
            return None;
        }
        tails.push(model.encode_limited(candidates[index], limit));
    }

    let mut plans = Vec::with_capacity(tails.len());
    let mut trie_nodes: Vec<TrieNode> = Vec::new();
    let mut node_lookup: HashMap<(TrieParent, u32), usize> = HashMap::new();
    let mut needs_prefix_hidden = false;

    for (cand_idx, tail) in tails.iter().enumerate() {
        if tail.is_empty() {
            plans.push(CandidatePlan::Empty);
            continue;
        }
        if let Some(prev_idx) = (0..cand_idx)
            .find(|&prev| !matches!(plans[prev], CandidatePlan::Empty) && &tails[prev] == tail)
        {
            plans.push(CandidatePlan::DuplicateOf(prev_idx));
            continue;
        }
        needs_prefix_hidden = true;
        let mut parent = TrieParent::Base(TrieBase::Prefix);
        let mut cand_nodes = Vec::with_capacity(tail.len().saturating_sub(1));
        for (pos, &tok) in (prefix_len..).zip(tail[..tail.len() - 1].iter()) {
            let key = (parent, tok);
            let node_idx = match node_lookup.get(&key).copied() {
                Some(existing) => existing,
                None => {
                    let id = trie_nodes.len();
                    trie_nodes.push(TrieNode {
                        parent,
                        base: TrieBase::Prefix,
                        pos,
                        token: tok,
                        fills_terminal: None,
                    });
                    node_lookup.insert(key, id);
                    id
                }
            };
            cand_nodes.push(node_idx);
            parent = TrieParent::Node(node_idx);
        }
        plans.push(CandidatePlan::Trie {
            base: TrieBase::Prefix,
            reusable_match: None,
            nodes: cand_nodes,
            terminal_node: None,
        });
    }

    let (prefix, trie_states) =
        model.run_prefix_and_trie_cancellable(prefix_tokens, &trie_nodes, cancelled)?;

    let mut pending_states: Vec<&HiddenState> =
        Vec::with_capacity(usize::from(needs_prefix_hidden) + trie_states.hidden.len());
    if needs_prefix_hidden {
        pending_states.push(&prefix.last_hidden);
    }
    for state in &trie_states.hidden {
        pending_states.push(state);
    }
    model.populate_log_normalizers_cancellable(&pending_states, cancelled)?;
    if cancelled() {
        return None;
    }

    let n_embd = model.config.n_embd;
    let mut built_runs: Vec<Option<Arc<TailRun>>> = vec![None; plans.len()];
    for (cand_idx, (tail, plan)) in tails.into_iter().zip(plans).enumerate() {
        match plan {
            CandidatePlan::Empty => {
                scores.push(f32::NEG_INFINITY);
            }
            CandidatePlan::DuplicateOf(prev_idx) => {
                let run = Arc::clone(
                    built_runs[prev_idx]
                        .as_ref()
                        .expect("earlier candidate already built"),
                );
                let total = run.cumulative[tail.len() - 1];
                scores.push(total / tail.len() as f32);
                built_runs[cand_idx] = Some(Arc::clone(&run));
                resume_out.push((tail, run));
            }
            CandidatePlan::Trie {
                nodes: cand_nodes, ..
            } => {
                let mut cumulative = Vec::with_capacity(tail.len());
                let mut running = model.log_probability(&prefix.last_hidden, tail[0]);
                cumulative.push(running);
                for (&node_idx, &next_tok) in cand_nodes.iter().zip(&tail[1..]) {
                    running += model.log_probability(&trie_states.hidden[node_idx], next_tok);
                    cumulative.push(running);
                }
                let hidden = cand_nodes
                    .iter()
                    .map(|&idx| Arc::clone(&trie_states.hidden[idx]))
                    .collect();

                let total_rows = prefix.length + tail.len() - 1;
                let mut keys = Vec::with_capacity(model.layer_indices().len());
                let mut values = Vec::with_capacity(model.layer_indices().len());
                for layer in model.layer_indices() {
                    let mut k_row = Vec::with_capacity(total_rows * n_embd);
                    let mut v_row = Vec::with_capacity(total_rows * n_embd);
                    k_row.extend_from_slice(&prefix.keys[layer]);
                    v_row.extend_from_slice(&prefix.values[layer]);
                    for &node_idx in &cand_nodes {
                        let span = node_idx * n_embd..(node_idx + 1) * n_embd;
                        k_row.extend_from_slice(&trie_states.keys[layer][span.clone()]);
                        v_row.extend_from_slice(&trie_states.values[layer][span]);
                    }
                    keys.push(k_row);
                    values.push(v_row);
                }
                let pending = *tail.last().expect("候选至少有一个 token");
                let total = cumulative[cumulative.len() - 1];
                let run = Arc::new(TailRun {
                    base: prefix.length,
                    keys,
                    values,
                    hidden,
                    cumulative,
                    pending,
                    terminal: OnceLock::new(),
                });
                scores.push(total / tail.len() as f32);
                built_runs[cand_idx] = Some(Arc::clone(&run));
                resume_out.push((tail, run));
            }
            CandidatePlan::ExactReusable(_) => unreachable!(),
        }
    }
    Some(prefix)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn score_batch_into(
    model: &SentenceModel,
    prefix: &Prefix<'_>,
    reusable: &[(Vec<u32>, Arc<TailRun>)],
    resume_out: &mut Vec<(Vec<u32>, Arc<TailRun>)>,
    candidates: &[&str],
    indices: impl Iterator<Item = usize>,
    limit: usize,
    scores: &mut Vec<f32>,
    cancelled: &(impl Fn() -> bool + ?Sized),
) -> bool {
    let mut tails = Vec::with_capacity(indices.size_hint().0);
    for index in indices {
        if cancelled() {
            return false;
        }
        tails.push(model.encode_limited(candidates[index], limit));
    }

    let mut plans = Vec::with_capacity(tails.len());
    let mut trie_nodes: Vec<TrieNode> = Vec::new();
    let mut node_lookup: HashMap<(TrieParent, u32), usize> = HashMap::new();
    let mut needs_prefix_hidden = false;

    for (cand_idx, tail) in tails.iter().enumerate() {
        if tail.is_empty() {
            plans.push(CandidatePlan::Empty);
            continue;
        }
        if let Some(run_idx) = reusable.iter().position(|(tokens, _)| tokens == tail) {
            plans.push(CandidatePlan::ExactReusable(run_idx));
            continue;
        }
        if let Some(prev_idx) = (0..cand_idx)
            .find(|&prev| !matches!(plans[prev], CandidatePlan::Empty) && &tails[prev] == tail)
        {
            plans.push(CandidatePlan::DuplicateOf(prev_idx));
            continue;
        }

        let best_reusable = reusable
            .iter()
            .enumerate()
            .map(|(idx, (tokens, _))| {
                let agreed = tokens
                    .iter()
                    .zip(tail.iter())
                    .take_while(|(left, right)| left == right)
                    .count()
                    .min(tail.len() - 1);
                (idx, agreed)
            })
            .max_by_key(|&(_, agreed)| agreed)
            .filter(|&(_, agreed)| agreed > 0);

        let (base, mut parent, mut pos, mut cand_nodes, terminal_node, start_idx) =
            match best_reusable {
                Some((run_idx, agreed)) => {
                    let run = &reusable[run_idx].1;
                    if agreed > run.hidden.len() && run.terminal.get().is_none() {
                        let base = if run.hidden.is_empty() {
                            TrieBase::Prefix
                        } else {
                            TrieBase::Reusable {
                                run_idx,
                                taken: run.hidden.len(),
                            }
                        };
                        let base_len = trie_base_length(base, prefix, reusable);
                        let key = (TrieParent::Base(base), run.pending);
                        let term_idx = match node_lookup.get(&key).copied() {
                            Some(existing) => {
                                if trie_nodes[existing].fills_terminal.is_none() {
                                    trie_nodes[existing].fills_terminal = Some(run_idx);
                                }
                                existing
                            }
                            None => {
                                let id = trie_nodes.len();
                                trie_nodes.push(TrieNode {
                                    parent: TrieParent::Base(base),
                                    base,
                                    pos: base_len,
                                    token: run.pending,
                                    fills_terminal: Some(run_idx),
                                });
                                node_lookup.insert(key, id);
                                id
                            }
                        };
                        (
                            base,
                            TrieParent::Node(term_idx),
                            base_len + 1,
                            vec![term_idx],
                            Some(term_idx),
                            agreed,
                        )
                    } else {
                        let base = TrieBase::Reusable {
                            run_idx,
                            taken: agreed,
                        };
                        let base_len = trie_base_length(base, prefix, reusable);
                        (
                            base,
                            TrieParent::Base(base),
                            base_len,
                            Vec::new(),
                            None,
                            agreed,
                        )
                    }
                }
                None => {
                    needs_prefix_hidden = true;
                    (
                        TrieBase::Prefix,
                        TrieParent::Base(TrieBase::Prefix),
                        prefix.length,
                        Vec::new(),
                        None,
                        0,
                    )
                }
            };

        for &tok in &tail[start_idx..tail.len() - 1] {
            let key = (parent, tok);
            let node_idx = match node_lookup.get(&key).copied() {
                Some(existing) => existing,
                None => {
                    let id = trie_nodes.len();
                    trie_nodes.push(TrieNode {
                        parent,
                        base,
                        pos,
                        token: tok,
                        fills_terminal: None,
                    });
                    node_lookup.insert(key, id);
                    id
                }
            };
            cand_nodes.push(node_idx);
            parent = TrieParent::Node(node_idx);
            pos += 1;
        }

        plans.push(CandidatePlan::Trie {
            base,
            reusable_match: best_reusable,
            nodes: cand_nodes,
            terminal_node,
        });
    }

    let Some(trie_states) =
        model.run_trie_states_cancellable(prefix, reusable, &trie_nodes, cancelled)
    else {
        return false;
    };

    let mut pending_states: Vec<&HiddenState> = Vec::new();
    let mut seen_ptrs: Vec<*const HiddenState> = Vec::new();
    if needs_prefix_hidden {
        push_uncached_state(&prefix.last_hidden, &mut pending_states, &mut seen_ptrs);
    }
    for plan in &plans {
        if let CandidatePlan::Trie {
            base,
            terminal_node,
            nodes: cand_nodes,
            ..
        } = plan
        {
            if terminal_node.is_none() {
                push_uncached_state(
                    trie_base_last_hidden(*base, prefix, reusable),
                    &mut pending_states,
                    &mut seen_ptrs,
                );
            }
            for &node_idx in cand_nodes {
                push_uncached_state(
                    &trie_states.hidden[node_idx],
                    &mut pending_states,
                    &mut seen_ptrs,
                );
            }
        }
    }
    if model
        .populate_log_normalizers_cancellable(&pending_states, cancelled)
        .is_none()
    {
        return false;
    }
    if cancelled() {
        return false;
    }

    let n_embd = model.config.n_embd;
    for (node_idx, node) in trie_nodes.iter().enumerate() {
        if let Some(run_idx) = node.fills_terminal {
            let _ = reusable[run_idx].1.terminal.get_or_init(|| TerminalState {
                keys: trie_states
                    .keys
                    .iter()
                    .map(|layer_k| layer_k[node_idx * n_embd..(node_idx + 1) * n_embd].to_vec())
                    .collect(),
                values: trie_states
                    .values
                    .iter()
                    .map(|layer_v| layer_v[node_idx * n_embd..(node_idx + 1) * n_embd].to_vec())
                    .collect(),
                hidden: Arc::clone(&trie_states.hidden[node_idx]),
            });
        }
    }

    let mut built_runs: Vec<Option<Arc<TailRun>>> = vec![None; plans.len()];
    for (cand_idx, (tail, plan)) in tails.into_iter().zip(plans).enumerate() {
        match plan {
            CandidatePlan::Empty => {
                scores.push(f32::NEG_INFINITY);
            }
            CandidatePlan::ExactReusable(run_idx) => {
                let run = Arc::clone(&reusable[run_idx].1);
                let total = run.cumulative[tail.len() - 1];
                scores.push(total / tail.len() as f32);
                built_runs[cand_idx] = Some(Arc::clone(&run));
                resume_out.push((tail, run));
            }
            CandidatePlan::DuplicateOf(prev_idx) => {
                let run = Arc::clone(
                    built_runs[prev_idx]
                        .as_ref()
                        .expect("earlier candidate already built"),
                );
                let total = run.cumulative[tail.len() - 1];
                scores.push(total / tail.len() as f32);
                built_runs[cand_idx] = Some(Arc::clone(&run));
                resume_out.push((tail, run));
            }
            CandidatePlan::Trie {
                base,
                reusable_match,
                nodes: cand_nodes,
                terminal_node,
            } => {
                let mut cumulative = Vec::with_capacity(tail.len());
                let mut hidden = Vec::with_capacity(tail.len() - 1);
                match reusable_match {
                    Some((run_idx, agreed)) => {
                        let prev_run = &reusable[run_idx].1;
                        cumulative.extend_from_slice(&prev_run.cumulative[..agreed]);
                        let carried = prev_run.cumulative[agreed - 1];
                        if terminal_node.is_some() {
                            let mut rest_running = 0.0f32;
                            for (&node_idx, &next_tok) in cand_nodes.iter().zip(&tail[agreed..]) {
                                rest_running +=
                                    model.log_probability(&trie_states.hidden[node_idx], next_tok);
                                cumulative.push(carried + rest_running);
                            }
                        } else {
                            let start_hidden = trie_base_last_hidden(base, prefix, reusable);
                            let mut rest_running =
                                model.log_probability(start_hidden, tail[agreed]);
                            cumulative.push(carried + rest_running);
                            for (&node_idx, &next_tok) in cand_nodes.iter().zip(&tail[agreed + 1..])
                            {
                                rest_running +=
                                    model.log_probability(&trie_states.hidden[node_idx], next_tok);
                                cumulative.push(carried + rest_running);
                            }
                        }
                        hidden.extend(prev_run.hidden.iter().take(agreed).cloned());
                        if agreed > prev_run.hidden.len() && terminal_node.is_none() {
                            hidden.push(Arc::clone(
                                &prev_run
                                    .terminal
                                    .get()
                                    .expect("terminal materialized")
                                    .hidden,
                            ));
                        }
                        hidden.extend(
                            cand_nodes
                                .iter()
                                .map(|&idx| Arc::clone(&trie_states.hidden[idx])),
                        );
                    }
                    None => {
                        let mut running = model.log_probability(&prefix.last_hidden, tail[0]);
                        cumulative.push(running);
                        for (&node_idx, &next_tok) in cand_nodes.iter().zip(&tail[1..]) {
                            running +=
                                model.log_probability(&trie_states.hidden[node_idx], next_tok);
                            cumulative.push(running);
                        }
                        hidden.extend(
                            cand_nodes
                                .iter()
                                .map(|&idx| Arc::clone(&trie_states.hidden[idx])),
                        );
                    }
                }

                let total_rows = prefix.length + tail.len() - 1;
                let mut keys = Vec::with_capacity(model.layer_indices().len());
                let mut values = Vec::with_capacity(model.layer_indices().len());
                for layer in model.layer_indices() {
                    let (base_k, base_v, term_kv) =
                        trie_base_kv(base, layer, n_embd, prefix, reusable);
                    let mut k_row = Vec::with_capacity(total_rows * n_embd);
                    let mut v_row = Vec::with_capacity(total_rows * n_embd);
                    k_row.extend_from_slice(base_k);
                    v_row.extend_from_slice(base_v);
                    if let Some((term_k, term_v)) = term_kv {
                        k_row.extend_from_slice(term_k);
                        v_row.extend_from_slice(term_v);
                    }
                    for &node_idx in &cand_nodes {
                        let span = node_idx * n_embd..(node_idx + 1) * n_embd;
                        k_row.extend_from_slice(&trie_states.keys[layer][span.clone()]);
                        v_row.extend_from_slice(&trie_states.values[layer][span]);
                    }
                    keys.push(k_row);
                    values.push(v_row);
                }

                let pending = *tail.last().expect("候选至少有一个 token");
                let total = cumulative[cumulative.len() - 1];
                let run = Arc::new(TailRun {
                    base: prefix.length,
                    keys,
                    values,
                    hidden,
                    cumulative,
                    pending,
                    terminal: OnceLock::new(),
                });
                scores.push(total / tail.len() as f32);
                built_runs[cand_idx] = Some(Arc::clone(&run));
                resume_out.push((tail, run));
            }
        }
    }
    true
}

impl SentenceModel {
    #[cfg(target_os = "macos")]
    fn run_prefix_and_trie_cancellable(
        &self,
        prefix_tokens: &[u32],
        nodes: &[TrieNode],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<(Prefix<'static>, TrieStates)> {
        if nodes.is_empty() {
            let prefix = self.run_prefix_cancellable(prefix_tokens, cancelled)?;
            return Some((
                prefix,
                TrieStates {
                    keys: Vec::new(),
                    values: Vec::new(),
                    hidden: Vec::new(),
                },
            ));
        }
        let p_len = prefix_tokens.len();
        let n_nodes = nodes.len();
        let total_rows = p_len + n_nodes;
        #[cfg(test)]
        FORWARD_POSITIONS.with(|positions| positions.set(positions.get() + total_rows));

        let n_embd = self.config.n_embd;
        let heads = self.config.n_head;
        let head_width = n_embd / heads;
        let scale = 1.0 / (head_width as f32).sqrt();

        let mut anc_offsets = Vec::with_capacity(n_nodes + 1);
        let mut anc_flat = Vec::with_capacity(n_nodes * 4);
        anc_offsets.push(0);
        let mut max_visible = p_len;
        for (idx, node) in nodes.iter().enumerate() {
            match node.parent {
                TrieParent::Base(_) => {}
                TrieParent::Node(parent_idx) => {
                    let start = anc_offsets[parent_idx];
                    let end = anc_offsets[parent_idx + 1];
                    anc_flat.extend_from_within(start..end);
                }
            }
            anc_flat.push(idx);
            anc_offsets.push(anc_flat.len());
            let depth_rows = anc_offsets[idx + 1] - anc_offsets[idx];
            max_visible = max_visible.max(p_len + depth_rows);
        }

        let mut x = vec![0.0; total_rows * n_embd];
        for (step, &token) in prefix_tokens.iter().enumerate() {
            let token = (token as usize).min(self.config.vocab - 1);
            let position = step.min(self.config.context - 1);
            let row = &mut x[step * n_embd..(step + 1) * n_embd];
            let position_row = &self.position[position * n_embd..(position + 1) * n_embd];
            self.token.embed_row(token, position_row, row);
        }
        for (idx, node) in nodes.iter().enumerate() {
            let token = (node.token as usize).min(self.config.vocab - 1);
            let position = node.pos.min(self.config.context - 1);
            let row = &mut x[(p_len + idx) * n_embd..(p_len + idx + 1) * n_embd];
            let position_row = &self.position[position * n_embd..(position + 1) * n_embd];
            self.token.embed_row(token, position_row, row);
        }

        let mut scratch = FeedForwardScratch::default();
        let mut prefix_keys = Vec::with_capacity(self.blocks.len());
        let mut prefix_values = Vec::with_capacity(self.blocks.len());
        let mut trie_keys = Vec::with_capacity(self.blocks.len());
        let mut trie_values = Vec::with_capacity(self.blocks.len());
        let mut attended = vec![0.0; total_rows * n_embd];
        let mut scores = vec![0.0; max_visible];

        for (layer, block) in self.blocks.iter().enumerate() {
            if cancelled() {
                return None;
            }
            let is_last = layer + 1 == self.blocks.len();
            self.normalize_attention_into(&x, block, &mut scratch);
            self.qkv_into(block, &mut scratch);

            let mut k_prefix = Vec::with_capacity(p_len * n_embd);
            let mut v_prefix = Vec::with_capacity(p_len * n_embd);
            let mut k_nodes = Vec::with_capacity(n_nodes * n_embd);
            let mut v_nodes = Vec::with_capacity(n_nodes * n_embd);
            scratch.normalized.clear();
            scratch.normalized.reserve(total_rows * n_embd);
            for row in 0..p_len {
                let source = &scratch.hidden[row * 3 * n_embd..(row + 1) * 3 * n_embd];
                scratch.normalized.extend_from_slice(&source[..n_embd]);
                k_prefix.extend_from_slice(&source[n_embd..2 * n_embd]);
                v_prefix.extend_from_slice(&source[2 * n_embd..]);
            }
            for idx in 0..n_nodes {
                let row = p_len + idx;
                let source = &scratch.hidden[row * 3 * n_embd..(row + 1) * 3 * n_embd];
                scratch.normalized.extend_from_slice(&source[..n_embd]);
                k_nodes.extend_from_slice(&source[n_embd..2 * n_embd]);
                v_nodes.extend_from_slice(&source[2 * n_embd..]);
            }

            let prefix_first = if is_last { p_len - 1 } else { 0 };
            let active_start = prefix_first * n_embd;
            #[cfg(test)]
            ATTENTION_POSITIONS
                .with(|positions| positions.set(positions.get() + (total_rows - prefix_first)));
            attended[active_start..].fill(0.0);
            let q_all = &scratch.normalized;

            for row in prefix_first..p_len {
                let visible = row + 1;
                for head in 0..heads {
                    let col = head * head_width;
                    let query = &q_all[row * n_embd + col..row * n_embd + col + head_width];
                    let mut highest = f32::NEG_INFINITY;
                    for (step, slot) in scores[..visible].iter_mut().enumerate() {
                        let key = &k_prefix[step * n_embd + col..step * n_embd + col + head_width];
                        let score = dot(query, key) * scale;
                        *slot = score;
                        highest = highest.max(score);
                    }
                    let inv_sum = 1.0 / softmax_in_place(&mut scores[..visible], highest);
                    let target = &mut attended[row * n_embd + col..row * n_embd + col + head_width];
                    for (step, &score) in scores[..visible].iter().enumerate() {
                        let weight = score * inv_sum;
                        let value =
                            &v_prefix[step * n_embd + col..step * n_embd + col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                    }
                }
            }

            for idx in 0..n_nodes {
                let row = p_len + idx;
                let ancs = &anc_flat[anc_offsets[idx]..anc_offsets[idx + 1]];
                let visible = p_len + ancs.len();
                for head in 0..heads {
                    let col = head * head_width;
                    let query = &q_all[row * n_embd + col..row * n_embd + col + head_width];
                    let mut highest = f32::NEG_INFINITY;
                    let mut pos = 0;
                    for step in 0..p_len {
                        let key = &k_prefix[step * n_embd + col..step * n_embd + col + head_width];
                        let score = dot(query, key) * scale;
                        scores[pos] = score;
                        highest = highest.max(score);
                        pos += 1;
                    }
                    for &anc in ancs {
                        let key = &k_nodes[anc * n_embd + col..anc * n_embd + col + head_width];
                        let score = dot(query, key) * scale;
                        scores[pos] = score;
                        highest = highest.max(score);
                        pos += 1;
                    }
                    let inv_sum = 1.0 / softmax_in_place(&mut scores[..visible], highest);
                    let target = &mut attended[row * n_embd + col..row * n_embd + col + head_width];
                    let mut pos = 0;
                    for step in 0..p_len {
                        let weight = scores[pos] * inv_sum;
                        let value =
                            &v_prefix[step * n_embd + col..step * n_embd + col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                        pos += 1;
                    }
                    for &anc in ancs {
                        let weight = scores[pos] * inv_sum;
                        let value = &v_nodes[anc * n_embd + col..anc * n_embd + col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                        pos += 1;
                    }
                }
            }

            self.project_attention_into(&attended[active_start..], block, &mut scratch);
            for (slot, &value) in x[active_start..].iter_mut().zip(&scratch.normalized) {
                *slot += value;
            }
            self.feed_forward(&mut x[active_start..], block, &mut scratch);
            prefix_keys.push(k_prefix);
            prefix_values.push(v_prefix);
            trie_keys.push(k_nodes);
            trie_values.push(v_nodes);
        }

        let final_start = (p_len - 1) * n_embd;
        let final_len = (1 + n_nodes) * n_embd;
        scratch.normalized.resize(final_len, 0.0);
        layer_norm_into(
            &x[final_start..],
            &self.final_weight,
            &self.final_bias,
            n_embd,
            &mut scratch.normalized,
        );
        let last_hidden = Arc::new(HiddenState::new(scratch.normalized[..n_embd].to_vec()));
        let hidden = scratch.normalized[n_embd..]
            .chunks_exact(n_embd)
            .map(|row| Arc::new(HiddenState::new(row.to_vec())))
            .collect();
        Some((
            Prefix {
                length: p_len,
                keys: Cow::Owned(prefix_keys),
                values: Cow::Owned(prefix_values),
                terminal: None,
                last_hidden,
            },
            TrieStates {
                keys: trie_keys,
                values: trie_values,
                hidden,
            },
        ))
    }

    fn run_trie_states_cancellable(
        &self,
        prefix: &Prefix<'_>,
        reusable: &[(Vec<u32>, Arc<TailRun>)],
        nodes: &[TrieNode],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<TrieStates> {
        let count = nodes.len();
        if count == 0 {
            return Some(TrieStates {
                keys: Vec::new(),
                values: Vec::new(),
                hidden: Vec::new(),
            });
        }
        #[cfg(test)]
        FORWARD_POSITIONS.with(|positions| positions.set(positions.get() + count));

        let n_embd = self.config.n_embd;
        let heads = self.config.n_head;
        let head_width = n_embd / heads;
        let scale = 1.0 / (head_width as f32).sqrt();

        let mut anc_offsets = Vec::with_capacity(count + 1);
        let mut anc_flat = Vec::with_capacity(count * 4);
        anc_offsets.push(0);
        let mut max_visible = 0usize;
        for (idx, node) in nodes.iter().enumerate() {
            match node.parent {
                TrieParent::Base(_) => {}
                TrieParent::Node(parent_idx) => {
                    let start = anc_offsets[parent_idx];
                    let end = anc_offsets[parent_idx + 1];
                    anc_flat.extend_from_within(start..end);
                }
            }
            anc_flat.push(idx);
            anc_offsets.push(anc_flat.len());
            let base_rows = trie_base_length(node.base, prefix, reusable);
            let depth_rows = anc_offsets[idx + 1] - anc_offsets[idx];
            max_visible = max_visible.max(base_rows + depth_rows);
        }

        let mut x = vec![0.0; count * n_embd];
        for (idx, node) in nodes.iter().enumerate() {
            let token = (node.token as usize).min(self.config.vocab - 1);
            let position = node.pos.min(self.config.context - 1);
            let row = &mut x[idx * n_embd..(idx + 1) * n_embd];
            let position_row = &self.position[position * n_embd..(position + 1) * n_embd];
            self.token.embed_row(token, position_row, row);
        }

        let mut scratch = FeedForwardScratch::default();
        let mut layer_keys = Vec::with_capacity(self.blocks.len());
        let mut layer_values = Vec::with_capacity(self.blocks.len());
        let mut attended = vec![0.0; count * n_embd];
        let mut scores = vec![0.0; max_visible];

        for (layer, block) in self.blocks.iter().enumerate() {
            if cancelled() {
                return None;
            }
            self.normalize_attention_into(&x, block, &mut scratch);
            self.qkv_into(block, &mut scratch);
            let mut k_nodes = Vec::with_capacity(count * n_embd);
            let mut v_nodes = Vec::with_capacity(count * n_embd);
            scratch.normalized.clear();
            scratch.normalized.reserve(count * n_embd);
            for row in 0..count {
                let source = &scratch.hidden[row * 3 * n_embd..(row + 1) * 3 * n_embd];
                scratch.normalized.extend_from_slice(&source[..n_embd]);
                k_nodes.extend_from_slice(&source[n_embd..2 * n_embd]);
                v_nodes.extend_from_slice(&source[2 * n_embd..]);
            }

            #[cfg(test)]
            ATTENTION_POSITIONS.with(|positions| positions.set(positions.get() + count));
            attended.fill(0.0);
            let q_nodes = &scratch.normalized;
            for (idx, node) in nodes.iter().enumerate() {
                let (base_k, base_v, term_kv) =
                    trie_base_kv(node.base, layer, n_embd, prefix, reusable);
                let base_rows = base_k.len() / n_embd;
                let term_rows = usize::from(term_kv.is_some());
                let ancs = &anc_flat[anc_offsets[idx]..anc_offsets[idx + 1]];
                let visible = base_rows + term_rows + ancs.len();

                for head in 0..heads {
                    let col = head * head_width;
                    let query = &q_nodes[idx * n_embd + col..idx * n_embd + col + head_width];
                    let mut highest = f32::NEG_INFINITY;
                    let mut pos = 0;
                    for step in 0..base_rows {
                        let key = &base_k[step * n_embd + col..step * n_embd + col + head_width];
                        let score = dot(query, key) * scale;
                        scores[pos] = score;
                        highest = highest.max(score);
                        pos += 1;
                    }
                    if let Some((term_k, _)) = term_kv {
                        let key = &term_k[col..col + head_width];
                        let score = dot(query, key) * scale;
                        scores[pos] = score;
                        highest = highest.max(score);
                        pos += 1;
                    }
                    for &anc in ancs {
                        let key = &k_nodes[anc * n_embd + col..anc * n_embd + col + head_width];
                        let score = dot(query, key) * scale;
                        scores[pos] = score;
                        highest = highest.max(score);
                        pos += 1;
                    }
                    let sum = softmax_in_place(&mut scores[..visible], highest);
                    let target = &mut attended[idx * n_embd + col..idx * n_embd + col + head_width];
                    let mut pos = 0;
                    for step in 0..base_rows {
                        let weight = scores[pos] / sum;
                        let value = &base_v[step * n_embd + col..step * n_embd + col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                        pos += 1;
                    }
                    if let Some((_, term_v)) = term_kv {
                        let weight = scores[pos] / sum;
                        let value = &term_v[col..col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                        pos += 1;
                    }
                    for &anc in ancs {
                        let weight = scores[pos] / sum;
                        let value = &v_nodes[anc * n_embd + col..anc * n_embd + col + head_width];
                        for (slot, &item) in target.iter_mut().zip(value) {
                            *slot += weight * item;
                        }
                        pos += 1;
                    }
                }
            }

            self.project_attention_into(&attended, block, &mut scratch);
            for (slot, &value) in x.iter_mut().zip(&scratch.normalized) {
                *slot += value;
            }
            self.feed_forward(&mut x, block, &mut scratch);
            layer_keys.push(k_nodes);
            layer_values.push(v_nodes);
        }

        scratch.normalized.resize(x.len(), 0.0);
        layer_norm_into(
            &x,
            &self.final_weight,
            &self.final_bias,
            n_embd,
            &mut scratch.normalized,
        );
        let hidden = scratch
            .normalized
            .chunks_exact(n_embd)
            .map(|row| Arc::new(HiddenState::new(row.to_vec())))
            .collect();
        Some(TrieStates {
            keys: layer_keys,
            values: layer_values,
            hidden,
        })
    }
}
