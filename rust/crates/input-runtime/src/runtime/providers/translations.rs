//! Cache glosses and apply asynchronous answers to the current page.

use super::refresh::retain_candidate_translations;
use super::{
    scheme_type, CommandTranslation, CommandTranslationQuery, HashMap, InputEngine, Runtime,
    RuntimeError, SchemeType, TranslationCandidate, TranslationCandidates,
};

impl<E: InputEngine> Runtime<E> {
    /// Copy only the state and candidate fields needed to plan translation requests. This avoids
    /// constructing display-only codes, annotations, IDs and highlight flags on every key.
    /// 候选取看得见的那一页：宿主报了显示页就按它，否则按高亮所在的固定页。
    pub fn translation_candidates(&self) -> Option<TranslationCandidates> {
        let seats = self.page_seats();
        let visible = self.visible_len();
        let mut candidates = Vec::with_capacity(seats.len());
        let mut highlighted = None;
        for index in seats.into_iter().filter(|&index| index < visible) {
            let Some(text) = self.cached.candidates.get(index) else {
                continue;
            };
            if index == self.highlighted {
                highlighted = Some(candidates.len());
            }
            candidates.push(TranslationCandidate {
                text: text.clone(),
                source: self
                    .cached
                    .candidate_sources
                    .get(index)
                    .copied()
                    .unwrap_or_default(),
            });
        }
        (!candidates.is_empty()).then_some(TranslationCandidates {
            generation: self.generation,
            scheme: self.cached.scheme,
            local_mode: self.cached.local_mode.clone(),
            highlighted,
            candidates,
        })
    }

    /// The live `/fy` request, if the composition is one; see [`CommandTranslation`].
    pub fn command_translation(&self) -> Option<CommandTranslation> {
        let query = self.engine.command_translation_query()?;
        Some(CommandTranslation {
            generation: self.generation,
            session_id: query.session_id,
            text: query.text,
        })
    }

    /// Show a translation for a `/fy` request as the first row, which commits the translation. False for an answer to an older generation, another session or text no longer typed, and for text a row cannot show.
    pub fn apply_command_translation(
        &mut self,
        query: &CommandTranslation,
        translation: &str,
    ) -> Result<bool, RuntimeError> {
        if query.generation != self.generation
            || !msime_client_core::is_bounded_text(translation, 4096)
        {
            return Ok(false);
        }
        if self.generation == u64::MAX {
            return Err(RuntimeError::IdentityExhausted);
        }
        let request = CommandTranslationQuery {
            session_id: query.session_id,
            text: query.text.clone(),
        };
        if !self.engine.apply_command_translation(&request, translation) {
            return Ok(false);
        }
        // The row arrives outside dispatch(), so the identity advances as it does for an online candidate and an ID from the page before cannot select the new first row.
        self.advance()?;
        self.refresh()?;
        Ok(true)
    }

    /// 释义请求的配置变化时，清掉旧释义并推进候选代次，使旧异步回包不能落在新配置下。
    pub fn invalidate_translations(&mut self) -> Result<(), RuntimeError> {
        self.advance()?;
        if !self.translations.is_empty() || !self.highlight_translations.is_empty() {
            self.translations.clear();
            self.highlight_translations.clear();
            self.bump_candidates_epoch();
        }
        Ok(())
    }

    /// 同代次非空释义合并，空数组显式清理；旧代次回包不能更新展示。回答都按候选词翻译处理（不带 `gloss` 标记），见 [`Self::apply_translation_answers`]。
    pub fn apply_translations(
        &mut self,
        generation: u64,
        translations: impl IntoIterator<Item = (String, String)>,
    ) -> bool {
        self.apply_translation_answers(
            generation,
            translations
                .into_iter()
                .map(|(text, translation)| (text, translation, false)),
        )
    }

    /// 同代次非空释义合并，空数组显式清理；旧代次回包不能更新展示。每条回答是（候选文字、释义、是否为不受范围限制的离线释义）。
    ///
    /// 「仅当前高亮」生效、且这一代的翻译查询为高亮行请求了候选词翻译（高亮在这一页的座位里）时，不带 `gloss` 标记的回答是候选词翻译，进 [`Self::highlight_translations`]，只画在高亮的那一行——没升级的宿主照旧把整页答回来，也只有高亮行画出来；带标记的回答（翻译查询里 `gloss_query` 的离线释义）进 [`Self::translations`]，每一行都画。高亮不在这一页时查询只剩那份不带服务的离线释义文档，宿主照普通查询处理、不加标记，这时的回答也都进 [`Self::translations`]。代次相同就说明高亮没动过：移动高亮会推进代次，所以这里的高亮就是宿主发查询时的高亮。
    pub fn apply_translation_answers(
        &mut self,
        generation: u64,
        answers: impl IntoIterator<Item = (String, String, bool)>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        let scoped = self.translation_scope_highlighted && self.highlight_on_page_seats();
        let mut highlight_translations: HashMap<String, String> = HashMap::new();
        // 范围不生效时整批进同一张表，按回包长度一次建好，与这个选项出现以前的分配相同。
        let translations: HashMap<String, String> = if scoped {
            let mut translations = HashMap::new();
            for (text, translation, gloss) in answers {
                if gloss {
                    translations.insert(text, translation);
                } else {
                    highlight_translations.insert(text, translation);
                }
            }
            translations
        } else {
            answers
                .into_iter()
                .map(|(text, translation, _)| (text, translation))
                .collect()
        };
        let any = !translations.is_empty() || !highlight_translations.is_empty();
        // The answer to a `/fy` request arrives through the same host path as candidate glosses, so a host forwarding `translation_query` needs nothing else: it becomes the row that commits the translation, not a gloss under the English.
        if let Some(query) = self.command_translation() {
            if let Some(translation) = translations
                .get(&query.text)
                .or_else(|| highlight_translations.get(&query.text))
            {
                let translation = translation.clone();
                return self
                    .apply_command_translation(&query, &translation)
                    .unwrap_or(false);
            }
        }
        // 释义画在候选行下面，有变化就是候选视图的变化。
        let mut changed = false;
        if !any {
            changed = !self.translations.is_empty() || !self.highlight_translations.is_empty();
            self.translations.clear();
            self.highlight_translations.clear();
        } else {
            for (incoming, stored) in [
                (translations, &mut self.translations),
                (highlight_translations, &mut self.highlight_translations),
            ] {
                let mut incoming = incoming;
                retain_candidate_translations(&mut incoming, &self.cached.candidates);
                for (text, translation) in incoming {
                    if stored.get(&text) != Some(&translation) {
                        stored.insert(text, translation);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.bump_candidates_epoch();
        }
        true
    }

    /// 候选词翻译开着且范围是「仅当前高亮」时为真，由 host-api 跟着最新请求的偏好设置。只改画法：释义查询的范围由 host-api 的 `msime_client_translation_query` 按同一份偏好决定。切换时的旧释义由 [`Self::invalidate_translations`] 清理（host-api 在释义相关的偏好变化时调用它）。
    pub fn set_translation_scope_highlighted(&mut self, highlighted: bool) {
        if self.translation_scope_highlighted != highlighted {
            self.translation_scope_highlighted = highlighted;
            self.bump_candidates_epoch();
        }
    }

    /// 高亮那一行在不在当前这一页的座位里（不建座位表）：宿主报了这一代的显示页就查它，否则固定页就是高亮所在的那一页。
    fn highlight_on_page_seats(&self) -> bool {
        if self.highlighted >= self.visible_len() {
            return false;
        }
        match self
            .display_page
            .as_ref()
            .filter(|_| self.display_page_current())
        {
            Some((_, indices)) => indices.contains(&self.highlighted),
            None => true,
        }
    }

    /// 当前这一页会不会请求释义：方案显示释义，不是临时日文或网址模式，这一页也没有脚本插件的行（插件的文字不能交给释义服务）。翻译查询和「仅当前高亮」为高亮行留的那一行用同一条判断。
    pub fn page_requests_translations(&self) -> bool {
        scheme_type(self.cached.scheme).is_some_and(SchemeType::shows_glosses)
            && !matches!(
                self.cached.local_mode.as_str(),
                "temporary_japanese" | "url"
            )
            && !self.page_seats().into_iter().any(|index| {
                self.cached.candidate_sources.get(index)
                    == Some(&(msime_engine::CandidateSource::Plugin as u8))
            })
    }
}
