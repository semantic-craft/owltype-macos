//! Keep the previous scoring round and select a candidate under the comparison policy.

use super::batch::score_batch_into;
#[cfg(target_os = "macos")]
use super::batch::score_fused_cold_into;
use super::policy::{comparable, CandidateFacts, DICTIONARY_SOURCES};
use super::{Arc, Reranker, SentenceModel};

impl Reranker {
    pub fn new(model: Arc<SentenceModel>) -> Self {
        Self {
            model,
            cached: None,
            resume: Vec::new(),
            resume_scratch: Vec::new(),
            scores_scratch: Vec::new(),
        }
    }

    pub fn model(&self) -> &SentenceModel {
        &self.model
    }

    /// The index of the candidate the model prefers over the engine's leader, or `None` to leave the
    /// order alone. Both slices are the engine's candidate list in its own order, and the returned
    /// index refers to that list.
    ///
    /// **This infers comparability from character count, which is only a proxy, and it is the wrong
    /// proxy as soon as the engine corrects what was typed.** Candidates of the leader's length are
    /// assumed to have answered the same key. That holds while one key has one segmentation, and
    /// breaks when it does not: `xian` reads as 现 or as 西安, both consuming the whole key, and this
    /// method compares only whichever of the two matches the leader. Fuzzy pinyin also makes the
    /// dictionary test wrong here, because `sources` cannot say whether a dictionary hit landed on
    /// the key the user typed or on a fuzz-expanded variant of it.
    ///
    /// Kept because it is the one call an engine using the same source numbering can make without
    /// supplying anything else. An engine that corrects input should use [`Reranker::best_where`],
    /// which asks for both facts instead of guessing at them.
    pub fn best(&mut self, context: &str, texts: &[&str], sources: &[u8]) -> Option<usize> {
        let width = texts.first().map_or(0, |text| text.chars().count());
        self.best_where(context, texts, |index| CandidateFacts {
            answers_key: texts
                .get(index)
                .is_some_and(|text| text.chars().count() == width),
            trusted_dictionary_hit: sources
                .get(index)
                .is_some_and(|source| DICTIONARY_SOURCES.contains(source)),
        })
    }

    /// The same decision with the caller supplying what only the engine knows about each candidate.
    ///
    /// See [`CandidateFacts`] for what the two fields mean and why neither can be derived from the
    /// candidate strings. The comparable set is every candidate that answers the key, capped at nine;
    /// the decision is declined when the leader is an exact dictionary hit on the typed key, when the
    /// leader does not itself answer the key, or when fewer than two candidates do.
    ///
    /// **Candidates that answer the key are compared even when they are different numbers of
    /// characters.** The scores are per-character means for exactly this reason. A summed
    /// log-probability would rank the shortest candidate first regardless of quality, which is what
    /// makes a mixed-length list dangerous — but "mixed length" was never the thing to exclude.
    /// Prefixes and predictive completions have to be excluded because they answer a different key,
    /// not because of their length, and `answers_key` says so directly.
    pub fn best_where(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: impl Fn(usize) -> CandidateFacts,
    ) -> Option<usize> {
        self.best_where_cancellable(context, texts, facts, &|| false)
    }

    /// The same selection, abandoning the entire comparison if a worker is cancelled.
    pub fn best_where_cancellable(
        &mut self,
        context: &str,
        texts: &[&str],
        facts: impl Fn(usize) -> CandidateFacts,
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<usize> {
        let considered = comparable(texts.len(), &facts)?;
        let mut scores = std::mem::take(&mut self.scores_scratch);
        let complete = self.score_indices_into(
            context,
            texts,
            considered.as_slice().iter().copied(),
            &mut scores,
            cancelled,
        );
        let mut best = 0;
        for (index, score) in scores.iter().enumerate() {
            if *score > scores[best] {
                best = index;
            }
        }
        let promoted = (complete && best != 0).then(|| considered.as_slice()[best]);
        self.scores_scratch = scores;
        promoted
    }

    /// Mean log-probability per character for each candidate, in the order given.
    ///
    /// Exposed because the model's opinion is only one term in the decision: combining it with the
    /// evidence the engine already has is a different question from letting it decide alone, and
    /// answering that question needs the numbers rather than the verdict.
    pub fn log_probabilities(&mut self, context: &str, candidates: &[&str]) -> Vec<f32> {
        self.score(context, candidates)
    }

    pub(super) fn score(&mut self, context: &str, candidates: &[&str]) -> Vec<f32> {
        self.log_probabilities_cancellable(context, candidates, &|| false)
            .expect("uncancellable score")
    }

    /// Returns no scores on cancellation, never a partial batch.
    pub fn log_probabilities_cancellable(
        &mut self,
        context: &str,
        candidates: &[&str],
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> Option<Vec<f32>> {
        let mut scores = Vec::new();
        self.score_indices_into(
            context,
            candidates,
            0..candidates.len(),
            &mut scores,
            cancelled,
        )
        .then_some(scores)
    }

    fn score_indices_into(
        &mut self,
        context: &str,
        candidates: &[&str],
        indices: impl Iterator<Item = usize> + Clone,
        scores: &mut Vec<f32>,
        cancelled: &(impl Fn() -> bool + ?Sized),
    ) -> bool {
        scores.clear();
        if cancelled() {
            return false;
        }
        let longest = indices
            .clone()
            .map(|index| candidates[index].chars().count())
            .max()
            .unwrap_or(0);
        // Keyed on the tokens rather than the context string, because two different contexts that
        // truncate to the same window are the same prefix and must not invalidate each other.
        let tokens = self.model.prefix_tokens(context, longest);
        let matched = self
            .cached
            .as_ref()
            .is_some_and(|(cached, _)| *cached == tokens);
        let capacity = indices.size_hint().0;
        let mut previous =
            std::mem::replace(&mut self.resume, std::mem::take(&mut self.resume_scratch));
        self.resume.clear();
        scores.reserve_exact(capacity);

        #[cfg(target_os = "macos")]
        let use_fused = !matched && self.model.uses_accelerate();
        #[cfg(not(target_os = "macos"))]
        let use_fused = false;

        let (old_prefix, complete) = if use_fused {
            #[cfg(target_os = "macos")]
            {
                match score_fused_cold_into(
                    &self.model,
                    &tokens,
                    &mut self.resume,
                    candidates,
                    indices,
                    scores,
                    cancelled,
                ) {
                    Some(prefix) if !cancelled() => (self.cached.replace((tokens, prefix)), true),
                    _ => (None, false),
                }
            }
            #[cfg(not(target_os = "macos"))]
            unreachable!()
        } else {
            let old_prefix = if matched {
                None
            } else {
                let Some(prefix) = self.model.run_prefix_cancellable(&tokens, cancelled) else {
                    std::mem::swap(&mut self.resume, &mut previous);
                    previous.clear();
                    self.resume_scratch = previous;
                    scores.clear();
                    return false;
                };
                self.cached.replace((tokens, prefix))
            };
            let (_, prefix) = self.cached.as_ref().expect("prefix was just computed");
            let reusable = if matched { previous.as_slice() } else { &[] };
            let limit = self
                .model
                .config
                .context
                .saturating_sub(prefix.length)
                .max(1);
            let ok = score_batch_into(
                &self.model,
                prefix,
                reusable,
                &mut self.resume,
                candidates,
                indices,
                limit,
                scores,
                cancelled,
            ) && !cancelled();
            (old_prefix, ok)
        };
        if !complete {
            // Retain only the previous complete comparison for the next job.
            if !matched && !use_fused {
                self.cached = old_prefix;
            }
            std::mem::swap(&mut self.resume, &mut previous);
            scores.clear();
        }
        previous.clear();
        self.resume_scratch = previous;
        complete
    }
}
