//! The Jyutping composition: typed letters and `'` boundaries, read as syllables against the inventory, and the candidates `msime-cantonese.db` has for them. A candidate may cover only the leading syllables; selecting it takes those letters out of the composition and leaves the rest composing, with nothing held back as phrase progress.

#[path = "alternative_readings.rs"]
mod alternative_readings;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::shuangpin;
use super::syllable::{self, Inventory, Segmentation};
use super::CantoneseLexicon;
use crate::error::Result;
use crate::language_dictionary::{LanguageDictionary, LanguageEntry};
use crate::types::{QueryRequest, SchemeKey, SchemeType};
use crate::zhuyin::conversion::{self, Lookup};

/// Entries read for one span of complete syllables. It covers every row of the heaviest key in `msime-cantonese.db` (`zi` has 386 in dict-v2.0.48), so a character at the end of a key can still be paged to; at 200 the 839 rows past it on ten keys were never offered (#10448). `msime-dict-build languages` fails a build in which some key has more rows than this.
pub const SPAN_LIMIT: usize = 512;
/// Entries read for a reading whose last syllable is still a prefix.
pub const COMPLETION_LIMIT: usize = 50;
const SMALL_CANDIDATE_DEDUP: usize = 64;

/// One candidate row, with what selecting it consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CantoneseCandidate {
    pub text: String,
    pub weight: i64,
    /// The `entries.key` the row is stored under; for a completed prefix it spells out the last syllable in full.
    pub key: String,
    /// How many syllables of the reading it covers, counted from the first.
    pub syllables: usize,
    /// The byte length of the typed input it covers, apostrophes inside it included.
    pub end: usize,
    /// 组出来的整句（`compose_sentence`），不是词库里的一行。粤语学习据此不给它调频，选中它时把它记成一个词。
    pub composed: bool,
}

#[derive(Debug, Clone)]
pub struct CantoneseScheme {
    /// Lowercase letters and single `'` boundaries, never starting with one.
    input: String,
    inventory: Arc<Inventory>,
    /// 首个完整双拼码被识别后保持该输入段按粤语双拼解释；普通粤拼仍优先保留。
    shuangpin: bool,
    /// 独立双拼入口从第一键起按双拼解释，即使两键也是合法粤拼音节。
    force_shuangpin: bool,
}

/// 双拼码展开后的粤拼读法。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShuangpinExpansion {
    /// 各完整双拼码的读音组合，音节间以 `'` 分隔；输入只有一个末尾单键时是一个空串。
    readings: Vec<String>,
    /// 末尾单独按下的双拼键，以及它在粤拼里可能的开头拼写（`shuangpin::initial_prefixes`）。
    trailing: Option<(u8, Vec<String>)>,
}

/// 会话查询复用的字典行和跨度键；不属于方案的组字状态。
#[derive(Default)]
pub(crate) struct CantoneseQueryBuffer {
    alternatives: alternative_readings::Alternatives,
    entries: Vec<LanguageEntry>,
    completions: Vec<(String, LanguageEntry)>,
    key: String,
    /// 组句时各音节区间的最重词条（发布词和用户的粤语词合起来），键是区间各位置的读音（`describe`）。发布词库在会话内只读，缓存按内容寻址，连续打字时只有新音节结尾的区间要查；用户的粤语词会在会话中途变（`UserWords::refresh` 读到设置页或别的进程提交的增删），所以缓存记下填它时的 `best_generation`，词库的 `user_generation` 不同就整体清空。
    best: HashMap<String, Option<(String, LanguageEntry)>>,
    /// 填 `best` 时用户粤语词的内容版本（`CantoneseLexicon::user_generation`）。
    best_generation: u64,
    description: String,
}

/// 组句的音节数上限，与注音组字的上限相同；超过时不出整句行，候选照旧。
pub const SENTENCE_MAX_SYLLABLES: usize = conversion::MAX_SYLLABLES;
/// 组句区间缓存的条目上限，超过就整体清空；一句 20 个音节最多 210 个区间。
const SENTENCE_CACHE_LIMIT: usize = 2048;

/// 组句的一个位置：这个音节允许的读音（双拼码可能解出几个），以及它在输入里结束的字节位置。
struct SentencePosition {
    readings: Vec<String>,
    end: usize,
}

impl CantoneseScheme {
    pub fn new(inventory: Arc<Inventory>) -> Self {
        Self {
            input: String::new(),
            inventory,
            shuangpin: false,
            force_shuangpin: false,
        }
    }

    /// 切换入口时设置解释方式；调用方在空组字上使用。
    pub fn set_force_shuangpin(&mut self, enabled: bool) {
        self.force_shuangpin = enabled;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.input.clear();
        self.shuangpin = self.force_shuangpin;
    }

    /// Lowercase letters append and Backspace removes the last key. `'` appends only between letters: a boundary before the first syllable or right after another boundary marks nothing. Uppercase letters are not part of Jyutping and are ignored, like every other key.
    pub fn handle_key(&mut self, key: SchemeKey) -> bool {
        match key {
            SchemeKey::Letter(letter) if letter.is_ascii_lowercase() => {
                self.input.push(char::from(letter));
                self.maybe_enable_shuangpin();
                true
            }
            SchemeKey::Apostrophe => {
                if !self.input.is_empty() && !self.input.ends_with('\'') {
                    self.input.push('\'');
                    true
                } else {
                    false
                }
            }
            SchemeKey::Semicolon if self.shuangpin && self.accepts_semicolon() => {
                self.input.push(';');
                true
            }
            SchemeKey::Semicolon if self.input.len() == 1 => {
                let code = [self.input.as_bytes()[0], b';'];
                if !shuangpin::decode(&self.inventory, code).is_empty() {
                    self.input.push(';');
                    self.shuangpin = true;
                    true
                } else {
                    false
                }
            }
            SchemeKey::Semicolon => false,
            SchemeKey::Backspace => {
                let removed = self.input.pop().is_some();
                if self.input.len() < 2 {
                    self.shuangpin = self.force_shuangpin;
                }
                removed
            }
            SchemeKey::Letter(_) | SchemeKey::Minus | SchemeKey::Symbol(_) | SchemeKey::Requery => {
                false
            }
        }
    }

    fn maybe_enable_shuangpin(&mut self) {
        if self.shuangpin || self.input.len() != 2 || self.input.contains('\'') {
            return;
        }
        let code = [self.input.as_bytes()[0], self.input.as_bytes()[1]];
        if !self.inventory.contains(&self.input)
            && !shuangpin::decode(&self.inventory, code).is_empty()
        {
            self.shuangpin = true;
        }
    }

    pub fn is_shuangpin(&self) -> bool {
        self.shuangpin
    }

    /// 当前组字是否应把 `;` 交给粤拼双拼作为第二键。
    pub fn accepts_semicolon(&self) -> bool {
        if self.shuangpin {
            return self
                .input
                .rsplit('\'')
                .next()
                .is_some_and(|chunk| !chunk.is_empty() && chunk.len() % 2 == 1);
        }
        self.input.len() == 1
            && !shuangpin::decode(&self.inventory, [self.input.as_bytes()[0], b';']).is_empty()
    }

    /// Replaces the composition with a host edit: letters are lowercased, `'` and the spaces `editing_text` shows at syllable boundaries are both boundaries, anything else is dropped, and boundaries are normalized as typing would leave them. Reading a space as a boundary keeps the syllables the user saw when an edit changes the letters around them (`ngo oi` edited to `ngo i` stays two syllables rather than becoming `ngoi`).
    pub fn set_raw_input(&mut self, raw: &str) {
        self.input.clear();
        self.shuangpin = self.force_shuangpin;
        self.input.reserve(raw.len());
        for character in raw.chars() {
            if character.is_ascii_alphabetic() {
                self.input.push(character.to_ascii_lowercase());
                self.maybe_enable_shuangpin();
            } else if character == ';' {
                self.handle_key(SchemeKey::Semicolon);
            } else if character == '\'' || character == ' ' {
                self.handle_key(SchemeKey::Apostrophe);
            }
        }
    }

    /// The typed letters and boundaries.
    pub fn input(&self) -> &str {
        &self.input
    }

    pub fn is_empty(&self) -> bool {
        self.input.is_empty()
    }

    /// The reading the composition shows and is looked up by (`syllable::best`).
    pub fn segmentation(&self) -> Segmentation {
        syllable::best(&self.input, &self.inventory)
    }

    /// The typed letters with a space at each syllable boundary (`nei hou`). Letters no syllable reads follow after a space as typed, and a trailing `'` stays visible so the key shows an effect.
    pub fn editing_text(&self) -> String {
        if self.shuangpin {
            let mut text = String::with_capacity(self.input.len() + self.input.len() / 2);
            for (chunk_index, chunk) in self.input.split('\'').enumerate() {
                if chunk_index > 0 {
                    text.push('\'');
                    if !chunk.is_empty() {
                        text.push(' ');
                    }
                }
                for (index, character) in chunk.chars().enumerate() {
                    if index > 0 && index % 2 == 0 {
                        text.push(' ');
                    }
                    text.push(character);
                }
            }
            return text;
        }
        let reading = self.segmentation();
        let mut text = String::new();
        self.editing_text_into(&reading, &mut text);
        text
    }

    /// 粤语双拼组字展开成粤拼的显示文字（`ngo daa nei`），只给宿主画在屏幕上，编辑和回车提交仍按原始按键。`leading` 是首选候选的词库键和它覆盖的输入字节数：被它覆盖的完整码按它用的读音写，其余的码取库存里解出的第一个读音；末尾单独的声母键、以及分隔符照原样保留，与 `editing_text` 的写法对应。候选不按双拼码查时返回 `None`，包括不在双拼解释下、以及 `shuangpin_expansions` 解不出（自动识别入口里奇数长度的输入如 `gwo`、`gwai`，或有码解不出音节）而改按普通粤拼查的情形：那时按两键一码展开会和候选对不上，由宿主退回原来的预编辑。
    pub fn jyutping_display(&self, leading: Option<(&str, usize)>) -> Option<String> {
        self.shuangpin_expansions()?;
        let mut leading_syllables = leading
            .map(|(key, end)| (key.split(' '), end))
            .into_iter()
            .flat_map(|(syllables, end)| syllables.map(move |syllable| (syllable, end)));
        let mut text = String::with_capacity(self.input.len() * 2);
        let mut offset = 0;
        for (chunk_index, chunk) in self.input.split('\'').enumerate() {
            if chunk_index > 0 {
                text.push('\'');
                offset += 1;
                if !chunk.is_empty() {
                    text.push(' ');
                }
            }
            for (index, code) in chunk.as_bytes().chunks(2).enumerate() {
                if index > 0 {
                    text.push(' ');
                }
                offset += code.len();
                let covered = leading_syllables
                    .next()
                    .filter(|(_, end)| offset <= *end)
                    .map(|(syllable, _)| syllable);
                match (code, covered) {
                    ([_, _], Some(syllable)) => text.push_str(syllable),
                    ([first, second], None) => {
                        match shuangpin::decode(&self.inventory, [*first, *second]).first() {
                            Some(syllable) => text.push_str(syllable),
                            None => text.push_str(&chunk[index * 2..index * 2 + 2]),
                        }
                    }
                    _ => text.push_str(&chunk[index * 2..]),
                }
            }
        }
        Some(text)
    }

    fn editing_text_into(&self, reading: &Segmentation, text: &mut String) {
        if self.shuangpin {
            text.clear();
            for (chunk_index, chunk) in self.input.split('\'').enumerate() {
                if chunk_index > 0 {
                    text.push('\'');
                    if !chunk.is_empty() {
                        text.push(' ');
                    }
                }
                for (index, character) in chunk.chars().enumerate() {
                    if index > 0 && index % 2 == 0 {
                        text.push(' ');
                    }
                    text.push(character);
                }
            }
            return;
        }
        let prefix_capacity = reading
            .syllables
            .iter()
            .map(|syllable| syllable.end - syllable.start)
            .sum::<usize>()
            .saturating_add(reading.syllables.len().saturating_sub(1));
        let rest = self.input[reading.end()..].trim_start_matches('\'');
        let suffix_capacity = if rest.is_empty() {
            usize::from(self.input.ends_with('\''))
        } else {
            rest.len().saturating_add(usize::from(prefix_capacity > 0))
        };
        text.clear();
        let capacity = prefix_capacity.saturating_add(suffix_capacity);
        if text.capacity() == 0 {
            text.reserve_exact(capacity);
        } else {
            text.reserve(capacity);
        }
        for (index, syllable) in reading.syllables.iter().enumerate() {
            if index > 0 {
                text.push(' ');
            }
            text.push_str(&self.input[syllable.start..syllable.end]);
        }
        if !rest.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(rest);
        } else if self.input.ends_with('\'') {
            text.push('\'');
        }
    }

    /// The request the session refreshes with. `raw_input` is the typed letters and boundaries, which the provider reads again through the same inventory; `segmentation` is the dictionary key of the reading and `normalized_segmentation` the text the composition shows.
    pub fn build_request(&self) -> QueryRequest {
        let mut request = QueryRequest::default();
        self.build_request_into(&mut request);
        request
    }

    pub fn build_request_into(&self, request: &mut QueryRequest) {
        let reading = self.segmentation();
        request.scheme = SchemeType::Cantonese;
        request.raw_input.clone_from(&self.input);
        request.raw_input_with_cases.clone_from(&self.input);
        request.normalized_input.clear();
        request.normalized_input.reserve(self.input.len());
        request
            .normalized_input
            .extend(self.input.chars().filter(|&character| character != '\''));
        request.raw_segmentation.clone_from(&self.input);
        self.editing_text_into(&reading, &mut request.normalized_segmentation);
        reading.key_into(
            &self.input,
            reading.syllables.len(),
            &mut request.segmentation,
        );
        request.valid = !self.input.is_empty();
    }

    /// The letters and boundaries as typed, which is what Enter commits; the spaced form the composition shows is `editing_text`.
    pub fn preedit(&self) -> String {
        self.input.clone()
    }

    /// The candidates for the composition, each text listed once per span length:
    /// 1. When the reading covers every letter, the entries of the whole reading, or when its last syllable is still a prefix, the entries that complete it. A last syllable that is complete but also starts a longer one (`ho` of `hou`) lists its exact entries and then the entries that complete it, so a word does not drop out of the list while its last syllable is half typed.
    /// 2. Then each leading span of complete syllables, longest first, each span's entries heaviest first.
    ///
    /// 没有词条覆盖全部完整音节时，再插入一行由词库里的词和单字拼成的整句（`insert_sentence`），排在覆盖音节更多的行之后、其余行之前。
    pub fn candidates(&self, dictionary: &LanguageDictionary) -> Result<Vec<CantoneseCandidate>> {
        let mut candidates = Vec::new();
        self.candidates_into(
            dictionary.into(),
            &mut CantoneseQueryBuffer::default(),
            &mut candidates,
        )?;
        candidates.shrink_to_fit();
        Ok(candidates)
    }

    /// 将候选写入已有缓冲，并复用字典行和候选行中的字符串容量。`dictionary` 带上用户的粤语词时，它们和发布词按同样的规则排进各段。
    pub(crate) fn candidates_into(
        &self,
        dictionary: CantoneseLexicon<'_>,
        buffer: &mut CantoneseQueryBuffer,
        candidates: &mut Vec<CantoneseCandidate>,
    ) -> Result<()> {
        let shuangpin = self.shuangpin_expansions();
        let expanded = shuangpin.is_some();
        if let Some(expansion) = shuangpin {
            self.shuangpin_candidates_into(dictionary, buffer, &expansion, candidates)?;
        } else {
            self.candidates_into_jyutping(dictionary, buffer, candidates, true)?;
            buffer
                .alternatives
                .append(&self.input, &self.inventory, dictionary, candidates)?;
        }
        self.insert_sentence(dictionary, buffer, expanded, candidates)
    }

    /// 双拼码的各个粤拼读法分别查词，合在一起按覆盖音节数和权重排。
    fn shuangpin_candidates_into(
        &self,
        dictionary: CantoneseLexicon<'_>,
        buffer: &mut CantoneseQueryBuffer,
        expansion: &ShuangpinExpansion,
        candidates: &mut Vec<CantoneseCandidate>,
    ) -> Result<()> {
        candidates.clear();
        let mut expanded = Vec::new();
        let mut temporary = self.clone();
        temporary.shuangpin = false;
        let mut rows = Vec::new();
        // 末尾单键的各个前缀先收窄成只落在本键上的段，各读音共用。
        let trailing = expansion.trailing.as_ref().map(|(key, prefixes)| {
            let groups = prefixes
                .iter()
                .map(|prefix| shuangpin::key_spans(&self.inventory, prefix, *key))
                .collect::<Vec<_>>();
            (*key, groups)
        });
        for reading in &expansion.readings {
            if let Some((key, groups)) = &trailing {
                self.trailing_initial_candidates(
                    dictionary,
                    buffer,
                    reading,
                    *key,
                    groups,
                    &mut expanded,
                )?;
            }
            if reading.is_empty() {
                continue;
            }
            temporary.input.clone_from(reading);
            // 每两键已是一个完整音节，末音节不再补全成更长的音节（`da` 只读 `daa`，不补出 `daap`）。
            temporary.candidates_into_jyutping(dictionary, buffer, &mut rows, false)?;
            for mut row in rows.drain(..) {
                row.end = self.shuangpin_code_end(row.syllables);
                expanded.push(row);
            }
        }
        // 同一双拼码的各个读音合在一起排：先比覆盖的音节数，再比权重，排序稳定，同权重保持读音的字节序。
        expanded.sort_by(|left, right| {
            right
                .syllables
                .cmp(&left.syllables)
                .then(right.weight.cmp(&left.weight))
        });
        deduplicate_candidates(&mut expanded);
        candidates.extend(expanded);
        Ok(())
    }

    /// 没有哪一行正好覆盖全部完整音节时，把组出来的整句插在覆盖音节数不超过它的第一行前面。覆盖更多音节的行（末尾单键、末尾半个音节的补全）仍在它前面，连续打字时首选不在整句和补全之间来回跳。
    fn insert_sentence(
        &self,
        dictionary: CantoneseLexicon<'_>,
        buffer: &mut CantoneseQueryBuffer,
        shuangpin: bool,
        candidates: &mut Vec<CantoneseCandidate>,
    ) -> Result<()> {
        // 先数位置，已有整段词条（最常见的情形）时不必再构造读音。
        let count = if shuangpin {
            self.input.split('\'').map(|chunk| chunk.len() / 2).sum()
        } else {
            self.segmentation()
                .syllables
                .iter()
                .take_while(|syllable| syllable.complete)
                .count()
        };
        if !(2..=SENTENCE_MAX_SYLLABLES).contains(&count)
            || candidates.iter().any(|row| {
                row.syllables == count
                    || (!shuangpin && alternative_readings::covers_complete_input(row, &self.input))
            })
        {
            return Ok(());
        }
        let positions = self.sentence_positions(shuangpin);
        debug_assert_eq!(positions.len(), count);
        let Some(sentence) = compose_sentence(
            dictionary,
            buffer,
            &positions,
            SENTENCE_AMBIGUOUS_WORD_FLOOR,
        )?
        else {
            return Ok(());
        };
        let index = candidates
            .iter()
            .position(|row| row.syllables <= count)
            .unwrap_or(candidates.len());
        candidates.insert(index, sentence);
        Ok(())
    }

    /// 组句用的完整音节：双拼时每个完整两键码一个位置，读音是它在库存里解出的全部音节；普通粤拼时是切分出的完整音节，各一个读音。末尾单独的声母键和还没拼完的音节不算。
    fn sentence_positions(&self, shuangpin: bool) -> Vec<SentencePosition> {
        let mut positions = Vec::new();
        if shuangpin {
            let mut offset = 0;
            for chunk in self.input.split('\'') {
                for code in chunk.as_bytes().chunks_exact(2) {
                    offset += 2;
                    positions.push(SentencePosition {
                        readings: shuangpin::decode(&self.inventory, [code[0], code[1]]),
                        end: offset,
                    });
                }
                // 奇数段的末尾单键和段后的分隔符。
                offset += chunk.len() % 2 + 1;
            }
            return positions;
        }
        let reading = self.segmentation();
        for syllable in &reading.syllables {
            if !syllable.complete {
                break;
            }
            positions.push(SentencePosition {
                readings: vec![self.input[syllable.start..syllable.end].to_owned()],
                end: syllable.end,
            });
        }
        positions
    }

    /// 末尾只按了一个双拼键：前面的完整音节照常定死，最后一个音节只知道声母。`groups` 的每一组来自一个 `initial_prefixes` 前缀，组内各段由 `shuangpin::key_spans` 收窄过，段下没有别的键的音节，别的键上的重行不会占满查询上限。每组合起来最多留最重的 `SPAN_LIMIT` 行。
    fn trailing_initial_candidates(
        &self,
        dictionary: CantoneseLexicon<'_>,
        buffer: &mut CantoneseQueryBuffer,
        reading: &str,
        key: u8,
        groups: &[Vec<(String, bool)>],
        expanded: &mut Vec<CantoneseCandidate>,
    ) -> Result<()> {
        let syllables = reading.split('\'').filter(|part| !part.is_empty()).count() + 1;
        let end = self.shuangpin_code_end(syllables);
        buffer.key.clear();
        for part in reading.split('\'').filter(|part| !part.is_empty()) {
            buffer.key.push_str(part);
            buffer.key.push(' ');
        }
        let base = buffer.key.len();
        for spans in groups {
            let start = expanded.len();
            for (span, whole) in spans {
                buffer.key.truncate(base);
                buffer.key.push_str(span);
                if *whole {
                    dictionary.lookup_into(&buffer.key, SPAN_LIMIT, &mut buffer.entries)?;
                    for entry in &buffer.entries {
                        expanded.push(CantoneseCandidate {
                            text: entry.text.clone(),
                            weight: entry.weight,
                            key: buffer.key.clone(),
                            syllables,
                            end,
                            composed: false,
                        });
                    }
                    continue;
                }
                dictionary.lookup_completions_into(
                    &buffer.key,
                    SPAN_LIMIT,
                    &mut buffer.completions,
                )?;
                for (entry_key, entry) in &buffer.completions {
                    // 段下没有别的键的音节；这里筛掉 `encode` 不认识的口语音（`deu`、`gep` 一类）。
                    let last = entry_key.rsplit(' ').next().unwrap_or_default();
                    if shuangpin::encode(last).is_some_and(|code| code[0] == key) {
                        expanded.push(CantoneseCandidate {
                            text: entry.text.clone(),
                            weight: entry.weight,
                            key: entry_key.clone(),
                            syllables,
                            end,
                            composed: false,
                        });
                    }
                }
            }
            if spans.len() > 1 {
                // 与单段区间查询的顺序一致：权重从重到轻，同权重按文字。
                expanded[start..].sort_by(|left, right| {
                    right
                        .weight
                        .cmp(&left.weight)
                        .then_with(|| left.text.cmp(&right.text))
                });
                expanded.truncate(start + SPAN_LIMIT);
            }
        }
        Ok(())
    }

    fn shuangpin_code_end(&self, syllables: usize) -> usize {
        if syllables == 0 {
            return 0;
        }
        let mut count = 0;
        let mut position = 0;
        while position < self.input.len() {
            if self.input.as_bytes()[position] == b'\'' {
                position += 1;
                continue;
            }
            // 末尾单独一个声母键也算一个音节，但它只占一个字节。
            position = (position + 2).min(self.input.len());
            count += 1;
            if count == syllables {
                return position;
            }
        }
        self.input.len()
    }

    /// 把双拼码展开成粤拼读法。每个音节之间都写上 `'`，让临时粤拼按双拼的两键一音节切分，不再交给最长匹配重切（`danz` 展开的 `daanei` 会被切成 `daan ei`）。
    ///
    /// 独立双拼入口下最后一段以单个键结尾时，那个键只定下声母，放在 `trailing` 里交给补全；中间段不允许奇数长度。任一码在库存里解不出音节、或末尾单键没有对应音节时返回 `None`，由调用方按普通粤拼读。
    fn shuangpin_expansions(&self) -> Option<ShuangpinExpansion> {
        if !self.shuangpin || self.input.is_empty() {
            return None;
        }
        let chunks = self.input.split('\'').collect::<Vec<_>>();
        let last = chunks.len() - 1;
        // 输入不以 `'` 开头、也不含连续的 `'`，空段只可能是末尾刚敲下的分隔符。
        if chunks[..last]
            .iter()
            .any(|chunk| chunk.is_empty() || chunk.len() % 2 != 0)
        {
            return None;
        }
        let trailing = if chunks[last].len() % 2 != 0 {
            // 自动识别时第三键也可能是粤拼在继续拼同一个音节（`gw` 之后的 `gwo`），奇数长度仍交给普通粤拼；只有独立双拼入口把它当下一个音节的声母。
            if !self.force_shuangpin {
                return None;
            }
            let key = chunks[last].as_bytes()[chunks[last].len() - 1];
            let prefixes = shuangpin::initial_prefixes(&self.inventory, key);
            if prefixes.is_empty() {
                return None;
            }
            Some((key, prefixes))
        } else {
            None
        };
        let mut values = vec![String::new()];
        for chunk in &chunks {
            for offset in (0..chunk.len() / 2 * 2).step_by(2) {
                let code = [chunk.as_bytes()[offset], chunk.as_bytes()[offset + 1]];
                let syllables = shuangpin::decode(&self.inventory, code);
                if syllables.is_empty() {
                    return None;
                }
                let mut combined = Vec::new();
                for prefix in &values {
                    for syllable in &syllables {
                        if combined.len() >= 64 {
                            break;
                        }
                        let mut value = prefix.clone();
                        if !value.is_empty() {
                            value.push('\'');
                        }
                        value.push_str(syllable);
                        combined.push(value);
                    }
                }
                values = combined;
            }
        }
        Some(ShuangpinExpansion {
            readings: values,
            trailing,
        })
    }

    /// `complete_trailing` 为假时，整段读法的末音节即使还是更长音节的开头也不再补全；双拼展开出的音节都是按键定死的。
    fn candidates_into_jyutping(
        &self,
        dictionary: CantoneseLexicon<'_>,
        buffer: &mut CantoneseQueryBuffer,
        candidates: &mut Vec<CantoneseCandidate>,
        complete_trailing: bool,
    ) -> Result<()> {
        let input = self.input.as_str();
        let reading = self.segmentation();
        let count = reading.syllables.len();
        let full = !reading.syllables.is_empty()
            && input[reading.end()..].bytes().all(|byte| byte == b'\'');
        let mut length = 0;
        let mut spans = count;
        if full {
            write_key(&reading, input, count, &mut buffer.key);
            if reading.ends_in_prefix() {
                dictionary.lookup_completions_into(
                    &buffer.key,
                    COMPLETION_LIMIT,
                    &mut buffer.completions,
                )?;
                reserve_candidate_batch(candidates, length, buffer.completions.len());
                for (key, entry) in &buffer.completions {
                    push_candidate(
                        candidates,
                        &mut length,
                        key,
                        &entry.text,
                        entry.weight,
                        count,
                        &reading,
                    );
                }
            } else {
                dictionary.lookup_into(&buffer.key, SPAN_LIMIT, &mut buffer.entries)?;
                reserve_candidate_batch(candidates, length, buffer.entries.len());
                for entry in &buffer.entries {
                    push_candidate(
                        candidates,
                        &mut length,
                        &buffer.key,
                        &entry.text,
                        entry.weight,
                        count,
                        &reading,
                    );
                }
                let last = reading.texts(input).last().unwrap_or_default();
                if complete_trailing && self.inventory.is_prefix(last) {
                    dictionary.lookup_completions_into(
                        &buffer.key,
                        COMPLETION_LIMIT,
                        &mut buffer.completions,
                    )?;
                    reserve_candidate_batch(candidates, length, buffer.completions.len());
                    for (key, entry) in &buffer.completions {
                        push_candidate(
                            candidates,
                            &mut length,
                            key,
                            &entry.text,
                            entry.weight,
                            count,
                            &reading,
                        );
                    }
                }
            }
            spans = count - 1;
        }
        for span_length in (1..=spans).rev() {
            write_key(&reading, input, span_length, &mut buffer.key);
            dictionary.lookup_into(&buffer.key, SPAN_LIMIT, &mut buffer.entries)?;
            reserve_candidate_batch(candidates, length, buffer.entries.len());
            for entry in &buffer.entries {
                push_candidate(
                    candidates,
                    &mut length,
                    &buffer.key,
                    &entry.text,
                    entry.weight,
                    span_length,
                    &reading,
                );
            }
        }
        candidates.truncate(length);
        deduplicate_candidates(candidates);
        Ok(())
    }

    /// Takes the letters `candidate` covers out of the composition, with the boundary after them. Returns whether letters are left composing; the caller commits the candidate's text either way.
    pub fn select(&mut self, candidate: &CantoneseCandidate) -> bool {
        self.select_end(candidate.end)
    }

    /// 按候选覆盖的字节数删掉组字前缀，避免提交路径复制整行候选。
    pub fn select_end(&mut self, end: usize) -> bool {
        self.input.drain(..end);
        let boundaries = self.input.len() - self.input.trim_start_matches('\'').len();
        self.input.drain(..boundaries);
        !self.input.is_empty()
    }
}

fn reserve_candidate_batch(candidates: &mut Vec<CantoneseCandidate>, length: usize, batch: usize) {
    let required = length + batch;
    if required > candidates.capacity() {
        candidates.reserve_exact(required - candidates.len());
    }
}

fn push_candidate(
    candidates: &mut Vec<CantoneseCandidate>,
    length: &mut usize,
    key: &str,
    text: &str,
    weight: i64,
    syllables: usize,
    reading: &Segmentation,
) {
    let end = reading.syllables[syllables - 1].end;
    if let Some(candidate) = candidates.get_mut(*length) {
        candidate.text.clear();
        candidate.text.push_str(text);
        candidate.key.clear();
        candidate.key.push_str(key);
        candidate.weight = weight;
        candidate.syllables = syllables;
        candidate.end = end;
        candidate.composed = false;
    } else {
        candidates.push(CantoneseCandidate {
            text: text.to_owned(),
            weight,
            key: key.to_owned(),
            syllables,
            end,
            composed: false,
        });
    }
    *length += 1;
}

fn write_key(reading: &Segmentation, input: &str, count: usize, destination: &mut String) {
    destination.clear();
    for (index, syllable) in reading.syllables.iter().take(count).enumerate() {
        if index > 0 {
            destination.push(' ');
        }
        destination.push_str(&input[syllable.start..syllable.end]);
    }
}

/// 多音节词经过一个解出多个读音的双拼码时，词频最多可以比它覆盖的最弱单字轻多少倍。取值见 `.agents/notes/implemented/feature/2026-11-02-cantonese-word-lattice-sentence.md` 的留一评估。
const SENTENCE_AMBIGUOUS_WORD_FLOOR: i64 = 1000;

/// 用注音的词图转换（`zhuyin::conversion`）把各位置拼成一句：每段取区间内最重的词条（发布词和用户的粤语词按同一规则比），长词优先，同长度比权重和。整句只有一段（本来就是整段词条）、或有位置连单字都查不到时不出整句。`floor` 见 `SENTENCE_AMBIGUOUS_WORD_FLOOR`。
fn compose_sentence(
    dictionary: CantoneseLexicon<'_>,
    buffer: &mut CantoneseQueryBuffer,
    positions: &[SentencePosition],
    floor: i64,
) -> Result<Option<CantoneseCandidate>> {
    if buffer.best.len() > SENTENCE_CACHE_LIMIT
        || buffer.best_generation != dictionary.user_generation()
    {
        buffer.best.clear();
        buffer.best_generation = dictionary.user_generation();
    }
    let readings = positions
        .iter()
        .map(|position| position.readings.as_slice())
        .collect::<Vec<_>>();
    let count = readings.len();
    let ambiguous = readings
        .iter()
        .map(|readings| readings.len() > 1)
        .collect::<Vec<_>>();
    // 每个位置单字最重词条的权重，只在有位置解出不止一个读音时才用得到。
    let mut singles = vec![0; count];
    if ambiguous.iter().any(|&ambiguous| ambiguous) {
        for (index, single) in singles.iter_mut().enumerate() {
            *single = cached_best(dictionary, buffer, &readings[index..=index], |entry| {
                entry.map_or(0, |(_, entry)| entry.weight)
            })?;
        }
    }
    let spans = conversion::convert_filtered(
        count,
        &[],
        |start, end, can_improve| {
            cached_best(
                dictionary,
                buffer,
                &readings[start..end],
                |entry| match entry.filter(|(_, entry)| {
                    clears_ambiguous_word_floor(
                        &ambiguous[start..end],
                        &singles[start..end],
                        entry,
                        floor,
                    )
                }) {
                    Some((key, entry)) if can_improve(entry.weight) => {
                        Lookup::Found(key.clone(), entry.clone())
                    }
                    Some(_) => Lookup::Rejected,
                    None => Lookup::Missing,
                },
            )
        },
        |index| readings[index][0].clone(),
    )?;
    // 兜底段的文字就是读音本身，整句里混进拉丁字母没有用处。
    if spans.len() < 2 || spans.iter().any(|span| span.text == span.key) {
        return Ok(None);
    }
    let mut sentence = CantoneseCandidate {
        text: String::new(),
        weight: 0,
        key: String::new(),
        syllables: count,
        end: positions[count - 1].end,
        composed: true,
    };
    for span in &spans {
        sentence.text.push_str(&span.text);
        if !sentence.key.is_empty() {
            sentence.key.push(' ');
        }
        sentence.key.push_str(&span.key);
        // 各段都来自缓存里的最重词条，这里再读一次只是取回它的权重。
        let weight = cached_best(
            dictionary,
            buffer,
            &readings[span.start..span.end],
            |entry| entry.map_or(0, |(_, entry)| entry.weight),
        )?;
        sentence.weight = sentence.weight.saturating_add(weight);
    }
    Ok(Some(sentence))
}

/// 区间里的多音节词能否参与组句。单个音节、以及每个位置都只有一个读音的区间（普通粤拼全部如此）总是可以；经过多读音位置的词，词频乘 `floor` 要不低于区间内最弱的单字词频，挡住因读音组合多而碰巧凑上的冷僻词。
fn clears_ambiguous_word_floor(
    ambiguous: &[bool],
    singles: &[i64],
    entry: &LanguageEntry,
    floor: i64,
) -> bool {
    if ambiguous.len() < 2 || !ambiguous.iter().any(|&ambiguous| ambiguous) {
        return true;
    }
    let weakest = singles.iter().copied().min().unwrap_or(0);
    entry.weight.saturating_mul(floor) >= weakest
}

/// 查 `positions` 区间最重的词条（含用户的粤语词）并交给 `consume`；用户词不变时，同一组读音在会话内只查一次。
fn cached_best<T>(
    dictionary: CantoneseLexicon<'_>,
    buffer: &mut CantoneseQueryBuffer,
    positions: &[&[String]],
    consume: impl FnOnce(Option<&(String, LanguageEntry)>) -> T,
) -> Result<T> {
    describe(positions, &mut buffer.description);
    if let Some(entry) = buffer.best.get(buffer.description.as_str()) {
        return Ok(consume(entry.as_ref()));
    }
    let entry = dictionary.lookup_best_reading(positions)?;
    let description = buffer.description.clone();
    Ok(consume(
        buffer.best.entry(description).or_insert(entry).as_ref(),
    ))
}

/// `cached_best` 的缓存键：各位置的读音以 `|` 连接，位置之间用空格。
fn describe(positions: &[&[String]], description: &mut String) {
    description.clear();
    for (index, readings) in positions.iter().enumerate() {
        if index > 0 {
            description.push(' ');
        }
        for (reading_index, reading) in readings.iter().enumerate() {
            if reading_index > 0 {
                description.push('|');
            }
            description.push_str(reading);
        }
    }
}

pub(crate) fn deduplicate_candidates(candidates: &mut Vec<CantoneseCandidate>) {
    if candidates.len() <= SMALL_CANDIDATE_DEDUP {
        let mut write = 0;
        for read in 0..candidates.len() {
            if candidates[..write].iter().any(|existing| {
                existing.text == candidates[read].text
                    && existing.syllables == candidates[read].syllables
            }) {
                continue;
            }
            if write != read {
                candidates.swap(write, read);
            }
            write += 1;
        }
        candidates.truncate(write);
        return;
    }
    let mut seen = HashSet::with_capacity(candidates.len());
    let duplicates = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            (!seen.insert((candidate.text.as_str(), candidate.syllables))).then_some(index)
        })
        .collect::<Vec<_>>();
    drop(seen);
    let mut duplicates = duplicates.into_iter().peekable();
    let mut write = 0;
    for read in 0..candidates.len() {
        if duplicates.peek() == Some(&read) {
            duplicates.next();
            continue;
        }
        if write != read {
            candidates.swap(write, read);
        }
        write += 1;
    }
    candidates.truncate(write);
}

#[cfg(test)]
mod tests;
