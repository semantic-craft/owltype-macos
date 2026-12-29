//! Learning on commit (core-session.md §7.3-§7.5, overlays.md §3.3, §9.2, §9.4): frequency adjustment, sentence and online-row phrases, accepted typos, rejected corrections, pick pairs and personal context. Every failure becomes the matching `diagnostics` string on the key result; learning never blocks the commit.
//!
//! A `Session` always configures frequency adjustment (session.cpp:21-23 rejects invalid options instead), so the reference's unconfigured compatibility path, which bumped a picked row to its key's maximum plus one, is unreachable and not ported.

use std::{borrow::Cow, time::Duration};

use crate::time::Instant;

use crate::assets;
use crate::diagnostics;
use crate::ime::queries::counts_toward_quick_phrase_slot;
use crate::lattice::personal::PersonalTransition;
use crate::local::jianpin::jianpin_ranking_context;
use crate::pinyin::autocorrect::autocorrect_suppression_key;
use crate::pinyin::segment::split_segments;
use crate::pinyin::syllables::normalize_umlaut_aliases;
use crate::pinyin::typos::syllable_typo_kind;
use crate::session::composition::{
    append_canonical_pinyin, fold_autocorrect_letters, normalize_canonical_pinyin_for_word,
};
use crate::session::input::InputSession;
use crate::shuangpin::typo_edges::{touch_correction_pairs, CorrectionPair, LearnedTypos};
use crate::text::{count_utf8_chars, is_all_han, is_han};
use crate::types::{
    CandidateSource, FrequencyAdjustmentMode, FrequencyAdjustmentOptions, LocalInputMode,
    PersonalDictionaryKind, SchemeType, ShuangpinProfileKind, WordItem,
};
use crate::user_dictionary::journal::is_user_deleted;
use crate::user_dictionary::picks::{clear_pick_transition, record_pick_transition};
use crate::user_dictionary::ranking::{
    adjust_candidate_ranking, adjust_english_candidate_ranking, learn_quick_phrase_bypass,
    learn_quick_phrase_selection, promote_default_above_prefix_group, RankingRequest,
};
use crate::user_dictionary::typo_profile::{
    is_storable_autocorrect_suppression, is_storable_shuangpin_suppression, ShuangpinTypoOutcome,
};

/// Match the engine's own maximum stored phrase width. Longer generated sentences are useful for this commit only and would otherwise grow the user dictionary without bound (ISC:51-53).
pub const MAX_LEARNED_SENTENCE_SYLLABLES: usize = 7;
/// Two explicit picks from separate compositions become one word after the same pair has been seen this many times.
pub const PICK_PAIR_WORD_THRESHOLD: i64 = 3;
pub const MAX_PICK_PAIR_WORD_CHARS: usize = 4;
/// Hosts do not report everything between two compositions (their own English mode, modifier shortcuts, caret moves by mouse), so picks further apart than this are not treated as one phrase.
pub const PICK_PAIR_MAX_GAP_SECONDS: u64 = 10;
/// 五笔累积段整段的字数上限，与引擎自己能存的词宽同级，封住 `pick_transitions` 单键尺寸。
pub const MAX_WUBI_RUN_CHARS: usize = 12;
/// 五笔累积段的片段数上限。与字数上限、素材规则叠加兜底：12 字里放不下 8 个多字片段，单字片段又被素材规则限制，8 片段单独触发不到，留着防将来上限改动后段无限变宽。
pub const MAX_WUBI_RUN_PIECES: usize = 8;
/// 五笔累积段在 `pick_transitions` 里的 `previous_key` 与 `previous_value` 哨兵。拼音凑对键全是规范拼音（小写字母和 `'`），含连字符的它不会撞；`previous_value` 也填它而不留空，空串过不了 `habit_is_storable`，本地备份导出时整行会被跳过。
pub const WUBI_RUN_SENTINEL: &str = "wubi-run";

/// An explicit pick among alternatives says more than accepting a decoded sentence, so it counts twice (IS:1181).
pub(in crate::session) const DICTIONARY_PICK_TIMES: u32 = 2;

/// Split and umlaut-normalised syllables of a reading.
fn normalized_syllables(pinyin: &str) -> Vec<String> {
    let mut segments = split_segments(pinyin);
    normalize_umlaut_aliases(&mut segments);
    segments
}

/// 只需判断句子长度时统计分隔符，避免为每个音节复制字符串。
fn segment_count(pinyin: &str) -> usize {
    if pinyin.is_empty() {
        0
    } else {
        pinyin.bytes().filter(|&byte| byte == b'\'').count() + 1
    }
}

fn join_words(first: &str, second: &str) -> String {
    let mut word = String::with_capacity(first.len() + second.len());
    word.push_str(first);
    word.push_str(second);
    word
}

fn english_context_key(context: &str) -> String {
    let mut key = String::with_capacity("english:".len() + context.len());
    key.push_str("english:");
    key.extend(
        context
            .chars()
            .map(|character| character.to_ascii_lowercase()),
    );
    key
}

/// 只复制实际参与排名的行，避免先复制完整排序列表再筛选一遍。
fn clone_matching_rows(
    ordered: &[WordItem],
    mut matches: impl FnMut(&WordItem) -> bool,
) -> Vec<WordItem> {
    ordered
        .iter()
        .filter(|item| matches(item))
        .cloned()
        .collect()
}

impl InputSession {
    /// input_session.cpp:1274-1319; `index` is in ranking order.
    pub(in crate::session) fn learn_candidate(&mut self, index: usize) -> Option<String> {
        // 五笔的临时拼音反查只是查编码：选中的拼音词不调词频、不记整句，免得一次查询改了拼音的排序。
        if !self.learning_enabled || self.engine.wubi_pinyin_lookup_active() {
            return None;
        }
        let quick_phrase = self.learn_quick_phrase_order(index);
        let shuangpin_typo = self.learn_shuangpin_touch_correction(index);
        let ranked = self.learn_ranked_candidate(index);
        quick_phrase.or(ranked).or(shuangpin_typo)
    }

    /// 快捷短语参与调频（`mixed_input.quick_phrase_frequency`，Windows `utility.quick_phrase_frequency`）：组在普通候选里时，选中组内短语让整组按调频规则前移，越过整组选普通候选让整组后退一格、最多退到首页末位（`learn_quick_phrase_order`，input_session.cpp:1054-1096）。
    fn learn_quick_phrase_order(&mut self, index: usize) -> Option<String> {
        if self.quick_phrase_first
            || !self.quick_phrase_frequency
            || self.frequency.mode == FrequencyAdjustmentMode::Disabled
            || !self.quick_phrase_candidates
            || self.local_mode != LocalInputMode::None
            || self.dedicated_english
            || self.prefix_active
        {
            return None;
        }
        let code = self.engine.request().raw_input.clone();
        if code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_lowercase()) {
            return None;
        }
        let ordered = self.ranking_list();
        let selected = ordered.get(index)?;
        let uses_learned_slot = |item: &WordItem| {
            item.source == CandidateSource::QuickPhrase
                && self
                    .queries
                    .quick_phrase_position(&code, &item.word)
                    .is_none()
        };
        let group_start = ordered.iter().position(uses_learned_slot)?;
        let slot = ordered[..group_start]
            .iter()
            .filter(|item| counts_toward_quick_phrase_slot(item))
            .count();
        let journal = self.journal_path().to_owned();
        if selected.source == CandidateSource::QuickPhrase {
            if !uses_learned_slot(selected) {
                return None;
            }
            let first_in_group = index == group_start;
            // 组在首位、选的又是组内第一条：这就是默认上屏的那一个，没有可学的。
            if slot == 0 && first_in_group {
                return None;
            }
            let main_db = self.paths.dictionary(assets::MAIN_DICTIONARY);
            return learn_quick_phrase_selection(
                &main_db,
                &journal,
                &code,
                &selected.word,
                first_in_group,
                slot,
                &self.frequency,
            )
            .err()
            .map(|_| diagnostics::FREQUENCY_NOT_PERSISTED.to_owned());
        }
        if !counts_toward_quick_phrase_slot(selected) {
            return None;
        }
        let ordinary_rank = ordered[..index]
            .iter()
            .filter(|item| counts_toward_quick_phrase_slot(item))
            .count();
        let max_slot = self.first_page_rows.saturating_sub(1);
        learn_quick_phrase_bypass(
            &journal,
            &code,
            ordinary_rank,
            slot,
            max_slot,
            &self.frequency,
        )
        .err()
        .map(|_| diagnostics::FREQUENCY_NOT_PERSISTED.to_owned())
    }

    fn learn_ranked_candidate(&mut self, index: usize) -> Option<String> {
        let selected_source = self.ranking_list().get(index)?.source;
        let temporary_english = self.local_mode == LocalInputMode::TemporaryEnglish;
        if (self.dedicated_english || temporary_english)
            && selected_source == CandidateSource::EnglishDictionary
            && self.frequency.mode != FrequencyAdjustmentMode::Disabled
            && index != 0
        {
            return self.adjust_candidate_frequency(index, self.frequency, false);
        }
        // Generated/Fallback and injected online sentences are not dictionary rows, so frequency adjustment has nowhere to persist them. Store the selected sentence as a user phrase instead. This applies even at index zero and is independent of the frequency-adjustment mode.
        if selected_source.is_sentence_learning() {
            return self.learn_sentence_candidate(index);
        }
        // 英文、日文或连续混合行占了首位时，紧跟在这些领先行后面的那一行才是拼音给的首选：选它仍是默认的选择，不调词频，也不写日志。
        let leading = self
            .ranking_list()
            .iter()
            .take_while(|item| {
                matches!(
                    item.source,
                    CandidateSource::EnglishDictionary
                        | CandidateSource::MixedJapanese
                        | CandidateSource::Multilingual
                )
            })
            .count();
        let default_behind_leaders = leading > 0 && index == leading;
        if !selected_source.is_dictionary()
            || !self
                .engine
                .current_scheme_type()
                .learns_into_main_dictionary()
        {
            return None;
        }
        if self.frequency.mode == FrequencyAdjustmentMode::Disabled {
            return None;
        }
        // 默认上屏（第 0 条，或混输里紧跟英文、日文行的那条拼音首选）以前什么也不记：它已经是自己完整编码的首位，没有往上挪的座位。同一个词在更短的编码下却要和别的词按权重竞争（#11955：ciku 上屏的词库，打 cik 时排第三），所以这里把它抬到那个短编码的那一组之上。
        if index == 0 || default_behind_leaders {
            return self.promote_default_candidate(index, self.frequency);
        }
        self.adjust_candidate_frequency(index, self.frequency, false)
    }

    /// input_session.cpp:1352-1412, with the ranking set filtered to the selected row's producer in mixed wubi.
    pub(in crate::session) fn adjust_candidate_frequency(
        &mut self,
        index: usize,
        options: FrequencyAdjustmentOptions,
        force_top: bool,
    ) -> Option<String> {
        // Ranks are read from the order before personal context reordering.
        let ordered = self.ranking_list();
        let selected = ordered.get(index)?;
        let user_db = self.journal_path();
        if selected.source == CandidateSource::EnglishDictionary {
            let context = if self.dedicated_english {
                self.dedicated_english_preedit.clone()
            } else if self.local_mode == LocalInputMode::TemporaryEnglish {
                self.local_preedit.get(1..).unwrap_or_default().to_owned()
            } else {
                self.engine.request().raw_input.clone()
            };
            let context_key = english_context_key(&context);
            let english_db = self.paths.dictionary(assets::ENGLISH_DICTIONARY);
            let adjusted = adjust_english_candidate_ranking(&RankingRequest {
                main_db: &english_db,
                user_db,
                context_key: &context_key,
                ordered,
                entry_key: &selected.pinyin,
                value: &selected.word,
                mode: options.mode,
                linear_step: options.linear_step,
                trigger_count: options.trigger_count,
                force_top,
                kind: PersonalDictionaryKind::English,
            });
            return adjusted
                .err()
                .map(|_| diagnostics::ENGLISH_FREQUENCY_NOT_PERSISTED.to_owned());
        }

        let super_jianpin = self.local_mode == LocalInputMode::SuperJianpin;
        // In a mixed wubi list the selected row's producer decides: a quanpin row is ranked, keyed and stored as pinyin, and only a row the wubi table answered is ranked under the code itself (overlays.md §3.3). The pinyin fallback reuses the context the fixed positions are written under, otherwise a pinned candidate would not be recognised here.
        let wubi = WordItem::is_wubi_native_candidate(selected);
        let pinyin_fallback = self.is_wubi() && !wubi;
        let request = self.engine.request();
        let mut context_key = if super_jianpin {
            jianpin_ranking_context(
                self.local_preedit.get(1..).unwrap_or_default(),
                self.scheme(),
                self.shuangpin_profile(),
            )
        } else if wubi {
            request.raw_input.clone()
        } else if pinyin_fallback {
            self.position_context(false, false).into_owned()
        } else {
            request.normalized_segmentation.clone()
        };
        if !super_jianpin && context_key.is_empty() {
            context_key = self.engine.request().segmentation.clone();
        }
        let wubi_row = wubi && !super_jianpin;
        let entry_key = if wubi_row {
            selected.pinyin.as_str()
        } else if selected.canonical_pinyin.is_empty() {
            context_key.as_str()
        } else {
            selected.canonical_pinyin.as_str()
        };
        let mixed_wubi = self.is_wubi();
        let ranked_storage;
        let ranked = if mixed_wubi {
            ranked_storage = clone_matching_rows(ordered, |item| item.scheme == selected.scheme);
            ranked_storage.as_slice()
        } else {
            ordered
        };
        let main_db = self.paths.dictionary(assets::MAIN_DICTIONARY);
        let adjusted = adjust_candidate_ranking(&RankingRequest {
            main_db: &main_db,
            user_db,
            context_key: &context_key,
            ordered: ranked,
            entry_key,
            value: &selected.word,
            mode: options.mode,
            linear_step: options.linear_step,
            trigger_count: options.trigger_count,
            force_top,
            kind: if wubi_row {
                self.engine.wubi_input_options().profile.dictionary_kind()
            } else {
                PersonalDictionaryKind::Pinyin
            },
        });
        match adjusted {
            Ok(changed) => {
                if changed {
                    self.engine.reset_cache();
                }
                None
            }
            Err(_) => Some(diagnostics::FREQUENCY_NOT_PERSISTED.to_owned()),
        }
    }

    /// #11955：默认上屏也记一次使用，抬到它在更短编码里的位置。选中词已经在自己完整编码的首位，座位算术没有目标可挪；这次处理的是末段只按了首字母的那一组（`ci'ku` → `ci'k`）。只认拼音与双拼的普通组字：单音节（首字母表）、五笔、粤语、临时英文和个人上下文模式都不参与。
    fn promote_default_candidate(
        &mut self,
        index: usize,
        options: FrequencyAdjustmentOptions,
    ) -> Option<String> {
        if self.is_wubi() || self.local_mode != LocalInputMode::None || self.dedicated_english {
            return None;
        }
        let selected = self.ranking_list().get(index)?;
        // 单音节不参与：首字母表不成组，抬到那组之上等于让每个单字母查询的首选都跟着最近一次上屏变。
        if segment_count(&selected.canonical_pinyin) < 2 {
            return None;
        }
        let request = self.engine.request();
        let mut context_key = request.normalized_segmentation.clone();
        if context_key.is_empty() {
            context_key = request.segmentation.clone();
        }
        let main_db = self.paths.dictionary(assets::MAIN_DICTIONARY);
        let user_db = self.journal_path();
        let promoted = promote_default_above_prefix_group(&RankingRequest {
            main_db: &main_db,
            user_db,
            context_key: &context_key,
            ordered: self.ranking_list(),
            entry_key: selected.canonical_pinyin.as_str(),
            value: &selected.word,
            mode: options.mode,
            linear_step: options.linear_step,
            trigger_count: options.trigger_count,
            force_top: false,
            kind: PersonalDictionaryKind::Pinyin,
        });
        match promoted {
            Ok(changed) => {
                if changed {
                    self.engine.reset_cache();
                }
                None
            }
            Err(_) => Some(diagnostics::FREQUENCY_NOT_PERSISTED.to_owned()),
        }
    }

    /// input_session_composition.cpp:562-600.
    pub(in crate::session) fn learn_sentence_candidate(&mut self, index: usize) -> Option<String> {
        // Local shortcuts and English/Japanese modes also use Generated candidates, but they are not pinyin sentences and must never enter the pinyin user dictionary. A native wubi row is not one either, while a pinyin row beside it in a mixed list is (overlays.md §3.3).
        let (typo_diagnostic, source, canonical, word) = {
            let selected = self.ranking_list().get(index)?;
            if !self.can_learn_sentence_candidate(selected) {
                return None;
            }
            let typo_diagnostic = self.learn_accepted_typos(selected);
            // Both quanpin and shuangpin sentences carry canonical quanpin; require a complete reading with one syllable per Han character before creating the row. Online cloud/AI rows are injected after the local query and carry no canonical reading: for a complete full-pinyin query the session's explicit segmentation is the canonical key, because the committed letters without apostrophes would let correction re-segment a reading such as qi'e'huan before it is stored.
            let online = selected.source.is_online();
            let selected_canonical: Cow<'_, str> = if selected.canonical_pinyin.is_empty()
                && online
                && self.is_all_complete_pure_pinyin()
            {
                self.pinyin_segmentation()
            } else {
                Cow::Borrowed(&selected.canonical_pinyin)
            };
            let canonical =
                normalize_canonical_pinyin_for_word(&selected_canonical, &selected.word);
            let word = selected.word.clone();
            (typo_diagnostic, selected.source, canonical, word)
        };
        if canonical.is_empty() || segment_count(&canonical) > MAX_LEARNED_SENTENCE_SYLLABLES {
            return typo_diagnostic;
        }
        if source.is_online() && !self.online_word_matches_reading(&canonical, &word, source) {
            return typo_diagnostic;
        }
        if self
            .store_user_phrase_from_canonical_pinyin(&canonical, &word)
            .is_err()
        {
            return Some(diagnostics::SENTENCE_NOT_PERSISTED.to_owned());
        }
        typo_diagnostic
    }

    pub(in crate::session) fn can_learn_sentence_candidate(&self, selected: &WordItem) -> bool {
        self.local_mode == LocalInputMode::None
            && !self.dedicated_english
            && self
                .engine
                .current_scheme_type()
                .learns_into_main_dictionary()
            && !WordItem::is_wubi_native_candidate(selected)
    }

    /// 在线行沿用当前切分学习。AI 可以采用另一条合法切分，词库未收录的字不能反过来作为当前读音正确的证据；云词的罕见字兼容规则保持不变。
    fn online_word_matches_reading(
        &mut self,
        canonical: &str,
        word: &str,
        source: CandidateSource,
    ) -> bool {
        let syllables = normalized_syllables(canonical);
        let mut characters = word.chars();
        let engine = self.canonical_phrase_engine();
        for syllable in &syllables {
            let Some(character) = characters.next() else {
                return false;
            };
            if !is_han(character) {
                return false;
            }
            let han = character.to_string();
            if engine.find_candidate(syllable, &han).is_none()
                && (source == CandidateSource::AiSuggestion || engine.knows_han_char(&han))
            {
                return false;
            }
        }
        characters.next().is_none()
    }

    /// input_session_composition.cpp:602-627.
    pub(in crate::session) fn learn_accepted_typos(&self, selected: &WordItem) -> Option<String> {
        if selected.source != CandidateSource::Generated
            || !selected.sentence_association
            || selected.corrected_from.is_empty()
            || !self.scheme().supports_autocorrect()
        {
            return None;
        }
        let typed = normalized_syllables(&selected.pinyin.to_ascii_lowercase());
        let intended = normalized_syllables(&selected.canonical_pinyin);
        if typed.is_empty() || typed.len() != intended.len() {
            return None;
        }
        let pairs: Vec<(String, String)> = typed
            .into_iter()
            .zip(intended)
            .filter(|(typed, intended)| {
                typed != intended && syllable_typo_kind(typed, intended).is_some()
            })
            .collect();
        if pairs.is_empty() {
            return None;
        }
        self.typo_profile
            .record_accepted(&pairs)
            .err()
            .map(|_| diagnostics::TYPO_NOT_PERSISTED.to_owned())
    }

    /// 双拼的触点纠错能学的时候（当前请求带触点、开着纠错、内置方案、普通组字），返回方案。桌面和实体键盘的请求从不带触点，所以双拼学习只发生在触屏上。
    fn shuangpin_touch_learning(&self) -> Option<&'static crate::shuangpin::ShuangpinProfile> {
        let profile = self.shuangpin_profile();
        let request = self.engine.request();
        (self.scheme() == SchemeType::Shuangpin
            && self.local_mode == LocalInputMode::None
            && !self.dedicated_english
            && self.autocorrect_types != 0
            && profile.kind != ShuangpinProfileKind::Custom
            && !request.key_touches.is_empty()
            && request.key_geometry.is_some())
        .then_some(profile)
    }

    /// 双拼的纠错行：带 `corrected_from` 的整句纠错行（Generated，`sentence_association`），或带 `corrected_from` 的词库行（1–2 个音节的短输入纠错）。
    fn is_shuangpin_correction_row(row: &WordItem) -> bool {
        !row.corrected_from.is_empty()
            && ((row.source == CandidateSource::Generated && row.sentence_association)
                || row.source.is_dictionary())
    }

    /// 纠错行改动过的每个音节在本次请求的触点下是哪一对两键码（`touch_correction_pairs`）。行回答的按键要是带触点那串输入的前缀。
    fn shuangpin_correction_pairs(
        &self,
        profile: &'static crate::shuangpin::ShuangpinProfile,
        row: &WordItem,
    ) -> Option<Vec<CorrectionPair>> {
        let request = self.engine.request();
        let geometry = request.key_geometry.as_deref()?;
        let typed = row.pinyin.as_str();
        if !request.raw_input.starts_with(typed) {
            return None;
        }
        touch_correction_pairs(
            profile,
            typed,
            &request.key_touches[..typed.len()],
            geometry,
            &request.touch_tuning,
            LearnedTypos::new(&self.typo_profile, profile.kind),
            &row.canonical_pinyin,
            self.autocorrect_types,
        )
    }

    /// 双拼按两键码学触点纠错（#10018）。选中纠错行是接受：每个改动过的音节记一次 (按到的码 → 本次变体集里解到纠正后音节的码)。首选是纠错行、用户却选了别的行是拒绝：选中的行覆盖到的、读音不是纠正后那个音节的位置各记一次拒绝；没覆盖到的位置用户没表态，不记。`index` 是学习顺序里的位置，首选看的是显示出来的第一行。
    fn learn_shuangpin_touch_correction(&self, index: usize) -> Option<String> {
        let profile = self.shuangpin_touch_learning()?;
        let selected = self.ranking_list().get(index)?;
        let (pairs, outcome) = if Self::is_shuangpin_correction_row(selected) {
            let pairs = self.shuangpin_correction_pairs(profile, selected)?;
            (pairs, ShuangpinTypoOutcome::Accepted)
        } else {
            let first = self.candidates().first()?;
            if !Self::is_shuangpin_correction_row(first)
                || (first.word == selected.word
                    && first.canonical_pinyin == selected.canonical_pinyin)
            {
                return None;
            }
            let chosen = normalized_syllables(&selected.canonical_pinyin);
            let mut pairs = self.shuangpin_correction_pairs(profile, first)?;
            pairs.retain(|pair| {
                chosen
                    .get(pair.position)
                    .is_some_and(|syllable| syllable != pair.syllable)
            });
            (pairs, ShuangpinTypoOutcome::Rejected)
        };
        if pairs.is_empty() {
            return None;
        }
        let codes: Vec<([u8; 2], [u8; 2])> = pairs
            .iter()
            .map(|pair| (pair.typed, pair.intended))
            .collect();
        self.typo_profile
            .record_shuangpin(profile.kind, &codes, outcome)
            .err()
            .map(|_| diagnostics::TYPO_NOT_PERSISTED.to_owned())
    }

    /// 双拼：带触点的输入有落点支持的纠错可选（`touch_supported` 的整句纠错行，或带 `corrected_from` 的词库行），用户却按原样上屏，记一次抑制，之后同一串输入不再纠（`apply_autocorrect_suppression`）。沉到表尾、落点不支持的纠错行用户多半没看到，不算。
    fn learn_rejected_shuangpin_correction(&self) -> Option<String> {
        if !self.learning_enabled || !self.has_composition() {
            return None;
        }
        let profile = self.shuangpin_touch_learning()?;
        let input = self.engine.request().raw_input.as_str();
        if !is_storable_shuangpin_suppression(input) {
            return None;
        }
        let offered = self.candidates().iter().any(|item| {
            Self::is_shuangpin_correction_row(item)
                && (item.touch_supported || item.source.is_dictionary())
        });
        if !offered {
            return None;
        }
        self.typo_profile
            .record_shuangpin_suppression(profile.kind, input)
            .err()
            .map(|_| diagnostics::AUTOCORRECT_PREFERENCE_NOT_PERSISTED.to_owned())
    }

    /// On CommitRaw while a correction is offered (input_session_composition.cpp:629-656).
    pub(in crate::session) fn learn_rejected_correction(&mut self) -> Option<String> {
        if self.scheme() == SchemeType::Shuangpin {
            return self.learn_rejected_shuangpin_correction();
        }
        if !self.learning_enabled
            || !self.scheme().supports_autocorrect()
            || self.local_mode != LocalInputMode::None
            || self.dedicated_english
            || self.autocorrect_types == 0
            || !self.has_composition()
        {
            return None;
        }
        let request = self.engine.request();
        let cases = if request.enable_quanpin_helpcode {
            &request.raw_input_with_cases
        } else {
            &request.raw_input
        };
        let key = autocorrect_suppression_key(&request.raw_input, cases);
        // An input the store cannot hold (longer than its limit) is not a write failure to report on every Enter.
        if !is_storable_autocorrect_suppression(&key) {
            return None;
        }
        // A row labelled as corrected whose reading is the typed letters after all (a v/u spelling) offered nothing to reject.
        let typed_letters = fold_autocorrect_letters(&key);
        let correction_offered = self.candidates().iter().any(|item| {
            if item.corrected_from.is_empty() {
                return false;
            }
            let reading = if item.canonical_pinyin.is_empty() {
                &item.pinyin
            } else {
                &item.canonical_pinyin
            };
            fold_autocorrect_letters(reading) != typed_letters
        });
        if !correction_offered {
            return None;
        }
        self.typo_profile
            .record_suppression(&key)
            .err()
            .map(|_| diagnostics::AUTOCORRECT_PREFERENCE_NOT_PERSISTED.to_owned())
    }

    /// input_session_composition.cpp:658-691.
    pub(in crate::session) fn learn_pick_pair(
        &mut self,
        previous: &crate::session::chain::Pick,
        current: &crate::session::chain::Pick,
    ) -> Option<String> {
        if current
            .committed_at
            .saturating_duration_since(previous.committed_at)
            > Duration::from_secs(PICK_PAIR_MAX_GAP_SECONDS)
        {
            return None;
        }
        let word = join_words(&previous.word, &current.word);
        if count_utf8_chars(&word) > MAX_PICK_PAIR_WORD_CHARS || !is_all_han(&word) {
            return None;
        }
        let previous_key =
            normalize_canonical_pinyin_for_word(&previous.canonical_pinyin, &previous.word);
        let current_key =
            normalize_canonical_pinyin_for_word(&current.canonical_pinyin, &current.word);
        if previous_key.is_empty() || current_key.is_empty() {
            return None;
        }
        let key = append_canonical_pinyin(&previous_key, &current_key);
        let Ok(count) = record_pick_transition(
            self.journal_path(),
            &previous_key,
            &previous.word,
            &current_key,
            &current.word,
        ) else {
            return Some(diagnostics::PICK_TRANSITION_NOT_PERSISTED.to_owned());
        };
        if count < PICK_PAIR_WORD_THRESHOLD {
            return None;
        }
        // A word the user deleted must not come back from the same habit that created it.
        if !is_user_deleted(
            self.journal_path(),
            PersonalDictionaryKind::Pinyin,
            &key,
            &word,
        ) {
            // The counter stays so that the next occurrence retries the insert.
            if self
                .store_user_phrase_from_canonical_pinyin(&key, &word)
                .is_err()
            {
                return Some(diagnostics::PHRASE_NOT_PERSISTED.to_owned());
            }
            // The phrase engine only resets its own cache; the typing engine must see the new word on its next query.
            self.engine.reset_cache();
        }
        // The reference discards this result (ISC:686): a counter left behind only makes the next occurrence of the pair try the insert again, which finds the word and changes nothing.
        let _ = clear_pick_transition(
            self.journal_path(),
            &previous_key,
            &previous.word,
            &current_key,
            &current.word,
        );
        None
    }

    /// 组字与会话的关闭点（宿主 flush 组字、回车原文、无选中上屏、光标后编辑、上下文重置、会话丢弃）共用的收尾：打开的段是五笔段（`pieces` 非空且 `canonical_pinyin` 为空，与 `is_wubi_run` 的判定一致）就关闭计数，凑满 `PICK_PAIR_WORD_THRESHOLD` 即落库，已作废的段在这里丢弃；拼音 pick 原样放回，让调用方维持既有的丢弃语义。重复调用无副作用（段已空时直接返回）。
    pub(in crate::session) fn close_open_wubi_run(&mut self) {
        let Some(open) = self.chain.last_pick.take() else {
            return;
        };
        if open.pieces.is_empty() || !open.canonical_pinyin.is_empty() {
            self.chain.last_pick = Some(open);
            return;
        }
        let _ = self.close_wubi_run(&open);
    }

    /// 把一次五笔原生上屏记成累积段的一个片段（`commit.rs` 的 early-return 分支调用）：与上一片段间隔 ≤10s 时，合并 ≤12 字且片段数 <8 就续段，放不下就把整段作废（`overflowed`），作废的段继续吞掉后面的片段，直到下一个关闭点或 >10s 的间隔才重新开段；间隔 >10s 时先关闭上一段（凑满阈值即落库），再以本片段开新段。不在上限处切开再计前半段，是因为上限落在句子中间，切出来的前半段是在任意位置截断的半句话，同样的套话打三遍就会被学成词。无论哪条路都把新段写回 `chain.last_pick`。返回需要合并进上屏结果的诊断。
    pub(in crate::session) fn note_wubi_pick(
        &mut self,
        word: &str,
        now: Instant,
    ) -> Option<String> {
        let open = self.chain.last_pick.take();
        let mut diagnostic = None;
        let run = match open.as_ref() {
            Some(previous)
                if Self::is_wubi_run(previous) && Self::within_wubi_gap(previous, now) =>
            {
                if previous.overflowed || !Self::fits_wubi_run(previous, word) {
                    crate::session::chain::Pick {
                        committed_at: now,
                        overflowed: true,
                        ..previous.clone()
                    }
                } else {
                    let mut pieces = previous.pieces.clone();
                    pieces.push(count_utf8_chars(word) as u8);
                    crate::session::chain::Pick {
                        canonical_pinyin: String::new(),
                        word: join_words(&previous.word, word),
                        committed_at: now,
                        pieces,
                        overflowed: false,
                    }
                }
            }
            Some(previous) => {
                diagnostic = self.close_wubi_run(previous);
                Self::new_wubi_run(word, now)
            }
            None => Self::new_wubi_run(word, now),
        };
        self.chain.last_pick = Some(run);
        diagnostic
    }

    /// 打开的 pick 是不是五笔段：`pieces` 非空且 `canonical_pinyin` 为空，拼音 pick 不可能两者同时成立。
    fn is_wubi_run(previous: &crate::session::chain::Pick) -> bool {
        !previous.pieces.is_empty() && previous.canonical_pinyin.is_empty()
    }

    /// 与上一片段的间隔 ≤10s，下一片段仍属于这一段（续进去或让它作废）。
    fn within_wubi_gap(previous: &crate::session::chain::Pick, now: Instant) -> bool {
        now.saturating_duration_since(previous.committed_at)
            <= Duration::from_secs(PICK_PAIR_MAX_GAP_SECONDS)
    }

    /// 下一片段放得进这一段：合并后 ≤12 字且片段数 <8。
    fn fits_wubi_run(previous: &crate::session::chain::Pick, word: &str) -> bool {
        count_utf8_chars(&previous.word) + count_utf8_chars(word) <= MAX_WUBI_RUN_CHARS
            && previous.pieces.len() < MAX_WUBI_RUN_PIECES
    }

    fn new_wubi_run(word: &str, now: Instant) -> crate::session::chain::Pick {
        crate::session::chain::Pick {
            canonical_pinyin: String::new(),
            word: word.to_owned(),
            committed_at: now,
            pieces: vec![count_utf8_chars(word) as u8],
            overflowed: false,
        }
    }

    /// 关闭一个五笔累积段：已作废（`overflowed`）、不足两个片段、超上限、或 >4 字段里混着单字片段的段不计数；否则按整段全文记 `pick_transitions`（哨兵 previous_key），凑满 `PICK_PAIR_WORD_THRESHOLD`（3 次，与拼音凑对同一个阈值）时经 `wubi_learning::learn` 落库并清计数。日志与落库失败用拼音凑对同一组诊断码；计数留着让下一次同段的出现重试。
    pub(in crate::session) fn close_wubi_run(
        &mut self,
        run: &crate::session::chain::Pick,
    ) -> Option<String> {
        if run.overflowed
            || run.pieces.len() < 2
            || run.pieces.len() > MAX_WUBI_RUN_PIECES
            || count_utf8_chars(&run.word) > MAX_WUBI_RUN_CHARS
            || (count_utf8_chars(&run.word) > MAX_PICK_PAIR_WORD_CHARS
                && run.pieces.iter().any(|&piece| piece <= 1))
        {
            return None;
        }
        let Ok(count) = record_pick_transition(
            self.journal_path(),
            WUBI_RUN_SENTINEL,
            WUBI_RUN_SENTINEL,
            &run.word,
            &run.word,
        ) else {
            return Some(diagnostics::PICK_TRANSITION_NOT_PERSISTED.to_owned());
        };
        if count < PICK_PAIR_WORD_THRESHOLD {
            return None;
        }
        let wubi = self.engine.wubi_input_options();
        // 词被用户删过时 `learn` 自己跳过并返回 Ok(false)，计数照常清掉——与拼音凑对的删词不复活同一条路。
        if crate::user_dictionary::wubi_learning::learn(
            &self.paths,
            &run.word,
            wubi.profile,
            wubi.wubi_phrase_placement,
        )
        .is_err()
        {
            return Some(diagnostics::PHRASE_NOT_PERSISTED.to_owned());
        }
        // The phrase engine only resets its own cache; the typing engine must see the new word on its next query.
        self.engine.reset_cache();
        let _ = clear_pick_transition(
            self.journal_path(),
            WUBI_RUN_SENTINEL,
            WUBI_RUN_SENTINEL,
            &run.word,
            &run.word,
        );
        None
    }

    /// input_session.cpp:1158-1200.
    pub(in crate::session) fn record_personal_context(
        &mut self,
        selected: Option<&WordItem>,
        learned_sentence_word: bool,
        composition_left: bool,
    ) -> Option<String> {
        // Wubi never reaches here with a context: personal_context_applies() admits only quanpin and shuangpin.
        let Some(selected) = selected else {
            self.close_open_wubi_run();
            self.chain.reset();
            return None;
        };
        if !self.personal_context_applies() || learned_sentence_word {
            self.close_open_wubi_run();
            self.chain.reset();
            return None;
        }
        let dictionary = selected.source.is_dictionary();
        // 借用现有词文本：词库行直接借用词面，整句只收集各段的借用。
        let single = [selected.word.as_str()];
        let sentence: Vec<&str>;
        let words: &[&str] = if dictionary {
            &single
        } else if selected.source.is_generated_or_fallback() && !selected.sentence_words.is_empty()
        {
            sentence = selected.sentence_words.iter().map(String::as_str).collect();
            &sentence
        } else {
            self.close_open_wubi_run();
            self.chain.reset();
            return None;
        };
        let now = self.steady_now();
        let continues = self.chain.same_composition && self.chain.previous.is_some();
        let mut transitions = Vec::with_capacity(words.len());
        for (index, word) in words.iter().enumerate() {
            let times = if dictionary {
                DICTIONARY_PICK_TIMES
            } else if index == 0 && continues {
                2
            } else {
                1
            };
            transitions.push(PersonalTransition {
                earlier: self.chain.earlier.clone().unwrap_or_default(),
                previous: self.chain.previous.clone().unwrap_or_default(),
                word: (*word).to_owned(),
                times,
            });
            self.chain.advance(word, composition_left, now);
        }
        self.personal_context
            .record(&transitions)
            .err()
            .map(|_| diagnostics::PERSONAL_CONTEXT_NOT_PERSISTED.to_owned())
    }

    /// learning, personal context, engine view, quanpin or shuangpin.
    pub(in crate::session) fn personal_context_applies(&self) -> bool {
        self.learning_enabled
            && self.personal_context_enabled
            && self.local_mode == LocalInputMode::None
            && !self.dedicated_english
            && self.scheme().reranks_with_sentence_model()
    }
}

#[cfg(test)]
mod tests;
