//! Place, anchor and deduplicate rows within the first-page budget.

use super::MIXED_ENGLISH_LIMIT;
use crate::local::emoji::{ExpressiveRow, MIXED_FETCH_LIMIT, MIXED_RESULT_LIMIT};
use crate::local::symbol_candidates::{SymbolRow, MIXED_SYMBOL_LIMIT};
use crate::types::{CandidateSource, WordItem};

/// 日文混输要混进列表的那一行（来源 `MixedJapanese`），以及它是否领先。
#[derive(Debug, Clone, PartialEq)]
pub struct MixedJapaneseRow {
    pub item: WordItem,
    /// 占首位，否则进优先位置；规则见 `InputSession::mixed_japanese_row`。
    pub lead: bool,
}

pub(super) const MIXED_DEDUP_CAPACITY: usize =
    MIXED_ENGLISH_LIMIT + MIXED_SYMBOL_LIMIT + MIXED_FETCH_LIMIT * 2;
/// 输入含糊（单音节名称派、度，两个字母的首字母 `ax`、`jf`）时符号最早排在第几位（下标）：这样的输入能指的词太多，排到第 4 位，前三个词不被挤动。
const SYMBOL_AMBIGUOUS_SLOT: usize = 3;
/// 名称那个词不在候选里时，符号排在第几位（下标）：默认每页 6 个，下标 5 是第一页最后一位，看得见又不挤掉前面的词。
const SYMBOL_UNANCHORED_SLOT: usize = 5;

/// 26 键首屏最多放一行 emoji 或颜文字，余下的表达候选留到后面，避免占掉同音字的位置。
const MIXED_FIRST_PAGE_EXPRESSIVE_LIMIT: usize = 1;
/// 短候选列表直接线性找锚点，避免为索引表分配堆内存。
const EXPRESSIVE_ANCHOR_LINEAR_LIMIT: usize = 64;
/// 同一个候选词后每组最多保留一行表情，其他行移到列表末尾，避免表情连续占满首页。
const MIXED_ANCHORED_RESULT_LIMIT: usize = 1;

/// 每组先按文字与列表、与前面各组去重。英文的第一行放进优先位置（首选之后，有云候选、AI 候选时再往后），其余接在末尾；`english_lead` 是调用方判定英文可以领先的那段输入（拼音拆不开的整段），去重后剩下的第一行英文正好拼出它时占首位，有云候选、AI 候选时也一样，其余英文照旧接在末尾。完全匹配的那行因为和候选重复被去掉时不领先，不拿补全词顶上。emoji、颜文字接在它描绘的那个候选词后面，接不上的排在末尾，见 `anchor_expressive_rows`。
#[cfg(test)]
pub(super) fn insert_mixed_rows(
    candidates: Vec<WordItem>,
    english: Vec<WordItem>,
    emoji: Vec<ExpressiveRow>,
    kaomoji: Vec<ExpressiveRow>,
    english_lead: Option<&str>,
) -> Vec<WordItem> {
    insert_mixed_rows_with_japanese(
        candidates,
        english,
        emoji,
        kaomoji,
        Vec::new(),
        english_lead,
        None,
        1,
        0,
    )
}

/// `insert_mixed_rows` 再加上日文混输的那一行和符号行。日文行在英文之后、emoji 和颜文字之前放进列表，文字和已有候选（含刚放进去的英文）重复时不加；领先时占首位，英文已经按 `english_lead` 占了首位时排在它后面（下标 1）；不领先时进和英文相同的优先位置（`priority_slot`），排在英文那一行前面。`first_page_count` 是首页最多展示的英文候选数（`EnglishInputOptions::first_page_count`，1–3）：第一行英文进位之后，其余英文紧跟它继续占首页的空位，`first_page_rows`（宿主每页候选数）放不下的照旧接在列表末尾，0 表示不展开。符号行在英文之后、emoji 之前去重，所以和它文字相同的 emoji 行被去掉；比较时 emoji 去掉 U+FE0F，留下不带变体选择符的符号。符号行最后放，见 `place_symbol_rows`。
#[allow(clippy::too_many_arguments)]
pub(super) fn insert_mixed_rows_with_japanese(
    mut candidates: Vec<WordItem>,
    mut english: Vec<WordItem>,
    mut emoji: Vec<ExpressiveRow>,
    mut kaomoji: Vec<ExpressiveRow>,
    mut symbols: Vec<SymbolRow>,
    english_lead: Option<&str>,
    japanese: Option<MixedJapaneseRow>,
    first_page_count: usize,
    first_page_rows: usize,
) -> Vec<WordItem> {
    if english.is_empty()
        && emoji.is_empty()
        && kaomoji.is_empty()
        && symbols.is_empty()
        && japanese.is_none()
    {
        return candidates;
    }
    deduplicate_providers(
        &candidates,
        &mut english,
        &mut symbols,
        &mut emoji,
        &mut kaomoji,
    );
    candidates.reserve(
        english.len()
            + emoji.len()
            + kaomoji.len()
            + symbols.len()
            + usize::from(japanese.is_some()),
    );

    place_languages(
        &mut candidates,
        english,
        english_lead,
        japanese,
        first_page_count,
        first_page_rows,
    );
    anchor_expressive_rows(&mut candidates, emoji, kaomoji, first_page_rows);
    place_symbol_rows(&mut candidates, symbols);
    candidates
}

fn deduplicate_providers(
    candidates: &[WordItem],
    english: &mut Vec<WordItem>,
    symbols: &mut Vec<SymbolRow>,
    emoji: &mut Vec<ExpressiveRow>,
    kaomoji: &mut Vec<ExpressiveRow>,
) {
    // 借用现有候选词并原地筛掉重复项；释放这些借用后再把候选行移入结果。
    let (english_unique, symbol_unique, emoji_unique, kaomoji_unique) = {
        let mut seen = [None; MIXED_DEDUP_CAPACITY];
        let mut seen_length = 0;
        let english_unique = unique_mask(
            english.iter().map(|item| item.word.as_str()),
            candidates,
            &mut seen,
            &mut seen_length,
        );
        let symbol_unique = unique_mask(
            symbols.iter().map(|row| row.item.word.as_str()),
            candidates,
            &mut seen,
            &mut seen_length,
        );
        let emoji_unique = unique_mask(
            emoji.iter().map(|row| row.item.word.as_str()),
            candidates,
            &mut seen,
            &mut seen_length,
        );
        let kaomoji_unique = unique_mask(
            kaomoji.iter().map(|row| row.item.word.as_str()),
            candidates,
            &mut seen,
            &mut seen_length,
        );
        (english_unique, symbol_unique, emoji_unique, kaomoji_unique)
    };
    retain_masked_rows(english, english_unique);
    retain_masked_rows(symbols, symbol_unique);
    retain_masked_rows(emoji, emoji_unique);
    retain_masked_rows(kaomoji, kaomoji_unique);
    if !symbols.is_empty() {
        // ✔️ 和符号 ✔ 是同一个字形的两种样式，只留符号行。
        emoji.retain(|row| {
            !symbols
                .iter()
                .any(|symbol| same_without_variation_selector(&row.item.word, &symbol.item.word))
        });
    }
}

fn place_languages(
    candidates: &mut Vec<WordItem>,
    english: Vec<WordItem>,
    english_lead: Option<&str>,
    japanese: Option<MixedJapaneseRow>,
    first_page_count: usize,
    first_page_rows: usize,
) {
    let mut english = english.into_iter();
    let mut english_led = false;
    let mut english_seat = None;
    if let Some(first) = english.next() {
        english_led = english_lead.is_some_and(|input| first.pinyin == input);
        let slot = if english_led {
            0
        } else {
            priority_slot(candidates)
        };
        candidates.insert(slot, first);
        english_seat = Some(slot);
    }
    if let Some(japanese) =
        japanese.filter(|row| !candidates.iter().any(|item| item.word == row.item.word))
    {
        let slot = if japanese.lead {
            usize::from(english_led)
        } else {
            priority_slot(candidates)
        };
        if let Some(seat) = &mut english_seat {
            *seat += usize::from(slot <= *seat);
        }
        candidates.insert(slot, japanese.item);
    }
    // 首页英文上限（Windows `cn_en_mixed_input_first_page_count`）：第一行之后的英文紧跟它继续占首页的空位，
    // 首页放不下或只有一行时照旧接在列表末尾。第一行总能留位，所以 `first_page_count` 至少能放一个。
    if let Some(seat) = english_seat {
        let room = first_page_rows.saturating_sub(seat + 1);
        let extra = usize::min(first_page_count.saturating_sub(1), room);
        let extra: Vec<WordItem> = english.by_ref().take(extra).collect();
        candidates.splice(seat + 1..seat + 1, extra);
        candidates.extend(english);
    }
}

/// 九宫格的混排：英文行已经按九宫格自己的规则插进了列表，emoji、颜文字和符号按与 26 键相同的规则去重、定位（`insert_mixed_rows_with_japanese`）。
pub(crate) fn insert_expressive_rows(
    candidates: Vec<WordItem>,
    emoji: Vec<ExpressiveRow>,
    kaomoji: Vec<ExpressiveRow>,
    symbols: Vec<SymbolRow>,
) -> Vec<WordItem> {
    insert_mixed_rows_with_japanese(
        candidates,
        Vec::new(),
        emoji,
        kaomoji,
        symbols,
        None,
        None,
        0,
        0,
    )
}

/// 两段文字去掉 U+FE0F（emoji 样式的变体选择符）后相同。
fn same_without_variation_selector(left: &str, right: &str) -> bool {
    left.chars()
        .filter(|&character| character != '\u{FE0F}')
        .eq(right.chars().filter(|&character| character != '\u{FE0F}'))
}

fn symbol_slot(row: &SymbolRow, first_position: &dyn Fn(&str) -> Option<usize>) -> Option<usize> {
    let anchor = row
        .anchors
        .iter()
        .filter_map(|anchor| first_position(anchor))
        .min();
    Some(match anchor {
        Some(anchor) if row.ambiguous => (anchor + 1).max(SYMBOL_AMBIGUOUS_SLOT),
        Some(anchor) => anchor + 1,
        None if row.unanchored => SYMBOL_UNANCHORED_SLOT,
        None => return None,
    })
}

/// 符号行接在它名称那个词（锚定词）后面，同一个词后面先符号、再 emoji、再颜文字（emoji 已经接好，插在锚定词下标 + 1 就把它们推到后面）：
///
/// - 锚定词在候选里：紧跟在第一个锚定词后面，几个名称给出同一个符号时取其中排得最靠前的；输入含糊（单音节名称、两个字母的首字母）时最早排在 `SYMBOL_AMBIGUOUS_SLOT`。
/// - 锚定词不在候选里：全拼两个音节以上和拉丁名称排在 `SYMBOL_UNANCHORED_SLOT`，单音节和首字母匹配不出。
///
/// 所有位置都 ≥ 1，列表空时不加，所以混排时符号不占首位。混排之后名称词还可能被挪走（只出单字、固定位置），那一步由 `keep_expressive_rows_off_the_lead` 兜住。位置超过列表长度时接在末尾。
fn place_symbol_rows(list: &mut Vec<WordItem>, mut symbols: Vec<SymbolRow>) {
    if symbols.is_empty() || list.is_empty() {
        return;
    }
    debug_assert!(symbols.len() <= MIXED_SYMBOL_LIMIT);
    // （插在第几行，组内第几行），排好序就是插入的先后。
    let mut placed = [(0_usize, 0_usize); MIXED_SYMBOL_LIMIT];
    let mut placed_length = 0;
    let length = list.len();
    with_first_position(list, |first_position| {
        for (index, row) in symbols.iter().enumerate() {
            let Some(slot) = symbol_slot(row, first_position) else {
                continue;
            };
            placed[placed_length] = (slot.min(length), index);
            placed_length += 1;
        }
    });
    let placed = &mut placed[..placed_length];
    placed.sort_unstable();
    // 从后往前插：后面的插入不移动前面的位置；同一个位置倒着插，插完正好是查询的先后。
    for &(slot, index) in placed.iter().rev() {
        list.insert(slot, std::mem::take(&mut symbols[index].item));
    }
}

/// 混排的 emoji、颜文字和符号行（来源 `Emoji`、`Kaomoji`）总跟在一个词后面，混排时不占首位；但混排之后列表还会变：只出单字筛掉了多字的名称词，固定位置把名称词挪到了后面，接在它后面的行就顶到了首位，空格会直接上屏它（W#842）。这一步在列表定型后补救：首位是这些行时，把后面第一个能挪的词提到首位，它前面的这些行各往后挪一位，填上它空出来的位置。
///
/// 能挪的词是没有固定位置、也不坐在线座位（云候选、AI）的行，前面夹着的固定词和在线行原地不动；没有这样的词时退而取第一个普通词（固定位置的词也算），仍然不碰在线行（占位席位不能被选中，Windows 候选窗也不画它，见 #11896）。整个列表都是这些行、或只剩在线行时不动。
pub(crate) fn keep_expressive_rows_off_the_lead(list: &mut [WordItem]) {
    let expressive = |item: &WordItem| {
        matches!(
            item.source,
            CandidateSource::Emoji | CandidateSource::Kaomoji
        )
    };
    if !list.first().is_some_and(expressive) {
        return;
    }
    let Some(word) = list
        .iter()
        .position(|item| {
            !expressive(item) && item.fixed_position == 0 && !item.source.takes_online_seat()
        })
        .or_else(|| {
            // 没有能挪的词时退而取第一个非表情行；在线行（云候选、AI 行和它们的占位席位）仍然原地不动。
            // 占位席位不是词，也选不中，Windows 候选窗还不画它，把它提到首位会让整页一个高亮行也没有（#11896）。
            list.iter()
                .position(|item| !expressive(item) && !item.source.takes_online_seat())
        })
    else {
        return;
    };
    // 从词的位置往前，逐个和前面的表情、符号行交换：词换到首位，这些行按原来的先后各占下一个这样的位置，中间的词不动。
    let mut at = word;
    for earlier in (0..word).rev() {
        if expressive(&list[earlier]) {
            list.swap(earlier, at);
            at = earlier;
        }
    }
}

/// 把「某个词在列表里第一次出现的位置」交给 `use_positions`。短列表直接线性找，不分配堆内存；26 键的列表常有几百行（`ji` 七百多行），每个词都从头扫一遍太慢，先把候选词连同位置排好序再二分查找，同一个词出现几次时取最前面的位置。
fn with_first_position<R>(
    list: &[WordItem],
    use_positions: impl FnOnce(&dyn Fn(&str) -> Option<usize>) -> R,
) -> R {
    if list.len() <= EXPRESSIVE_ANCHOR_LINEAR_LIMIT {
        use_positions(&|word: &str| list.iter().position(|candidate| candidate.word == word))
    } else {
        let mut words: Vec<(&str, usize)> = list
            .iter()
            .enumerate()
            .map(|(at, candidate)| (candidate.word.as_str(), at))
            .collect();
        words.sort_unstable();
        use_positions(&|word: &str| {
            let at = words.partition_point(|(known, _)| *known < word);
            words
                .get(at)
                .filter(|(known, _)| *known == word)
                .map(|(_, position)| *position)
        })
    }
}

/// 英文第一行默认的位置：首选之后；有云候选时在它之后。AI 候选不算：引擎把 AI 行排在最后，第一条显示在第一页最后一格（input-runtime 的 `normalize_online_slots`），英文行的位置因此在回答到达前后不变（#6888）。拼音拆不开、英文完全匹配时不用它，英文直接占首位（见 `insert_mixed_rows`）。
fn priority_slot(candidates: &[WordItem]) -> usize {
    let has_cloud = candidates.iter().any(|item| {
        matches!(
            item.source,
            CandidateSource::CloudSuggestion | CandidateSource::CloudPending
        )
    });
    (1 + usize::from(has_cloud)).min(candidates.len())
}

/// 一行 emoji 或颜文字的某个关键词正好是某个候选词时，紧接在第一个这样的候选后面；同一个词后每组只保留一行，其余行按查询顺序排到末尾，避免表情连续挤占首页。它总跟在一个词后面，所以不会占首选。接不上任何候选的行每组只留前 `MIXED_RESULT_LIMIT` 行，emoji 在前，排在列表末尾。只对插入前的行找词，混入的行不互相接。容量由调用方预留；有关键词时为候选词的有序索引分配一次。
fn anchor_expressive_rows(
    list: &mut Vec<WordItem>,
    mut emoji: Vec<ExpressiveRow>,
    mut kaomoji: Vec<ExpressiveRow>,
    first_page_rows: usize,
) {
    // （接在第几行后面，组，组内第几行），按字典序排好就是插入的先后。
    let mut anchored = [(0_usize, 0_usize, 0_usize); MIXED_FETCH_LIMIT * 2];
    let mut anchored_length = 0;
    let mut placed = [0_u64; 2];
    let mut anchored_slots = [(0_usize, 0_usize); MIXED_FETCH_LIMIT * 2];
    let mut anchored_slots_length = 0;
    let any_keywords = emoji
        .iter()
        .chain(kaomoji.iter())
        .any(|row| !row.keywords.is_empty());
    if any_keywords {
        let mut add_anchors = |first_position: &dyn Fn(&str) -> Option<usize>| {
            for (group, rows) in [&emoji, &kaomoji].into_iter().enumerate() {
                debug_assert!(rows.len() <= MIXED_FETCH_LIMIT);
                for (index, row) in rows.iter().enumerate() {
                    let anchor = row
                        .keywords
                        .split_whitespace()
                        .filter_map(first_position)
                        .min();
                    if let Some(anchor) = anchor {
                        let already_placed = anchored_slots[..anchored_slots_length]
                            .iter()
                            .filter(|&&(known_group, known_anchor)| {
                                known_group == group && known_anchor == anchor
                            })
                            .count()
                            >= MIXED_ANCHORED_RESULT_LIMIT;
                        if already_placed {
                            continue;
                        }
                        anchored[anchored_length] = (anchor, group, index);
                        anchored_length += 1;
                        anchored_slots[anchored_slots_length] = (group, anchor);
                        anchored_slots_length += 1;
                    }
                }
            }
        };
        with_first_position(list, |first_position| add_anchors(first_position));
    }
    let anchored = &mut anchored[..anchored_length];
    anchored.sort_unstable();
    let mut selected = [(0_usize, 0_usize, 0_usize); MIXED_FETCH_LIMIT * 2];
    let mut selected_length = 0;
    let mut inserted_before = 0;
    let enforce_first_page_limit = first_page_rows > 0 && list.len() >= first_page_rows;
    let mut first_page_expressive = list
        .iter()
        .take(first_page_rows)
        .filter(|item| {
            matches!(
                item.source,
                CandidateSource::Emoji | CandidateSource::Kaomoji
            )
        })
        .count();
    for &(anchor, group, index) in anchored.iter() {
        let position = anchor + 1 + inserted_before;
        let in_first_page = enforce_first_page_limit && position < first_page_rows;
        if in_first_page && first_page_expressive >= MIXED_FIRST_PAGE_EXPRESSIVE_LIMIT {
            continue;
        }
        selected[selected_length] = (anchor, group, index);
        selected_length += 1;
        inserted_before += 1;
        placed[group] |= 1 << index;
        if in_first_page {
            first_page_expressive += 1;
        }
    }
    // 从后往前插：后面的插入不移动前面的锚点；同一个锚点倒着插，插完正好是要的先后。
    for &(anchor, group, index) in selected[..selected_length].iter().rev() {
        let rows = if group == 0 { &mut emoji } else { &mut kaomoji };
        list.insert(anchor + 1, std::mem::take(&mut rows[index].item));
    }
    for (group, rows) in [emoji, kaomoji].into_iter().enumerate() {
        list.extend(
            rows.into_iter()
                .enumerate()
                .filter(|(index, _)| placed[group] & (1 << index) == 0)
                .take(MIXED_RESULT_LIMIT)
                .map(|(_, row)| row.item),
        );
    }
}

/// 用位掩码原地移除重复行，保留首次出现的顺序和原列表容量。
pub(super) fn retain_masked_rows<T>(rows: &mut Vec<T>, mut mask: u64) {
    let mut index = 0;
    rows.retain(|_| {
        let keep = mask & 1 != 0;
        mask >>= 1;
        index += 1;
        debug_assert!(index <= u64::BITS as usize);
        keep
    });
}

/// 用位掩码记录每组候选的首次出现，避免为受协议限制的短列表分配布尔数组。
pub(super) fn unique_mask<'a>(
    words: impl Iterator<Item = &'a str>,
    existing: &[WordItem],
    seen: &mut [Option<&'a str>; MIXED_DEDUP_CAPACITY],
    seen_length: &mut usize,
) -> u64 {
    words.enumerate().fold(0, |mask, (index, word)| {
        debug_assert!(index < u64::BITS as usize);
        let duplicate = existing
            .iter()
            .any(|candidate| candidate.word.as_str() == word)
            || seen[..*seen_length]
                .iter()
                .flatten()
                .any(|seen| *seen == word);
        if duplicate {
            return mask;
        }
        seen[*seen_length] = Some(word);
        *seen_length += 1;
        mask | (1_u64 << index)
    })
}
