//! Apply live host preferences and update engine tables.

use super::{
    CharacterWidth, CommandTableEntry, InputEngine, MentionEntry, PluginCommand, PunctuationMarks,
    QuickPhraseEntry, Runtime, RuntimeError, Session, SharedKeymap,
};

impl Runtime<Session> {
    pub fn set_quick_phrase_candidates(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        if self.engine.quick_phrase_candidates_enabled() == enabled {
            return Ok(());
        }
        self.advance()?;
        self.engine.set_quick_phrase_candidates(enabled);
        self.refresh()
    }

    pub fn set_mixed_emoji_candidates(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        if self.engine.mixed_emoji_candidates_enabled() == enabled {
            return Ok(());
        }
        self.advance()?;
        InputEngine::set_mixed_emoji_candidates(&mut self.engine, enabled)?;
        self.refresh()
    }

    pub fn set_wubi_z_pinyin_lookup(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.engine.set_wubi_z_pinyin_lookup(enabled);
        self.refresh()
    }

    /// 打开或关闭云候选固定席位；宿主偏好变化时立即刷新当前组字。
    pub fn set_cloud_candidates_enabled(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        if self.engine.cloud_candidates_enabled() == enabled {
            return Ok(());
        }
        // 开关会插入或移除云占位行，必须在修改引擎前使旧候选身份失效。
        self.advance()?;
        self.engine.set_cloud_candidates_enabled(enabled);
        self.refresh()
    }

    /// 英文在线授权的改变立即失效旧查询，并刷新已经显示的英文列表。
    pub fn set_english_online_candidates_enabled(
        &mut self,
        enabled: bool,
    ) -> Result<(), RuntimeError> {
        if self.engine.english_online_candidates_enabled() == enabled {
            return Ok(());
        }
        self.advance()?;
        self.engine.set_english_online_candidates_enabled(enabled);
        self.refresh()
    }

    /// A live host mode changes neither composition nor candidate identity.
    pub fn set_chinese_punctuation_enabled(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.engine
            .set_chinese_punctuation_enabled(enabled)
            .map_err(|error| RuntimeError::Engine(error.to_string()))?;
        self.refresh_idle_spelling_symbols()
    }
}

impl<E: InputEngine> Runtime<E> {
    pub fn apply_candidate_preference(&mut self, preference: super::CandidatePreference) {
        use super::CandidatePreference::*;
        match preference {
            Vertical(value) => self.set_vertical_candidates(value),
            WubiAutoCommitUnique(value) => self.set_wubi_auto_commit_unique(value),
            WubiFifthCodeTopCommit(value) => self.set_wubi_fifth_code_top_commit(value),
        }
    }

    pub fn set_paired_punctuation_enabled(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.engine.set_paired_punctuation_enabled(enabled)
    }

    pub fn balance_paired_punctuation_after_auto_close(
        &mut self,
        opening: u8,
    ) -> Result<(), RuntimeError> {
        if opening != b'<' {
            return Err(RuntimeError::InvalidPunctuation);
        }
        self.engine
            .balance_paired_punctuation_after_auto_close(opening)
    }

    pub fn set_punctuation_lock(&mut self, lock: u8) -> Result<(), RuntimeError> {
        self.engine.set_punctuation_lock(lock)?;
        self.refresh_idle_spelling_symbols()
    }

    /// With nothing composed, whether `/` and `@` open their modes follows the punctuation mode and lock, so the cached `spelling_symbols` that `punctuation` and the host read is taken again. A composition keeps its view: its symbols do not depend on either.
    fn refresh_idle_spelling_symbols(&mut self) -> Result<(), RuntimeError> {
        if self.cached.editing_text.is_empty() {
            self.refresh()?;
        }
        Ok(())
    }

    pub fn set_dedicated_english(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_dedicated_english(enabled)?;
        // 引擎在模式翻转时取消读音，runtime 暂存的词段和撤回记录也属于同一段组字。先清理再刷新，刷新失败也不能留下旧词段；重复设置同一模式则保留。
        if self.cached.dedicated_english != enabled {
            self.phrase_selections.clear();
            if !self.phrase_prefix.is_empty() {
                self.phrase_prefix.clear();
                self.bump_composition_epoch();
            }
        }
        self.refresh()
    }

    /// 更新即时隐私门禁，并使之前显示的联想候选身份过期。
    pub fn set_prediction_allowed(&mut self, allowed: bool) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_prediction_allowed(allowed);
        self.refresh()
    }

    /// 整个候选列表只回一个词的完整五笔码，是否在第四键提交。
    ///
    /// 这是宿主状态而不是 Engine 状态：它决定本 runtime 要不要执行提交，所以组字中途改也安全，不需要重建 Engine。下一键生效，因此已经打进组字的四码不会因为把开关关掉而自己上屏。
    pub fn set_wubi_auto_commit_unique(&mut self, enabled: bool) {
        self.wubi_auto_commit_unique = enabled;
    }

    /// 完整四码后再敲字母时是否顶字上屏。
    ///
    /// 宿主状态而不是 Engine 状态：它决定本 runtime 要不要先 `select(0)` 再把这个字母送进新组合，所以组字中途改也安全，下一键生效。
    pub fn set_wubi_fifth_code_top_commit(&mut self, enabled: bool) {
        self.wubi_fifth_code_top_commit = enabled;
    }

    pub fn wubi_fifth_code_top_commit(&self) -> bool {
        self.wubi_fifth_code_top_commit
    }

    /// 只影响下一次退格，不清空已选词段或历史，也不重建 Engine。
    pub fn set_backspace_reverts_selection(&mut self, enabled: bool) {
        self.backspace_reverts_selection = enabled;
    }

    /// 造词时第一次 Esc 只丢掉还没选的拼写、保留已经选好的词，再按一次才整体取消。只影响下一次 Esc，不清空已选词段或历史，也不重建 Engine。
    pub fn set_escape_keeps_selected_word(&mut self, enabled: bool) {
        self.escape_keeps_selected_word = enabled;
    }

    /// 左右键的候选回退（`navigation.left_right`）：只影响左右键这一次怎么解释，不动组字状态，也不重建 Engine。
    pub fn set_left_right_navigation(&mut self, enabled: bool) {
        self.left_right_navigation = enabled;
    }

    /// 首页英文候选上限（`mixed_input.first_page_count`）：1–3，越界按 1 处理；和 `set_left_right_navigation` 一样是宿主状态，下一次座位整理就生效。
    pub fn set_english_first_page_count(&mut self, count: u8) {
        self.english_first_page_count = usize::from(count.clamp(1, 3));
    }

    /// 候选窗是否竖排：和 `set_left_right_navigation` 一样只影响左右键这一次怎么解释。
    pub fn set_vertical_candidates(&mut self, vertical: bool) {
        self.vertical_candidates = vertical;
    }

    /// 选词字符是宿主编排状态，切换配置无需等待 Engine 重建。
    pub fn set_wubi_candidate_selection(
        &mut self,
        settings: msime_client_core::preferences::WubiCandidateSelectionPreferences,
    ) {
        self.wubi_candidate_selection = settings;
    }

    pub fn wubi_candidate_selection(
        &self,
    ) -> &msime_client_core::preferences::WubiCandidateSelectionPreferences {
        &self.wubi_candidate_selection
    }

    /// 「二三候选」键同样是宿主编排状态，切换配置无需等待 Engine 重建。
    pub fn set_second_third_candidate(
        &mut self,
        settings: msime_client_core::preferences::SecondThirdCandidatePreferences,
    ) {
        self.second_third_candidate = settings;
    }

    pub fn second_third_candidate(
        &self,
    ) -> &msime_client_core::preferences::SecondThirdCandidatePreferences {
        &self.second_third_candidate
    }

    pub fn wubi_auto_commit_unique(&self) -> bool {
        self.wubi_auto_commit_unique
    }

    /// Hand the Engine a new `/` command table. An open command list is rebuilt from it, so the view is refreshed.
    pub fn set_command_table(&mut self, table: &[CommandTableEntry]) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_command_table(table)?;
        self.refresh()
    }

    /// 把宿主给的辅助码表交给引擎（`None` 回到方案自己的表），并刷新视图里的候选和辅助码注释。
    pub fn set_helpcode_table(&mut self, table: Option<SharedKeymap>) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_helpcode_table(table)?;
        self.refresh()
    }

    /// 把新的 K 模式宿主短语表交给引擎；打开的 K 模式列表据此重建，所以视图要刷新。
    pub fn set_quick_phrase_table(
        &mut self,
        table: &[QuickPhraseEntry],
    ) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_quick_phrase_table(table)?;
        self.refresh()
    }

    /// 把宿主算好的插件指令交给引擎；打开的 `/` 列表据此重建，所以视图要刷新。引擎缓存的插件行随之清掉。标题也由引擎保管，插件注释格画标题时向引擎要。
    pub fn set_plugin_commands(&mut self, commands: &[PluginCommand]) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_plugin_commands(commands)?;
        self.refresh()
    }

    /// Hand the Engine a new `@` name list, refreshing the view as `set_command_table` does.
    pub fn set_mention_entries(&mut self, entries: &[MentionEntry]) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_mention_entries(entries)?;
        self.refresh()
    }

    /// Turn the places of `@` mode on or off, refreshing the view as `set_mention_entries` does. The engine starts with them off, so a new or replaced engine needs this again.
    pub fn set_mention_places(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.advance()?;
        self.engine.set_mention_places(enabled)?;
        self.refresh()
    }

    pub fn set_character_width(&mut self, width: CharacterWidth) {
        self.character_width = width;
    }

    /// 记下引擎当前用的标点样式，只用于在 View 里报告；出字由引擎按自己的选项决定。宿主在建会话和每次重建引擎后设它。
    pub fn set_punctuation_marks(&mut self, marks: PunctuationMarks) {
        self.punctuation_marks = marks;
    }
}
