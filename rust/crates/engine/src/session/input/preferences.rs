use super::*;

impl InputSession {
    /// Replaces the `/` mode's command table, refreshing the list on screen when that mode is open.
    pub fn set_command_table(&mut self, table: &[CommandTableEntry]) -> Option<String> {
        self.queries.set_command_table(table);
        // 表变了，生效的插件指令可能跟着变：缓存的行不再可信。
        self.plugin_rows = None;
        (self.local_mode == LocalInputMode::Command)
            .then(|| self.update_local_candidates())
            .flatten()
    }

    /// 换上插件指令，清掉缓存的插件行（授权撤销之后旧行不能再插回来）；`/` 模式打开时刷新屏幕上的列表。
    pub fn set_plugin_commands(&mut self, commands: &[PluginCommand]) -> Option<String> {
        self.queries.set_plugin_commands(commands);
        self.plugin_rows = None;
        (self.local_mode == LocalInputMode::Command)
            .then(|| self.update_local_candidates())
            .flatten()
    }

    /// 替换 K 模式的宿主短语表；K 模式打开时刷新屏幕上的列表。
    pub fn set_quick_phrase_table(&mut self, table: &[QuickPhraseEntry]) -> Option<String> {
        self.queries.set_quick_phrase_table(table);
        (self.local_mode == LocalInputMode::QuickPhrase)
            .then(|| self.update_local_candidates())
            .flatten()
    }

    /// 替换本地名单，刷新打开的 `@` 列表或普通组字中的联系人候选。
    pub fn set_mention_entries(&mut self, entries: &[MentionEntry]) -> Option<String> {
        self.queries.set_mentions(entries);
        if self.local_mode == LocalInputMode::Mention {
            self.update_local_candidates()
        } else {
            if self.local_mode == LocalInputMode::None && self.has_composition() {
                self.update_mixed_candidates();
            }
            None
        }
    }

    pub fn set_mention_places(&mut self, enabled: bool) -> Option<String> {
        self.queries
            .set_mention_places(enabled, self.local_mode)
            .then(|| self.update_local_candidates())
            .flatten()
    }

    /// Discards the composition. A scheme whose dictionary cannot be opened is unavailable: the error is returned and the session stays in its scheme with its composition untouched.
    pub fn switch_scheme(&mut self, scheme: SchemeType) -> Result<()> {
        // Opening the dictionary first leaves nothing changed when it fails; the switch after it then cannot fail. Resetting must come before the switch, because leaving temporary Japanese switches back to the scheme it was entered from.
        self.engine.activate(scheme)?;
        self.reset_composition();
        self.chain.reset();
        self.engine.switch_scheme(scheme)?;
        self.update_mixed_candidates();
        Ok(())
    }

    pub fn set_dedicated_english_mode(&mut self, enabled: bool) {
        if self.dedicated_english == enabled {
            return;
        }
        self.reset_composition();
        self.chain.reset();
        self.dedicated_english = enabled;
    }

    /// False for an unsupported schema.
    pub fn set_helpcode_schema(&mut self, schema: &str) -> bool {
        if !is_supported_helpcode_schema(schema) {
            return false;
        }
        // The reference threw for a custom table that went missing after the name check; the public setter reports that as false, and the old keymap stays in force.
        self.install_helpcode_keymap(schema).is_ok()
    }

    /// 换上宿主给的辅助码表（辅助码表插件），替换当前的表。
    pub fn set_helpcode_table(&mut self, table: SharedKeymap) {
        self.install_helpcode_table(table);
    }

    pub fn set_helpcode_enabled(&mut self, enabled: bool) {
        self.helpcode_entry = None;
        self.set_quanpin_helpcode_enabled(enabled);
        self.set_shuangpin_helpcode_enabled(enabled);
    }

    pub fn set_wubi_mixed_pinyin(&mut self, enabled: bool) {
        self.set_wubi_input_options(WubiInputOptions {
            mixed_pinyin: enabled,
            ..self.engine.wubi_input_options()
        });
    }

    pub fn set_wubi_z_pinyin_lookup(&mut self, enabled: bool) {
        self.set_wubi_input_options(WubiInputOptions {
            z_pinyin_lookup: enabled,
            ..self.engine.wubi_input_options()
        });
    }

    pub(in crate::session) fn quick_phrase_candidates_enabled(&self) -> bool {
        self.quick_phrase_candidates
    }

    pub(in crate::session) fn set_quick_phrase_candidates(&mut self, enabled: bool) {
        if self.quick_phrase_candidates == enabled {
            return;
        }
        self.quick_phrase_candidates = enabled;
        self.update_mixed_candidates();
    }

    pub(in crate::session) fn mixed_emoji_candidates_enabled(&self) -> bool {
        self.expressive_options.emoji_candidates
    }

    pub(in crate::session) fn set_mixed_emoji_candidates(&mut self, enabled: bool) {
        if self.expressive_options.emoji_candidates == enabled {
            return;
        }
        self.expressive_options.emoji_candidates = enabled;
        self.update_mixed_candidates();
    }

    pub fn set_personal_context_enabled(&mut self, enabled: bool) {
        if self.personal_context_enabled == enabled {
            return;
        }
        self.personal_context_enabled = enabled;
        if !enabled {
            self.reset_commit_context();
        }
    }

    pub fn set_cloud_candidates_enabled(&mut self, enabled: bool) {
        if self.cloud_candidates_enabled == enabled {
            return;
        }
        self.cloud_candidates_enabled = enabled;
        self.update_mixed_candidates();
    }

    pub fn set_english_online_candidates_enabled(&mut self, enabled: bool) {
        if self.english_online_candidates_enabled == enabled {
            return;
        }
        self.english_online_candidates_enabled = enabled;
        self.invalidate_online_requests();
    }

    pub fn set_rescoring_context(&mut self, context: &str) {
        self.engine.set_rescoring_context(context);
    }

    pub fn set_sentence_scorer(
        &mut self,
        scorer: Option<std::sync::Arc<dyn crate::ordering::SentenceScorer>>,
    ) {
        self.engine.set_sentence_scorer(scorer);
    }

    pub fn set_sentence_pool(&mut self, paths: usize) {
        self.engine.set_sentence_pool(paths);
    }

    /// 首页行数只决定词库要不要并入补全词；宿主改每页候选数时不必重建会话，跟着改一下即可。
    pub(super) fn sync_quanpin_options(&mut self) {
        self.engine.configure_quanpin(
            self.autocorrect_types,
            self.quanpin_helpcode_enabled,
            self.first_page_rows,
        );
    }

    pub fn set_first_page_rows(&mut self, rows: FirstPageRows) {
        self.first_page_rows = rows.get();
        self.sync_quanpin_options();
    }

    pub(super) fn install_helpcode_keymap(&mut self, schema: &str) -> Result<()> {
        let keymap = Arc::new(load_helpcode_keymap_with_fallback(
            &self.paths.resources,
            schema,
            self.helpcode_fallback_resources.as_deref(),
            self.custom_helpcode_root.as_deref(),
        )?);
        self.install_helpcode_table(keymap);
        Ok(())
    }

    pub(super) fn install_helpcode_table(&mut self, keymap: SharedKeymap) {
        self.helpcode_keymap = Some(keymap.clone());
        self.engine.set_helpcode_keymap(Some(keymap));
        self.update_mixed_candidates();
    }

    pub(super) fn set_autocorrect_types(&mut self, types: u32) {
        // Hosts may re-apply their configuration before every key; an unchanged value must not rebuild the list on that hot path.
        if self.autocorrect_types == types {
            return;
        }
        self.autocorrect_types = types;
        self.sync_quanpin_options();
        self.update_mixed_candidates();
    }

    pub(super) fn set_quanpin_helpcode_enabled(&mut self, enabled: bool) {
        if self.quanpin_helpcode_enabled == enabled {
            return;
        }
        self.quanpin_helpcode_enabled = enabled;
        self.sync_quanpin_options();
        // The engine reads the flag only while querying, so a live composition has to be asked again.
        self.recompute_candidates();
        self.invalidate_online_requests();
    }

    pub(super) fn set_shuangpin_helpcode_enabled(&mut self, enabled: bool) {
        if self.shuangpin_helpcode_enabled == enabled {
            return;
        }
        self.shuangpin_helpcode_enabled = enabled;
        self.engine.set_shuangpin_helpcode_enabled(enabled);
        self.recompute_candidates();
        self.invalidate_online_requests();
    }

    /// 双拼辅助码的触发方式（`SessionOptions::shuangpin_helpcode_modes`）。
    pub(super) fn set_shuangpin_helpcode_modes(&mut self, modes: ShuangpinHelpcodeModes) {
        self.engine.set_shuangpin_helpcode_modes(modes);
        self.recompute_candidates();
        self.online_requests.invalidate();
    }

    pub(super) fn set_local_mode_options(&mut self, options: LocalModeOptions) {
        self.local_mode_options = options;
        // Unit conversion builds its rink context from the definitions in local/units.rs once per process; doing it now, off this thread, keeps that load off the first key that needs it.
        if options.expression {
            crate::local::expression::units::warm_up_in_background();
        }
        if self.local_mode != LocalInputMode::None && !local_mode_enabled(options, self.local_mode)
        {
            self.reset_composition();
        }
    }

    pub(super) fn set_wubi_input_options(&mut self, options: WubiInputOptions) {
        self.engine.set_wubi_input_options(options);
        // The setting decides which dictionary answers the code in hand, so a live composition has to be asked again; otherwise the fallback rows outlive the switch being turned off.
        if self.is_wubi() && !self.dedicated_english && self.local_mode == LocalInputMode::None {
            self.recompute_candidates();
        }
    }
}
