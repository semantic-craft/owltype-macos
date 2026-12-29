//! `CandidateQueries` (core-session.md §7.2, §10; schemes-lang.md §4.5): local mode dispatch and the mixed English / emoji / kaomoji insertion into pinyin lists.

use std::borrow::Cow;

use crate::assets;
use crate::dictionary::english::EnglishDictionary;
use crate::local::chaizi::query_chaizi;
use crate::local::command::{
    command_title, plugin_command_source, query_command, translation_source, usable_command_table,
    usable_plugin_commands,
};
use crate::local::date_time::{query_date_time, LocalDateTime};
use crate::local::emoji::{query_emoji, query_kaomoji, MODE_RESULT_LIMIT};
use crate::local::expression::query_expression;
use crate::local::jianpin::{query_jianpin, result_limit};
use crate::local::mention::query_mentions;
use crate::local::quick_phrase::{merge_quick_phrases, query_quick_phrases};
use crate::local::unicode::query_unicode;
use crate::local::LocalQueryResult;
use crate::paths::RuntimePaths;
use crate::shuangpin::ShuangpinProfile;
use crate::types::{
    CandidateSource, CommandTableEntry, LocalInputMode, MentionEntry, PluginCommand,
    QuickPhraseEntry, SchemeType, WordItem,
};

pub const MIXED_ENGLISH_LIMIT: usize = 5;
pub const MODE_ENGLISH_LIMIT: usize = 1_000;

/// 混入 emoji 和颜文字所需的最短输入：它们按拼音查，一个字母能匹配的太多。九宫格按数字个数算，同样是 2。
pub(crate) const MIXED_EXPRESSIVE_MINIMUM_INPUT: usize = 2;

mod contacts;
mod mixed;
mod placement;
mod quick_phrase;

pub(crate) use mixed::spells_whole_syllables;
pub use placement::MixedJapaneseRow;
pub(crate) use placement::{insert_expressive_rows, keep_expressive_rows_off_the_lead};
#[cfg(test)]
use placement::{
    insert_mixed_rows, insert_mixed_rows_with_japanese, retain_masked_rows, unique_mask,
    MIXED_DEDUP_CAPACITY,
};
pub(crate) use quick_phrase::counts_toward_quick_phrase_slot;

pub(crate) fn lowercase_prefix(raw: &str) -> Cow<'_, str> {
    if raw.bytes().all(|byte| byte.is_ascii_lowercase()) {
        Cow::Borrowed(raw)
    } else {
        Cow::Owned(raw.to_ascii_lowercase())
    }
}

pub struct CandidateQueries {
    paths: RuntimePaths,
    profile: &'static ShuangpinProfile,
    english: Option<EnglishDictionary>,
    /// The host's command table, usable rows only.
    command_table: Vec<CommandTableEntry>,
    /// 宿主交来的插件指令，原样保留：指令表一换就要按新表重新过滤。
    requested_plugin_commands: Vec<PluginCommand>,
    /// 生效的插件指令，经过 `usable_plugin_commands`。
    plugin_commands: Vec<PluginCommand>,
    /// 宿主的短语表（插件），只保留能用的行，按编码排序。
    quick_phrase_table: Vec<QuickPhraseEntry>,
    pub(crate) quick_phrase_table_in_candidates: bool,
    /// The host's mention list, usable entries only.
    mentions: Vec<MentionEntry>,
    /// Whether `@` mode offers the embedded places after the list.
    mention_places: bool,
    /// 宿主开着繁体输出：拆字行按转换后的字形去重。
    chaizi_traditional_output: bool,
}

impl CandidateQueries {
    pub fn new(paths: &RuntimePaths, profile: &'static ShuangpinProfile) -> Self {
        Self {
            paths: paths.clone(),
            profile,
            english: None,
            command_table: Vec::new(),
            requested_plugin_commands: Vec::new(),
            plugin_commands: Vec::new(),
            quick_phrase_table: Vec::new(),
            quick_phrase_table_in_candidates: true,
            mentions: Vec::new(),
            mention_places: false,
            chaizi_traditional_output: false,
        }
    }

    fn exact_phrases(&self, code: &str) -> &[QuickPhraseEntry] {
        let table = &self.quick_phrase_table;
        let start = table.partition_point(|entry| entry.key.as_str() < code);
        let end = table.partition_point(|entry| entry.key.as_str() <= code);
        &table[start..end]
    }

    /// Keeps the rows `/` mode can use and drops the rest.
    pub fn set_command_table(&mut self, table: &[CommandTableEntry]) {
        self.command_table = usable_command_table(table);
        // 用户的指令表永远赢：表变了，插件指令按新表重新过滤。
        self.refresh_plugin_commands();
    }

    fn refresh_plugin_commands(&mut self) {
        self.plugin_commands =
            usable_plugin_commands(&self.command_table, &self.requested_plugin_commands);
    }

    /// 换上宿主算好的插件指令，只留下引擎能用的（见 `usable_plugin_commands`）。
    pub fn set_plugin_commands(&mut self, commands: &[PluginCommand]) {
        self.requested_plugin_commands = commands.to_vec();
        self.refresh_plugin_commands();
    }

    /// 生效的插件指令里 `trigger` 的标题；`trigger` 不属于任何生效的插件指令时为 `None`。宿主交来的表里触发词重复、或者标题不合规时，标题以过滤之后留下的那一条为准。
    pub fn plugin_command_title(&self, trigger: &str) -> Option<&str> {
        self.plugin_commands
            .iter()
            .find(|command| command.trigger == trigger)
            .map(|command| command.title.as_str())
    }

    /// `/` 之后的输入属于哪条生效的插件指令：（触发词，参数）。
    pub fn plugin_command_source<'a>(&self, code: &'a str) -> Option<(&str, &'a str)> {
        plugin_command_source(code, &self.plugin_commands)
    }

    /// `code`（`/` 之后的输入）已经完整打出了一条生效的 `extended` 插件指令的触发词。
    pub fn extended_plugin_trigger_typed(&self, code: &str) -> bool {
        crate::local::command::extended_trigger_typed(code, &self.plugin_commands)
    }

    /// 宿主是否把候选转成繁体输出；开着时拆字行按繁体字形去重，否则简繁两种字形都列出。
    pub fn set_chaizi_traditional_output(&mut self, enabled: bool) {
        self.chaizi_traditional_output = enabled;
    }

    /// The translate command's trigger and English for the letters after `/`, against the live command table.
    pub fn translation_source(&self, code: &str) -> Option<(&'static str, String)> {
        translation_source(code, &self.command_table)
    }

    /// The title of a `/` mode row, by the trigger its `pinyin` holds. 插件指令的标题不在这里查：它由 runtime 画在插件注释格里，不进引擎的注释。
    pub fn command_title(&self, trigger: &str) -> Option<&str> {
        command_title(trigger, &self.command_table)
    }

    /// The English dictionary, opened on first use from the generation copy with the resource translations sidecar and the learned-gloss store (candidate_queries.cpp:197-207). The store is a user file because the generation copy is replaced on every new generation and would lose what is written into it; it is `translation-glosses.db` rather than the contract's `gloss_cache.db` because that is the file the host writes and users have (data-formats.md §1.4, §11).
    pub fn english_dictionary(&mut self) -> &EnglishDictionary {
        let paths = &self.paths;
        self.english.get_or_insert_with(|| {
            EnglishDictionary::open(
                &paths.dictionary(assets::ENGLISH_DICTIONARY),
                Some(&paths.resource(assets::TRANSLATIONS)),
                Some(&paths.user(assets::LEARNED_GLOSSES)),
            )
        })
    }

    /// The rows of a local mode for its preedit (prefix letter included); `engine_candidates` are the Japanese provider rows for temporary Japanese.
    pub fn local(
        &mut self,
        mode: LocalInputMode,
        preedit: &str,
        scheme: SchemeType,
        now: &LocalDateTime,
        engine_candidates: &[WordItem],
    ) -> LocalQueryResult {
        // Every local preedit starts with its ASCII prefix letter (candidate_queries.cpp:15-99 strips it with `substr(1)`).
        let code = preedit.get(1..).unwrap_or_default();
        let shuangpin = self.profile;
        let rows = |candidates| LocalQueryResult {
            candidates,
            diagnostic: None,
        };
        match mode {
            LocalInputMode::None => LocalQueryResult::default(),
            LocalInputMode::Unicode => rows(query_unicode(code)),
            LocalInputMode::DateTime => rows(query_date_time(code, now)),
            LocalInputMode::QuickPhrase => {
                // Owl invocation resolvers require a complete trigger; preserve native DB prefix
                // browsing and the upstream host-table behavior when this adapter switch is on.
                let table = if self.quick_phrase_table_in_candidates {
                    &self.quick_phrase_table[..]
                } else {
                    self.exact_phrases(code)
                };
                merge_quick_phrases(
                    code,
                    query_quick_phrases(code, &self.paths.dictionary(assets::MAIN_DICTIONARY)),
                    table,
                )
            }
            LocalInputMode::Emoji => query_emoji(
                code,
                scheme,
                &self.paths.resource(assets::OTHER_DICTIONARY),
                MODE_RESULT_LIMIT,
                shuangpin,
            ),
            LocalInputMode::Kaomoji => query_kaomoji(
                code,
                scheme,
                &self.paths.resource(assets::OTHER_DICTIONARY),
                MODE_RESULT_LIMIT,
                shuangpin,
            ),
            LocalInputMode::SuperJianpin => query_jianpin(
                code,
                scheme,
                &self.paths.dictionary(assets::MAIN_DICTIONARY),
                result_limit(code),
                shuangpin,
            ),
            LocalInputMode::TemporaryEnglish => rows(self.temporary_english(code)),
            LocalInputMode::TemporaryJapanese => rows(engine_candidates.to_vec()),
            LocalInputMode::Expression => rows(query_expression(code)),
            // 输入属于某条插件指令时，引擎不列任何行：插件的行由宿主问过插件之后写进会话的缓存，在那之前由兜底行顶着。
            LocalInputMode::Command if self.plugin_command_source(code).is_some() => {
                LocalQueryResult::default()
            }
            LocalInputMode::Command => rows(query_command(code, now, &self.command_table)),
            LocalInputMode::Mention => {
                rows(query_mentions(code, &self.mentions, self.mention_places))
            }
            // 网址模式不查任何候选，只留显示整段预编辑的兜底行。
            LocalInputMode::Url => LocalQueryResult::default(),
            LocalInputMode::Chaizi => rows(query_chaizi(
                code,
                scheme,
                shuangpin,
                self.chaizi_traditional_output,
            )),
            // 符号模式查两张编进引擎的表（分组码与符号名），不发诊断：表总在，输入只是没命中。
            LocalInputMode::Symbol => rows(crate::local::symbol_groups::query_symbol_mode(
                code,
                crate::local::symbol_groups::SYMBOL_MODE_LIMIT,
            )),
        }
    }

    /// The typed text as a Generated row, then the completions of its lowercase form other than the typed word itself (candidate_queries.cpp:62-90).
    fn temporary_english(&mut self, raw: &str) -> Vec<WordItem> {
        if raw.is_empty() {
            return Vec::new();
        }
        let completions = self
            .english_dictionary()
            .query_prefix(&lowercase_prefix(raw), MODE_ENGLISH_LIMIT);
        let mut candidates = Vec::with_capacity(completions.len().saturating_add(1));
        candidates.push(WordItem::new("", raw, 0, CandidateSource::Generated, ""));
        candidates.extend(
            completions
                .into_iter()
                .filter(|candidate| !candidate.word.eq_ignore_ascii_case(raw)),
        );
        candidates
    }
}

#[cfg(test)]
mod tests;
