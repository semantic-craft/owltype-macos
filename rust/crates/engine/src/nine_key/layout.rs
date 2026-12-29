//! Key groups, code widths and exact-letter encoding for each keypad.

use super::{Cow, NineKeyShuangpin, DIGIT_LIMIT};

/// The digit printed beside each of `a..=z` (NK:37).
const KEYPAD: &[u8; 26] = b"22233344455566677778889999";
/// The letters printed on each digit key (NK:74).
const DIGIT_LETTERS: [&str; 10] = [
    "", "", "abc", "def", "ghi", "jkl", "mno", "pqrs", "tuv", "wxyz",
];
/// 全拼 14 键 `a..=z` 各自的组码：QWERTY 上相邻两个字母一个键，组码取这一组首字母的小写。
pub(super) const FOURTEEN_KEYPAD: &[u8; 26] = b"abcdedggujjlmbooqeatucqztz";
/// 全拼 14 键的十四个键，按键面从左到右、从上到下。组码是每组的首字母，与左列的大写字母项和 `'` 都不冲突。
pub(super) const FOURTEEN_KEY_GROUPS: [&str; 14] = [
    "qw", "er", "ty", "ui", "op", "as", "df", "gh", "jk", "l", "zx", "cv", "bn", "m",
];
/// 全拼十八键的字母归组，组码取键面首字母。
const EIGHTEEN_KEYPAD: &[u8; 26] = b"abxswffhijjlmbipqrsruvwxyz";
pub(super) const EIGHTEEN_KEY_GROUPS: [&str; 18] = [
    "q", "we", "rt", "y", "u", "io", "p", "a", "sd", "fg", "h", "jk", "l", "z", "xc", "v", "bn",
    "m",
];

/// 十八键双拼沿用全拼字母分组，并把分号归入 L。
pub(crate) fn eighteen_key_code(letter: u8) -> Option<u8> {
    if letter == b';' {
        Some(b'l')
    } else {
        KeyGrid::EighteenKey.code_of(letter)
    }
}

/// 九宫格会话把字母归成组码用的键盘。一个组码键上有几个字母，解码只认组码：路径搜索、锁定、切分、整句、简拼和英文混入都与「字母怎么变成码」无关，只经由这里的表。
///
/// 九键双拼不按字母归组，而是一个音节两位数字（声母一位、韵母一位），表由用户选的方案给出，所以它带着那张表（进程里按内容只留一份，见 `nine_key_shuangpin`）；相等按表的引用比较。
#[derive(Clone, Copy, Debug)]
pub enum KeyGrid {
    /// 电话键盘：组码是 `2`–`9`。
    NineKey,
    /// 全拼 14 键：组码是每组首字母的小写 `q e t u o a d g j l z c b m`。
    FourteenKey,
    /// 全拼十八键：八组双字母键与十组单字母键。
    EighteenKey,
    /// 九键双拼：组码是方案用到的数字，可以有 `1` 和 `0`。
    NineKeyShuangpin(&'static NineKeyShuangpin),
    /// 14 键双拼：当前 26 键方案投到相邻字母组，每个音节仍占两键，分号与 L 共键。
    FourteenKeyShuangpin(&'static NineKeyShuangpin),
    /// 双拼 18 键：按 Q WE RT Y U IO P／A SD FG H JK L／Z XC V BN M 分组。
    EighteenKeyShuangpin(&'static NineKeyShuangpin),
}

impl PartialEq for KeyGrid {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::NineKey, Self::NineKey)
            | (Self::FourteenKey, Self::FourteenKey)
            | (Self::EighteenKey, Self::EighteenKey) => true,
            (Self::NineKeyShuangpin(left), Self::NineKeyShuangpin(right))
            | (Self::FourteenKeyShuangpin(left), Self::FourteenKeyShuangpin(right))
            | (Self::EighteenKeyShuangpin(left), Self::EighteenKeyShuangpin(right)) => {
                std::ptr::eq(*left, *right)
            }
            _ => false,
        }
    }
}

impl Eq for KeyGrid {}

impl std::hash::Hash for KeyGrid {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        if let Some(table) = self.shuangpin_table() {
            std::ptr::hash(table, state);
        }
    }
}

impl KeyGrid {
    pub(super) fn shuangpin_table(self) -> Option<&'static NineKeyShuangpin> {
        match self {
            Self::NineKeyShuangpin(table)
            | Self::FourteenKeyShuangpin(table)
            | Self::EighteenKeyShuangpin(table) => Some(table),
            _ => None,
        }
    }

    /// `a..=z` 各自的组码；双拼网格使用音节编码表，不使用这张字母归组表。
    pub(super) fn keypad(self) -> Option<&'static [u8; 26]> {
        match self {
            Self::NineKey => Some(KEYPAD),
            Self::FourteenKey => Some(FOURTEEN_KEYPAD),
            Self::EighteenKey => Some(EIGHTEEN_KEYPAD),
            Self::NineKeyShuangpin(_)
            | Self::FourteenKeyShuangpin(_)
            | Self::EighteenKeyShuangpin(_) => None,
        }
    }

    /// 字母所在键的组码；14／18 键的全拼和双拼另收大写字母，标记精确输入（见 `takes_exact_letters`）。字母双拼网格的分号归入 L，九键双拼不按字母归组。
    pub fn code_of(self, letter: u8) -> Option<u8> {
        if self.takes_exact_letters() && letter.is_ascii_uppercase() {
            return Some(letter);
        }
        if matches!(self, Self::EighteenKeyShuangpin(_)) {
            return eighteen_key_code(letter);
        }
        if matches!(self, Self::FourteenKeyShuangpin(_)) {
            return if letter == b';' {
                Some(b'l')
            } else {
                Self::FourteenKey.code_of(letter)
            };
        }
        let keypad = self.keypad()?;
        letter
            .is_ascii_lowercase()
            .then(|| keypad[usize::from(letter - b'a')])
    }

    /// `grid_key` 另收大写 ASCII 字母，表示同一组里的一个精确小写字母。大写只是组码串里的内部标记，兜底上屏前转回小写。全拼网格的匹配见 `grid_exact`。
    pub(crate) fn takes_exact_letters(self) -> bool {
        matches!(
            self,
            Self::FourteenKey
                | Self::EighteenKey
                | Self::FourteenKeyShuangpin(_)
                | Self::EighteenKeyShuangpin(_)
        )
    }

    /// 组码键上的字母；不是这种键盘的组码时为空。九键双拼是这个键上能起头一个音节的字母（声母的首字母和从这个键开始的零声母音节的首字母）。
    pub fn letters(self, code: u8) -> &'static str {
        if let Some(letter) = self.exact_letter(code) {
            return letter;
        }
        match self {
            Self::NineKey if (b'2'..=b'9').contains(&code) => {
                DIGIT_LETTERS[usize::from(code - b'0')]
            }
            Self::NineKey => "",
            Self::FourteenKey => FOURTEEN_KEY_GROUPS
                .iter()
                .find(|group| group.as_bytes().first() == Some(&code))
                .copied()
                .unwrap_or(""),
            Self::EighteenKey => EIGHTEEN_KEY_GROUPS
                .iter()
                .find(|group| group.as_bytes().first() == Some(&code))
                .copied()
                .unwrap_or(""),
            Self::NineKeyShuangpin(table)
            | Self::FourteenKeyShuangpin(table)
            | Self::EighteenKeyShuangpin(table) => table.letters(code),
        }
    }

    /// `byte` 是这种键盘的一个组码键。九键双拼是方案用到的数字。
    pub fn is_code(self, byte: u8) -> bool {
        match self {
            Self::NineKeyShuangpin(table)
            | Self::FourteenKeyShuangpin(table)
            | Self::EighteenKeyShuangpin(table) => table.uses_key(byte),
            _ => !self.letters(byte).is_empty(),
        }
    }

    /// 拼音（或任何字母串）的组码；`a..=z` 以外的字节（`'`）跳过。九键双拼按 `'` 分开的音节编码，完整音节两位、单独的声母一位，有一段两样都不是时为空。
    pub fn encode(self, pinyin: &str) -> String {
        let Some(keypad) = self.keypad() else {
            return match self {
                Self::NineKeyShuangpin(table)
                | Self::FourteenKeyShuangpin(table)
                | Self::EighteenKeyShuangpin(table) => table.encode(pinyin),
                _ => String::new(),
            };
        };
        pinyin
            .bytes()
            .filter(u8::is_ascii_lowercase)
            .map(|letter| char::from(keypad[usize::from(letter - b'a')]))
            .collect()
    }

    /// 返回相容组码覆盖的输入长度；按字母分组时只比较共同前缀，不拥有中间编码。
    pub(super) fn matching_code_prefix_len(self, pinyin: &str, digits: &str) -> Option<usize> {
        let Some(keypad) = self.keypad() else {
            return self.shuangpin_table()?.matching_prefix_len(pinyin, digits);
        };
        let digits = digits.as_bytes();
        let mut covered = None;
        for (index, letter) in pinyin.bytes().filter(u8::is_ascii_lowercase).enumerate() {
            let Some(&digit) = digits.get(index) else {
                return Some(index);
            };
            if !fits(keypad, letter, digit) {
                return None;
            }
            covered = Some(index + 1);
        }
        covered
    }

    /// 一个完整音节（锁定的拼写、左列的音节、整句种子里的音节）占几个组码：全拼按字母计数，双拼总是两个。
    pub(crate) fn syllable_code_len(self, syllable: &str) -> usize {
        match self {
            Self::NineKeyShuangpin(_)
            | Self::FourteenKeyShuangpin(_)
            | Self::EighteenKeyShuangpin(_) => 2,
            _ => syllable.len(),
        }
    }

    /// 一行候选的全拼（`'` 连接的完整音节）一共占几个组码，不分配。
    pub(super) fn reading_code_len(self, canonical_pinyin: &str) -> usize {
        match self {
            Self::NineKeyShuangpin(_)
            | Self::FourteenKeyShuangpin(_)
            | Self::EighteenKeyShuangpin(_) => 2 * reading_syllable_count(canonical_pinyin),
            _ => canonical_pinyin
                .bytes()
                .filter(u8::is_ascii_lowercase)
                .count(),
        }
    }

    /// 组码本身是不是可上屏的文字。九键的数字是：左列在没有锁定时给出「原样上屏这一键」，`CommitRaw` 上屏数字。十四键或十八键的组码只是这一组的首字母，原样上屏没有意义：左列没有这一项，`CommitRaw` 改为结束组字。九键双拼的数字和九键一样是数字本身。
    pub fn offers_raw_key(self) -> bool {
        match self {
            Self::NineKey | Self::NineKeyShuangpin(_) => true,
            Self::FourteenKey
            | Self::EighteenKey
            | Self::FourteenKeyShuangpin(_)
            | Self::EighteenKeyShuangpin(_) => false,
        }
    }

    /// 组码是数字，从 `character` 进来：九键和九键双拼。数字在这两种网格下是组字的键，不是选词键。
    pub fn uses_digits(self) -> bool {
        matches!(self, Self::NineKey | Self::NineKeyShuangpin(_))
    }

    /// 能拼英文词（英文九键、英文混入）。双拼网格按声母和韵母编码，不按字母分组拼英文。
    pub(super) fn spells_english(self) -> bool {
        self.shuangpin_table().is_none()
    }
}

pub(super) fn reading_syllable_count(canonical: &str) -> usize {
    canonical.bytes().filter(|&byte| byte == b'\'').count() + 1
}

// 14／18 键全拼的横滑精确字母。组码串里的大写 ASCII 字母表示同一组里的一个精确小写字母（`KeyGrid::takes_exact_letters`）。全拼一个组码就是一个字母，所以精确字母只约束读法里同一位置的那个字母，音节在哪里分开与它无关。
//
// 标记留在组码串里，插入、删除、切分、锁定、部分选词和恢复都照旧搬动同一串字节。匹配只经过这里的几个小函数：`letters` 对精确码只给那一个字母（简拼、英文混入、左列的首字母随之收窄），`fits` 是逐字母的比对，拼写表按组码查找前先用 `group_codes` 把精确码换回整组码，再用 `marks_agree` 去掉精确位上字母不对的片段。没有精确码时这些都不改变原来的结果。决策见 `.agents/notes/implemented/feature/2026-11-08-grid-exact-swipe.md`。

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

impl KeyGrid {
    /// 收精确码的全拼网格：14 键和十八键。五笔 14 键共用 `FourteenKey`，由 `wubi::grid::representative` 拒收大写。
    fn quanpin_exact(self) -> bool {
        matches!(self, Self::FourteenKey | Self::EighteenKey)
    }

    /// 全拼网格上大写精确码代表的那一个小写字母；其他网格或整组码为 `None`。
    pub(super) fn exact_letter(self, code: u8) -> Option<&'static str> {
        if !self.quanpin_exact() || !code.is_ascii_uppercase() {
            return None;
        }
        let index = usize::from(code - b'A');
        LETTERS.get(index..=index)
    }

    /// 把 `typed` 里的精确码换回它那一组的整组码，给按组码建的拼写表查找用。没有精确码或不是全拼网格时为 `None`，调用方直接用 `typed`；有时写进栈上的 `buffer`，只有超过 `DIGIT_LIMIT` 的串才分配。
    pub(super) fn group_codes<'a>(
        self,
        typed: &str,
        buffer: &'a mut [u8; DIGIT_LIMIT],
    ) -> Option<Cow<'a, str>> {
        let keypad = self.keypad().filter(|_| self.quanpin_exact())?;
        if !typed.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return None;
        }
        let group = |byte: u8| {
            if byte.is_ascii_uppercase() {
                keypad[usize::from(byte.to_ascii_lowercase() - b'a')]
            } else {
                byte
            }
        };
        if typed.len() > buffer.len() {
            return Some(Cow::Owned(
                typed.bytes().map(group).map(char::from).collect(),
            ));
        }
        for (slot, byte) in buffer.iter_mut().zip(typed.bytes()) {
            *slot = group(byte);
        }
        // 只把 ASCII 大写换成 ASCII 小写，其余字节原样，仍是合法 UTF-8。
        std::str::from_utf8(&buffer[..typed.len()])
            .ok()
            .map(Cow::Borrowed)
    }

    /// 锁定拼写时写回组码串的编码：拼写的整组码，已打的那几位上保留精确码，锁定后在拼写中间改字也不会把限定放宽回整组。双拼网格的编码由方案表给，照旧整段换成方案的编码。
    pub(super) fn locked_code(self, spelling: &str, typed: &str) -> String {
        let code = self.encode(spelling);
        if !self.quanpin_exact() {
            return code;
        }
        let mut bytes = code.into_bytes();
        for (byte, &mark) in bytes.iter_mut().zip(typed.as_bytes()) {
            if mark.is_ascii_uppercase() {
                *byte = mark;
            }
        }
        String::from_utf8(bytes).unwrap_or_default()
    }
}

/// 小写字母 `letter` 能不能由组码 `code` 打出：精确码只收它那一个字母，整组码收印在这一键上的字母。
pub(super) fn fits(keypad: &[u8; 26], letter: u8, code: u8) -> bool {
    if !letter.is_ascii_lowercase() {
        return false;
    }
    if code.is_ascii_uppercase() {
        letter == code.to_ascii_lowercase()
    } else {
        keypad[usize::from(letter - b'a')] == code
    }
}

/// 拼写片段在精确码那几位上是不是对应的字母；`typed` 是片段对应的那段原始组码（全拼一码一字母，比到较短的一方为止）。整组码那几位由按组码查表或比较保证。
pub(super) fn marks_agree(piece: &str, typed: &[u8]) -> bool {
    piece
        .bytes()
        .zip(typed)
        .all(|(letter, &code)| !code.is_ascii_uppercase() || letter == code.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nine_key::{SpellingTable, SyllablePrior};
    use std::collections::BTreeSet;

    const GRIDS: [KeyGrid; 2] = [KeyGrid::FourteenKey, KeyGrid::EighteenKey];

    #[test]
    fn exact_codes_stand_for_one_letter_only_on_quanpin_grids() {
        for grid in GRIDS {
            assert_eq!(grid.code_of(b'N'), Some(b'N'), "{grid:?}");
            assert_eq!(grid.letters(b'N'), "n", "{grid:?}");
            assert!(grid.is_code(b'N'), "{grid:?}");
            let keypad = grid.keypad().unwrap();
            assert!(fits(keypad, b'n', b'N') && !fits(keypad, b'b', b'N'));
            assert!(fits(keypad, b'n', b'b') && fits(keypad, b'b', b'b'));
            assert!(!fits(keypad, b'\'', b'N'));
        }
        assert_eq!(KeyGrid::NineKey.code_of(b'N'), None);
        assert_eq!(KeyGrid::NineKey.letters(b'N'), "");
        assert_eq!(KeyGrid::NineKey.exact_letter(b'N'), None);
    }

    #[test]
    fn group_codes_borrow_unmarked_input_and_map_marks_on_the_stack() {
        let mut buffer = [0; DIGIT_LIMIT];
        assert!(KeyGrid::FourteenKey
            .group_codes("bugao", &mut buffer)
            .is_none());
        let mut buffer = [0; DIGIT_LIMIT];
        let mapped = KeyGrid::FourteenKey
            .group_codes("NuHao", &mut buffer)
            .unwrap();
        assert!(matches!(mapped, Cow::Borrowed(_)));
        assert_eq!(mapped, "bugao");
        let mut buffer = [0; DIGIT_LIMIT];
        assert_eq!(
            KeyGrid::EighteenKey
                .group_codes("NihaI", &mut buffer)
                .unwrap(),
            "bihai"
        );
        // 双拼网格的大写是方案表里的编码，不换。
        let table = crate::nine_key_shuangpin::resolve_eighteen_key_shuangpin(
            crate::types::ShuangpinProfileKind::Xiaohe,
            None,
        )
        .unwrap();
        let mut buffer = [0; DIGIT_LIMIT];
        assert!(KeyGrid::EighteenKeyShuangpin(table)
            .group_codes("Ni", &mut buffer)
            .is_none());
        let long = "N".repeat(DIGIT_LIMIT + 1);
        let mut buffer = [0; DIGIT_LIMIT];
        let owned = KeyGrid::FourteenKey
            .group_codes(&long, &mut buffer)
            .unwrap();
        assert_eq!(owned, "b".repeat(DIGIT_LIMIT + 1));
    }

    #[test]
    fn locked_codes_keep_the_typed_marks() {
        assert_eq!(KeyGrid::FourteenKey.locked_code("ni", "Nu"), "Nu");
        assert_eq!(KeyGrid::FourteenKey.locked_code("ni", "N"), "Nu");
        assert_eq!(
            KeyGrid::EighteenKey.locked_code("zhuang", "zhuaN"),
            "zhuaNf"
        );
        assert_eq!(KeyGrid::FourteenKey.locked_code("ni", "bu"), "bu");
    }

    /// 带精确码的切分只有精确位上字母对得上的路径，而且只按整组切分时留下的相容路径一条不少（不相容的路径让出位置后，每个位置的 `PATH_LIMIT` 条里可能多留一些）。每个音节在两字母键上的位置，逐个子集标成它自己的字母，再全部标成同键的另一个字母，各核对一遍。
    #[test]
    fn marked_paths_are_the_unmarked_paths_whose_letters_agree() {
        for grid in GRIDS {
            let table = grid.spelling_table();
            let prior = SyllablePrior::shipped(table);
            for (syllable, code) in &table.syllables {
                let doubled: Vec<usize> = (0..code.len())
                    .filter(|&index| grid.letters(code.as_bytes()[index]).len() == 2)
                    .collect();
                let other = |index: usize| {
                    let letters = grid.letters(code.as_bytes()[index]).as_bytes();
                    letters[usize::from(letters[0] == syllable.as_bytes()[index])]
                };
                let mut variants: Vec<(String, bool)> = (1..(1u32 << doubled.len()))
                    .map(|mask| {
                        let mut typed = code.clone().into_bytes();
                        for (bit, &index) in doubled.iter().enumerate() {
                            if mask & (1 << bit) != 0 {
                                typed[index] = syllable.as_bytes()[index].to_ascii_uppercase();
                            }
                        }
                        (String::from_utf8(typed).unwrap(), true)
                    })
                    .collect();
                if !doubled.is_empty() {
                    let mut typed = code.clone().into_bytes();
                    for &index in &doubled {
                        typed[index] = other(index).to_ascii_uppercase();
                    }
                    variants.push((String::from_utf8(typed).unwrap(), false));
                }
                let unmarked = table.split_paths_limited(code, &[], &prior, usize::MAX);
                for (typed, own) in variants {
                    let marked: BTreeSet<Vec<String>> = table
                        .split_paths_limited(&typed, &[], &prior, usize::MAX)
                        .into_iter()
                        .collect();
                    assert!(
                        marked
                            .iter()
                            .all(|path| marks_agree(&path.concat(), typed.as_bytes())),
                        "{grid:?} {typed}"
                    );
                    let compatible = unmarked
                        .iter()
                        .filter(|path| marks_agree(&path.concat(), typed.as_bytes()));
                    for path in compatible {
                        assert!(marked.contains(path), "{grid:?} {typed} {path:?}");
                    }
                    if own {
                        assert!(marked.contains(&vec![syllable.clone()]), "{grid:?} {typed}");
                    }
                }
            }
        }
    }

    #[test]
    fn spellings_keep_only_syllables_whose_marked_letters_agree() {
        let prior = SyllablePrior::default();
        for (grid, ambiguous, exact) in [
            (KeyGrid::FourteenKey, "bu", "Nu"),
            (KeyGrid::EighteenKey, "bi", "Ni"),
        ] {
            let table: &SpellingTable = grid.spelling_table();
            let all = table.spellings_for(ambiguous, 0, None, &prior);
            assert!(all.contains(&"bi".to_owned()) && all.contains(&"ni".to_owned()));
            let narrowed = table.spellings_for(exact, 0, None, &prior);
            assert!(narrowed.contains(&"ni".to_owned()), "{grid:?} {narrowed:?}");
            assert!(
                narrowed
                    .iter()
                    .all(|spelling| marks_agree(spelling, exact.as_bytes())),
                "{grid:?} {narrowed:?}"
            );
            assert_eq!(
                narrowed,
                all.iter()
                    .filter(|spelling| marks_agree(spelling, exact.as_bytes()))
                    .cloned()
                    .collect::<Vec<_>>(),
                "{grid:?}"
            );
            assert!(grid.matching_code_prefix_len("ni", exact).is_some());
            assert!(grid.matching_code_prefix_len("bi", exact).is_none());
        }
    }
}
