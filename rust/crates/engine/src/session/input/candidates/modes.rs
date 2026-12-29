use crate::session::input::*;

impl InputSession {
    pub(in crate::session::input) fn local_mode_for_entry(
        &self,
        value: u8,
    ) -> Option<LocalInputMode> {
        let options = self.local_mode_options;
        // 总开关关掉时 Shift+字母一律不进模式，大写字母照常交给宿主输出。
        if !options.shift_letter_entry {
            return None;
        }
        let (mode, enabled) = match value {
            b'U' => (LocalInputMode::Unicode, options.unicode),
            b'T' => (LocalInputMode::DateTime, options.date_time),
            b'K' => (LocalInputMode::QuickPhrase, options.quick_phrase),
            b'E' => (LocalInputMode::Emoji, options.emoji),
            b'M' => (LocalInputMode::Kaomoji, options.kaomoji),
            b'J' => (LocalInputMode::SuperJianpin, options.super_jianpin),
            b'Y' => (LocalInputMode::TemporaryEnglish, options.temporary_english),
            // 临时日文切到日文方案，日文不在会话允许的方案里时这个模式进不去，`R` 照常当字母处理。
            b'R' => (
                LocalInputMode::TemporaryJapanese,
                options.temporary_japanese
                    && self
                        .engine
                        .enabled_schemes()
                        .contains(SchemeType::JapaneseRomaji),
            ),
            b'V' => (LocalInputMode::Expression, options.expression),
            b'C' => (LocalInputMode::Chaizi, options.chaizi),
            b'S' => (LocalInputMode::Symbol, options.symbol),
            _ => return None,
        };
        // 五笔编码只用小写字母，没有组字时的 Shift+字母不会和编码冲突，所以不经过当前方案拼写的模式在五笔下也能进入（`opens_table_modes`）：快捷短语、Unicode 码位、日期时间关键词、临时英文和符号分组码各有自己的输入，拆字查的是编进引擎的部件拼音表，五笔用户同样会遇到不会读的字（#9696）。Emoji、颜文字和超级简拼按当前方案的拼音拼写查，计算模式的数字和运算符要宿主按方案路由（Windows 的 LocalModeTriggersChanged），它们仍只在全拼、双拼下进入（`opens_local_modes`）。
        let scheme_opens = if matches!(
            mode,
            LocalInputMode::QuickPhrase
                | LocalInputMode::Chaizi
                | LocalInputMode::Unicode
                | LocalInputMode::DateTime
                | LocalInputMode::TemporaryEnglish
                | LocalInputMode::Symbol
        ) {
            self.scheme().opens_table_modes()
        } else {
            self.scheme().opens_local_modes()
        };
        (enabled && scheme_opens).then_some(mode)
    }

    /// 没有组字时，`/` 和 `@` 只在支持本地表入口且启用中文标点时打开模式；英文标点下它们是字面字符。
    pub(in crate::session::input) fn local_mode_for_symbol(
        &self,
        value: u8,
    ) -> Option<LocalInputMode> {
        if !self.scheme().opens_table_modes()
            || !self.chinese_punctuation_enabled
            || self.punctuation_lock == 2
        {
            return None;
        }
        let options = self.local_mode_options;
        let (mode, enabled) = match value {
            b'/' => (LocalInputMode::Command, options.command),
            b'@' => (LocalInputMode::Mention, options.mention),
            _ => return None,
        };
        enabled.then_some(mode)
    }

    /// 当前组字能否进入网址模式：方案识别网址、不在本地模式或专用英文、有组字、光标在末尾。
    pub(in crate::session::input) fn url_entry_ready(&self) -> bool {
        !self.dedicated_english
            && self.local_mode == LocalInputMode::None
            && self.scheme().detects_urls()
            && self.has_composition()
            && self
                .caret
                .is_none_or(|caret| caret >= self.editing_text_len())
    }

    /// 当前组字进入网址模式的按键（触发键和邮箱的 `@`）；没有这样的键或条件不满足时为 `None`。
    pub(in crate::session::input) fn url_entry_keys(&self) -> Option<String> {
        if !self.url_entry_ready() {
            return None;
        }
        Some(url::entry_keys(self.raw_with_cases())).filter(|keys| !keys.is_empty())
    }

    /// 按下 `value` 会进入网址模式时，进入后的预编辑：组字原文加上这个键。
    pub(in crate::session::input) fn url_entry(&self, value: u8) -> Option<String> {
        if !self.url_entry_ready() {
            return None;
        }
        let raw = self.raw_with_cases();
        let opens = url::opens(raw, value)
            || (self.scheme() == SchemeType::Wubi && url::wubi_continues(raw, value));
        opens.then(|| format!("{raw}{}", char::from(value)))
    }

    /// 丢弃组字（连同引擎里的原文和候选），以 `text` 为预编辑进入网址模式；已在网址模式时换成新的预编辑（选中网址补全）。
    pub(in crate::session) fn enter_url_mode(&mut self, text: String) {
        self.reset_composition();
        self.local_mode = LocalInputMode::Url;
        self.local_preedit = text;
        self.chain.reset();
        self.add_local_fallback_candidate();
        self.add_url_completions();
    }

    /// 网址模式在整段网址那一行后面接上补全：邮箱后缀和顶级域名（`url::email_completions`、`url::tld_completions`）。整段网址留在第一行，空格、失焦和结束网址的标点上屏的仍是用户打的网址，补全要明确选中才用。来源记成 `Fallback` 而不是 `Generated`：runtime 的整句读法降位按 `Generated` 认词网格整句，同样宽的补全会被当成整句挪位。
    pub(in crate::session) fn add_url_completions(&mut self) {
        let completions = url::email_completions(&self.local_preedit)
            .into_iter()
            .chain(url::tld_completions(&self.local_preedit));
        self.local_candidates.extend(
            completions.map(|text| WordItem::new("", text, 0, CandidateSource::Fallback, "")),
        );
    }

    /// 组字原文是 `ht`、`www` 这类网址开头时，在候选里接上 `https://`、`www.` 等补全（`url::scheme_completions`）：第一行是词典或英文词典里的词（五笔 `www` 的“众”）时排在它后面，否则排在最前面。五笔四码（`http`）不加：runtime 的顶字在第 5 个字母上选第一行，补全领先时 `s` 会接到 `https://` 后面，而 `http` 加 `s` 本来直接进入网址模式。
    pub(in crate::session) fn insert_url_scheme_completions(&self, items: &mut Vec<WordItem>) {
        if !self.url_entry_ready() || (self.is_wubi() && self.raw_with_cases().len() >= 4) {
            return;
        }
        let at = usize::from(items.first().is_some_and(|item| {
            item.source.is_dictionary() || item.source == CandidateSource::EnglishDictionary
        }));
        let completions = url::scheme_completions(self.raw_with_cases())
            .map(|text| WordItem::new("", text, 0, CandidateSource::Fallback, ""));
        items.splice(at..at, completions);
    }

    /// 这一行是网址补全：组字里的 `https://` 等，或网址模式里补全了邮箱后缀、顶级域名的行。补全不算回答了按键，重排模型不拿它比较。
    pub(in crate::session) fn is_url_completion(&self, item: &WordItem) -> bool {
        if item.source != CandidateSource::Fallback {
            return false;
        }
        match self.local_mode {
            LocalInputMode::None => {
                self.url_entry_ready()
                    && url::scheme_completions(self.raw_with_cases()).any(|text| text == item.word)
            }
            LocalInputMode::Url => item.word != self.local_preedit,
            _ => false,
        }
    }

    /// 选中第 `index` 行时不上屏、以它为预编辑（重新）进入网址模式的行：组字里的 `https://` 等，和网址模式里补全了顶级域名的行（之后还可能接着打路径）。邮箱补全选中即上屏，不在此列。
    pub(in crate::session) fn url_continuation(&self, index: usize) -> Option<String> {
        let item = self.candidates().get(index)?;
        let continues = match self.local_mode {
            LocalInputMode::None => self.is_url_completion(item),
            LocalInputMode::Url => {
                item.source == CandidateSource::Fallback
                    && url::tld_completions(&self.local_preedit).contains(&item.word)
            }
            _ => false,
        };
        continues.then(|| item.word.to_string())
    }

    pub(in crate::session) fn enter_local_mode(
        &mut self,
        mode: LocalInputMode,
        letter: u8,
    ) -> Option<String> {
        if mode == LocalInputMode::TemporaryJapanese {
            self.temporary_original_scheme = Some(self.scheme());
            // Japanese reads no language dictionary, so the switch cannot fail.
            let switched = self.engine.switch_scheme(SchemeType::JapaneseRomaji);
            debug_assert!(switched.is_ok());
        }
        self.local_mode = mode;
        self.local_preedit = (letter as char).to_string();
        self.local_candidates.clear();
        self.plugin_rows = None;
        self.chain.reset();
        // The command and mention lists are worth showing before a letter narrows them.
        if matches!(mode, LocalInputMode::Command | LocalInputMode::Mention) {
            return self.update_local_candidates();
        }
        self.add_local_fallback_candidate();
        None
    }
}
