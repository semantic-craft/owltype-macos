//! Change auxiliary slots and refresh the composition after each accepted edit.

use super::*;

impl NineKeySession {
    /// `None` 是不接受，`Some(false)` 是接受了但没有变化（重复放下分隔符）。放下分隔符时清掉笔画筛选，单字筛选保留。
    pub(crate) fn begin_grid_helpcode(
        &mut self,
        table: SharedKeymap,
        strict: bool,
    ) -> Option<bool> {
        if self.helpcode.is_some() {
            return Some(false);
        }
        if !self.grid_helpcode_ready() {
            return None;
        }
        self.helpcode = Some(GridHelpcode {
            table,
            strict,
            slots: Vec::with_capacity(SLOTS),
        });
        if !self.strokes.is_empty() {
            self.strokes.clear();
            self.stroke_texts.clear();
            self.refresh();
        }
        Some(true)
    }

    /// `Group`、`Exact` 在有分隔符时往下一槽放整组或确定的字母；两槽已满时接受但不变。只收小写（见 [`GridHelpcodeOp`]）。
    pub(crate) fn append_grid_helpcode(&mut self, letter: u8, exact: bool) -> Option<bool> {
        if self.helpcode.is_none() || !letter.is_ascii_lowercase() {
            return None;
        }
        Some(self.push_helpcode_slot(letter, exact))
    }

    fn push_helpcode_slot(&mut self, letter: u8, exact: bool) -> bool {
        let Some(keyboard) = self.helpcode_keyboard() else {
            return false;
        };
        let Some(letters) = keyboard.code_of(letter).map(|code| keyboard.letters(code)) else {
            return false;
        };
        let Some(helpcode) = self
            .helpcode
            .as_mut()
            .filter(|helpcode| helpcode.slots.len() < SLOTS)
        else {
            return false;
        };
        let typed = (exact || letters.len() == 1).then_some(letter);
        helpcode.slots.push(HelpcodeSlot {
            letters,
            typed,
            exact: typed,
        });
        self.refresh();
        true
    }

    /// 有分隔符时拼音选择区里是整串解释，选中一项锁定各槽，不上屏。
    pub(in crate::nine_key) fn choose_grid_helpcode(&mut self, index: usize) -> KeyResult {
        if !self
            .helpcode
            .as_mut()
            .is_some_and(|helpcode| helpcode.choose(index))
        {
            return KeyResult::unhandled();
        }
        self.refresh();
        KeyResult::handled()
    }

    /// 去掉分隔符和辅助码，返回原来是否在筛选；要不要刷新由调用方决定。
    pub(in crate::nine_key) fn drop_grid_helpcode(&mut self) -> bool {
        self.helpcode
            .take()
            .is_some_and(|helpcode| helpcode.constrains())
    }

    /// `None` 是本来就没有分隔符。
    pub(crate) fn clear_grid_helpcode(&mut self) -> Option<bool> {
        self.helpcode.as_ref()?;
        if self.drop_grid_helpcode() {
            self.refresh();
        }
        Some(true)
    }

    /// 有分隔符时先处理的命令：退格先删槽（留下的槽撤销选过的整串解释）、再去掉分隔符，这两次都不删组码；筛空时首选上屏吞掉，原样上屏（宿主在插入别的内容之前用它结束组字）丢掉这次组字、什么也不上屏，免得只剩组码字母的组码被当原文上屏；移光标和向后删除走进主码编辑，先去掉辅助码。返回 `None` 时照常处理。
    pub(in crate::nine_key) fn grid_helpcode_command(
        &mut self,
        command: Command,
    ) -> Option<KeyResult> {
        let constrained = self.helpcode.as_ref()?.constrains();
        match command {
            Command::Backspace => {
                if !constrained {
                    self.helpcode = None;
                } else if let Some(helpcode) = self.helpcode.as_mut() {
                    helpcode.slots.pop();
                    // 整串解释是对全部槽选的，去掉一槽后不再成立，留下的槽回到按键时的样子。
                    for slot in &mut helpcode.slots {
                        slot.exact = slot.typed;
                    }
                }
                if constrained {
                    self.refresh();
                }
                Some(KeyResult::handled())
            }
            Command::CommitCandidate if self.grid_helpcode_blocks() => Some(KeyResult::handled()),
            Command::CommitRaw if self.grid_helpcode_blocks() => {
                Some(self.command(Command::Cancel))
            }
            Command::MoveLeft
            | Command::MoveRight
            | Command::MoveHome
            | Command::MoveEnd
            | Command::DeleteForward => {
                self.helpcode = None;
                if constrained {
                    self.refresh();
                }
                None
            }
            _ => None,
        }
    }
}
