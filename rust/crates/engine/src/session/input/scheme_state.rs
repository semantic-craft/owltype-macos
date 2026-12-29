//! Scheme and clock facts shared by dispatch, editing and learning.

use super::*;

impl InputSession {
    pub(in crate::session) fn steady_now(&self) -> Instant {
        (self.clock.steady)()
    }

    pub(in crate::session) fn local_now(&self) -> LocalDateTime {
        (self.clock.local)()
    }

    pub(in crate::session) fn shuangpin_profile(&self) -> &'static ShuangpinProfile {
        self.profile
    }

    pub(in crate::session) fn journal_path(&self) -> &Path {
        &self.journal_path
    }

    /// 回车能不能学英文词。不要求 `msime-english.db` 的方案集合（[`crate::SchemeSet::requires_english_dictionary`]）在资源目录没带它时准备出的代次里没有它：这时英文行查不到，回车也不学词，免得学词时的建表把一个空库建进代次里（下一个代次不会有它，学到的词只剩日志里那一行）。要求它的集合照旧：准备代次保证它在，没经过准备的目录里缺了它就由学词时建出来。
    pub(in crate::session) fn can_learn_english_words(&self) -> bool {
        self.engine.enabled_schemes().requires_english_dictionary()
            || self.paths.dictionary(assets::ENGLISH_DICTIONARY).is_file()
    }

    pub(in crate::session) fn is_shuangpin(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Shuangpin
    }

    pub(in crate::session) fn is_japanese(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::JapaneseRomaji
    }

    pub(in crate::session) fn is_korean(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Korean
    }

    /// The Korean scheme's own rules are in force: dedicated English and the local modes keep theirs inside it.
    pub(in crate::session) fn korean_rules_apply(&self) -> bool {
        self.is_korean() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    pub(in crate::session) fn is_vietnamese(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Vietnamese
    }

    /// The Vietnamese scheme's own rules are in force: dedicated English and the local modes keep theirs inside it.
    pub(in crate::session) fn vietnamese_rules_apply(&self) -> bool {
        self.is_vietnamese() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    pub(in crate::session) fn is_tibetan(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Tibetan
    }

    /// 藏文方案自己的规则生效：专用英文和本地模式在其中仍按各自的规则。
    pub(in crate::session) fn tibetan_rules_apply(&self) -> bool {
        self.is_tibetan() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    pub(in crate::session) fn is_cantonese(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Cantonese
    }

    /// The Cantonese scheme's own rules are in force: dedicated English keeps its own inside it.
    pub(in crate::session) fn cantonese_rules_apply(&self) -> bool {
        self.is_cantonese() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    pub(in crate::session) fn is_stroke(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Stroke
    }

    /// 笔画方案自己的规则生效：专用英文模式和本地模式内按它们自己的规则。
    pub(in crate::session) fn stroke_rules_apply(&self) -> bool {
        self.is_stroke() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    pub(in crate::session) fn is_zhuyin(&self) -> bool {
        self.engine.current_scheme_type() == SchemeType::Zhuyin
    }

    /// The Zhuyin scheme's own rules are in force: dedicated English and the local modes keep theirs inside it.
    pub(in crate::session) fn zhuyin_rules_apply(&self) -> bool {
        self.is_zhuyin() && self.local_mode == LocalInputMode::None && !self.dedicated_english
    }

    /// The scheme's openable candidate list is showing: the composing syllable's Hanja in Korean, the list the user opened over the conversion in Zhuyin.
    pub(in crate::session) fn candidate_list_open(&self) -> bool {
        self.engine
            .current_scheme_type()
            .has_openable_candidate_list()
            && ((self.korean_rules_apply() && self.engine.korean_hanja_open())
                || (self.zhuyin_rules_apply() && self.engine.zhuyin_list_open()))
    }
}
