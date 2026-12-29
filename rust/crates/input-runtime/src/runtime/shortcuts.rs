//! Resolve host shortcuts against the current display page and caret.

use super::{
    scheme_type, Action, CandidateId, Command, InputEngine, Runtime, SchemeType,
    MAX_CANDIDATE_PAGE_SIZE,
};

/// 「二三候选」键在这个方案的组字里能不能选候选。日文把 `;`/`'` 用在罗马字输入里（`n'` 打出ん）；
/// 韩文、注音、越南文、藏文由宿主自己组字或自己开候选列表。与 Windows
/// `SecondThirdCandidatePolicy.h` 的 `second_third_candidate_scheme` 同一张表：
/// 方案号未知时不接管的两边都不算，照样接管。
fn second_third_candidate_scheme(scheme: u8) -> bool {
    !matches!(
        scheme_type(scheme),
        Some(
            SchemeType::JapaneseRomaji
                | SchemeType::Korean
                | SchemeType::Zhuyin
                | SchemeType::Vietnamese
                | SchemeType::Tibetan
        )
    )
}

/// 微软双拼（及零声母编码用 `;` 的方案）把 `;` 当韵母 ing：光标前、自上一个 `'` 起的片段
/// 长度为奇数（刚打完声母）时它是输入。与 Windows `microsoft_shuangpin_final_position`
/// 和引擎 `accepts_ing_key` 同一条判断；`editing` 是 ASCII 组字原文，`caret` 是它的字节偏移。
fn microsoft_shuangpin_final_position(editing: &[u8], caret: usize) -> bool {
    let caret = caret.min(editing.len());
    let mut start = caret;
    while start > 0 && editing[start - 1] != b'\'' {
        start -= 1;
    }
    (caret - start) % 2 == 1
}

/// 数字键在当前页里选的格子：`1`–`9` 是前九格；`0` 只在每页十个时选第十格，每页不到十个时它不是选词键，照旧交回去。
pub(super) fn candidate_digit_slot(value: u8, page_size: usize) -> Option<usize> {
    match value {
        b'1'..=b'9' => Some(usize::from(value - b'1')),
        b'0' if page_size >= usize::from(MAX_CANDIDATE_PAGE_SIZE) => Some(9),
        _ => None,
    }
}

impl<E: InputEngine> Runtime<E> {
    /// 将已解码的选词字符转成当前页的候选动作，供统计与生命周期共用：五笔的自定义键在前，通用「二三候选」键在后。
    pub fn candidate_shortcut(&self, action: Action) -> Action {
        if !self.focused || self.cached.prediction {
            return action;
        }
        // 宿主显示页上的座位可能不在固定页里，普通选择只认固定页，所以按全部候选选择（同样核对代次与范围）。
        let shown = self.display_page_current();
        self.wubi_candidate_shortcut(&action)
            .or_else(|| self.second_third_candidate_shortcut(&action))
            .map(|id| {
                if shown {
                    Action::SelectAnyCandidate(id)
                } else {
                    Action::Select(id)
                }
            })
            .unwrap_or(action)
    }

    fn wubi_candidate_shortcut(&self, action: &Action) -> Option<CandidateId> {
        if !self.snapshot_valid
            || self.cached.scheme != SchemeType::Wubi as u8
            || self.cached.dedicated_english
            || self.cached.local_mode != "none"
            || self.cached.editing_text.is_empty()
        {
            return None;
        }
        let value = match action {
            Action::Character { value, .. }
            | Action::Punctuation(value)
            | Action::PunctuationAscii(value) => *value,
            _ => return None,
        };
        let slot = self.wubi_candidate_selection.slot(value)?;
        self.page_seat_candidate(slot)
    }

    /// 宿主报出这一代实际显示的候选座位：选词快捷键与翻译查询都按看得见的这一组，空列表清掉。
    /// 代次不是当前这一代或有座位越界时不改动，返回假。
    pub fn set_display_page(&mut self, generation: u64, indices: Vec<usize>) -> bool {
        if generation != self.generation {
            return false;
        }
        if indices.is_empty() {
            self.display_page = None;
            return true;
        }
        let visible = self.visible_len();
        if indices.iter().any(|&index| index >= visible) {
            return false;
        }
        self.display_page = Some((generation, indices));
        true
    }

    /// 宿主报的显示页是不是这一代的。
    pub(super) fn display_page_current(&self) -> bool {
        self.display_page
            .as_ref()
            .is_some_and(|(generation, _)| *generation == self.generation)
    }

    /// 当前这一页的座位：宿主报了这一代的显示页就用它，否则是高亮所在的固定页。
    pub(super) fn page_seats(&self) -> Vec<usize> {
        if let Some((_, indices)) = self
            .display_page
            .as_ref()
            .filter(|_| self.display_page_current())
        {
            return indices.clone();
        }
        let start = (self.highlighted / self.page_size) * self.page_size;
        (start..self.visible_len().min(start + self.page_size)).collect()
    }

    /// 当前页第 `slot` 个座位上的候选；这一页没有这么多座位时为空，键照原路处理。
    fn page_seat_candidate(&self, slot: usize) -> Option<CandidateId> {
        let index = *self.page_seats().get(slot)?;
        (index < self.visible_len()).then_some(CandidateId {
            session: self.session,
            generation: self.generation,
            index,
        })
    }

    /// 通用「二三候选」键：`;` 选当前页第二个、`'` 选第三个。边界与 `wubi_candidate_shortcut`
    /// 相同（快照有效、组字中、无本地模式、非英文模式），方案与输入排除照 Windows
    /// `SecondThirdCandidatePolicy.h` 的 `second_third_candidate_scheme` 与
    /// `second_third_candidate_engine_input`。
    fn second_third_candidate_shortcut(&self, action: &Action) -> Option<CandidateId> {
        if !self.second_third_candidate.enabled
            || !self.snapshot_valid
            || self.cached.dedicated_english
            || self.cached.local_mode != "none"
            || self.cached.editing_text.is_empty()
            || !second_third_candidate_scheme(self.cached.scheme)
        {
            return None;
        }
        let value = match action {
            Action::Character { value, .. }
            | Action::Punctuation(value)
            | Action::PunctuationAscii(value) => *value,
            _ => return None,
        };
        let slot = self.second_third_candidate.slot(value)?;
        // 引擎在当前状态下把这个键当输入时不接管：网址、V 模式的拼写符号，
        // 以及微软双拼声母后的韵母 ing。
        if self.cached.spelling_symbols.contains(char::from(value))
            || (value == b';'
                && self.cached.microsoft_shuangpin
                && microsoft_shuangpin_final_position(
                    self.cached.editing_text.as_bytes(),
                    self.cached.caret_position,
                ))
        {
            return None;
        }
        self.page_seat_candidate(slot)
    }

    /// 左右键的候选导航（`navigation.left_right`）：不带修饰键的左右键在宿主那里是编辑输入串的光标命令，这里按高亮决定这一次按键是编辑还是移动候选，移动候选与 ↑/↓ 落在同一段代码上（[`Action::PreviousCandidate`] / [`Action::NextCandidate`]）。
    ///
    /// 只在候选横排时接管：方向键沿着候选的排列方向移动高亮，竖排时由 ↑/↓ 移高亮，左右键只编辑输入串。
    ///
    /// 高亮在首选（全部候选里的第一个，不是当前页的第一个）时，← 编辑输入串；→ 在光标没到末尾时把光标往末尾送，到了末尾才选下一个。高亮不在首选时，左右键只移动候选，不再编辑输入串：离开首选的那一下光标就在末尾，用 ↓ 离开首选时光标可能停在中间，那时 → 也照样选下一个。
    ///
    /// 只在当前页有候选时接管，与 `candidate_shortcut` 同理：没有候选可移时左右键照旧交给引擎，于是仍被吞掉，不会作为应用的按键落进文档。
    ///
    /// 整句改字和已经打开的候选列表都不在这里接管。改字期间左右键移的是改字的光标，它不在输入串里（`caret_position` 停在末尾），交给引擎才对；打开的列表（韩文汉字、注音）本来就有自己的左右键规则，各宿主也先一步把四个方向键都归给高亮。
    pub(super) fn caret_edge_candidate_shortcut(&self, action: Action) -> Action {
        if !self.left_right_navigation
            || self.vertical_candidates
            || !self.snapshot_valid
            || self.visible_len() == 0
            || self.cached.candidate_list_open
            || !self.cached.conversion.is_empty()
        {
            return action;
        }
        let backwards = match action {
            Action::Command(Command::MoveLeft | Command::ConversionLeft) => true,
            Action::Command(Command::MoveRight | Command::ConversionRight) => false,
            _ => return action,
        };
        let edits = self.highlighted == 0
            && (backwards || self.cached.caret_position < self.cached.editing_text.len());
        if edits {
            return action;
        }
        if backwards {
            Action::PreviousCandidate
        } else {
            Action::NextCandidate
        }
    }

    /// Home 键分两段：高亮不在首选时第一下回到首选，已经在首选时才把输入串的光标移到开头。打开的候选列表（韩文汉字、注音）里没有可编辑的光标，那里一直是回到首选。整句改字时也一直是回到首选：改字的光标不在输入串里，`MoveHome` 会让引擎退出改字、丢掉已经钉住的段，而刚进改字时高亮就在首选，按一下 Home 就会把改好的句子扔掉；End 在改字里同样只跳到末选。
    ///
    /// 宿主只在 Home 键上发这条命令；日文转换用 [`Action::FirstCandidate`] 循环回首选，不能因为高亮已在首选就去动读音的光标。
    pub(super) fn home_key_action(&self, action: Action) -> Action {
        if !matches!(action, Action::FirstCandidateOrHome) {
            return action;
        }
        let caret_home = self.snapshot_valid
            && self.highlighted == 0
            && !self.cached.candidate_list_open
            && self.cached.conversion.is_empty()
            && !self.cached.editing_text.is_empty();
        if caret_home {
            Action::Command(Command::MoveHome)
        } else {
            Action::FirstCandidate
        }
    }
}
