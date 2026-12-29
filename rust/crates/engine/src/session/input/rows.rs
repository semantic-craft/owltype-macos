//! Candidate snapshots, ranking keys and syllable operations shared by mixing and learning.
use crate::pinyin::segment::split_segments;
use crate::pinyin::syllables::normalize_umlaut_aliases;
use crate::types::WordItem;

/// Split and umlaut-normalised syllables of a reading.
pub(super) fn normalized_syllables(pinyin: &str) -> Vec<String> {
    let mut segments = split_segments(pinyin);
    normalize_umlaut_aliases(&mut segments);
    segments
}

/// 只需判断句子长度时统计分隔符，避免为每个音节复制字符串。
pub(super) fn segment_count(pinyin: &str) -> usize {
    if pinyin.is_empty() {
        0
    } else {
        pinyin.bytes().filter(|&byte| byte == b'\'').count() + 1
    }
}

pub(super) fn join_words(first: &str, second: &str) -> String {
    let mut word = String::with_capacity(first.len() + second.len());
    word.push_str(first);
    word.push_str(second);
    word
}

/// 只复制实际参与排名的行，避免先复制完整排序列表再筛选一遍。
pub(super) fn clone_matching_rows(
    ordered: &[WordItem],
    mut matches: impl FnMut(&WordItem) -> bool,
) -> Vec<WordItem> {
    ordered
        .iter()
        .filter(|item| matches(item))
        .cloned()
        .collect()
}

pub(super) fn english_position_context(input: &str) -> String {
    let mut context = String::with_capacity("english:".len() + input.len());
    context.push_str("english:");
    context.extend(
        input
            .chars()
            .map(|character| character.to_ascii_lowercase()),
    );
    context
}

pub(super) fn plain_position_context(context: &str) -> String {
    let mut plain = String::with_capacity(context.len());
    plain.extend(context.chars().filter(|character| *character != '\''));
    plain
}

pub(in crate::session) fn clone_candidate_rows(
    source: &[WordItem],
    destination: &mut Vec<WordItem>,
) {
    let common = source.len().min(destination.len());
    for (target, item) in destination.iter_mut().take(common).zip(source.iter()) {
        target.pinyin.clone_from(&item.pinyin);
        target.canonical_pinyin.clone_from(&item.canonical_pinyin);
        target.word.clone_from(&item.word);
        target.weight = item.weight;
        target.source = item.source;
        target.scheme = item.scheme;
        target.fixed_position = item.fixed_position;
        target.fuzzy = item.fuzzy;
        target.corrected_from.clone_from(&item.corrected_from);
        target.sentence_association = item.sentence_association;
        target.sentence_words.clone_from(&item.sentence_words);
        target.touch_supported = item.touch_supported;
        target.confident_correction = item.confident_correction;
    }
    if destination.len() > source.len() {
        destination.truncate(source.len());
    } else {
        destination.extend(source[common..].iter().cloned());
    }
}

pub(super) fn split_wubi_candidates(items: &mut Vec<WordItem>) -> Vec<WordItem> {
    let mut wubi_count = 0;
    for index in 0..items.len() {
        if WordItem::is_wubi_native_candidate(&items[index]) {
            if index != wubi_count {
                items[wubi_count..=index].rotate_right(1);
            }
            wubi_count += 1;
        }
    }
    items.split_off(wubi_count)
}
