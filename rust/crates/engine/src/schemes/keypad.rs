//! Letter groups shared by pinyin, shuangpin and Wubi.

/// 全拼 14 键 `a..=z` 各自的组码：QWERTY 上相邻两个字母一个键，组码取这一组首字母的小写。
pub(crate) const FOURTEEN_KEYPAD: &[u8; 26] = b"abcdedggujjlmbooqeatucqztz";
/// 全拼 14 键的十四个键，按键面从左到右、从上到下。组码是每组的首字母，与左列的大写字母项和 `'` 都不冲突。
pub(crate) const FOURTEEN_KEY_GROUPS: [&str; 14] = [
    "qw", "er", "ty", "ui", "op", "as", "df", "gh", "jk", "l", "zx", "cv", "bn", "m",
];
/// 全拼十八键的字母归组，组码取键面首字母。
pub(crate) const EIGHTEEN_KEYPAD: &[u8; 26] = b"abxswffhijjlmbipqrsruvwxyz";
pub(crate) const EIGHTEEN_KEY_GROUPS: [&str; 18] = [
    "q", "we", "rt", "y", "u", "io", "p", "a", "sd", "fg", "h", "jk", "l", "z", "xc", "v", "bn",
    "m",
];

/// 十八键双拼沿用全拼字母分组，并把分号归入 L。
pub(crate) fn eighteen_key_code(letter: u8) -> Option<u8> {
    if letter == b';' {
        Some(b'l')
    } else {
        letter_code(EIGHTEEN_KEYPAD, letter)
    }
}

fn letter_code(keypad: &[u8; 26], letter: u8) -> Option<u8> {
    if letter.is_ascii_uppercase() {
        return Some(letter);
    }
    letter
        .is_ascii_lowercase()
        .then(|| keypad[usize::from(letter - b'a')])
}

pub(crate) fn fourteen_key_code(letter: u8) -> Option<u8> {
    letter_code(FOURTEEN_KEYPAD, letter)
}

pub(crate) fn fourteen_key_letters(code: u8) -> &'static str {
    if code.is_ascii_uppercase() {
        let index = usize::from(code - b'A');
        return &"abcdefghijklmnopqrstuvwxyz"[index..=index];
    }
    FOURTEEN_KEY_GROUPS
        .iter()
        .find(|group| group.as_bytes().first() == Some(&code))
        .copied()
        .unwrap_or("")
}
