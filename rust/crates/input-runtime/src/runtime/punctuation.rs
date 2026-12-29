//! Handle punctuation during composition and after a candidate commit.

use super::{scheme_type, Command, EngineResult, InputEngine, Runtime, RuntimeError, SelectionHow};

/// `value` committed as it is, for a mark that has to leave together with a held phrase piece.
fn literal_mark(value: u8, diagnostic: String) -> EngineResult {
    EngineResult {
        handled: true,
        has_commit: true,
        commit: char::from(value).to_string(),
        diagnostic,
    }
}

/// `DispatchFacts::tail_chars` 用的字符数（Unicode 标量），超出 `u32` 时取上限。
pub(super) fn char_count(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

impl<E: InputEngine> Runtime<E> {
    pub(super) fn punctuation(&mut self, value: u8) -> Result<EngineResult, RuntimeError> {
        // A symbol the Engine spells with (an operator in the expression mode) or opens a mode with (`/` with nothing composed) is input, whichever route the host chose for the key: finishing first would commit the half-typed spelling. A phrase still being held is a composition too, and the mark has to end it rather than open a mode after it.
        if self.cached.spelling_symbols.as_bytes().contains(&value)
            && (self.cached.local_mode != "none" || self.phrase_prefix.is_empty())
        {
            return self.engine.character(value, false);
        }
        // The apostrophe is not a spelling symbol, but right after a unit (`3jin'g`) or a `/fy` word it separates rather than ends.
        if value == b'\'' && self.engine.takes_local_separator() {
            return self.engine.character(value, false);
        }
        // A mark on a bare `/` or `@` ends the mode as punctuation; finishing first would commit the first row.
        if self.bare_mode_prefix() {
            return self.engine.punctuation(value);
        }
        self.finish_with_punctuation(value)
    }

    /// 从宿主高亮的那一行结束组字，再把标点接在后面：普通标点键走到最后就是这一步，撤回 `/` 转出来的超级简拼之后的 `//` 也直接走这一步（`jianpin_slash`）。
    pub(crate) fn finish_with_punctuation(
        &mut self,
        value: u8,
    ) -> Result<EngineResult, RuntimeError> {
        // Finish through Engine with the host highlight BEFORE asking it to translate.
        // Calling Engine punctuation on an active composition would choose candidate zero.
        let mut finished = self.finish_seat(self.highlighted)?;
        self.record_selection(
            SelectionHow::PunctuationFinish,
            self.highlighted,
            &finished,
            None,
        );
        let punctuation = match self.engine.punctuation(value) {
            Ok(result) => result,
            Err(error) if finished.has_commit => {
                // Completion already changed Engine state: never discard that commit.
                finished.commit.push(char::from(value));
                self.facts.tail_chars = 1;
                finished.handled = true;
                finished.diagnostic =
                    format!("{} Punctuation failed: {error}", finished.diagnostic)
                        .trim()
                        .to_owned();
                return Ok(finished);
            }
            Err(error) => return Err(error),
        };
        if !finished.has_commit {
            if !punctuation.handled && !self.phrase_prefix.is_empty() {
                // The held phrase piece goes out ahead of the mark (`hold_phrase_progress`), which marks the key handled, so a mark with no Chinese form has to go out with it rather than be left to the host.
                self.facts.tail_chars = 1;
                return Ok(literal_mark(value, punctuation.diagnostic));
            }
            // 没有组字可结束时上屏的只有标点；暂存段若随后拼在前面，标点仍是尾巴。
            if punctuation.has_commit {
                self.facts.tail_chars = char_count(&punctuation.commit);
            }
            return Ok(punctuation);
        }
        finished.handled = true;
        if punctuation.has_commit {
            finished.commit.push_str(&punctuation.commit);
            self.facts.tail_chars = char_count(&punctuation.commit);
        } else if !punctuation.handled {
            // ASCII mode/unsupported symbols still terminate composition in one commit.
            finished.commit.push(char::from(value));
            self.facts.tail_chars = 1;
        }
        if !punctuation.diagnostic.is_empty() {
            finished.diagnostic = format!("{} {}", finished.diagnostic, punctuation.diagnostic)
                .trim()
                .to_owned();
        }
        Ok(finished)
    }

    /// A `/` or `@` mode holding nothing but its prefix.
    pub(super) fn bare_mode_prefix(&self) -> bool {
        matches!(self.cached.local_mode.as_str(), "command" | "mention")
            && self.cached.editing_text.len() == 1
    }

    pub(super) fn punctuation_ascii(&mut self, value: u8) -> Result<EngineResult, RuntimeError> {
        // 已发布的组字符号仍交给引擎；空闲的模式入口和普通拼音的网址触发键保留 ASCII 标点语义。
        let spells = self.cached.local_mode != "none"
            || (self.phrase_prefix.is_empty()
                && (scheme_type(self.cached.scheme)
                    .is_some_and(|scheme| !scheme.opens_table_modes())
                    || (!self.cached.editing_text.is_empty()
                        && !matches!(value, b'/' | b'@' | b'.' | b':'))));
        if spells && self.cached.spelling_symbols.as_bytes().contains(&value) {
            return self.engine.character(value, false);
        }
        if value == b'\'' && self.engine.takes_local_separator() {
            return self.engine.character(value, false);
        }
        // Keep the same highlighted-candidate completion semantics as normal
        // punctuation, but do not ask Engine to translate the trailing mark.
        // The Linux host has already applied its surrounding-text policy.
        // A bare `/` or `@` commits as the literal prefix rather than its first row.
        let mut finished = if self.bare_mode_prefix() {
            let raw = self.engine.command(Command::CommitRaw)?;
            self.facts.raw = raw.has_commit;
            raw
        } else {
            let finished = self.finish_seat(self.highlighted)?;
            self.record_selection(
                SelectionHow::PunctuationFinish,
                self.highlighted,
                &finished,
                None,
            );
            finished
        };
        if !finished.has_commit {
            // As in `punctuation`: a held phrase piece takes the key, so the mark goes out with it.
            if !self.phrase_prefix.is_empty() {
                self.facts.tail_chars = 1;
                return Ok(literal_mark(value, finished.diagnostic));
            }
            return Ok(finished);
        }
        finished.handled = true;
        finished.commit.push(char::from(value));
        self.facts.tail_chars = 1;
        Ok(finished)
    }
}
