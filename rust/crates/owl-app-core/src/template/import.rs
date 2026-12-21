//! Raycast schema conversion and review decisions, sharing the library and parser owners.
use super::{library::*, parser, transaction as tx};
use crate::storage::host::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub number: usize,
    pub original_title: String,
    pub original_body: Option<String>,
    pub field_errors: Vec<String>,
    pub unsupported_keys: Vec<String>,
    pub entry: Option<Entry>,
    pub selected: bool,
    #[serde(default)]
    syntax_issues: Vec<parser::Diagnostic>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Preview {
    pub baseline: Library,
    pub rows: Vec<Row>,
    #[serde(default = "default_true", rename = "enableAutomatic")]
    pub enable_automatic: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Assessment {
    pub duplicates: BTreeMap<String, String>,
    pub conflicts: BTreeMap<String, Vec<String>>,
    pub selected_indices: Vec<usize>,
    pub pending_count: usize,
}
pub fn fingerprint(s: &ImportSource) -> String {
    let mut bytes = vec![];
    for v in [
        s.version.to_string(),
        s.original_name.clone(),
        s.original_body.clone(),
        s.original_keyword.clone().unwrap_or_default(),
    ] {
        bytes.extend(format!("{}:", v.len()).bytes());
        bytes.extend(v.bytes())
    }
    hash(&bytes)
}
fn parameter(p: parser::Parameter) -> Parameter {
    Parameter {
        key: p.key,
        name: p.name,
        is_required: p.is_required,
        default_value: p.default_value,
        options: p.options,
    }
}
pub fn plain(e: &mut Entry) {
    e.body_type = BodyType::PlainText;
    e.parameters.clear();
    e.review_state = None
}
fn meaning(e: &Entry) -> String {
    let parameters: Vec<_> = e
        .parsed(false)
        .parameters
        .into_iter()
        .map(parameter)
        .collect();
    json!({"title":e.title,"body":e.body,"trigger":e.trigger.as_ref().filter(|v|!v.is_empty()),"bodyType":e.body_type,"syntax":if e.body_type==BodyType::PlainText{Syntax::Standard}else{e.syntax},"parameters":parameters}).to_string()
}
fn row(v: &Value, number: usize) -> Result<Row> {
    let title = v["name"].as_str();
    let body = v["text"].as_str();
    let keyword = v["keyword"].as_str();
    let mut r = Row {
        id: next_uuid_v4(),
        number,
        original_title: title
            .map(str::to_owned)
            .unwrap_or(format!("第 {number} 项")),
        original_body: body.map(str::to_owned),
        field_errors: vec![],
        unsupported_keys: vec![],
        entry: None,
        selected: false,
        syntax_issues: vec![],
    };
    let Some(object) = v.as_object() else {
        r.field_errors.push("记录必须是对象。".into());
        return Ok(r);
    };
    if title.is_none() {
        r.field_errors.push("name 必须是字符串。".into())
    }
    if body.is_none() {
        r.field_errors.push("text 必须是字符串。".into())
    }
    if object.contains_key("keyword") && keyword.is_none() {
        r.field_errors.push("keyword 必须是字符串或省略。".into())
    }
    r.unsupported_keys = object
        .keys()
        .filter(|k| !["name", "text", "keyword"].contains(&k.as_str()))
        .cloned()
        .collect();
    if let (Some(title), Some(body)) = (title, body) {
        if r.field_errors.is_empty() {
            let mut e = Entry::new(next_uuid_v4(), title.into(), body.into());
            e.trigger = keyword.filter(|s| !s.is_empty()).map(str::to_owned);
            e.import_source = Some(ImportSource {
                version: 1,
                original_name: title.into(),
                original_body: body.into(),
                original_keyword: keyword.map(str::to_owned),
            });
            e.body_type = BodyType::Template;
            let parsed = e.parsed(false);
            let dynamic = parsed
                .tokens
                .iter()
                .any(|t| !matches!(t.kind, parser::Kind::Literal));
            e.parameters = parsed
                .parameters
                .into_iter()
                .map(|p| {
                    let mut p = parameter(p);
                    p.is_required = p.default_value.is_none();
                    p
                })
                .collect();
            r.syntax_issues = e.import_compatibility();
            if !r.syntax_issues.is_empty() {
                e.review_state = Some(Review::Pending)
            } else if !dynamic {
                e.body_type = BodyType::PlainText;
                e.parameters.clear()
            }
            match validate(&Library {
                entries: vec![e.clone()],
                ..Library::default()
            }) {
                Ok(()) => r.entry = Some(e),
                Err(error) => r.field_errors.push(error),
            }
        }
    }
    Ok(r)
}
impl Preview {
    pub fn assessment(&self) -> Assessment {
        let mut result = Assessment::default();
        let mut meanings: BTreeSet<_> = self.baseline.entries.iter().map(meaning).collect();
        let mut sources: BTreeSet<_> = self
            .baseline
            .entries
            .iter()
            .filter_map(|e| e.import_source.as_ref().map(fingerprint))
            .collect();
        for (index, row) in self.rows.iter().enumerate() {
            let Some(e) = &row.entry else { continue };
            let m = meaning(e);
            let s = e.import_source.as_ref().map(fingerprint);
            if meanings.contains(&m) {
                result
                    .duplicates
                    .insert(index.to_string(), "identical".into());
            } else if s.as_ref().is_some_and(|s| sources.contains(s)) {
                result
                    .duplicates
                    .insert(index.to_string(), "alreadyImported".into());
            } else if row.selected {
                result.selected_indices.push(index);
                if e.review_state.is_some() {
                    result.pending_count += 1
                }
                meanings.insert(m);
                if let Some(s) = s {
                    sources.insert(s);
                }
            }
        }
        let active = self.baseline.entries.iter().chain(
            result
                .selected_indices
                .iter()
                .filter_map(|i| self.rows[*i].entry.as_ref()),
        );
        let mut codes: BTreeMap<String, usize> = BTreeMap::new();
        for e in active {
            for code in e
                .trigger
                .iter()
                .chain(&e.candidate_aliases)
                .map(|c| nfc(c))
                .collect::<BTreeSet<_>>()
            {
                *codes.entry(code).or_default() += 1
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if result.duplicates.contains_key(&i.to_string()) {
                continue;
            }
            if let Some(trigger) = row
                .entry
                .as_ref()
                .and_then(|e| e.trigger.as_ref())
                .filter(|t| !t.is_empty())
            {
                if codes.get(&nfc(trigger)).copied().unwrap_or(0)
                    > usize::from(result.selected_indices.contains(&i))
                {
                    result
                        .conflicts
                        .insert(i.to_string(), vec![trigger.clone()]);
                }
            }
        }
        result
    }
    pub fn library(&self, a: &Assessment) -> Library {
        let mut l = self.baseline.clone();
        l.entries.extend(
            a.selected_indices
                .iter()
                .filter_map(|i| self.rows[*i].entry.clone()),
        );
        l
    }
    fn promote_edited_trigger(&mut self, index: usize, assessment: &Assessment) {
        let Some(entry) = &self.rows[index].entry else {
            return;
        };
        if entry.invocation_mode != Invocation::SearchOnly {
            return;
        }
        let Some(trigger) = entry.trigger.as_deref() else {
            return;
        };
        if !self.enable_automatic || entry.review_state.is_some() || !automatic_valid(trigger) {
            return;
        }
        let key = index.to_string();
        if assessment.duplicates.contains_key(&key) || assessment.conflicts.contains_key(&key) {
            return;
        }
        let others = self.baseline.entries.iter().chain(
            assessment
                .selected_indices
                .iter()
                .copied()
                .filter(|&other| other != index)
                .filter_map(|other| self.rows[other].entry.as_ref()),
        );
        if AutomaticConflictTracker::from_entries(others).try_register_immediate(trigger) {
            if let Some(entry) = &mut self.rows[index].entry {
                entry.invocation_mode = Invocation::Automatic;
                entry.expansion_mode = Expansion::Immediate;
            }
        }
    }

    pub fn message(&self, a: &Assessment) -> Option<String> {
        for row in self.rows.iter().filter(|r| r.selected) {
            if !row.field_errors.is_empty() {
                return Some(format!("第 {} 项字段错误，请取消选择。", row.number));
            }
        }
        for i in &a.selected_indices {
            let row = &self.rows[*i];
            if a.conflicts.contains_key(&i.to_string()) {
                return Some(format!(
                    "第 {} 项触发词冲突，请改词、仅搜索或跳过。",
                    row.number
                ));
            }
            if row
                .entry
                .as_ref()
                .is_some_and(|e| e.review_state.is_none() && !e.import_compatibility().is_empty())
            {
                return Some(format!("第 {} 项语法需要处理。", row.number));
            }
        }
        validate(&self.library(a)).err()
    }
}
pub fn apply_automatic_defaults(preview: &mut Preview, enabled: bool) {
    let assessment = preview.assessment();
    apply_defaults(preview, enabled, &assessment);
}
fn apply_defaults(preview: &mut Preview, enabled: bool, assessment: &Assessment) {
    preview.enable_automatic = enabled;
    if !enabled {
        for row in &mut preview.rows {
            if let Some(e) = &mut row.entry {
                if e.invocation_mode == Invocation::Automatic {
                    e.invocation_mode = Invocation::SearchOnly;
                }
            }
        }
        return;
    }

    let mut existing: Vec<Entry> = preview.baseline.entries.clone();
    for (index, row) in preview.rows.iter().enumerate() {
        if assessment.duplicates.contains_key(&index.to_string()) {
            continue;
        }
        if let Some(e) = &row.entry {
            if e.invocation_mode != Invocation::SearchOnly {
                existing.push(e.clone());
            }
        }
    }
    let mut tracker = AutomaticConflictTracker::from_entries(&existing);
    for (index, row) in preview.rows.iter_mut().enumerate() {
        let key = index.to_string();
        if assessment.duplicates.contains_key(&key) || assessment.conflicts.contains_key(&key) {
            continue;
        }
        let Some(e) = &mut row.entry else { continue };
        if e.invocation_mode != Invocation::SearchOnly
            || e.review_state.is_some()
            || e.execution_issue().is_some()
        {
            continue;
        }
        let Some(trigger) = e.trigger.as_deref().filter(|s| automatic_valid(s)) else {
            continue;
        };
        if tracker.try_register_immediate(trigger) {
            e.invocation_mode = Invocation::Automatic;
            e.expansion_mode = Expansion::Immediate;
            e.candidate_aliases.clear();
        }
    }
}

pub fn preview<H: Host>(host: &mut H, bytes: &[u8], enable_automatic: bool) -> Result<Preview> {
    Ok(build(tx::load(host)?, bytes, enable_automatic)?.0)
}

fn build(baseline: Library, bytes: &[u8], enable_automatic: bool) -> Result<(Preview, Assessment)> {
    let v: Value =
        serde_json::from_slice(bytes).map_err(|_| "JSON 无法读取，请保留原文件并检查格式。")?;
    let objects = v.as_array().ok_or("Raycast 基础 JSON 须为条目数组。")?;

    let mut rows = vec![];
    for (i, v) in objects.iter().enumerate() {
        let mut r = row(v, i + 1)?;
        r.selected = r.entry.as_ref().is_some_and(|e| e.review_state.is_none());
        rows.push(r)
    }
    let mut preview = Preview {
        baseline,
        rows,
        enable_automatic,
    };
    let a = preview.assessment();
    for index in a.duplicates.keys() {
        preview.rows[index.parse::<usize>().unwrap()].selected = false
    }
    if enable_automatic {
        apply_defaults(&mut preview, true, &a);
    }
    Ok((preview, a))
}
pub fn dispatch_rule(operation: &str, args: Value) -> Result<Value> {
    match operation {
        "import_message" => {
            let p: Preview = decode(args["preview"].clone())?;
            Ok(json!({"message":p.message(&p.assessment())}))
        }
        "import_compatibility" => {
            let e: Entry = decode(args["entry"].clone())?;
            Ok(json!(e.import_compatibility()))
        }
        "import_plain" => {
            let mut e: Entry = decode(args["entry"].clone())?;
            plain(&mut e);
            Ok(json!(e))
        }
        "import_enable" => {
            let mut e: Entry = decode(args["entry"].clone())?;
            let enabled = enable(&mut e);
            Ok(json!({"enabled":enabled,"entry":e}))
        }
        "import_set_automatic" => {
            let mut p: Preview = decode(args["preview"].clone())?;
            let enabled = args["enabled"].as_bool().unwrap_or(true);
            apply_automatic_defaults(&mut p, enabled);
            Ok(json!(p))
        }
        "import_change" => {
            let mut p: Preview = decode(args["preview"].clone())?;
            let mut assessment = Assessment::default();
            p.change(&args, &mut assessment)?;
            Ok(json!(p))
        }
        _ => Err("unknown_operation".into()),
    }
}
pub fn dispatch_storage<H: Host>(host: &mut H, operation: &str, args: Value) -> Result<Value> {
    match operation {
        "import_preview" => {
            let bytes: Vec<u8> = decode(args["bytes"].clone())?;
            let enable_automatic = args["enableAutomatic"].as_bool().unwrap_or(true);
            Ok(json!(preview(host, &bytes, enable_automatic)?))
        }
        "import_commit" => {
            let (baseline, next) = if let Some(plan) = args.get("plan") {
                let baseline: Library = decode(plan["baseline"].clone())?;
                let mut next = baseline.clone();
                next.entries
                    .extend(decode::<Vec<Entry>>(plan["additions"].clone())?);
                (baseline, next)
            } else {
                let p: Preview = decode(args["preview"].clone())?;
                let a = p.assessment();
                if let Some(message) = p.message(&a) {
                    return Err(message);
                }
                let next = p.library(&a);
                (p.baseline, next)
            };
            locked(host, |host| {
                let existing = tx::load_unlocked(host)?;
                if !same(&existing, &baseline) {
                    return Err("changed_on_disk".into());
                }
                if !same(&next, &baseline) {
                    tx::save_unlocked(host, &next, None)?;
                }
                Ok(json!(next))
            })
        }
        _ => Err("unknown_operation".into()),
    }
}

impl Preview {
    fn change(&mut self, args: &Value, assessment: &mut Assessment) -> Result<usize> {
        let i = args["index"].as_u64().ok_or("invalid_payload")? as usize;
        let r = self.rows.get_mut(i).ok_or("invalid_payload")?;
        if let Some(e) = &mut r.entry {
            match args["action"].as_str() {
                Some("plain") => {
                    plain(e);
                    r.syntax_issues.clear();
                    r.selected = true
                }
                Some("search") => {
                    e.trigger = None;
                    e.candidate_aliases.clear();
                    e.invocation_mode = Invocation::SearchOnly
                }
                Some("select") => r.selected = decode(args["selected"].clone())?,
                Some("candidate") => {
                    e.invocation_mode = if args["enabled"] == true {
                        Invocation::Candidate
                    } else {
                        Invocation::SearchOnly
                    }
                }
                Some("trigger") => {
                    let trigger = args["trigger"].as_str().unwrap_or("");
                    e.trigger = if trigger.is_empty() {
                        None
                    } else {
                        Some(trigger.into())
                    };
                    e.candidate_aliases.clear();
                    match e.invocation_mode {
                        Invocation::Candidate if e.trigger.is_some() => {}
                        _ => e.invocation_mode = Invocation::SearchOnly,
                    }
                }
                _ => return Err("invalid_event".into()),
            }
        }

        *assessment = self.assessment();
        if args["action"] == "trigger" {
            self.promote_edited_trigger(i, assessment);
        }
        Ok(i)
    }
}

pub struct ReviewSession {
    preview: Preview,
    assessment: Assessment,
    message: Option<String>,
}
impl ReviewSession {
    pub(super) fn new(mut args: Value) -> Result<Self> {
        let (preview, assessment) = build(
            decode(args["baseline"].take())?,
            &decode::<Vec<u8>>(args["bytes"].take())?,
            args["enableAutomatic"] != false,
        )?;
        let message = preview.message(&assessment);
        Ok(Self {
            preview,
            assessment,
            message,
        })
    }

    pub(super) fn event(&mut self, event: &str, mut args: Value) -> Result<Value> {
        let mut view = json!({});
        match event {
            "snapshot" => view["rows"] = json!(self.preview.rows),
            "automatic" => {
                apply_defaults(
                    &mut self.preview,
                    decode(args["enabled"].clone())?,
                    &self.assessment,
                );
                view["rows"] = json!(self.preview.rows);
            }
            "commit" => {
                if let Some(message) = &self.message {
                    return Err(message.clone());
                }
                return Ok(
                    json!({"baseline":self.preview.baseline,"additions":self.assessment.selected_indices.iter().filter_map(|i|self.preview.rows[*i].entry.as_ref()).collect::<Vec<_>>()}),
                );
            }
            "select" | "candidate" | "trigger" | "plain" | "search" => {
                args["action"] = json!(event);
                let i = self.preview.change(&args, &mut self.assessment)?;
                view["row"] = json!(self.preview.rows[i]);
            }
            _ => return Err("invalid_event".into()),
        }
        if event != "snapshot" {
            self.message = self.preview.message(&self.assessment);
        }
        let selected = &self.assessment.selected_indices;
        let automatic = selected
            .iter()
            .filter_map(|i| self.preview.rows[*i].entry.as_ref())
            .filter(|e| e.invocation_mode == Invocation::Automatic)
            .count();
        view["assessment"] = json!(self.assessment);
        view["assessment"]["status"] = json!(format!(
            "已导入 {} 项（自动展开 {} 项，待处理 {} 项）。",
            selected.len(),
            automatic,
            self.assessment.pending_count
        ));
        view["validationMessage"] = json!(self.message);
        view["enableAutomatic"] = json!(self.preview.enable_automatic);
        Ok(view)
    }
}

pub(super) fn enable(e: &mut Entry) -> bool {
    let mut enabled = false;
    if e.body_type == BodyType::Template {
        let mut inline = e.clone();
        inline.parameters.clear();
        let parsed = inline.parsed(false);
        let keys: BTreeSet<_> = parsed.parameters.iter().map(|p| nfc(&p.key)).collect();
        e.parameters.retain(|p| keys.contains(&nfc(&p.key)));
        for p in parsed.parameters {
            if !e.parameters.iter().any(|v| nfc(&v.key) == nfc(&p.key)) {
                let mut p = parameter(p);
                p.is_required = p.default_value.is_none();
                e.parameters.push(p)
            }
        }
        if e.import_compatibility().is_empty() {
            enabled = true;
            e.review_state = None
        }
    }
    enabled
}
