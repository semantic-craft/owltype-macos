//! Gather enabled providers for a mixed-language query.

use super::placement::insert_mixed_rows_with_japanese;
use super::{
    CandidateQueries, MixedJapaneseRow, MIXED_ENGLISH_LIMIT, MIXED_EXPRESSIVE_MINIMUM_INPUT,
};
use crate::assets;
use crate::dictionary::english::{takes_priority_slot, takes_priority_slot_or_own};
use crate::lattice::offensive::is_offensive_english;
use crate::local::emoji::{query_mixed_emoji, query_mixed_kaomoji, ExpressiveRow};
use crate::local::symbol_candidates::{query_mixed_symbols, SymbolRow};
use crate::shuangpin::ShuangpinProfile;
use crate::types::{
    EnglishInputOptions, LocalInputMode, MixedExpressiveOptions, SchemeType, WordItem,
};
use crate::user_dictionary::journal::has_english_upsert;

/// 输入能不能整段切成完整音节。全拼看严格的完整音节（不认纠错和别名），双拼看是不是每两键一个音节；其余方案不让英文、日文领先，按完整算。
pub(crate) fn spells_whole_syllables(
    input: &str,
    scheme: SchemeType,
    profile: &ShuangpinProfile,
) -> bool {
    match scheme {
        SchemeType::Quanpin => crate::pinyin::segment::is_complete_pinyin_input(input),
        SchemeType::Shuangpin => crate::shuangpin::query::is_complete_input(input, profile),
        _ => true,
    }
}

impl CandidateQueries {
    /// 英文、emoji、颜文字、符号和日文混输行混入拼音列表，规则见 `insert_mixed_rows_with_japanese`。英文第一行默认进 candidate_queries.cpp:101-195 的优先位置（首选之后）；只有达到 `minimum_prefix`、`english_may_lead` 为真、输入拆不成完整音节（全拼 `is_complete_pinyin_input`，双拼 `is_complete_input`），且去重后剩下的第一行英文正好就是整段输入时，它才占首位。这条规则从不比较英文和拼音的权重，两边不在一个尺度上（#1040、#1063）。`japanese` 是调用方已经判定要混入的那一行日文（见 `InputSession::mixed_japanese_row`），这里只决定它的位置。符号行（打拼音出符号）另要 `symbols_allowed`：调用方在光标前缀解码和辅助码激活时传假，这两种情况下整段输入不是用户打的名称。`first_page_rows` 是宿主的每页候选数，英文组在首页最多占到这一行（`EnglishInputOptions::first_page_count`）。`mixed_enabled` 是候选混输总开关（`SessionOptions::mixed_candidates`），为假时各分成员不查，列表原样返回。不是全拼、双拼，在本地模式或专用英文里，或者什么都没开时原样返回。
    #[allow(clippy::too_many_arguments)]
    pub fn mixed(
        &mut self,
        candidates: Vec<WordItem>,
        prefix: &str,
        scheme: SchemeType,
        english: EnglishInputOptions,
        expressive: MixedExpressiveOptions,
        dedicated_english: bool,
        local_mode: LocalInputMode,
        english_may_lead: bool,
        symbols_allowed: bool,
        japanese: Option<MixedJapaneseRow>,
        first_page_rows: usize,
        mixed_enabled: bool,
    ) -> Vec<WordItem> {
        let anything_enabled = mixed_enabled
            && (english.mixed_candidates
                || expressive.emoji_candidates
                || expressive.kaomoji_candidates
                || (expressive.symbol_candidates && symbols_allowed)
                || japanese.is_some());
        if !anything_enabled
            || dedicated_english
            || local_mode != LocalInputMode::None
            || !scheme.allows_english_emoji_mixing()
            || prefix.is_empty()
        {
            return candidates;
        }

        let english_rows = self.mixed_english_rows(prefix, english);
        let (english_rows, english_tail, english_lead) =
            self.seat_english(english_rows, prefix, scheme, english, english_may_lead);
        let (emoji_rows, kaomoji_rows, symbol_rows) =
            self.mixed_expressive_rows(prefix, scheme, expressive, symbols_allowed);
        let mut candidates = insert_mixed_rows_with_japanese(
            candidates,
            english_rows,
            emoji_rows,
            kaomoji_rows,
            symbol_rows,
            english_lead,
            japanese,
            english.first_page_count,
            first_page_rows,
        );
        for row in english_tail {
            if !candidates.iter().any(|item| item.word == row.word) {
                candidates.push(row);
            }
        }
        candidates
    }

    fn mixed_english_rows(&mut self, prefix: &str, english: EnglishInputOptions) -> Vec<WordItem> {
        if english.mixed_candidates && prefix.bytes().all(|byte| byte.is_ascii_lowercase()) {
            if prefix.len() >= english.minimum_prefix {
                self.english_dictionary()
                    .query_prefix(prefix, MIXED_ENGLISH_LIMIT)
            } else if prefix.len() >= 2 {
                self.english_dictionary()
                    .query_exact(prefix)
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    }

    fn seat_english<'a>(
        &self,
        mut english_rows: Vec<WordItem>,
        prefix: &'a str,
        scheme: SchemeType,
        english: EnglishInputOptions,
        english_may_lead: bool,
    ) -> (Vec<WordItem>, Vec<WordItem>, Option<&'a str>) {
        // 英文粗俗词和蔑称不领先（`offensive_placement`），只在把拼写打全时坐优先位置，与中文粗俗词打全拼写时只让出首选一致。2 到 4 个字母、又能整段切成完整音节的输入（na、ai、bole），英文词和中文争的是同一串字母，查出来的第一行英文不论权重都会坐到首选之后，所以这时还要常见（`english::takes_priority_slot`），用户自己加过或选过、拼写打全了的词除外（`takes_priority_slot_or_own`，只有这一行要查日志）。坐不上的照原来的先后接在列表末尾。
        // 只有查到了英文才算音节完整性：双拼的判定每段要分配一次。下面的优先位置和领先都用这一个结果。
        let whole_syllables =
            !english_rows.is_empty() && spells_whole_syllables(prefix, scheme, self.profile);
        let short_pinyin = (2..=4).contains(&prefix.len()) && whole_syllables;
        let english_tail = self.defer_english_rows(&mut english_rows, prefix, short_pinyin);
        let offensive_first = english_rows
            .first()
            .is_some_and(|row| is_offensive_english(&row.word));
        let english_lead = (english_may_lead
            && prefix.len() >= english.minimum_prefix
            && !english_rows.is_empty()
            && !offensive_first
            && !whole_syllables)
            .then_some(prefix);
        (english_rows, english_tail, english_lead)
    }

    fn mixed_expressive_rows(
        &self,
        prefix: &str,
        scheme: SchemeType,
        expressive: MixedExpressiveOptions,
        symbols_allowed: bool,
    ) -> (Vec<ExpressiveRow>, Vec<ExpressiveRow>, Vec<SymbolRow>) {
        let shuangpin = self.profile;
        let long_enough = prefix.len() >= MIXED_EXPRESSIVE_MINIMUM_INPUT;
        let (emoji_rows, kaomoji_rows) =
            if long_enough && (expressive.emoji_candidates || expressive.kaomoji_candidates) {
                let others_db = self.paths.resource(assets::OTHER_DICTIONARY);
                let emoji_rows = if expressive.emoji_candidates {
                    query_mixed_emoji(prefix, scheme, &others_db, shuangpin)
                } else {
                    Vec::new()
                };
                let kaomoji_rows = if expressive.kaomoji_candidates {
                    query_mixed_kaomoji(prefix, scheme, &others_db, shuangpin)
                } else {
                    Vec::new()
                };
                (emoji_rows, kaomoji_rows)
            } else {
                (Vec::new(), Vec::new())
            };
        let symbol_rows = if expressive.symbol_candidates && symbols_allowed && long_enough {
            query_mixed_symbols(prefix, scheme, shuangpin)
        } else {
            Vec::new()
        };
        (emoji_rows, kaomoji_rows, symbol_rows)
    }

    fn defer_english_rows(
        &self,
        english_rows: &mut Vec<WordItem>,
        prefix: &str,
        short_pinyin: bool,
    ) -> Vec<WordItem> {
        let seats_without_journal = |row: &WordItem| {
            if short_pinyin {
                takes_priority_slot(row)
            } else {
                row.pinyin == prefix || !is_offensive_english(&row.word)
            }
        };
        // 都坐得上（最常见的情况）时不分配、不查日志。
        if english_rows.iter().all(seats_without_journal) {
            Vec::new()
        } else {
            let journal = self.paths.user(assets::USER_JOURNAL);
            let (seated, tail) = std::mem::take(english_rows).into_iter().partition(|row| {
                seats_without_journal(row)
                    || (short_pinyin
                        && takes_priority_slot_or_own(row, |row| {
                            row.pinyin == prefix && has_english_upsert(&journal, &row.pinyin)
                        }))
            });
            *english_rows = seated;
            tail
        }
    }
}
