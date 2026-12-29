//! Unit tests for the parent module, in their own file because the module
//! is large enough that mixing them with the implementation obscured both.
//! Same `mod tests` as before, so `use super::*` still names the parent.

use super::runtime::empty_result;
use super::*;
use serde_json::json;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
#[derive(Default)]
struct Fixture {
    scheme: u8,
    dedicated_english: bool,
    /// 引擎的组码网格：九键的数字从 `character` 进来，14 键的字母从 `grid_key` 进来。
    key_grid: Option<KeyGrid>,
    nine_key_spellings: Vec<String>,
    local_mode: String,
    words: Vec<String>,
    codes: Vec<String>,
    text: String,
    snapshot_fails: bool,
    balanced_openings: Vec<u8>,
    cache_resets: usize,
    context_resets: usize,
    /// Candidates this engine holds back until asked, standing in for the Engine's cap on a
    /// single-letter query. Empty means an engine that already returns everything it has.
    withheld: Vec<String>,
    /// Where each candidate came from, parallel to `words`. Empty means an engine answering from
    /// the local dictionary alone, which is what most of these tests are about.
    sources: Vec<u8>,
    /// What is left to compose after a candidate is picked, standing in for an Engine that answered
    /// with a candidate covering only part of the input. `None` is an engine that finishes.
    remaining_after_select: Option<String>,
    /// The seat each candidate is fixed to, parallel to `words`: 1-based, 0 for unfixed. Empty means nothing is fixed.
    positions: Vec<u8>,
    /// 九宫格标的窄裁决点（`ordering::CONTEST_*`），与 `words` 同序；空的是一行都没标。
    contests: Vec<u8>,
    /// 按候选顺序提供词网格证据。
    static_evidence: Vec<Option<msime_engine::ordering::StaticEvidence>>,
    /// What the Engine reports as the reading, which the Japanese scheme sets to the converted kana. Empty means no reading.
    reading: String,
    /// What the Engine reports it takes as characters rather than punctuation.
    spelling_symbols: String,
    /// 引擎快照的 `microsoft_shuangpin`：当前方案是双拼且韵母或零声母编码用 `;` 作第二键。
    microsoft_shuangpin: bool,
    /// 引擎的首屏门槛，宿主每改一次分页就该跟着换一次。
    first_page_rows: usize,
    /// 九宫格组码的上限，代替引擎的 `DIGIT_LIMIT`；0 表示没有上限。到上限且有候选时，`grid_limit_pick_ready` 说可以先选首选。
    grid_limit: usize,
    multilingual_conversion: Option<msime_engine::host::session::MultilingualComposition>,
    /// 边缘选字回归直接给出引擎已确认的字符，不在夹具里复制汉字判断。
    edge_commits: Option<[String; 2]>,
    /// 引擎快照的 `grid_helpcode_constrained`：候选是网格辅助码筛过的。
    grid_helpcode_constrained: bool,
}

#[cfg(unix)]
fn private_tempdir() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    directory
}

impl InputEngine for Fixture {
    fn reset_context(&mut self) {
        self.context_resets += 1;
    }
    fn set_first_page_rows(&mut self, rows: usize) {
        self.first_page_rows = rows;
    }
    fn reset_cache(&mut self) -> Result<(), RuntimeError> {
        self.cache_resets += 1;
        Ok(())
    }
    fn balance_paired_punctuation_after_auto_close(
        &mut self,
        opening: u8,
    ) -> Result<(), RuntimeError> {
        self.balanced_openings.push(opening);
        Ok(())
    }
    /// Model what the engine does: a real change to the mode resets the composition.
    ///
    /// `InputSession::set_dedicated_english_mode` calls `reset_composition()` when the flag
    /// actually flips, which is the source's `SetEnglishInputMode` followed by `ClearState`. The
    /// default here was a no-op, so nothing on this side held the rule and a change in the engine
    /// -- pinned 467 commits ahead of the reference -- would have gone unnoticed.
    fn set_dedicated_english(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        if self.dedicated_english == enabled {
            return Ok(());
        }
        self.dedicated_english = enabled;
        self.text.clear();
        Ok(())
    }
    fn expand_initial_candidates(&mut self) -> Result<bool, RuntimeError> {
        if self.withheld.is_empty() {
            return Ok(false);
        }
        self.words.append(&mut self.withheld);
        Ok(true)
    }
    fn set_nine_key_enabled(&mut self, enabled: bool) -> Result<(), RuntimeError> {
        self.set_key_grid(enabled.then_some(KeyGrid::NineKey))
    }
    fn grid_limit_pick_ready(&self, value: u8, grid_key: bool) -> bool {
        let route = match self.key_grid {
            Some(KeyGrid::NineKey) => !grid_key && (b'2'..=b'9').contains(&value),
            Some(KeyGrid::FourteenKey) => grid_key && value.is_ascii_lowercase(),
            _ => false,
        };
        route && self.grid_limit > 0 && self.text.len() >= self.grid_limit && !self.words.is_empty()
    }
    fn set_key_grid(&mut self, grid: Option<KeyGrid>) -> Result<(), RuntimeError> {
        self.key_grid = grid;
        self.nine_key_spellings.clear();
        Ok(())
    }
    /// 14 键的组码照原样记成字母，拼写条给两个读音，和九键的数字一样。
    fn grid_key(&mut self, letter: u8) -> Result<EngineResult, RuntimeError> {
        if self.key_grid != Some(KeyGrid::FourteenKey) || !letter.is_ascii_lowercase() {
            return Ok(empty_result(false));
        }
        self.text.push(letter as char);
        self.nine_key_spellings = vec!["ni".into(), "bi".into()];
        Ok(empty_result(true))
    }
    fn choose_nine_key_spelling(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        if self.key_grid.is_none() || index >= self.nine_key_spellings.len() {
            return Ok(empty_result(false));
        }
        self.text = self.nine_key_spellings[index].clone();
        self.nine_key_spellings = vec![self.text.clone()];
        Ok(empty_result(true))
    }
    fn punctuation(&mut self, value: u8) -> Result<EngineResult, RuntimeError> {
        if value == b'!' {
            return Err(RuntimeError::Engine("injected punctuation failure".into()));
        }
        if value != b',' {
            return Ok(empty_result(false));
        }
        Ok(EngineResult {
            handled: true,
            has_commit: true,
            commit: "，".into(),
            diagnostic: String::new(),
        })
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        if self.text.is_empty() {
            return Ok(empty_result(false));
        }
        let mut result = self.select(index)?;
        result.commit.push_str("-remaining-segments");
        Ok(result)
    }
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        if self.snapshot_fails {
            return Err(RuntimeError::Engine("injected snapshot failure".into()));
        }
        Ok(EngineSnapshot {
            prediction: false,
            scheme: self.scheme,
            nine_key: self.key_grid == Some(KeyGrid::NineKey),
            key_grid: self.key_grid,
            // 这里只有网格的按键会给出拼写条，硬件字母和 `command` 都不会，所以拼写条非空就是网格在组字。
            grid_composing: self.key_grid.is_some() && !self.nine_key_spellings.is_empty(),
            nine_key_spellings: self.nine_key_spellings.clone(),
            nine_key_reading: String::new(),
            nine_key_single_character: false,
            nine_key_strokes: String::new(),
            grid_helpcode_constrained: self.grid_helpcode_constrained,
            candidate_codes: self.codes.clone(),
            candidate_annotations: self
                .words
                .iter()
                .enumerate()
                .map(|(index, _)| format!("({index})"))
                .collect(),
            candidate_sources: if self.sources.len() == self.words.len() {
                self.sources.clone()
            } else {
                vec![0; self.words.len()]
            },
            candidate_positions: if self.positions.len() == self.words.len() {
                self.positions.clone()
            } else {
                vec![0; self.words.len()]
            },
            candidate_corrected: vec![false; self.words.len()],
            candidate_static_evidence: self.static_evidence.clone(),
            candidate_answers_key: vec![true; self.words.len()],
            candidate_contest: if self.contests.len() == self.words.len() {
                self.contests.clone()
            } else {
                Vec::new()
            },
            candidate_list_open: false,
            microsoft_shuangpin: self.microsoft_shuangpin,
            shuangpin_profile: "xiaohe".into(),
            answered_by_pinyin_fallback: false,
            wubi_unique_four_code: self.scheme == 2
                && self.text.len() == 4
                && self.words.len() == 1,
            local_mode: self.local_mode.clone(),
            spelling_symbols: self.spelling_symbols.clone(),
            dedicated_english: self.dedicated_english,
            preedit: self.text.clone(),
            reading: self.reading.clone(),
            display_reading: self.reading.clone(),
            editing_text: self.text.clone(),
            multilingual_conversion: self.multilingual_conversion.clone(),
            caret_position: self.text.len(),
            helpcode_trigger: None,
            segment_raw_boundaries: vec![],
            candidates: if self.text.is_empty() {
                vec![]
            } else {
                self.words.clone()
            },
            ..EngineSnapshot::default()
        })
    }
    fn character(&mut self, value: u8, _shift: bool) -> Result<EngineResult, RuntimeError> {
        if self.key_grid == Some(KeyGrid::NineKey) && (b'2'..=b'9').contains(&value) {
            self.text.push(value as char);
            self.nine_key_spellings = vec!["ni".into(), "mi".into()];
            return Ok(empty_result(true));
        }
        if value.is_ascii_digit() || value.is_ascii_punctuation() {
            return Ok(empty_result(false));
        }
        self.text.push(value as char);
        Ok(empty_result(true))
    }
    fn command(&mut self, _command: Command) -> Result<EngineResult, RuntimeError> {
        self.text.clear();
        self.nine_key_spellings.clear();
        Ok(empty_result(true))
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        if let Some(remaining) = self.remaining_after_select.take() {
            self.text = remaining;
            self.local_mode = "none".into();
            return Ok(EngineResult {
                handled: true,
                has_commit: true,
                commit: self.words[index].clone(),
                diagnostic: String::new(),
            });
        }
        self.text.clear();
        self.nine_key_spellings.clear();
        self.local_mode = "none".into();
        Ok(EngineResult {
            handled: true,
            has_commit: true,
            commit: self.words[index].clone(),
            diagnostic: String::new(),
        })
    }
    fn select_edge(
        &mut self,
        index: usize,
        edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        let edge_commit = self
            .edge_commits
            .as_ref()
            .map(|values| values[edge as usize].clone());
        let mut result = self.select(index)?;
        if let Some(text) = edge_commit {
            result.commit = text;
            return Ok(result);
        }
        result.commit.push_str(match edge {
            CandidateEdge::FirstHan => "-first",
            CandidateEdge::LastHan => "-last",
        });
        Ok(result)
    }
}

fn wubi_shortcut_runtime(count: usize) -> Runtime<Fixture> {
    let mut runtime = Runtime::new(
        Fixture {
            scheme: 2,
            local_mode: "none".into(),
            words: (0..count).map(|i| format!("合成候选{i}")).collect(),
            ..Fixture::default()
        },
        3,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime.set_wubi_candidate_selection(
        msime_client_core::preferences::WubiCandidateSelectionPreferences {
            enabled: true,
            ..Default::default()
        },
    );
    if count > 0 {
        runtime
            .dispatch(Action::Character {
                value: b'a',
                shift: false,
            })
            .unwrap();
    }
    runtime
}

fn second_third_runtime(count: usize) -> Runtime<Fixture> {
    let mut runtime = Runtime::new(
        Fixture {
            scheme: 0,
            local_mode: "none".into(),
            words: (0..count).map(|i| format!("合成候选{i}")).collect(),
            ..Fixture::default()
        },
        3,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime.set_second_third_candidate(
        msime_client_core::preferences::SecondThirdCandidatePreferences {
            enabled: true,
            ..Default::default()
        },
    );
    if count > 0 {
        runtime
            .dispatch(Action::Character {
                value: b'a',
                shift: false,
            })
            .unwrap();
    }
    runtime
}

fn runtime() -> Runtime<Fixture> {
    Runtime::new(
        Fixture {
            scheme: 0,
            dedicated_english: false,
            key_grid: None,
            nine_key_spellings: Vec::new(),
            local_mode: "none".into(),
            words: (0..12).map(|n| format!("candidate-{n}")).collect(),
            codes: Vec::new(),
            text: String::new(),
            snapshot_fails: false,
            balanced_openings: Vec::new(),
            cache_resets: 0,
            context_resets: 0,
            withheld: Vec::new(),
            sources: Vec::new(),
            remaining_after_select: None,
            positions: Vec::new(),
            contests: Vec::new(),
            static_evidence: Vec::new(),
            reading: String::new(),
            spelling_symbols: String::new(),
            microsoft_shuangpin: false,
            first_page_rows: 0,
            grid_limit: 0,
            multilingual_conversion: None,
            edge_commits: None,
            grid_helpcode_constrained: false,
        },
        5,
    )
    .unwrap()
}

// An engine that models the one thing the phrase rules turn on: a selection takes its reading off
// the front and leaves the rest, and the caret can sit somewhere other than the end.
//
// `Fixture` cannot express either - its `select` replaces the whole reading and its caret is always
// at the end - and a rule about what is left in front of the caret cannot be tested against an
// engine that has no such thing.
struct PhraseEngine {
    reading: String,
    caret: usize,
    /// How much of the reading each selection takes off the front, oldest first. A selection past
    /// the end of this list finishes the composition.
    consumes: Vec<usize>,
    words: Vec<String>,
    /// Published with nothing composed, as the Engine publishes `/` and `@` when their modes are on.
    idle_symbols: String,
    /// 非空时快照报告正在整句改字（`View::conversion`）；`MoveHome` 像真引擎一样先退出改字，把它清空。
    conversion: String,
}

impl PhraseEngine {
    fn new(consumes: Vec<usize>) -> Self {
        Self {
            reading: String::new(),
            caret: 0,
            consumes,
            words: vec!["海滩".into(), "跑步".into()],
            idle_symbols: String::new(),
            conversion: String::new(),
        }
    }
}

impl InputEngine for PhraseEngine {
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        Ok(EngineSnapshot {
            prediction: false,
            scheme: 0,
            nine_key: false,
            nine_key_spellings: Vec::new(),
            nine_key_reading: String::new(),
            nine_key_single_character: false,
            nine_key_strokes: String::new(),
            candidate_codes: Vec::new(),
            candidate_annotations: vec![String::new(); self.words.len()],
            candidate_sources: vec![0; self.words.len()],
            candidate_positions: vec![0; self.words.len()],
            candidate_corrected: vec![false; self.words.len()],
            candidate_answers_key: vec![true; self.words.len()],
            candidate_list_open: false,
            microsoft_shuangpin: false,
            shuangpin_profile: "xiaohe".into(),
            answered_by_pinyin_fallback: false,
            wubi_unique_four_code: false,
            local_mode: "none".into(),
            spelling_symbols: if self.reading.is_empty() {
                self.idle_symbols.clone()
            } else {
                String::new()
            },
            dedicated_english: false,
            preedit: self.reading.clone(),
            reading: String::new(),
            display_reading: String::new(),
            editing_text: self.reading.clone(),
            caret_position: self.caret.min(self.reading.len()),
            helpcode_trigger: None,
            segment_raw_boundaries: Vec::new(),
            conversion: self.conversion.clone(),
            candidates: if self.reading.is_empty() {
                Vec::new()
            } else {
                self.words.clone()
            },
            ..EngineSnapshot::default()
        })
    }
    fn character(&mut self, value: u8, _shift: bool) -> Result<EngineResult, RuntimeError> {
        self.reading.push(value as char);
        self.caret = self.reading.len();
        Ok(empty_result(true))
    }
    fn command(&mut self, command: Command) -> Result<EngineResult, RuntimeError> {
        match command {
            // 与真引擎的字母光标一致：每次移一个字符，到两端就停住（这里没有本地模式的前缀字母）。
            Command::MoveLeft => self.caret = self.caret.saturating_sub(1),
            Command::MoveRight => self.caret = (self.caret + 1).min(self.reading.len()),
            Command::MoveHome => {
                self.conversion.clear();
                self.caret = 0;
            }
            Command::MoveEnd => self.caret = self.reading.len(),
            Command::Backspace => {
                if self.caret > 0 {
                    self.reading.remove(self.caret - 1);
                    self.caret -= 1;
                }
            }
            _ => {
                // Like the real Engine, a key that ends a composition is not wanted when there is no reading to end.
                let composing = !self.reading.is_empty();
                self.reading.clear();
                self.caret = 0;
                return Ok(empty_result(composing));
            }
        }
        Ok(empty_result(true))
    }
    // The whole reading before the caret is one segment, so a segment Backspace takes all of it.
    fn segment_command(&mut self, command: SegmentCommand) -> Result<EngineResult, RuntimeError> {
        if !matches!(command, SegmentCommand::Backspace) || self.caret == 0 {
            return Ok(empty_result(!self.reading.is_empty()));
        }
        self.reading = self.reading.split_off(self.caret);
        self.caret = 0;
        Ok(empty_result(true))
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        let commit = self.words[index].clone();
        if self.consumes.is_empty() {
            self.reading.clear();
        } else {
            let consumed = self.consumes.remove(0).min(self.reading.len());
            self.reading = self.reading.split_off(consumed);
        }
        self.caret = self.reading.len();
        Ok(EngineResult {
            handled: true,
            has_commit: true,
            commit,
            diagnostic: String::new(),
        })
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        // Like the real Engine, there is nothing to finish without a reading.
        if self.reading.is_empty() {
            return Ok(empty_result(false));
        }
        self.select(index)
    }
    // Every mark is one without a Chinese form, such as `/`.
    fn punctuation(&mut self, _value: u8) -> Result<EngineResult, RuntimeError> {
        Ok(empty_result(false))
    }
    fn select_edge(
        &mut self,
        index: usize,
        _edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
}

// The reading is typed rather than seeded: taking focus cancels the composition, so an engine that
// started with one would lose it before the first key of the test.
fn phrase_runtime(reading: &str, consumes: Vec<usize>) -> Runtime<PhraseEngine> {
    let mut runtime = Runtime::new(PhraseEngine::new(consumes), 5).unwrap();
    runtime.set_phrase_preedit(true);
    runtime.focus(true).unwrap();
    for byte in reading.bytes() {
        runtime
            .dispatch(Action::Character {
                value: byte,
                shift: false,
            })
            .unwrap();
    }
    runtime
}

fn type_key(runtime: &mut Runtime<Fixture>) -> Transition {
    runtime
        .dispatch(Action::Character {
            value: b'a',
            shift: false,
        })
        .unwrap()
}

/// A runtime over an engine answering `rows` (text, source) in that order, with one key typed.
fn lattice_runtime(rows: &[(&str, u8)]) -> Runtime<Fixture> {
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: rows.iter().map(|(text, _)| (*text).to_owned()).collect(),
            sources: rows.iter().map(|(_, source)| *source).collect(),
            codes: vec![String::new(); rows.len()],
            ..Fixture::default()
        },
        9,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime
}

fn candidate_texts(runtime: &mut Runtime<Fixture>) -> Vec<String> {
    runtime
        .all_candidates()
        .candidates
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

/// Records every rescoring context the runtime hands over.
struct RecordsContext {
    inner: Fixture,
    contexts: Vec<String>,
}

impl InputEngine for RecordsContext {
    fn set_rescoring_context(&mut self, context: &str) {
        self.contexts.push(context.to_owned());
    }
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        self.inner.snapshot()
    }
    fn character(&mut self, value: u8, shift: bool) -> Result<EngineResult, RuntimeError> {
        self.inner.character(value, shift)
    }
    fn command(&mut self, command: Command) -> Result<EngineResult, RuntimeError> {
        self.inner.command(command)
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.inner.select(index)
    }
    fn select_edge(
        &mut self,
        index: usize,
        edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.inner.select_edge(index, edge)
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.inner.finish(index)
    }
    fn punctuation(&mut self, value: u8) -> Result<EngineResult, RuntimeError> {
        self.inner.punctuation(value)
    }
}

fn recording_engine() -> RecordsContext {
    RecordsContext {
        inner: Fixture {
            local_mode: "none".into(),
            words: vec!["会议".into(), "回忆".into()],
            ..Fixture::default()
        },
        contexts: Vec::new(),
    }
}

// The real Engine, not the fixture. Unicode mode is the one place where a bare
// digit is input rather than a candidate index, and the two layers decide that
// separately: the Engine reports the digit as handled, and the runtime only
// falls through to selection for a digit the Engine refused. A regression in
// either one silently turns "U4e2d" into a candidate pick, and the Windows and
// macOS suites that would notice both need their own host to run.
fn real_engine_options(root: &std::path::Path) -> msime_engine::host::EngineOptions {
    let path = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    msime_engine::host::EngineOptions {
        resources: path("resources"),
        user_data: path("user"),
        cache: path("cache"),
        dictionaries: path("dictionaries"),
        first_page_rows: 6,
        scheme: 0,
        enabled_schemes: msime_engine::SchemeSet::ALL,
        shuangpin_profile: 0,
        shuangpin_custom_profile: None,
        shuangpin_preedit_uses_raw: true,
        shuangpin_preedit_separated: false,
        force_cantonese_shuangpin: false,
        cantonese_output_conversion: None,
        single_character_only: false,
        caret_edit_suffix: false,
        learning: false,
        learn_english_on_enter: true,
        next_word_prediction: false,
        autocorrect_transposition: true,
        autocorrect_neighbor: true,
        fuzzy_pinyin_rules: 0,
        wubi_mixed_pinyin: false,
        wubi_z_wildcard: false,
        wubi_reverse_code: true,
        wubi_phrase_placement: 0,
        wubi_profile: 0,
        helpcode: false,
        strict_quanpin_helpcode: false,
        component_filter_backtick: false,
        show_helpcode: true,
        shuangpin_helpcode_modes: msime_engine::ShuangpinHelpcodeModes::default(),
        grid_helpcode: false,
        precise_nine_key: false,
        helpcode_schema: "ziranma".into(),
        helpcode_trigger_key: None,
        chinese_punctuation: true,
        paired_punctuation: true,
        punctuation_lock: 0,
        corner_quotes: false,
        hollow_brackets: false,
        enumeration_comma_backslash: true,
        enumeration_comma_slash: false,
        preserve_english_punctuation: msime_engine::PreservedEnglish::NONE,
        frequency_mode: "promote".into(),
        frequency_trigger_count: 1,
        frequency_linear_step: 1,
        mixed_candidates: true,
        mixed_english: true,
        english_minimum_prefix: 2,
        english_first_page_count: 1,
        mixed_emoji: false,
        mixed_kaomoji: false,
        mixed_symbols: false,
        mixed_japanese: false,
        multilingual_languages: Vec::new(),
        local_unicode: true,
        local_date_time: true,
        local_date_time_inline: true,
        local_date_time_menu: true,
        local_quick_phrase: true,
        local_emoji: true,
        local_kaomoji: true,
        local_super_jianpin: true,
        local_super_jianpin_slash: true,
        local_temporary_english: true,
        local_temporary_japanese: true,
        local_expression: false,
        local_command: false,
        local_mention: false,
        local_chaizi: false,
        local_symbol: true,
        local_shift_letter_entry: true,
        chaizi_traditional_output: false,
        command_table: Vec::new(),
        plugin_commands: Vec::new(),
        mention_entries: Vec::new(),
        quick_phrase_table: Vec::new(),
        quick_phrase_table_in_candidates: false,
        quick_phrase_candidates: false,
        quick_phrase_frequency: true,
        quick_phrase_first: false,
        helpcode_table: None,
        helpcode_fallback_resources: None,
        custom_helpcode_root: None,
        sentence_association: msime_engine::SentenceAssociationOptions {
            word_lattice: true,
            neural_keyboard: false,
            show_next_on_duplicate: false,
            ..Default::default()
        },
        rescoring_context: String::new(),
        sentence_alternatives: true,
        vietnamese_input_method: 0,
        vietnamese_tone_style: 0,
        korean_layout: 0,
        cantonese_dictionary: String::new(),
        zhuyin_dictionary: String::new(),
        stroke_dictionary: String::new(),
        japanese_dictionary: String::new(),
        wubi_dictionary: String::new(),
    }
}

fn prediction_runtime() -> (tempfile::TempDir, Runtime) {
    let directory = tempfile::tempdir().unwrap();
    let mut options = real_engine_options(directory.path());
    options.next_word_prediction = true;
    let database = std::path::Path::new(&options.dictionaries).join("msime-pinyin.db");
    rusqlite::Connection::open(database)
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_1_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);
         INSERT INTO tbl_1_c VALUES('chi','c','吃',1000);
         CREATE TABLE tbl_2_c(key TEXT,jp TEXT,value TEXT,weight INTEGER);
         INSERT INTO tbl_2_c VALUES('chi''fan','cf','吃饭',100);
         INSERT INTO tbl_2_c VALUES('chi''hao','ch','吃好',90);",
        )
        .unwrap();
    let engine = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(engine, 6).unwrap();
    runtime.focus(true).unwrap();
    for value in b"chi" {
        runtime
            .dispatch(Action::Character {
                value: *value,
                shift: false,
            })
            .unwrap();
    }
    let id = runtime
        .view()
        .candidates
        .iter()
        .find(|row| row.text == "吃")
        .unwrap()
        .id;
    assert_eq!(
        runtime
            .dispatch(Action::Select(id))
            .unwrap()
            .commit
            .as_deref(),
        Some("吃")
    );
    (directory, runtime)
}

fn korean_runtime(directory: &std::path::Path) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = KOREAN_SCHEME;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// Types `keys` and opens the Hanja list of the syllable they leave composing.
fn open_korean_hanja(runtime: &mut Runtime, keys: &str) -> Transition {
    for value in keys.bytes() {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    let opened = runtime
        .dispatch(Action::Command(Command::ConvertHanja))
        .unwrap();
    assert!(opened.handled && opened.commit.is_none(), "{keys}");
    opened
}

fn texts(view: &View) -> Vec<String> {
    view.candidates
        .iter()
        .map(|candidate| candidate.text.clone())
        .collect()
}

/// An Engine whose digits end the composition with a commit and are left to the host, as Korean digits are with the Hanja list closed, while it still shows candidates.
struct DigitCommitsEngine {
    reading: String,
}

impl InputEngine for DigitCommitsEngine {
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        let words: Vec<String> = if self.reading.is_empty() {
            Vec::new()
        } else {
            vec!["甲".into(), "乙".into()]
        };
        let count = words.len();
        Ok(EngineSnapshot {
            prediction: false,
            scheme: KOREAN_SCHEME,
            nine_key: false,
            nine_key_spellings: Vec::new(),
            nine_key_reading: String::new(),
            nine_key_single_character: false,
            nine_key_strokes: String::new(),
            candidate_codes: vec![self.reading.clone(); count],
            candidate_annotations: vec![String::new(); count],
            candidate_sources: vec![0; count],
            candidate_positions: vec![0; count],
            candidate_corrected: vec![false; count],
            candidate_answers_key: vec![true; count],
            candidate_list_open: false,
            microsoft_shuangpin: false,
            shuangpin_profile: "xiaohe".into(),
            answered_by_pinyin_fallback: false,
            wubi_unique_four_code: false,
            local_mode: "none".into(),
            spelling_symbols: String::new(),
            dedicated_english: false,
            preedit: self.reading.clone(),
            reading: self.reading.clone(),
            display_reading: self.reading.clone(),
            editing_text: self.reading.clone(),
            caret_position: self.reading.len(),
            helpcode_trigger: None,
            segment_raw_boundaries: Vec::new(),
            candidates: words,
            ..EngineSnapshot::default()
        })
    }
    fn character(&mut self, value: u8, _shift: bool) -> Result<EngineResult, RuntimeError> {
        if value.is_ascii_digit() {
            return Ok(EngineResult {
                handled: false,
                has_commit: true,
                commit: std::mem::take(&mut self.reading),
                diagnostic: String::new(),
            });
        }
        self.reading.push(value as char);
        Ok(empty_result(true))
    }
    fn command(&mut self, _command: Command) -> Result<EngineResult, RuntimeError> {
        self.reading.clear();
        Ok(empty_result(true))
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.reading.clear();
        Ok(EngineResult {
            handled: true,
            has_commit: true,
            commit: ["甲", "乙"][index].to_owned(),
            diagnostic: String::new(),
        })
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
    fn punctuation(&mut self, _value: u8) -> Result<EngineResult, RuntimeError> {
        Ok(empty_result(false))
    }
    fn select_edge(
        &mut self,
        index: usize,
        _edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
}

fn generated_mode_runtime(directory: &std::path::Path) -> Runtime {
    let mut options = real_engine_options(directory);
    options.local_expression = true;
    options.local_command = true;
    options.local_mention = true;
    options.mention_entries = vec![msime_engine::MentionEntry {
        phone: String::new(),
        text: "张三".into(),
        key: "zhang'san".into(),
    }];
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

fn character(runtime: &mut Runtime, value: u8) -> Transition {
    runtime
        .dispatch(Action::Character {
            value,
            shift: value.is_ascii_uppercase(),
        })
        .unwrap()
}

/// A sentence model whose next-character distribution ignores the context: the final layer norm has zero gain, so every position's hidden state is its bias, and the tied embedding turns that into the same logits each time. Characters listed in `favoured` get a high logit and the rest of `characters` a low one, so the model prefers any candidate spelled with the favoured characters and nothing else about it is left to chance.
fn favouring_model(characters: &[char], favoured: &[char]) -> SentenceModel {
    const CONTEXT: usize = 16;
    let vocabulary: Vec<String> = ["<pad>", "<unk>", "<bos>"]
        .into_iter()
        .map(str::to_owned)
        .chain(characters.iter().map(char::to_string))
        .collect();
    let logits: Vec<f32> = [0.0, -8.0, 0.0]
        .into_iter()
        .chain(
            characters
                .iter()
                .map(|c| if favoured.contains(c) { 8.0 } else { -8.0 }),
        )
        .collect();
    let config = format!(
        r#"{{"vocab":{},"n_layer":0,"n_head":1,"n_embd":1,"context":{CONTEXT},"dropout":0.0}}"#,
        vocabulary.len()
    );
    let tensors: [(&str, usize, Vec<f32>); 4] = [
        ("tok.weight", vocabulary.len(), logits),
        ("pos.weight", CONTEXT, vec![0.0; CONTEXT]),
        ("ln_f.weight", 1, vec![0.0]),
        ("ln_f.bias", 1, vec![1.0]),
    ];
    let mut header = serde_json::Map::new();
    header.insert(
        "__metadata__".into(),
        serde_json::json!({
            "format": "chinese-ime-lm",
            "version": "1",
            "precision": "f32",
            "config": config,
            "vocab": serde_json::to_string(&vocabulary).unwrap(),
        }),
    );
    let mut data = Vec::new();
    for (name, rows, values) in tensors {
        let start = data.len();
        data.extend(values.iter().flat_map(|value| value.to_le_bytes()));
        header.insert(
            name.into(),
            serde_json::json!({"dtype": "F32", "shape": [rows, 1], "data_offsets": [start, data.len()]}),
        );
    }
    // The 1-D tensors are declared with their real shape.
    header["ln_f.weight"]["shape"] = serde_json::json!([1]);
    header["ln_f.bias"]["shape"] = serde_json::json!([1]);
    let header = serde_json::to_vec(&serde_json::Value::Object(header)).unwrap();
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&data);
    SentenceModel::load(&bytes).unwrap()
}

/// The Wubi mixed-pinyin list for `dyn`: the exact code hit 态, a longer code's row 太快 (dynn), and a pinyin fallback row that corrected dyn to dun. `answered_by_pinyin_fallback` stands in for a list with no Wubi rows at all.
struct WubiMixedEngine {
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    reading: String,
    /// 快照报告光标后编辑正在生效（`EngineSnapshot::caret_edit_suffix`）。
    caret_edit_suffix: bool,
}

impl WubiMixedEngine {
    const WORDS: [&'static str; 3] = ["态", "太快", "顿"];
}

impl InputEngine for WubiMixedEngine {
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        let words: Vec<String> = if self.reading.is_empty() {
            Vec::new()
        } else {
            Self::WORDS.iter().map(|word| (*word).to_owned()).collect()
        };
        let count = words.len();
        Ok(EngineSnapshot {
            prediction: false,
            scheme: self.scheme,
            nine_key: false,
            nine_key_spellings: Vec::new(),
            nine_key_reading: String::new(),
            nine_key_single_character: false,
            nine_key_strokes: String::new(),
            candidate_codes: ["dyn", "dynn", "dun"]
                .into_iter()
                .take(count)
                .map(str::to_owned)
                .collect(),
            candidate_annotations: vec![String::new(); count],
            candidate_sources: vec![0; count],
            candidate_positions: vec![0; count],
            candidate_corrected: [false, false, true].into_iter().take(count).collect(),
            candidate_answers_key: vec![true; count],
            candidate_list_open: false,
            microsoft_shuangpin: false,
            shuangpin_profile: "xiaohe".into(),
            answered_by_pinyin_fallback: self.answered_by_pinyin_fallback && count > 0,
            wubi_unique_four_code: false,
            local_mode: "none".into(),
            spelling_symbols: String::new(),
            dedicated_english: false,
            preedit: self.reading.clone(),
            reading: String::new(),
            display_reading: String::new(),
            editing_text: self.reading.clone(),
            caret_position: self.reading.len(),
            helpcode_trigger: None,
            segment_raw_boundaries: Vec::new(),
            candidates: words,
            caret_edit_suffix: self.caret_edit_suffix && count > 0,
            ..EngineSnapshot::default()
        })
    }
    fn character(&mut self, value: u8, _shift: bool) -> Result<EngineResult, RuntimeError> {
        self.reading.push(value as char);
        Ok(empty_result(true))
    }
    fn command(&mut self, _command: Command) -> Result<EngineResult, RuntimeError> {
        let composing = !self.reading.is_empty();
        self.reading.clear();
        Ok(empty_result(composing))
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.reading.clear();
        Ok(EngineResult {
            handled: true,
            has_commit: true,
            commit: Self::WORDS[index].to_owned(),
            diagnostic: String::new(),
        })
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
    fn punctuation(&mut self, _value: u8) -> Result<EngineResult, RuntimeError> {
        Ok(empty_result(false))
    }
    fn select_edge(
        &mut self,
        index: usize,
        _edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
}

fn typed_dyn_with_reranker(scheme: u8, answered_by_pinyin_fallback: bool) -> Vec<String> {
    typed_dyn_favouring(scheme, answered_by_pinyin_fallback, &['太', '快'])
}

fn typed_dyn_favouring(
    scheme: u8,
    answered_by_pinyin_fallback: bool,
    favoured: &[char],
) -> Vec<String> {
    let mut runtime = Runtime::new(
        WubiMixedEngine {
            scheme,
            answered_by_pinyin_fallback,
            reading: String::new(),
            caret_edit_suffix: false,
        },
        5,
    )
    .unwrap();
    let model = favouring_model(&['态', '太', '快', '顿'], favoured);
    runtime.set_reranker(Some(Reranker::new(std::sync::Arc::new(model))));
    runtime.focus(true).unwrap();
    for value in *b"dyn" {
        runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
    }
    runtime
        .view()
        .candidates
        .iter()
        .map(|candidate| candidate.text.clone())
        .collect()
}

fn withholding_runtime(offered: usize, withheld: usize, page_size: u8) -> Runtime<Fixture> {
    Runtime::new(
        Fixture {
            scheme: 0,
            dedicated_english: false,
            key_grid: None,
            nine_key_spellings: Vec::new(),
            local_mode: "none".into(),
            words: (0..offered).map(|n| format!("candidate-{n}")).collect(),
            codes: Vec::new(),
            text: String::new(),
            snapshot_fails: false,
            balanced_openings: Vec::new(),
            cache_resets: 0,
            context_resets: 0,
            withheld: (offered..offered + withheld)
                .map(|n| format!("candidate-{n}"))
                .collect(),
            sources: Vec::new(),
            remaining_after_select: None,
            positions: Vec::new(),
            contests: Vec::new(),
            static_evidence: Vec::new(),
            reading: String::new(),
            spelling_symbols: String::new(),
            microsoft_shuangpin: false,
            first_page_rows: 0,
            grid_limit: 0,
            multilingual_conversion: None,
            edge_commits: None,
            grid_helpcode_constrained: false,
        },
        page_size,
    )
    .unwrap()
}

fn cloud_page_runtime() -> Runtime<Fixture> {
    let count = 12;
    let mut runtime = Runtime::new(
        Fixture {
            local_mode: "none".into(),
            words: (0..count).map(|n| format!("词{n}")).collect(),
            codes: (0..count).map(|n| format!("ci{n}")).collect(),
            sources: vec![0; count],
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    type_key(&mut runtime);
    runtime
}

fn push_cloud_candidate(runtime: &mut Runtime<Fixture>) {
    runtime.engine.words.push("云联想".into());
    runtime.engine.codes.push("yun".into());
    runtime.engine.sources.push(2);
}

/// An engine whose snapshot fails once a candidate has been committed.
struct FailsAfterCommit {
    inner: Fixture,
    committed: bool,
}

impl InputEngine for FailsAfterCommit {
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        if self.committed {
            return Err(RuntimeError::Engine("injected snapshot failure".into()));
        }
        self.inner.snapshot()
    }
    fn character(&mut self, value: u8, shift: bool) -> Result<EngineResult, RuntimeError> {
        self.inner.character(value, shift)
    }
    fn command(&mut self, command: Command) -> Result<EngineResult, RuntimeError> {
        self.inner.command(command)
    }
    fn select(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        self.committed = true;
        self.inner.select(index)
    }
    fn select_edge(
        &mut self,
        index: usize,
        edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.committed = true;
        self.inner.select_edge(index, edge)
    }
    fn finish(&mut self, index: usize) -> Result<EngineResult, RuntimeError> {
        let result = self.inner.finish(index)?;
        self.committed = result.has_commit;
        Ok(result)
    }
    fn punctuation(&mut self, value: u8) -> Result<EngineResult, RuntimeError> {
        self.inner.punctuation(value)
    }
}

fn scheme_runtime(scheme: u8, local_mode: &str) -> Runtime<Fixture> {
    let mut runtime = Runtime::new(
        Fixture {
            scheme,
            local_mode: local_mode.into(),
            words: vec!["甲".into(), "乙".into()],
            ..Fixture::default()
        },
        5,
    )
    .unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// An Engine that spells with punctuation marks it lists in `spelling_symbols`, as Zhuyin's bopomofo keys are, recording every mark it is handed as a character.
struct SpellingMarksEngine {
    scheme: u8,
    symbols: String,
    text: String,
}

impl InputEngine for SpellingMarksEngine {
    fn snapshot(&self) -> Result<EngineSnapshot, RuntimeError> {
        Ok(EngineSnapshot {
            prediction: false,
            scheme: self.scheme,
            nine_key: false,
            nine_key_spellings: Vec::new(),
            nine_key_reading: String::new(),
            nine_key_single_character: false,
            nine_key_strokes: String::new(),
            candidate_codes: Vec::new(),
            candidate_annotations: Vec::new(),
            candidate_sources: Vec::new(),
            candidate_positions: Vec::new(),
            candidate_corrected: Vec::new(),
            candidate_answers_key: Vec::new(),
            candidate_list_open: false,
            microsoft_shuangpin: false,
            shuangpin_profile: "xiaohe".into(),
            answered_by_pinyin_fallback: false,
            wubi_unique_four_code: false,
            local_mode: "none".into(),
            spelling_symbols: self.symbols.clone(),
            dedicated_english: false,
            preedit: self.text.clone(),
            reading: String::new(),
            display_reading: String::new(),
            editing_text: self.text.clone(),
            caret_position: self.text.len(),
            helpcode_trigger: None,
            segment_raw_boundaries: Vec::new(),
            candidates: Vec::new(),
            ..EngineSnapshot::default()
        })
    }
    fn character(&mut self, value: u8, _shift: bool) -> Result<EngineResult, RuntimeError> {
        if !self.symbols.as_bytes().contains(&value) {
            return Ok(empty_result(false));
        }
        self.text.push(char::from(value));
        Ok(empty_result(true))
    }
    fn command(&mut self, _command: Command) -> Result<EngineResult, RuntimeError> {
        self.text.clear();
        Ok(empty_result(true))
    }
    fn select(&mut self, _index: usize) -> Result<EngineResult, RuntimeError> {
        Ok(empty_result(false))
    }
    fn finish(&mut self, _index: usize) -> Result<EngineResult, RuntimeError> {
        Ok(EngineResult {
            handled: !self.text.is_empty(),
            has_commit: !self.text.is_empty(),
            commit: std::mem::take(&mut self.text),
            diagnostic: String::new(),
        })
    }
    fn punctuation(&mut self, _value: u8) -> Result<EngineResult, RuntimeError> {
        Ok(empty_result(false))
    }
    fn select_edge(
        &mut self,
        index: usize,
        _edge: CandidateEdge,
    ) -> Result<EngineResult, RuntimeError> {
        self.select(index)
    }
}

const VIETNAMESE_SCHEME: u8 = 7;

/// A real Engine on the Vietnamese scheme with the given input method (0 Telex, 1 VNI), focused.
fn vietnamese_runtime(directory: &std::path::Path, input_method: u8) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = VIETNAMESE_SCHEME;
    options.vietnamese_input_method = input_method;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// Types `keys` as plain characters, each one composing without a commit.
fn compose_vietnamese(runtime: &mut Runtime, keys: &str) -> Transition {
    let mut last = None;
    for value in keys.bytes() {
        let transition = character(runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{keys}: {}",
            value as char
        );
        last = Some(transition);
    }
    last.unwrap()
}

const TIBETAN_SCHEME: u8 = 8;

/// 藏文方案上已获得焦点的真实 Engine。
fn tibetan_runtime(directory: &std::path::Path) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = TIBETAN_SCHEME;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// 把 `keys` 当作普通字符逐个输入，大写字母不带 Shift（威利转写的大写是拼写），每个键都只组字、不上屏。
fn compose_tibetan(runtime: &mut Runtime, keys: &str) -> Transition {
    let mut last = None;
    for value in keys.bytes() {
        let transition = runtime
            .dispatch(Action::Character {
                value,
                shift: false,
            })
            .unwrap();
        assert!(
            transition.handled && transition.commit.is_none(),
            "{keys}: {}",
            value as char
        );
        last = Some(transition);
    }
    last.unwrap()
}

const CANTONESE_SCHEME: u8 = 5;

/// A `msime-cantonese.db` with a few Jyutping rows, written with the shipped schema.
fn cantonese_dictionary(directory: &std::path::Path) -> String {
    use msime_engine::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let path = directory.join("msime-cantonese.db");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('nei'),('hou'),('ngo'),('ngoi'),('oi'),('i');\
             INSERT INTO entries VALUES ('nei hou','你好',900),('nei hou','妳好',40),('nei','你',5000),('nei','妳',300),('hou','好',4000),('hou','號',500),('ngo','我',6000),('oi','愛',2500),('ngoi','外',1000);",
        )
        .unwrap();
    path.to_str().unwrap().to_owned()
}

/// A real Engine on the Cantonese scheme with the learning switch as given. Since #10758 Cantonese learns like Pinyin while the switch is on (frequency adjustment and words made from pieces), and writes nothing while it is off. Focused.
fn cantonese_runtime(directory: &std::path::Path, learning: bool) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = CANTONESE_SCHEME;
    options.learning = learning;
    options.cantonese_dictionary = cantonese_dictionary(directory);
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// Types `keys` as plain characters, each one composing without a commit.
fn compose_cantonese(runtime: &mut Runtime, keys: &str) -> Transition {
    let mut last = None;
    for value in keys.bytes() {
        let transition = character(runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{keys}: {}",
            value as char
        );
        last = Some(transition);
    }
    last.unwrap()
}

/// Every table of each SQLite file under `root`, with its row count, to show that nothing was written.
fn database_rows(root: &std::path::Path) -> Vec<(String, String, i64)> {
    let mut rows = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().and_then(|extension| extension.to_str()) != Some("db") {
                continue;
            }
            let connection = rusqlite::Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            let tables: Vec<String> = connection
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            for table in tables {
                let count = connection
                    .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                        row.get(0)
                    })
                    .unwrap();
                rows.push((path.display().to_string(), table, count));
            }
        }
    }
    rows.sort();
    rows
}

const ZHUYIN_SCHEME: u8 = 6;

/// A `msime-zhuyin.db` with a few bopomofo rows, written with the shipped schema.
fn zhuyin_dictionary(directory: &std::path::Path) -> String {
    use msime_engine::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let path = directory.join("msime-zhuyin.db");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('ㄋㄧˇ'),('ㄌㄧˇ'),('ㄏㄠˇ'),('ㄊㄞˊ'),('ㄨㄢ'),('ㄇㄚ˙'),('ㄇㄚ'),('ㄝ');\
             INSERT INTO entries VALUES ('ㄋㄧˇ','你',1000),('ㄋㄧˇ','妳',300),('ㄌㄧˇ','李',1200),('ㄏㄠˇ','好',2000),('ㄏㄠˇ','郝',10),('ㄋㄧˇ ㄏㄠˇ','你好',500),('ㄊㄞˊ','台',900),('ㄊㄞˊ','臺',400),('ㄨㄢ','彎',500),('ㄨㄢ','灣',300),('ㄊㄞˊ ㄨㄢ','臺灣',800),('ㄊㄞˊ ㄨㄢ','台灣',600),('ㄇㄚ˙','嗎',800),('ㄇㄚ','媽',700),('ㄝ','欸',50);",
        )
        .unwrap();
    path.to_str().unwrap().to_owned()
}

/// A real Engine on the Zhuyin scheme, focused.
fn zhuyin_runtime(directory: &std::path::Path) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = ZHUYIN_SCHEME;
    options.zhuyin_dictionary = zhuyin_dictionary(directory);
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// Types `keys` as plain characters, each one composing without a commit.
fn compose_zhuyin(runtime: &mut Runtime, keys: &str) -> Transition {
    let mut last = None;
    for value in keys.bytes() {
        let transition = character(runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{keys}: {}",
            value as char
        );
        last = Some(transition);
    }
    last.unwrap()
}

const STROKE_SCHEME: u8 = 9;

/// A `msime-stroke.db` with a few single characters keyed by their stroke letters, written with the shipped schema. `土` has two codes, as characters with variant stroke orders do in the real data. The weights are made up.
fn stroke_dictionary(directory: &std::path::Path) -> String {
    use msime_engine::language_dictionary::{FORMAT_VERSION, METADATA_FORMAT_VERSION, SCHEMA};
    let path = directory.join("msime-stroke.db");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
        .execute(
            "INSERT INTO metadata VALUES (?1, ?2)",
            (METADATA_FORMAT_VERSION, FORMAT_VERSION.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO syllables VALUES ('h'),('s'),('p'),('n'),('z');\
             INSERT INTO entries VALUES ('h','一',9000),('hh','二',5000),('hhh','三',4000),('hs','十',4500),('hsh','土',2000),('hshh','土',10),('hhsh','王',2500),('hpn','大',5500),('pn','人',6000),('szh','口',3500);",
        )
        .unwrap();
    path.to_str().unwrap().to_owned()
}

/// A real Engine on the Stroke scheme with learning on, so a learning path the scheme failed to skip would write. Focused.
fn stroke_runtime(directory: &std::path::Path) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = STROKE_SCHEME;
    options.learning = true;
    options.stroke_dictionary = stroke_dictionary(directory);
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

/// Types `keys` as plain characters, each one composing without a commit.
fn compose_stroke(runtime: &mut Runtime, keys: &str) -> Transition {
    let mut last = None;
    for value in keys.bytes() {
        let transition = character(runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{keys}: {}",
            value as char
        );
        last = Some(transition);
    }
    last.unwrap()
}

// ---- 网址模式 ----

/// 用真实引擎（空词库）建一个指定方案的 runtime。
fn url_runtime(directory: &std::path::Path, scheme: u8) -> Runtime {
    let mut options = real_engine_options(directory);
    options.scheme = scheme;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

fn type_characters(runtime: &mut Runtime, text: &str) {
    for value in text.bytes() {
        let transition = character(runtime, value);
        assert!(
            transition.handled && transition.commit.is_none(),
            "{:?} of {text:?}: {transition:?}",
            value as char
        );
    }
}

/// 读音 ni 有六个本地候选的真 Engine，每页 `page_size` 个候选。
fn ai_answer_runtime(root: &std::path::Path, page_size: u8) -> Runtime {
    let dictionaries = root.join("dictionaries");
    std::fs::create_dir_all(&dictionaries).unwrap();
    rusqlite::Connection::open(dictionaries.join(msime_engine::assets::MAIN_DICTIONARY))
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_n VALUES('ni','n','你',100),('ni','n','拟',90),('ni','n','妮',80),\
             ('ni','n','倪',70),('ni','n','泥',60),('ni','n','尼',50);",
        )
        .unwrap();
    let session = msime_engine::host::Session::new(&real_engine_options(root)).unwrap();
    let mut runtime = Runtime::new(session, page_size).unwrap();
    runtime.focus(true).unwrap();
    runtime
}

fn apply_ai_answer(runtime: &mut Runtime, words: &[&str]) -> bool {
    let mut query = runtime.online_query().unwrap().unwrap();
    query.ai_assistant =
        Some(serde_json::from_value(json!({"enabled": true, "candidate_limit": 3})).unwrap());
    let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    runtime.apply_online_candidates(&query, &words, 1).unwrap()
}

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    all(target_os = "linux", not(target_env = "ohos"))
))]
mod candidate_transform;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    all(target_os = "linux", not(target_env = "ohos"))
))]
#[path = "tests/editing/plugin_commands.rs"]
mod plugin_commands;

#[path = "tests/editing/caret_edit.rs"]
mod caret_edit;
mod facts;
#[path = "tests/editing/super_jianpin_slash.rs"]
mod super_jianpin_slash;

#[allow(unsafe_code)]
pub(crate) mod allocations;
#[path = "tests/providers/online_gloss_retention.rs"]
mod online_gloss_retention;

#[path = "tests/providers/online_slot_allocations.rs"]
mod online_slot_allocations;

#[path = "tests/ranking/parallel_order_allocations.rs"]
mod parallel_order_allocations;

#[path = "tests/ranking/static_evidence.rs"]
mod static_evidence;

#[path = "tests/ranking/rerank_declined.rs"]
mod rerank_declined;

#[path = "tests/ranking/model_contests.rs"]
mod model_contests;

#[path = "tests/ranking/candidate_scorer.rs"]
mod candidate_scorer;

#[path = "tests/ranking/prediction_rerank.rs"]
mod prediction_rerank;

#[path = "tests/ranking/date_time_menu_order.rs"]
mod date_time_menu_order;
#[path = "tests/ranking/deferred_scorer.rs"]
mod deferred_scorer;
#[path = "tests/editing/grid_helpcode.rs"]
mod grid_helpcode;
#[path = "tests/ranking/sentence_pool.rs"]
mod sentence_pool;
#[path = "tests/ranking/sentence_start.rs"]
mod sentence_start;

#[path = "tests/ranking/settled_async.rs"]
mod settled_async;

#[path = "tests/ranking/online_slot_order_equivalence.rs"]
mod online_slot_order_equivalence;

#[path = "tests/providers/translation_reply_allocations.rs"]
mod translation_reply_allocations;

#[path = "tests/editing/multilingual.rs"]
mod multilingual;
#[path = "tests/editing/quick_phrase_cursor.rs"]
mod quick_phrase_cursor;

/// 五笔 14 键的真实引擎：拼音主词库给词频，码表在同一个工作副本里。
fn wubi_grid_runtime(root: &std::path::Path) -> Runtime {
    let dictionaries = root.join("dictionaries");
    std::fs::create_dir_all(&dictionaries).unwrap();
    rusqlite::Connection::open(dictionaries.join(msime_engine::assets::MAIN_DICTIONARY))
        .unwrap()
        .execute_batch(
            "CREATE TABLE tbl_1_n(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_n VALUES('ni','n','你',3000000);\
             CREATE TABLE tbl_1_d(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_d VALUES('duo','d','多',1500000);\
             CREATE TABLE tbl_1_h(key TEXT,jp TEXT,value TEXT,weight INTEGER);\
             INSERT INTO tbl_1_h VALUES('hao','h','好',2000000);\
             CREATE TABLE wubi86(key TEXT,value TEXT,weight INTEGER);\
             INSERT INTO wubi86 VALUES('qq','多',20),('wq','你',10),('wqiy','你',20),('qqiy','铄',20),\
             ('vb','好',10),('xxxx','纟',10);",
        )
        .unwrap();
    let mut options = real_engine_options(root);
    options.scheme = 2;
    let session = msime_engine::host::Session::new(&options).unwrap();
    let mut runtime = Runtime::new(session, 5).unwrap();
    runtime.focus(true).unwrap();
    runtime.set_key_grid(Some(KeyGrid::FourteenKey)).unwrap();
    runtime
}

fn grid_keys(runtime: &mut Runtime, letters: &[u8]) -> Transition {
    let mut last = None;
    for &letter in letters {
        last = Some(runtime.dispatch(Action::GridKey(letter)).unwrap());
    }
    last.expect("至少一个键")
}

#[path = "tests/editing/commands.rs"]
mod commands;
#[path = "tests/editing/corrected_completion.rs"]
mod corrected_completion;
#[path = "tests/editing/grid.rs"]
mod grid;
#[path = "tests/editing/languages.rs"]
mod languages;
mod lifecycle;
mod navigation;
mod paging;
#[path = "tests/editing/phrase_progress.rs"]
mod phrase_progress;
#[path = "tests/ranking/ranking_and_paging.rs"]
mod ranking_and_paging;
#[path = "tests/ranking/reranking.rs"]
mod reranking;
#[path = "tests/providers/services.rs"]
mod services;
#[path = "tests/editing/typing.rs"]
mod typing;
#[path = "tests/providers/voice.rs"]
mod voice;
