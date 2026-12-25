//! The shared template model, validation and indexes. All UI and Agent consumers cross
//! this module; Unicode NFC collation and matching live in `foundation_text`.
use super::parser;
use std::sync::LazyLock;
pub use crate::foundation_text::nfc;
use crate::foundation_text::{
    case_contains, is_whitespace_and_newline, localized_contains, title_ranks, trim,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub fn valid_id(value: &str) -> bool {
    static ENTRY_ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-fA-F0-9]{8}(-[a-fA-F0-9]{4}){3}-[a-fA-F0-9]{12}$").unwrap());
    ENTRY_ID.is_match(value)
}
pub fn decode_id<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<String, D::Error> {
    let value = String::deserialize(decoder)?;
    if !valid_id(&value) {
        return Err(serde::de::Error::custom("invalid UUID"));
    }
    Ok(value.to_uppercase())
}
pub fn decode_optional_id<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(decoder)?;
    if value.as_ref().is_some_and(|v| !valid_id(v)) {
        return Err(serde::de::Error::custom("invalid UUID"));
    }
    Ok(value.map(|v| v.to_uppercase()))
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub key: String,
    pub name: String,
    pub is_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    pub options: Vec<String>,
}
impl Parameter {
    pub fn parser(&self) -> parser::Parameter {
        parser::Parameter {
            key: self.key.clone(),
            name: self.name.clone(),
            is_required: self.is_required,
            default_value: self.default_value.clone(),
            options: self.options.clone(),
            legacy: false,
            ranges: vec![],
        }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSource {
    pub version: u32,
    pub original_name: String,
    pub original_body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_keyword: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BodyType {
    PlainText,
    Template,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Syntax {
    Standard,
    LegacyDoubleBraces,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    General,
    Prompt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Invocation {
    SearchOnly,
    Candidate,
    Automatic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Expansion {
    Immediate,
    DelimiterKeep,
    DelimiterDrop,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Review {
    Pending,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(deserialize_with = "decode_id")]
    pub id: String,
    pub title: String,
    pub body: String,
    pub body_type: BodyType,
    pub syntax: Syntax,
    pub candidate_aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    pub tags: Vec<String>,
    pub is_pinned: bool,
    pub category: Category,
    pub parameters: Vec<Parameter>,
    pub invocation_mode: Invocation,
    pub expansion_mode: Expansion,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_source: Option<ImportSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_state: Option<Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exposed_to_agents: Option<bool>,
}

pub(super) const UNSUPPORTED: &str = "未支持的字段将原样插入。";
pub(super) const PENDING_UNSUPPORTED: &str = "含尚未支持的字段，保留待处理，不能执行。";

impl Entry {
    pub fn new(id: String, title: String, body: String) -> Self {
        Self {
            id,
            title,
            body,
            body_type: BodyType::PlainText,
            syntax: Syntax::Standard,
            candidate_aliases: vec![],
            trigger: None,
            tags: vec![],
            is_pinned: false,
            category: Category::General,
            parameters: vec![],
            invocation_mode: Invocation::SearchOnly,
            expansion_mode: Expansion::DelimiterDrop,
            import_source: None,
            review_state: None,
            exposed_to_agents: None,
        }
    }
    pub fn duplicated(self, new_id: String) -> Self {
        let mut copy = Self::new(new_id, self.title + " 副本", self.body);
        copy.body_type = self.body_type;
        copy.syntax = self.syntax;
        copy.tags = self.tags;
        copy.is_pinned = self.is_pinned;
        copy.category = self.category;
        copy.parameters = self.parameters;
        copy.review_state = self.review_state;
        copy
    }
    pub fn parsed(&self, review: bool) -> parser::Parsed {
        parser::parse(
            &self.body,
            self.body_type == BodyType::PlainText,
            self.syntax == Syntax::LegacyDoubleBraces,
            review && self.review_state.is_some(),
            self.parameters.iter().map(Parameter::parser).collect(),
        )
    }
    pub(super) fn import_compatibility(&self) -> Vec<parser::Diagnostic> {
        if self.body_type != BodyType::Template {
            return vec![];
        }
        let parsed = self.parsed(false);
        let mut issues = parsed.diagnostics;
        for d in &mut issues {
            if d.message == UNSUPPORTED {
                d.message = PENDING_UNSUPPORTED.into()
            }
        }
        for p in parsed.parameters.into_iter().filter(|p| p.legacy) {
            issues.push(parser::Diagnostic {
                severity: "error".into(),
                range: p.ranges.first().cloned().unwrap_or_default(),
                message: "双花括号与 Owltype 旧参数语法有歧义；请修正，或明确转为普通文本。".into(),
            })
        }
        issues
    }

    pub fn execution_issue(&self) -> Option<String> {
        self.parsed(true)
            .diagnostics
            .into_iter()
            .find(|d| d.severity == "error")
            .map(|d| d.message)
    }
    pub fn candidate(&self) -> String {
        format!("🦉[{}]{}", self.id.to_uppercase(), self.title)
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub format_version: u32,
    pub entries: Vec<Entry>,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            format_version: 1,
            entries: vec![],
        }
    }
}
pub const AUTOMATIC_PREFIX_BYTES: &[u8] = b";/\\:";

pub fn is_automatic_prefix_byte(byte: u8) -> bool {
    AUTOMATIC_PREFIX_BYTES.contains(&byte)
}

pub fn code_valid(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}
pub fn automatic_valid(s: &str) -> bool {
    let b = s.as_bytes();
    let prefix_len = b
        .iter()
        .take_while(|byte| is_automatic_prefix_byte(**byte))
        .count();
    if !(1..=2).contains(&prefix_len) {
        return false;
    }
    let body = &b[prefix_len..];
    !body.is_empty()
        && body
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

pub(crate) struct AutomaticConflictTracker {
    active_triggers: BTreeSet<String>,
    automatic_entries: Vec<(String, Expansion)>,
}

impl AutomaticConflictTracker {
    pub fn new() -> Self {
        Self {
            active_triggers: BTreeSet::new(),
            automatic_entries: Vec::new(),
        }
    }

    pub fn from_entries<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Self {
        let mut tracker = Self::new();
        for e in entries {
            if e.invocation_mode != Invocation::SearchOnly {
                if let Some(t) = e.trigger.as_deref().filter(|s| !s.is_empty()) {
                    tracker.active_triggers.insert(nfc(t));
                    if e.invocation_mode == Invocation::Automatic && e.review_state.is_none() {
                        tracker
                            .automatic_entries
                            .push((t.to_owned(), e.expansion_mode));
                    }
                }
                if e.invocation_mode == Invocation::Candidate {
                    for alias in &e.candidate_aliases {
                        tracker.active_triggers.insert(nfc(alias));
                    }
                }
            }
        }
        tracker
    }

    pub fn try_register_automatic(
        &mut self,
        trigger: &str,
        expansion_mode: Expansion,
        pending_review: bool,
    ) -> bool {
        if trigger.is_empty() || (!pending_review && !automatic_valid(trigger)) {
            return false;
        }
        let normalized = nfc(trigger);
        if self.active_triggers.contains(&normalized) {
            return false;
        }
        if !pending_review {
            let prefix_conflict = self.automatic_entries.iter().any(|(existing, mode)| {
                (expansion_mode == Expansion::Immediate && existing.starts_with(trigger))
                    || (*mode == Expansion::Immediate && trigger.starts_with(existing.as_str()))
            });
            if prefix_conflict {
                return false;
            }
        }
        self.active_triggers.insert(normalized);
        if !pending_review {
            self.automatic_entries
                .push((trigger.to_owned(), expansion_mode));
        }
        true
    }

    pub fn try_register_immediate(&mut self, trigger: &str) -> bool {
        self.try_register_automatic(trigger, Expansion::Immediate, false)
    }

    pub fn try_register_candidate(
        &mut self,
        trigger: &str,
        aliases: &mut Vec<String>,
    ) -> (bool, Vec<String>) {
        if !code_valid(trigger) {
            return (false, Vec::new());
        }
        let normalized = nfc(trigger);
        if self.active_triggers.contains(&normalized) {
            return (false, Vec::new());
        }
        self.active_triggers.insert(normalized);
        let mut kept = Vec::with_capacity(aliases.len());
        let mut dropped = Vec::new();
        for alias in aliases.drain(..) {
            let valid = alias.strip_prefix('v').is_some_and(code_valid);
            if valid && self.active_triggers.insert(nfc(&alias)) {
                kept.push(alias);
            } else {
                dropped.push(alias);
            }
        }
        *aliases = kept;
        (true, dropped)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomaticMigrationResult {
    pub library: Library,
    pub enabled_count: usize,
    pub skipped_conflict_count: usize,
    pub skipped_invalid_count: usize,
    pub enabled_ids: Vec<String>,
    pub skipped_conflict_ids: Vec<String>,
}

pub fn enable_automatic_entries(library: &Library) -> AutomaticMigrationResult {
    let mut next = library.clone();
    let mut tracker = AutomaticConflictTracker::from_entries(&next.entries);
    let mut enabled_ids = Vec::new();
    let mut skipped_conflict_ids = Vec::new();
    let mut skipped_invalid_count = 0;

    for entry in &mut next.entries {
        if entry.invocation_mode != Invocation::SearchOnly {
            continue;
        }
        let Some(trigger) = entry.trigger.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        if !automatic_valid(trigger)
            || entry.review_state.is_some()
            || entry.execution_issue().is_some()
        {
            skipped_invalid_count += 1;
            continue;
        }
        if tracker.try_register_immediate(trigger) {
            entry.invocation_mode = Invocation::Automatic;
            entry.expansion_mode = Expansion::Immediate;
            entry.candidate_aliases.clear();
            enabled_ids.push(entry.id.clone());
        } else {
            skipped_conflict_ids.push(entry.id.clone());
        }
    }

    AutomaticMigrationResult {
        library: next,
        enabled_count: enabled_ids.len(),
        skipped_conflict_count: skipped_conflict_ids.len(),
        skipped_invalid_count,
        enabled_ids,
        skipped_conflict_ids,
    }
}
#[derive(Clone, Default, Serialize)]
pub struct AutomaticNode {
    pub(crate) children: BTreeMap<String, usize>,
    pub(crate) entry: Option<Entry>,
}
pub fn automatic_index(entries: &[Entry]) -> Result<Vec<AutomaticNode>> {
    let mut nodes = vec![AutomaticNode::default()];
    for e in entries
        .iter()
        .filter(|e| e.invocation_mode == Invocation::Automatic && e.review_state.is_none())
    {
        let trigger = e
            .trigger
            .as_deref()
            .filter(|s| automatic_valid(s))
            .ok_or("automatic_invalid")?;
        if let Some(issue) = e.execution_issue() {
            return Err(format!("automatic_template:{issue}"));
        }
        let mut cursor = 0;
        for byte in trigger.bytes() {
            if nodes[cursor]
                .entry
                .as_ref()
                .is_some_and(|e| e.expansion_mode == Expansion::Immediate)
            {
                return Err("automatic_prefix".into());
            }
            let key = byte.to_string();
            if let Some(next) = nodes[cursor].children.get(&key) {
                cursor = *next
            } else {
                let next = nodes.len();
                nodes.push(AutomaticNode::default());
                nodes[cursor].children.insert(key, next);
                cursor = next
            }
        }
        if nodes[cursor].entry.is_some() {
            return Err("automatic_duplicate".into());
        }
        if e.expansion_mode == Expansion::Immediate && !nodes[cursor].children.is_empty() {
            return Err("automatic_prefix".into());
        }
        nodes[cursor].entry = Some(e.clone());
    }
    Ok(nodes)
}
pub fn automatic_validate(entries: &[Entry]) -> Result<()> {
    automatic_index(entries).map(|_| ())
}
pub fn validate(library: &Library) -> Result<()> {
    if library.format_version != 1 {
        return Err("不支持的模板库版本。".into());
    }
    let mut ids = BTreeSet::new();
    let mut triggers = BTreeSet::new();
    for e in &library.entries {
        if !valid_id(&e.id) {
            return Err("invalid_uuid".into());
        }
        if !ids.insert(e.id.to_uppercase()) {
            return Err("条目 ID 重复。".into());
        }
        if trim(&e.title).is_empty()
            || e.title.chars().any(|c| {
                [
                    '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}', '\t',
                ]
                .contains(&c)
            })
        {
            return Err("标题不能为空，且不能包含换行或 Tab。".into());
        }
        if trim(&e.body).is_empty() {
            return Err("正文不能全部为空白。".into());
        }
        if e.review_state.is_none() {
            if let Some(issue) = e.execution_issue() {
                return Err(issue);
            }
        }
        if e.trigger
            .as_deref()
            .is_some_and(|s| s.is_empty() || s.chars().any(is_whitespace_and_newline))
        {
            return Err("触发词不能包含空白。".into());
        }
        if e.invocation_mode == Invocation::Candidate
            && !e.trigger.as_deref().is_some_and(code_valid)
        {
            return Err("候选编码须为小写字母开头的字母或数字，最多 32 位。".into());
        }
        for alias in &e.candidate_aliases {
            if e.invocation_mode != Invocation::Candidate
                || !alias.strip_prefix('v').is_some_and(code_valid)
                || !triggers.insert(nfc(alias))
            {
                return Err("候选别名无效或冲突。".into());
            }
        }
        if e.invocation_mode != Invocation::SearchOnly
            && !e
                .trigger
                .as_deref()
                .is_some_and(|v| triggers.insert(nfc(v)))
        {
            return Err("生效触发词缺失或重复。".into());
        }
        if e.import_source.as_ref().is_some_and(|s| s.version != 1) {
            return Err("不支持的导入来源版本。".into());
        }
        let mut keys = BTreeSet::new();
        if e.parameters
            .iter()
            .any(|p| p.key.is_empty() || p.name.is_empty() || !keys.insert(nfc(&p.key)))
        {
            return Err("参数名称或标识无效。".into());
        }
    }
    automatic_validate(&library.entries)
}
pub fn encoded(library: &Library) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(library).map_err(|_| "invalid_payload".into())
}
pub fn same(a: &Library, b: &Library) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}
pub fn sorted(entries: &[Entry]) -> Vec<Entry> {
    let titles: Vec<String> = entries.iter().map(|e| e.title.clone()).collect();
    let ranks = title_ranks(&titles);
    let mut order: Vec<_> = (0..entries.len()).collect();
    order.sort_by_key(|i| {
        (
            !entries[*i].is_pinned,
            ranks[*i],
            entries[*i].id.to_uppercase(),
        )
    });
    order.into_iter().map(|i| entries[i].clone()).collect()
}
pub fn projection(library: &Library) -> String {
    let mut output =
        "# Rime table\n# coding: utf-8\n#@/db_name\towl_templates\n#@/db_type\ttabledb\n"
            .to_owned();
    for e in sorted(&library.entries)
        .iter()
        .filter(|e| e.invocation_mode == Invocation::Candidate && e.review_state.is_none())
    {
        for code in std::iter::once(e.trigger.as_deref().unwrap_or(""))
            .chain(e.candidate_aliases.iter().map(String::as_str))
        {
            output.push_str(&format!("{}\t{code}\t100000\n", e.candidate()));
        }
    }
    output
}
pub fn search_text(e: &Entry) -> String {
    let mut parts = vec![
        e.title.clone(),
        e.body.clone(),
        e.trigger.clone().unwrap_or_default(),
        e.import_source
            .as_ref()
            .and_then(|s| s.original_keyword.clone())
            .unwrap_or_default(),
    ];
    parts.extend(e.tags.clone());
    parts.extend(e.candidate_aliases.clone());
    parts.join("\n")
}

pub(super) fn filtered(
    entries: &[Entry],
    query: &str,
    tag: Option<&str>,
    prompt: bool,
) -> Vec<Entry> {
    let query = trim(query);
    sorted(entries)
        .into_iter()
        .filter(|entry| {
            (!prompt || entry.category == Category::Prompt)
                && tag.is_none_or(|tag| case_contains(&entry.tags, tag))
                && (query.is_empty() || localized_contains(&search_text(entry), query))
        })
        .collect()
}

pub(super) fn tags(entries: &[Entry]) -> Vec<String> {
    let mut tags: Vec<String> = vec![];
    for tag in entries.iter().flat_map(|entry| &entry.tags) {
        if !case_contains(&tags, tag) {
            tags.push(tag.clone());
        }
    }
    let ranks = title_ranks(&tags);
    let mut indices: Vec<_> = (0..tags.len()).collect();
    indices.sort_by_key(|index| ranks[*index]);
    indices
        .into_iter()
        .map(|index| tags[index].clone())
        .collect()
}

pub(super) fn candidate_id(text: &str) -> Option<&str> {
    text.strip_prefix("🦉[")
        .and_then(|rest| rest.split_once(']'))
        .map(|(id, _)| id)
        .filter(|id| valid_id(id))
}

pub(super) fn resolve<'a>(library: &'a Library, text: &str, code: &str) -> Option<&'a Entry> {
    let code = code.strip_prefix('K').unwrap_or(code);
    library.entries.iter().find(|entry| {
        entry.review_state.is_none()
            && entry.invocation_mode == Invocation::Candidate
            && (entry.trigger.as_deref() == Some(code)
                || entry
                    .candidate_aliases
                    .iter()
                    .any(|alias| nfc(alias) == nfc(code)))
            && nfc(&entry.candidate()) == nfc(text)
    })
}
