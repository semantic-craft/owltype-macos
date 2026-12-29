//! Identity and invalidation of asynchronous candidate requests.

#[cfg(test)]
use crate::OnlineQuery;
use std::sync::atomic::{AtomicU64, Ordering};

/// Session ids are unique for the process, so an answer can never be applied to a different session than the one that asked.
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

/// Stamps queries with the session id and a generation that every composition change advances, so a late answer for an older composition is refused. Session ids come from one process-wide counter starting at 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::session) struct OnlineRequestGuard {
    pub session_id: u64,
    pub generation: u64,
    pub(super) exhausted: bool,
}

impl OnlineRequestGuard {
    pub fn new() -> Self {
        Self {
            session_id: NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed),
            generation: 0,
            exhausted: false,
        }
    }

    pub fn invalidate(&mut self) {
        if self.exhausted {
            return;
        }
        let Some(next) = self.generation.checked_add(1) else {
            self.exhausted = true;
            return;
        };
        self.generation = next;
    }

    /// Same session, generation and every query field.
    #[cfg(test)]
    pub fn matches(&self, live: &OnlineQuery, answered: &OnlineQuery) -> bool {
        !self.exhausted
            && answered.session_id == self.session_id
            && answered.generation == self.generation
            && live.scheme == answered.scheme
            && live.mode == answered.mode
            && live.identity == answered.identity
            && live.query_text == answered.query_text
            && live.cache_key == answered.cache_key
            && live.pinyin_segments == answered.pinyin_segments
            && live.cloud_eligible == answered.cloud_eligible
            && live.ai_eligible == answered.ai_eligible
    }
}
