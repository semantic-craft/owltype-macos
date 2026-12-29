//! Query and apply online candidates against the matching session snapshot.

use super::{OnlineQuery, OnlineQuerySnapshot, Runtime, RuntimeError, Session};

impl Runtime<Session> {
    pub fn online_query(&self) -> Result<Option<OnlineQuery>, RuntimeError> {
        let query = self
            .engine
            .online_query()
            .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        if !query.available {
            return Ok(None);
        }
        Ok(Some(OnlineQuery {
            mode: query.mode,
            scheme: query.scheme,
            generation: query.generation,
            identity: query.identity,
            query_text: query.query_text,
            cache_key: query.cache_key,
            pinyin_segments: query.pinyin_segments,
            cloud_eligible: query.cloud_eligible,
            ai_eligible: query.ai_eligible,
            cloud_candidates: true,
            cloud_request: None,
            session_id: query.session_id,
            ai_context: if query.ai_eligible {
                self.ai_context.clone()
            } else {
                String::new()
            },
            ai_assistant: None,
            ai_cache_only: false,
        }))
    }

    pub fn apply_online_candidate(
        &mut self,
        query: &OnlineQuery,
        candidate: &str,
        source: u8,
    ) -> Result<bool, RuntimeError> {
        let cloud_candidates = query.cloud_candidates;
        let query = OnlineQuerySnapshot {
            available: true,
            mode: query.mode,
            scheme: query.scheme,
            generation: query.generation,
            identity: query.identity.clone(),
            query_text: query.query_text.clone(),
            cache_key: query.cache_key.clone(),
            pinyin_segments: query.pinyin_segments.clone(),
            cloud_eligible: query.cloud_eligible,
            ai_eligible: query.ai_eligible,
            session_id: query.session_id,
        };
        self.apply_online_candidate_snapshot(query, candidate, source, cloud_candidates)
    }

    /// Apply a provider result while transferring its query into the Engine call.
    ///
    /// Hosts that own the deserialized query do not need it after this call. Moving its strings
    /// and pinyin segments avoids rebuilding the same bounded query just before every asynchronous
    /// candidate is merged.
    pub fn apply_online_candidate_owned(
        &mut self,
        query: OnlineQuery,
        candidate: &str,
        source: u8,
    ) -> Result<bool, RuntimeError> {
        let cloud_candidates = query.cloud_candidates;
        let OnlineQuery {
            mode,
            scheme,
            generation,
            identity,
            query_text,
            cache_key,
            pinyin_segments,
            cloud_eligible,
            ai_eligible,
            session_id,
            ..
        } = query;
        let query = OnlineQuerySnapshot {
            available: true,
            mode,
            scheme,
            generation,
            identity,
            query_text,
            cache_key,
            pinyin_segments,
            cloud_eligible,
            ai_eligible,
            session_id,
        };
        self.apply_online_candidate_snapshot(query, candidate, source, cloud_candidates)
    }

    fn apply_online_candidate_snapshot(
        &mut self,
        query: OnlineQuerySnapshot,
        candidate: &str,
        source: u8,
        cloud_candidates: bool,
    ) -> Result<bool, RuntimeError> {
        // Provider callbacks are asynchronous and can be malformed even when
        // their query identity is still current. Keep the single-item path
        // subject to the same bounds as the batch path before handing text to
        // Engine; the Windows source rejects empty callback results as well.
        if candidate.is_empty()
            || !msime_client_core::is_bounded_text(candidate, 4096)
            || source > 1
            // Windows only merges a cloud suggestion into an existing
            // candidate page.  A callback arriving after the local page was
            // cleared must not manufacture a new page from stale provider
            // state.  AI suggestions intentionally do not use this guard:
            // Windows accepts them for an otherwise eligible pinyin query
            // even when the local dictionary returned no rows.
            || (source == 0 && self.cached.candidates.is_empty())
            || (source == 0 && (!cloud_candidates || !query.cloud_eligible))
            || (source == 1 && !query.ai_eligible)
        {
            return Ok(false);
        }
        if self.generation == u64::MAX {
            return Err(RuntimeError::IdentityExhausted);
        }
        let applied = self
            .engine
            .apply_online_candidate(&query, candidate, source)
            .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        if applied {
            // An asynchronous provider replaces the visible Engine candidate
            // set without going through dispatch(). Advance the host-owned
            // identity just as an input action does, so stale candidate IDs
            // cannot select the pre-provider page and Windows UI mailboxes can
            // recognize the replacement as a new rendered generation.
            self.advance()?;
            self.refresh_online_candidates()
                .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        }
        Ok(applied)
    }
    pub fn apply_online_candidates(
        &mut self,
        query: &OnlineQuery,
        candidates: &[String],
        source: u8,
    ) -> Result<bool, RuntimeError> {
        let cloud_candidates = query.cloud_candidates;
        let limit = if source == 0 {
            1
        } else {
            query.ai_candidate_limit()
        };
        let query = OnlineQuerySnapshot {
            available: true,
            mode: query.mode,
            scheme: query.scheme,
            generation: query.generation,
            identity: query.identity.clone(),
            query_text: query.query_text.clone(),
            cache_key: query.cache_key.clone(),
            pinyin_segments: query.pinyin_segments.clone(),
            cloud_eligible: query.cloud_eligible,
            ai_eligible: query.ai_eligible,
            session_id: query.session_id,
        };
        self.apply_online_candidates_snapshot(query, candidates, source, cloud_candidates, limit)
    }

    /// Apply an ordered provider batch while transferring its query into the Engine call.
    pub fn apply_online_candidates_owned(
        &mut self,
        query: OnlineQuery,
        candidates: &[String],
        source: u8,
    ) -> Result<bool, RuntimeError> {
        let cloud_candidates = query.cloud_candidates;
        let limit = if source == 0 {
            1
        } else {
            query.ai_candidate_limit()
        };
        let OnlineQuery {
            mode,
            scheme,
            generation,
            identity,
            query_text,
            cache_key,
            pinyin_segments,
            cloud_eligible,
            ai_eligible,
            session_id,
            ..
        } = query;
        let query = OnlineQuerySnapshot {
            available: true,
            mode,
            scheme,
            generation,
            identity,
            query_text,
            cache_key,
            pinyin_segments,
            cloud_eligible,
            ai_eligible,
            session_id,
        };
        self.apply_online_candidates_snapshot(query, candidates, source, cloud_candidates, limit)
    }

    /// Remove cached and visible rows for one online provider.
    pub fn clear_online_candidates(&mut self, source: u8) -> Result<(), RuntimeError> {
        if source > 1 {
            return Err(RuntimeError::Engine(
                "invalid online candidate source".into(),
            ));
        }
        if self.generation == u64::MAX {
            return Err(RuntimeError::IdentityExhausted);
        }
        self.engine
            .clear_online_candidates(source)
            .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        self.advance()?;
        self.refresh_online_candidates()
    }

    fn apply_online_candidates_snapshot(
        &mut self,
        query: OnlineQuerySnapshot,
        candidates: &[String],
        source: u8,
        cloud_candidates: bool,
        limit: usize,
    ) -> Result<bool, RuntimeError> {
        if candidates.is_empty()
            || candidates.len() > limit
            || candidates
                .iter()
                .any(|text| text.is_empty() || !msime_client_core::is_bounded_text(text, 4096))
            || source > 1
            || (source == 0 && self.cached.candidates.is_empty())
            || (source == 0 && (!cloud_candidates || !query.cloud_eligible))
            || (source == 1 && !query.ai_eligible)
        {
            return Ok(false);
        }
        if self.generation == u64::MAX {
            return Err(RuntimeError::IdentityExhausted);
        }
        let applied = self
            .engine
            .apply_online_candidates(&query, candidates, source)
            .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        if applied {
            self.advance()?;
            self.refresh_online_candidates()
                .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        }
        Ok(applied)
    }
}
