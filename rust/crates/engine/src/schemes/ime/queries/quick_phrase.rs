//! Merge quick phrases while preserving their configured positions.

use super::CandidateQueries;
use crate::assets;
use crate::local::quick_phrase::{query_exact_quick_phrases, usable_quick_phrase_table};
use crate::types::{CandidateSource, QuickPhraseEntry, WordItem};

/// 没有学习记录时整组快捷短语的默认槽位（组前面有几个计位候选），#9702：追加在全部普通候选之后，高频码的短语会落到十几页之外。记每页 `P = max(first_page_rows, 1)` 个、计位的普通候选 `N` 个、短语 `phrases` 条：`N < P` 时返回 `None`，整组照旧接在普通候选之后；否则首页让出 `k = max(min(phrases, ⌊P/2⌋), 1)` 格，槽位是 `max(P - k, 1)`。首页至少留下前一半普通候选，首选永远是普通候选；整组连在一起，放不下的接在下一页开头。
fn default_quick_phrase_slot(
    candidates: &[WordItem],
    phrases: usize,
    first_page_rows: usize,
) -> Option<usize> {
    let page = first_page_rows.max(1);
    let ordinary = candidates
        .iter()
        .filter(|item| counts_toward_quick_phrase_slot(item))
        .count();
    if phrases == 0 || ordinary < page {
        return None;
    }
    let seats = phrases.min(page / 2).max(1);
    Some(page.saturating_sub(seats).max(1))
}

/// 槽位计数的普通候选（`counts_toward_quick_phrase_slot`，quick_phrase_query.cpp:123-143）：固定位置的行、快捷短语自己和混输/在线/插件/联系人行都不算。
pub(crate) fn counts_toward_quick_phrase_slot(item: &WordItem) -> bool {
    if item.fixed_position > 0 {
        return false;
    }
    !matches!(
        item.source,
        CandidateSource::QuickPhrase
            | CandidateSource::CloudSuggestion
            | CandidateSource::CloudPending
            | CandidateSource::AiSuggestion
            | CandidateSource::AiPending
            | CandidateSource::EnglishDictionary
            | CandidateSource::Emoji
            | CandidateSource::Kaomoji
            | CandidateSource::MixedJapanese
            | CandidateSource::Multilingual
            | CandidateSource::Plugin
            | CandidateSource::Contact
    )
}

impl CandidateQueries {
    /// 保留 K 模式能用的宿主短语行，丢弃其余。
    pub fn set_quick_phrase_table(&mut self, table: &[QuickPhraseEntry]) {
        self.quick_phrase_table = usable_quick_phrase_table(table);
    }

    pub(crate) fn quick_phrase_position(&self, code: &str, text: &str) -> Option<usize> {
        let start = self
            .quick_phrase_table
            .partition_point(|entry| entry.key.as_str() < code);
        self.quick_phrase_table[start..]
            .iter()
            .take_while(|entry| entry.key == code)
            .find(|entry| entry.text == text)
            .and_then(|entry| entry.position.map(usize::from))
    }

    /// 按码表位置摆放快捷短语；同一名次保留候选次序，空出来的名次就近收拢。
    pub(crate) fn apply_quick_phrase_positions(
        &self,
        code: &str,
        candidates: &mut Vec<WordItem>,
        is_url_completion: impl Fn(&WordItem) -> bool,
    ) {
        if self.quick_phrase_table.is_empty() {
            return;
        }
        let positioned = |row: &WordItem| {
            if row.source == CandidateSource::QuickPhrase && row.fixed_position == 0 {
                self.quick_phrase_position(code, &row.word)
            } else {
                None
            }
        };
        if !candidates.iter().any(|row| positioned(row).is_some()) {
            return;
        }
        let reserved = |row: &WordItem| {
            row.fixed_position > 0
                || row.source.takes_online_seat()
                || row.source == CandidateSource::Contact
                || is_url_completion(row)
        };
        let mut ordinary = Vec::new();
        let mut positions = Vec::new();
        let mut moved = Vec::new();
        let mut slots: Vec<_> = candidates
            .drain(..)
            .enumerate()
            .map(|(index, row)| {
                if reserved(&row) {
                    return Some(row);
                }
                positions.push(index);
                if let Some(position) = positioned(&row) {
                    moved.push((position - 1, row));
                } else {
                    ordinary.push(row);
                }
                None
            })
            .collect();
        moved.sort_by_key(|(position, _)| *position);
        let mut next = 0;
        for (position, row) in moved {
            let index = positions
                .partition_point(|&index| index < position)
                .max(next)
                .min(ordinary.len());
            ordinary.insert(index, row);
            next = index + 1;
        }
        for (index, row) in positions.into_iter().zip(ordinary) {
            slots[index] = Some(row);
        }
        candidates.extend(slots.into_iter().flatten());
    }

    /// 普通组字的编码恰好是某条快捷短语的编码时，把短语并进候选：`slot` 为 `Some(n)` 时插在第 n 个计位候选之后（`quick_phrase_slots` 学下来的位置）；为 `None`（`quick_phrase_frequency` 关着或还没有学习记录）时按 `first_page_rows`（宿主每页候选数）落在首页尾部，规则见 [`default_quick_phrase_slot`]。只认整个编码，不按前缀匹配（见 [`query_exact_quick_phrases`]）。
    pub fn insert_quick_phrase_candidates(
        &self,
        code: &str,
        candidates: &mut Vec<WordItem>,
        slot: Option<usize>,
        first_page_rows: usize,
    ) {
        if code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_lowercase()) {
            return;
        }
        let phrases = self.new_quick_phrases(code, candidates);
        let unpositioned = phrases
            .iter()
            .filter(|row| self.quick_phrase_position(code, &row.word).is_none())
            .count();
        let slot =
            slot.or_else(|| default_quick_phrase_slot(candidates, unpositioned, first_page_rows));
        let Some(slot) = slot else {
            candidates.extend(phrases);
            return;
        };
        let index = insertion_index(candidates, slot);
        candidates.splice(index..index, phrases);
    }

    fn new_quick_phrases(&self, code: &str, candidates: &[WordItem]) -> Vec<WordItem> {
        let merged = query_exact_quick_phrases(
            code,
            &self.paths.dictionary(assets::MAIN_DICTIONARY),
            if self.quick_phrase_table_in_candidates {
                &self.quick_phrase_table
            } else {
                &[]
            },
        );
        merged
            .candidates
            .into_iter()
            .filter(|candidate| {
                !candidates
                    .iter()
                    .any(|existing| existing.word == candidate.word)
            })
            .collect()
    }
}

fn insertion_index(candidates: &[WordItem], slot: usize) -> usize {
    // slot 是「组前面有几个计位候选」：0 放最前，n 放第 n 个之后，超出放回末尾。
    if slot == 0 {
        0
    } else {
        candidates
            .iter()
            .enumerate()
            .filter(|(_, item)| counts_toward_quick_phrase_slot(item))
            .nth(slot - 1)
            .map(|(index, _)| index + 1)
            .unwrap_or(candidates.len())
    }
}
