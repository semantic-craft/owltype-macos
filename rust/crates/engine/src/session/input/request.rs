//! Identity and invalidation of asynchronous candidate requests.

use crate::pinyin::segment::is_complete_pinyin_input;
use crate::types::SchemeType;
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

pub(super) fn online_identity_matches(identity: &str, scheme: SchemeType, input: &str) -> bool {
    let bytes = identity.as_bytes();
    bytes.len() == input.len() + 2
        && bytes[0] == b'0' + scheme as u8
        && bytes[1] == b':'
        && &bytes[2..] == input.as_bytes()
}

/// 不构造另一个 `Vec<String>`，直接比较提供者持有的分段和当前组字。返回值表示所有分段是否都是完整拼音。
pub(super) fn segments_match(segments: &[String], segmentation: &str) -> Option<bool> {
    let mut complete = true;
    let mut count = 0;
    for (expected, actual) in segments.iter().zip(segmentation.split('\'')) {
        if expected != actual {
            return None;
        }
        complete &= is_complete_pinyin_input(actual);
        count += 1;
    }
    (count == segments.len() && count == segmentation.split('\'').count()).then_some(complete)
}

pub(super) fn online_identity(scheme: SchemeType, input: &str) -> String {
    let mut identity = String::with_capacity(2 + input.len());
    identity.push(char::from(b'0' + scheme as u8));
    identity.push(':');
    identity.push_str(input);
    identity
}

/// 全拼的本地切分不是 AI 的唯一合法路径；英文区间也可能落在不完整音节里。
pub(super) fn raw_quanpin_ai_eligible(scheme: SchemeType, input: &str) -> bool {
    scheme == SchemeType::Quanpin
        && !input.is_empty()
        && input.len() <= 256
        && input.bytes().any(|byte| byte.is_ascii_alphabetic())
        && input
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'\'')
}
