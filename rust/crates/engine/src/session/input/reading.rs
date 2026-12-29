//! Canonical readings, helpcode boundaries and display spelling derived from a request.
use crate::pinyin::autocorrect::{
    autocorrect_cut_detail, looks_like_syllable_with_jianpin_tail, AutocorrectCutSegment,
};
use crate::pinyin::segment::is_complete_pinyin_input;
use crate::shuangpin::query::{
    detect_active_double_helpcode_length, effective_input_length, is_complete_input,
    raw_length_for_effective_prefix, remove_manual_delimiters, standalone_direct_helpcode,
};
use crate::shuangpin::ShuangpinProfile;
use crate::text::count_han_chars;
use crate::types::{request_autocorrect_mask, QueryRequest};
use std::borrow::Cow;

/// A shuangpin composition split into the pinyin keys and a trailing helpcode (input_session_composition.cpp:111-163).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct ShuangpinCompositionBase<'a> {
    pub raw_input: Cow<'a, str>,
    pub raw_input_with_cases: Cow<'a, str>,
    /// Manual delimiters removed.
    pub effective_raw_input: Cow<'a, str>,
    pub effective_raw_input_with_cases: Cow<'a, str>,
    pub helpcode_length: usize,
}

pub(super) fn resolve_shuangpin_composition_base<'a>(
    request: &'a QueryRequest,
    profile: &ShuangpinProfile,
) -> ShuangpinCompositionBase<'a> {
    let raw_input = Cow::Borrowed(request.raw_input.as_str());
    let raw_input_with_cases = if request.raw_input_with_cases.is_empty() {
        Cow::Borrowed(request.raw_input.as_str())
    } else {
        Cow::Borrowed(request.raw_input_with_cases.as_str())
    };
    let effective_raw_input = remove_manual_delimiters_cow(request.raw_input.as_str());
    let raw_input_with_cases_source = if request.raw_input_with_cases.is_empty() {
        request.raw_input.as_str()
    } else {
        request.raw_input_with_cases.as_str()
    };
    let effective_raw_input_with_cases = remove_manual_delimiters_cow(raw_input_with_cases_source);
    ShuangpinCompositionBase {
        effective_raw_input,
        effective_raw_input_with_cases,
        raw_input,
        raw_input_with_cases,
        helpcode_length: active_shuangpin_helpcode_length(request, profile),
    }
}

fn remove_manual_delimiters_cow(raw: &str) -> Cow<'_, str> {
    if raw.contains('\'') {
        Cow::Owned(remove_manual_delimiters(raw))
    } else {
        Cow::Borrowed(raw)
    }
}

pub(super) fn remove_delimiters(segmented: &str) -> String {
    let mut result = String::with_capacity(segmented.len());
    result.extend(segmented.chars().filter(|c| *c != '\''));
    result
}

pub(super) fn with_trailing_separator<'a>(
    preedit: Cow<'a, str>,
    request: &QueryRequest,
) -> Cow<'a, str> {
    if request.raw_input_with_cases.ends_with('\'') && !preedit.ends_with('\'') {
        let mut preedit = preedit.into_owned();
        preedit.push('\'');
        Cow::Owned(preedit)
    } else {
        preedit
    }
}

/// A consumed prefix can leave the remainder starting with the separator that followed it.
pub(super) fn remove_consumed_leading_separators(raw: &str) -> &str {
    raw.trim_start_matches('\'')
}

/// Detect an active shuangpin helpcode without constructing the owned composition base. The
/// candidate refresh path only needs this length to decide whether dynamic rows can move.
pub(super) fn active_shuangpin_helpcode_length(
    request: &QueryRequest,
    profile: &ShuangpinProfile,
) -> usize {
    if !request.enable_shuangpin_helpcode
        || !(request.shuangpin_helpcode_modes.direct || standalone_direct_helpcode(request))
    {
        return 0;
    }
    let raw = &request.raw_input;
    let raw_with_cases = if request.raw_input_with_cases.is_empty() {
        raw
    } else {
        &request.raw_input_with_cases
    };
    if effective_input_length(raw) == 0 {
        return 0;
    }
    if detect_active_double_helpcode_length(raw, raw_with_cases, profile) == 2 {
        return 2;
    }
    let length = effective_input_length(raw);
    if length % 2 == 1 && length > 1 {
        let raw_prefix_length = raw_length_for_effective_prefix(raw, length - 1);
        // 音节后手打的撇号把下一键明确交给新的拼音段。
        let separated = raw.as_bytes().get(raw_prefix_length) == Some(&b'\'');
        if !separated && is_complete_input(&raw[..raw_prefix_length], profile) {
            return 1;
        }
    }
    0
}

/// 所选词的规范读音：撇号段数等于字符数，且每段可完整切分（input_session_composition.cpp:76-96）。
pub(super) fn normalize_canonical_pinyin_for_word(pinyin: &str, word: &str) -> String {
    if canonical_pinyin_is_valid_for_word(pinyin, word) {
        pinyin.to_owned()
    } else {
        String::new()
    }
}

// 只读调用直接复用校验结论；需要保存读音的调用仍由拥有型接口复制结果。
pub(super) fn canonical_pinyin_is_valid_for_word(pinyin: &str, word: &str) -> bool {
    if pinyin.is_empty() {
        return false;
    }
    let segment_count = pinyin.bytes().filter(|&byte| byte == b'\'').count() + 1;
    if segment_count != count_han_chars(word) {
        return false;
    }
    !pinyin
        .split('\'')
        .any(|segment| segment.is_empty() || !is_complete_pinyin_input(segment))
}

/// An unknown reading anywhere makes the whole phrase unstorable, so an empty suffix empties the result.
pub(super) fn append_canonical_pinyin(prefix: &str, suffix: &str) -> String {
    if prefix.is_empty() {
        return suffix.to_owned();
    }
    if suffix.is_empty() {
        return String::new();
    }
    let mut result = String::with_capacity(prefix.len() + 1 + suffix.len());
    result.push_str(prefix);
    result.push('\'');
    result.push_str(suffix);
    result
}

/// Lowercased letters without delimiters, with the `v` spelling of ü folded onto `u`, so that length-preserving aliases (jv -> ju, nue -> nve) count as explained by the cut. It only compares two derived strings; the dictionary's `corrected_from` treats v and u as distinct on purpose.
pub(super) fn fold_autocorrect_letters(text: &str) -> String {
    text.bytes()
        .filter(|byte| *byte != b'\'')
        .map(|byte| match byte.to_ascii_lowercase() {
            b'v' => 'u',
            lower => lower as char,
        })
        .collect()
}

fn folded_autocorrect_byte(byte: u8) -> Option<u8> {
    if byte == b'\'' {
        None
    } else {
        Some(match byte.to_ascii_lowercase() {
            b'v' => b'u',
            lower => lower,
        })
    }
}

pub(super) fn folded_letters_equal(left: &str, right: &str) -> bool {
    left.bytes()
        .filter_map(folded_autocorrect_byte)
        .eq(right.bytes().filter_map(folded_autocorrect_byte))
}

pub(super) fn folded_segments_equal(segments: &[AutocorrectCutSegment], text: &str) -> bool {
    segments
        .iter()
        .flat_map(|segment| segment.syllable.bytes().filter_map(folded_autocorrect_byte))
        .eq(text.bytes().filter_map(folded_autocorrect_byte))
}

/// The preedit must always show the letters the user typed. Two layers can rewrite them into canonical pinyin: the scheme's alias table (sahng -> shang, baked into raw_segmentation) and the dictionary's correction search (shabg -> shang, which only re-separates). Both are redrawn here from the raw letters with separators at the cut positions; when the search cannot explain a rewrite (length-changing aliases such as mihng -> ming) the raw letters are shown without separators (input_session_composition.cpp:286-333).
pub(super) fn build_quanpin_autocorrect_display<'a>(request: &'a QueryRequest) -> Cow<'a, str> {
    let cased = if request.raw_input_with_cases.is_empty() {
        &request.raw_input
    } else {
        &request.raw_input_with_cases
    };
    let base = if request.raw_segmentation.is_empty() {
        cased
    } else {
        &request.raw_segmentation
    };
    if request.raw_input.is_empty() || cased.is_empty() {
        return Cow::Borrowed(base);
    }
    let types = request_autocorrect_mask(
        request.enable_quanpin_autocorrect_transposition,
        request.enable_quanpin_autocorrect_neighbor,
    );
    let letters_rewritten = !folded_letters_equal(base, cased);
    // 完整拼音保留已有切分，尾部隔音符不参与完整性判定，避免被纠错重新切开。
    if !letters_rewritten
        && (types == 0 || is_complete_pinyin_input(request.raw_input.trim_end_matches('\'')))
    {
        return Cow::Borrowed(base);
    }
    // A legal syllable plus one trailing letter is jianpin, never a typo, as in the dictionary's own guard; without this the deletion table would re-separate `zheg`.
    if looks_like_syllable_with_jianpin_tail(&request.raw_input) {
        return Cow::Borrowed(base);
    }
    let folded_input = fold_autocorrect_letters(cased);
    let cut = autocorrect_cut_detail(&folded_input, types).filter(|cut| !cut.is_empty());
    if let Some(cut) = cut {
        // When the scheme rewrote the letters, the query went through the alias reading, so separators may only come from the cut when both layers read the letters the same way (sahnghao -> shang'hao).
        if !letters_rewritten || folded_segments_equal(&cut.segments, base) {
            let boundary_count = cut.segments.len() - 1;
            let mut display = String::with_capacity(cased.len() + cut.segments.len());
            let mut letter_index = 0;
            let mut boundary_index = 0;
            for byte in cased.bytes().filter(|byte| *byte != b'\'') {
                display.push(byte as char);
                letter_index += 1;
                if boundary_index < boundary_count {
                    let segment = &cut.segments[boundary_index];
                    if letter_index == segment.start + segment.raw_text.len() {
                        display.push('\'');
                        boundary_index += 1;
                    }
                }
            }
            return Cow::Owned(display);
        }
    }
    if letters_rewritten {
        Cow::Owned(remove_delimiters(cased))
    } else {
        Cow::Borrowed(base)
    }
}
