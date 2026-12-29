//! Build preedit text, spelling choices and expressive candidate rows.

use super::layout::KeyGrid;
use super::scoring::{is_initials_row, reads_pinyin};
use super::{
    assets, fits, is_complete_pinyin_input, query_emoji_readings, query_kaomoji_readings,
    query_symbol_readings, remaining_digits, CandidateSource, Cow, ExpressiveRow, LocalInputMode,
    NineKeySession, Path, SchemeType, SessionSnapshot, SharedString, SymbolRow, WordItem,
    DIGIT_LIMIT, MIXED_EXPRESSIVE_MINIMUM_INPUT, MIXED_SYMBOL_LIMIT,
};

/// 混入 emoji、颜文字时最多按几种读法查。一串数字能拼出几十种读法，每种读法要各查一次 emoji 和颜文字；按候选列表排好先后之后只查前面这几种，最可能的读法总在里面。
pub(super) const EXPRESSIVE_READING_LIMIT: usize = 8;

/// 把另一组读法查到的 emoji、颜文字接在后面，按文字去重。
fn append_unique_rows(rows: &mut Vec<ExpressiveRow>, more: Vec<ExpressiveRow>) {
    for row in more {
        if !rows.iter().any(|known| known.item.word == row.item.word) {
            rows.push(row);
        }
    }
}

/// 去掉 `'` 之后，`pinyin` 的字母以 `reading` 开头。
pub(super) fn letters_start_with(pinyin: &str, reading: &str) -> bool {
    let mut letters = pinyin.bytes().filter(|&byte| byte != b'\'');
    reading.bytes().all(|byte| letters.next() == Some(byte))
}

/// emoji、颜文字的编码（全拼连写，没有 `'`）能不能让 `boundaries`（字母位置，升序）都落在音节之间：各边界之间、以及最后一个边界之后的部分都能切成完整音节。最后一个边界正好在编码末尾时，后面什么都没有也算。没有边界时都算，与 26 键按前缀匹配相同。
///
/// 编码本身不记音节在哪里分开，`xiangjiao` 也能切成 xi'ang'jiao，所以锁定 xi 之后它仍然算；这里排除的是怎么切都对不上的编码，比如锁定 xian 之后的 `xiangjiao`（剩下的 gjiao 切不成音节）。
pub(super) fn splits_into_syllables_at(key: &str, boundaries: &[usize]) -> bool {
    let mut start = 0;
    for &end in boundaries.iter().chain(std::iter::once(&key.len())) {
        let Some(piece) = key.get(start..end) else {
            return false;
        };
        // 单片编码不接受撇号；完整性接口接受撇号分段，因此在这里保留旧限制。
        if !piece.is_empty() && (piece.contains('\'') || !is_complete_pinyin_input(piece)) {
            return false;
        }
        start = end;
    }
    true
}

impl NineKeySession {
    pub fn snapshot(&self) -> SessionSnapshot {
        let locked_length = self.locked_length();
        let protect_exact = self.precise()
            && self.candidates.iter().any(|item| {
                reads_pinyin(item.source)
                    && item.pinyin.len() == self.digits.len()
                    && !self.precise_completion(item)
            });
        let locked_preedit_length = self
            .locked
            .iter()
            .map(String::len)
            .sum::<usize>()
            .saturating_add(self.locked.len().saturating_sub(1));
        let mut preedit = String::with_capacity(
            locked_preedit_length
                .saturating_add(self.digits.len().saturating_sub(locked_length))
                .saturating_add(self.splits.len())
                .saturating_add(usize::from(
                    self.active() && locked_length < self.digits.len() && !self.locked.is_empty(),
                )),
        );
        for (index, spelling) in self.locked.iter().enumerate() {
            if index != 0 {
                preedit.push('\'');
            }
            preedit.push_str(spelling);
        }
        if self.active() && locked_length < self.digits.len() {
            if !preedit.is_empty() {
                preedit.push('\'');
            }
            let mut start = locked_length;
            for &split in &self.splits {
                preedit.push_str(&self.digits[start..split]);
                preedit.push('\'');
                start = split;
            }
            preedit.push_str(&self.digits[start..]);
            if let Some(initial) = self.initial {
                // 选了首字母的那一位显示成字母。
                let at = locked_preedit_length + usize::from(!self.locked.is_empty());
                let mut initial_text = [0; 4];
                let initial_text = char::from(initial.letter).encode_utf8(&mut initial_text);
                preedit.replace_range(at..=at, initial_text);
            }
        }
        SessionSnapshot {
            prediction: false,
            scheme: if matches!(
                self.grid,
                KeyGrid::FourteenKeyShuangpin(_) | KeyGrid::EighteenKeyShuangpin(_)
            ) {
                SchemeType::Shuangpin
            } else {
                SchemeType::Quanpin
            },
            local_mode: LocalInputMode::None,
            // The grid's snapshot stands in for the whole session's while it is composing, so it carries the mode too: a host that draws its English keys from this flag would otherwise put Chinese ones back on the first digit.
            dedicated_english: self.english_only,
            preedit,
            candidates: self.candidates.clone(),
            editing_text: self.digits.clone(),
            caret_position: self.caret_position(),
            nine_key_spellings: self
                .grid_helpcode_choices()
                .unwrap_or_else(|| self.spellings.clone()),
            nine_key_reading: self.reading.clone(),
            nine_key_single_character: self.single_character,
            nine_key_strokes: self.strokes.clone(),
            grid_helpcode_display: self.grid_helpcode_display(),
            grid_helpcode_constrained: self.grid_helpcode_constrains(),
            candidate_sources: self.candidates.iter().map(|item| item.source).collect(),
            candidate_annotations: self
                .candidates
                .iter()
                .map(|item| item.corrected_from.to_string())
                .collect(),
            // 精确读法已覆盖整串时，重排模型只比较同样覆盖整串的精确读法。
            candidate_answers_key: self
                .candidates
                .iter()
                .map(|item| {
                    item.pinyin.len() >= self.digits.len()
                        && (!protect_exact || !self.precise_completion(item))
                })
                .collect(),
            candidate_contest: if self.contests.len() == self.candidates.len() {
                self.contests.clone()
            } else {
                Vec::new()
            },
            ..SessionSnapshot::default()
        }
    }

    /// 按数字串可能的读法查要混入的 emoji、颜文字和符号，开关都关、数字不足 `MIXED_EXPRESSIVE_MINIMUM_INPUT` 个时不查。符号要读法与名称的全拼完全相等（`query_symbol_readings`），不认首字母。
    ///
    /// 读法是锁定的拼写加上一条拼满其余数字的切分路径（`alternatives` 已经按切分和左列选的首字母筛过），只保留各个字母；只拼了开头一个音节、供部分选择用的路径不算，它对应的不是整串数字。读法按支持它的拼音候选在列表里的位置排先后（候选的全拼以这个读法开头），没有候选支持的按路径原来的先后排在后面，只查前 `EXPRESSIVE_READING_LIMIT` 种。命中的编码还要能在已确定的音节边界（锁定拼写的结尾、用户打的切分）处切成完整音节，见 `splits_into_syllables_at`。
    pub(super) fn expressive_candidates(
        &self,
        alternatives: &[Path],
        candidates: &[WordItem],
    ) -> (Vec<ExpressiveRow>, Vec<ExpressiveRow>, Vec<SymbolRow>) {
        let enabled = self.mixed_candidates_enabled
            && (self.expressive.emoji_candidates
                || self.expressive.kaomoji_candidates
                || self.expressive.symbol_candidates);
        if !enabled || self.digits.len() < MIXED_EXPRESSIVE_MINIMUM_INPUT {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let mut boundaries: Vec<usize> = self
            .locked
            .iter()
            .scan(0, |end, spelling| {
                *end += self.grid.syllable_code_len(spelling);
                Some(*end)
            })
            .chain(self.splits.iter().copied())
            .collect();
        boundaries.sort_unstable();
        boundaries.dedup();
        // 边界是数字位置，读法是字母：按字母归组的键盘一个数字一个字母，所有读法共用一组边界；九键双拼的边界落在每条读法的不同字母位置上，按读法换算，边界相同的读法一起查。
        let mut groups: Vec<(Vec<usize>, Vec<String>)> = Vec::new();
        for (reading, letters) in self.expressive_readings(alternatives, &boundaries, candidates) {
            match groups
                .iter_mut()
                .find(|(known, _)| known.as_slice() == letters.as_ref())
            {
                Some((_, readings)) => readings.push(reading),
                None => groups.push((letters.into_owned(), vec![reading])),
            }
        }
        let others = (self.expressive.emoji_candidates || self.expressive.kaomoji_candidates)
            .then(|| self.paths.resource(assets::OTHER_DICTIONARY));
        let mut emoji = Vec::new();
        let mut kaomoji = Vec::new();
        let mut symbols: Vec<SymbolRow> = Vec::new();
        for (letters, readings) in &groups {
            let accept = |key: &str| splits_into_syllables_at(key, letters);
            // 与 26 键相同，资源打不开或查询失败时只是没有这些行，不报诊断。
            if self.expressive.emoji_candidates {
                if let Some(others) = others.as_deref() {
                    append_unique_rows(&mut emoji, query_emoji_readings(readings, others, &accept));
                }
            }
            if self.expressive.kaomoji_candidates {
                if let Some(others) = others.as_deref() {
                    append_unique_rows(
                        &mut kaomoji,
                        query_kaomoji_readings(readings, others, &accept),
                    );
                }
            }
            if self.expressive.symbol_candidates {
                for row in query_symbol_readings(readings, &accept) {
                    if symbols.len() < MIXED_SYMBOL_LIMIT
                        && !symbols.iter().any(|known| known.item.word == row.item.word)
                    {
                        symbols.push(row);
                    }
                }
            }
        }
        // 选中后吃掉全部数字，与覆盖整串数字的拼音候选一样结束组字。
        for item in emoji
            .iter_mut()
            .chain(kaomoji.iter_mut())
            .map(|row| &mut row.item)
            .chain(symbols.iter_mut().map(|row| &mut row.item))
        {
            item.pinyin = SharedString::from(&self.digits);
        }
        (emoji, kaomoji, symbols)
    }

    /// 见 `expressive_candidates`。每种读法带着 `boundaries`（数字位置）在它里面的字母位置。
    pub(super) fn expressive_readings<'a>(
        &self,
        alternatives: &[Path],
        boundaries: &'a [usize],
        candidates: &[WordItem],
    ) -> Vec<(String, Cow<'a, [usize]>)> {
        let mut readings: Vec<(String, usize)> = Vec::new();
        for (path_index, path) in alternatives.iter().enumerate() {
            if !self.reading_fits(path) {
                continue;
            }
            let mut reading = String::with_capacity(self.digits.len());
            for spelling in &self.locked {
                reading.push_str(spelling);
            }
            path.iter().for_each(|piece| reading.push_str(piece));
            if !readings.iter().any(|(known, _)| *known == reading) {
                readings.push((reading, path_index));
            }
        }
        let support = |reading: &String| {
            candidates
                .iter()
                .position(|item| {
                    !item.fuzzy
                        && item.pinyin.len() == self.digits.len()
                        && letters_start_with(&item.canonical_pinyin, reading)
                })
                .unwrap_or(usize::MAX)
        };
        // 稳定排序：同样的支持位置保留路径原来的先后。
        readings.sort_by_cached_key(|(reading, _)| support(reading));
        readings.truncate(EXPRESSIVE_READING_LIMIT);
        readings
            .into_iter()
            .filter_map(|(reading, path_index)| {
                self.reading_boundaries(&alternatives[path_index], boundaries)
                    .map(|letters| (reading, letters))
            })
            .collect()
    }

    /// 只验证切分路径是否拼满输入，延后双拼边界向量的物化，避免为排序后丢弃的读法分配存储。
    fn reading_fits(&self, path: &Path) -> bool {
        let remaining = remaining_digits(&self.digits, self.locked_length());
        let Some(table) = self.grid.shuangpin_table() else {
            return path.iter().map(String::len).sum::<usize>() == remaining.len();
        };
        let mut offset = 0;
        for piece in path {
            let Some(length) = table.piece_code_len(piece, &remaining[offset..]) else {
                return false;
            };
            offset += length;
        }
        offset == remaining.len()
    }

    /// 切分路径正好拼满未锁定的数字时，`boundaries`（数字位置，含锁定拼写的结尾）在「锁定拼写加这条路径」的字母里落在哪些位置；没拼满（只拼了开头一个音节、供部分选择用的路径）时为 `None`。按字母归组的键盘一个数字一个字母，位置不变。
    fn reading_boundaries<'a>(
        &self,
        path: &Path,
        boundaries: &'a [usize],
    ) -> Option<Cow<'a, [usize]>> {
        let remaining = remaining_digits(&self.digits, self.locked_length());
        let Some(table) = self.grid.shuangpin_table() else {
            return (path.iter().map(String::len).sum::<usize>() == remaining.len())
                .then_some(Cow::Borrowed(boundaries));
        };
        // 边界按数字位置升序；走到每个音节末尾时直接记录对应的字母位置。
        let mut letters_at_boundaries = Vec::with_capacity(boundaries.len());
        let mut next_boundary = 0;
        let (mut digit, mut letter) = (0, 0);
        for spelling in &self.locked {
            digit += self.grid.syllable_code_len(spelling);
            letter += spelling.len();
            while next_boundary < boundaries.len() && boundaries[next_boundary] <= digit {
                if boundaries[next_boundary] == digit {
                    letters_at_boundaries.push(letter);
                }
                next_boundary += 1;
            }
        }
        let mut offset = 0;
        for piece in path {
            let length = table.piece_code_len(piece, &remaining[offset..])?;
            offset += length;
            digit += length;
            letter += piece.len();
            while next_boundary < boundaries.len() && boundaries[next_boundary] <= digit {
                if boundaries[next_boundary] == digit {
                    letters_at_boundaries.push(letter);
                }
                next_boundary += 1;
            }
        }
        (offset == remaining.len()).then_some(Cow::Owned(letters_at_boundaries))
    }

    /// 左列末尾的按键选项：下一个数字键上能起头一个音节的字母（大写，和同形的音节 `o`、`a`、`e` 区分开），再是这个数字本身。数字只在没有锁定时给：前面锁定的音节还没上屏。
    pub(super) fn append_key_choices(&mut self, locked_length: usize) {
        let remaining = remaining_digits(&self.digits, locked_length);
        let Some(&digit) = remaining.as_bytes().first() else {
            return;
        };
        let table = self.grid.spelling_table();
        let letters = self.grid.letters(digit);
        let raw_key = !self.precise() && self.locked.is_empty() && self.grid.offers_raw_key();
        self.spellings.reserve(letters.len() + usize::from(raw_key));
        for letter in letters
            .bytes()
            .filter(|&letter| table.starts_syllable(letter))
        {
            self.spellings
                .push(char::from(letter.to_ascii_uppercase()).to_string());
        }
        if raw_key {
            self.spellings.push(char::from(digit).to_string());
        }
    }

    #[cfg(test)]
    pub(super) fn key_choices(&self, remaining: &str) -> Vec<String> {
        let Some(&digit) = remaining.as_bytes().first() else {
            return Vec::new();
        };
        let table = self.grid.spelling_table();
        let mut choices: Vec<String> = self
            .grid
            .letters(digit)
            .bytes()
            .filter(|&letter| table.starts_syllable(letter))
            .map(|letter| char::from(letter.to_ascii_uppercase()).to_string())
            .collect();
        if self.locked.is_empty() && self.grid.offers_raw_key() {
            choices.push(char::from(digit).to_string());
        }
        choices
    }

    /// 读音行（`lenient_reading` 的 `write_reading`）：首行的拼音截到它覆盖的那几个键，后面接上没覆盖的那段按音节频度切出的拼音，例如 `94'26` 上的 西安 是 `xi'an`，`942` 上的 遗产 是 `yi'c`；尾段切不成音节时，全拼网格上切不开的那一键单独成段、显示这个键上的一个字母（`6442677` 是 `ni'hao's's`），双拼网格仍是原样的键码和切分。首行不是从拼音读出来的（英文词、emoji、日期时间行）、是模糊音行或者没有首行时，全拼九键上是已按的键切出的拼写（首行是英文词时是这个词覆盖已打键数的小写字母），其他网格为空；14 键的首行是英文词时是这个词覆盖已打键数的那段小写字母，一键一个字母，没有歧义。
    #[cfg(test)]
    pub(super) fn reading_for(&self, front: Option<&WordItem>) -> String {
        let mut reading = String::new();
        self.write_reading(front, &mut reading);
        reading
    }

    /// 按首行写读音：首行给不出读音时 `reading` 为空，全拼九键上由 `write_reading` 接着兜底。
    pub(super) fn write_front_reading(&self, front: Option<&WordItem>, reading: &mut String) {
        reading.clear();
        let Some(front) = front else {
            return;
        };
        // A fuzzy row was matched through another spelling (知 under `94` as zi), so its canonical letters do not line up one per typed digit.
        if front.fuzzy {
            return;
        }
        if front.source == CandidateSource::EnglishDictionary
            && matches!(self.grid, KeyGrid::FourteenKey | KeyGrid::EighteenKey)
        {
            // 英文行的 `pinyin` 是小写的查询键（完整组码查询保证全是字母）；九键的英文读音取词本身逐位核对，见 `lenient_reading`。
            let typed = front.pinyin.len().min(self.digits.len());
            for byte in front.pinyin[..typed].bytes() {
                reading.push(char::from(byte.to_ascii_lowercase()));
            }
            return;
        }
        // 只有从拼音读出来的行（词库行、整句）才有可显示的读音：按来源正向判定，不看 `pinyin` 的字节形状，因为 14 键的组码和英文词一样都是小写字母。
        if front.canonical_pinyin.is_empty() || !reads_pinyin(front.source) {
            return;
        }
        // 简拼行一个数字一个音节，读音行显示每个音节的首字母（`m't`），而不是全拼的前几个字母（`me`）。
        if is_initials_row(front) {
            let mut first = true;
            for syllable in front.canonical_pinyin.split('\'') {
                let Some(letter) = syllable.get(..1) else {
                    continue;
                };
                if !first {
                    reading.push('\'');
                }
                reading.push_str(letter);
                first = false;
            }
            return;
        }
        let covered = front.pinyin.len();
        if self.precise() {
            if !self.write_precise_reading(front, reading) {
                return;
            }
        } else if let Some(table) = self.grid.shuangpin_table() {
            // 一个音节两位；只覆盖了一位的那个音节显示它的声母（零声母音节显示首字母）：`8146` 上没打完的 中国 是 `zhong'g`。
            let mut digits = covered;
            for syllable in front.canonical_pinyin.split('\'') {
                if digits == 0 {
                    break;
                }
                if !reading.is_empty() {
                    reading.push('\'');
                }
                if digits >= 2 {
                    reading.push_str(syllable);
                    digits -= 2;
                } else {
                    reading.push_str(table.initial_part(syllable));
                    digits = 0;
                }
            }
        } else {
            let mut letters = 0;
            for character in front.canonical_pinyin.chars() {
                if letters == covered {
                    break;
                }
                if character.is_ascii_lowercase() {
                    letters += 1;
                }
                reading.push(character);
            }
        }
        let trimmed_len = reading.trim_end_matches('\'').len();
        reading.truncate(trimmed_len);
        if reading.is_empty() {
            return;
        }
        let mut start = covered.min(self.digits.len());
        if start < self.digits.len() {
            reading.push('\'');
            if self.write_tail_spelling(start, reading) {
                return;
            }
            if self.write_lenient_tail(start, reading) {
                return;
            }
            for &split in &self.splits {
                if split > start && split < self.digits.len() {
                    reading.push_str(&self.digits[start..split]);
                    reading.push('\'');
                    start = split;
                }
            }
            reading.push_str(&self.digits[start..]);
        }
    }

    /// 首行没覆盖的尾段写成最可能的那条音节切分（与左列、切分路径同一份音节频度，音节少的在前），而不是原样的键码：整句关掉时首行常常只是前面一段的词，`今天你` 后面的 `926` 显示成 `yao`，不再把数字写进读音行和输入框（#10603）。用户打的切分照样守住；尾段切不成音节（`77`、切分处不能断开）时返回 `false`，调用方在全拼网格上改用容错切分（`write_lenient_tail`，切不开的那一键单独成段），双拼网格按原样写键码。
    fn write_tail_spelling(&self, start: usize, reading: &mut String) -> bool {
        let Some(prior) = self.prior.as_ref() else {
            return false;
        };
        let tail = &self.digits[start..];
        let mut splits = [0usize; DIGIT_LIMIT];
        let mut split_count = 0;
        for &split in &self.splits {
            if split > start && split < self.digits.len() {
                splits[split_count] = split - start;
                split_count += 1;
            }
        }
        let paths =
            self.grid
                .spelling_table()
                .split_paths_limited(tail, &splits[..split_count], prior, 1);
        let Some(path) = paths.first() else {
            return false;
        };
        for (index, syllable) in path.iter().enumerate() {
            if index != 0 {
                reading.push('\'');
            }
            reading.push_str(syllable);
        }
        true
    }
}

impl NineKeySession {
    /// 读音行。先按首行写（`write_front_reading`）；全拼九键上首行给不出读音时（没有首行、模糊音首行、emoji 和日期时间行、英文词）改写成已按的键的拼写，不让宿主退回去画数字。首行是英文词时是这个词覆盖已按键数的小写字母，与 14 键一致；其余是锁定的拼写接上未锁定数字的容错切分，数字全部锁定时就是锁定的拼写。14／18 键读音为空时宿主画的是组码字母，三种双拼网格不做单键兜底，都保持原样。
    pub(super) fn write_reading(&self, front: Option<&WordItem>, reading: &mut String) {
        self.write_front_reading(front, reading);
        if !reading.is_empty()
            || !matches!(self.grid, KeyGrid::NineKey)
            || self.english_only
            || !self.pinyin
        {
            return;
        }
        let locked_length = self.locked_length();
        if locked_length >= self.digits.len() {
            // 数字全部锁定：没有要切的键，读音就是锁定的拼写。
            for (index, spelling) in self.locked.iter().enumerate() {
                if index != 0 {
                    reading.push('\'');
                }
                reading.push_str(spelling);
            }
            return;
        }
        if front.is_some_and(|front| {
            front.source == CandidateSource::EnglishDictionary
                && self.write_english_letters(front.word.as_str(), reading)
        }) {
            return;
        }
        for spelling in &self.locked {
            reading.push_str(spelling);
            reading.push('\'');
        }
        if !self.write_lenient_tail(locked_length, reading) {
            reading.clear();
        }
    }

    /// 英文词的前几个字母逐位落在已按的键上时，把它们的小写写进 `reading`。行的 `pinyin` 在九键上是什么形状没有保证，所以取词本身逐位核对；词比已按的键短或有一位对不上时返回 `false`，不动 `reading`。
    fn write_english_letters(&self, word: &str, reading: &mut String) -> bool {
        let Some(keypad) = self.grid.keypad() else {
            return false;
        };
        let typed = self.digits.as_bytes();
        let Some(letters) = word.as_bytes().get(..typed.len()) else {
            return false;
        };
        if !letters
            .iter()
            .zip(typed)
            .all(|(letter, &code)| fits(keypad, letter.to_ascii_lowercase(), code))
        {
            return false;
        }
        reading.extend(
            letters
                .iter()
                .map(|letter| char::from(letter.to_ascii_lowercase())),
        );
        true
    }

    /// 从第 `start` 位起的数字按容错切分接到 `reading` 后面，用户打的切分照样守住（换算成这一段里的位置，末尾的切分不算）；这一段从第一个未锁定的数字开始时还守住选定的首字母。只对全拼网格有效，双拼网格返回 `false`、不动 `reading`，由调用方原样写键码。
    pub(super) fn write_lenient_tail(&self, start: usize, reading: &mut String) -> bool {
        if self.grid.keypad().is_none() {
            return false;
        }
        let Some(tail) = self.digits.get(start..) else {
            return false;
        };
        let mut splits = [0usize; DIGIT_LIMIT];
        let mut split_count = 0;
        for &split in &self.splits {
            if split > start && split < self.digits.len() && split_count < splits.len() {
                splits[split_count] = split - start;
                split_count += 1;
            }
        }
        let initial = self
            .initial
            .filter(|_| start == self.locked_length())
            .map(|initial| initial.letter);
        self.grid.spelling_table().lenient_split(
            tail,
            &splits[..split_count],
            self.prior.as_ref(),
            initial,
            reading,
        )
    }
}
