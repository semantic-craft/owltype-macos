//! Draft mutation policy. Native view state is an editable projection; Rust returns accepted
//! drafts and commit plans, and failed persistence never publishes that plan to readers.
use super::{library::*, parser};
use crate::foundation_text::{case_contains, is_newline, trim};
use crate::storage::host::{decode, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
fn options(s: &str) -> Vec<String> {
    if s.is_empty() {
        vec![]
    } else {
        s.split(',').map(|s| trim(s).into()).collect()
    }
}
fn field(p: &Parameter, anonymous: bool) -> String {
    let mut text = "{argument".to_owned();
    if !anonymous {
        text.push_str(&format!(" name={}", parser::quoted(&p.name)))
    }
    if let Some(v) = &p.default_value {
        text.push_str(&format!(" default={}", parser::quoted(v)))
    }
    if !p.options.is_empty() {
        text.push_str(&format!(
            " options={}",
            parser::quoted(&p.options.join(", "))
        ))
    }
    text + "}"
}

fn insert_at_utf16(body: &mut String, range: Option<[usize; 2]>, insertion: &str) -> Result<usize> {
    match range {
        None => {
            body.push_str(insertion);
            Ok(body.encode_utf16().count())
        }
        Some([loc, len]) => {
            let bytes =
                crate::utf16_range(body, loc, len).ok_or_else(|| "插入位置无效。".to_owned())?;
            body.replace_range(bytes, insertion);
            loc.checked_add(insertion.encode_utf16().count())
                .ok_or_else(|| "插入位置无效。".to_owned())
        }
    }
}

enum BracketScan {
    Placeholder { end: usize, name: String },
    SkipTo(usize),
}

fn at_line_start(body: &str, start: usize) -> bool {
    let prefix = &body[..start];
    let line_prefix = prefix.rsplit(is_newline).next().unwrap_or(prefix);
    line_prefix.chars().all(|c| c == ' ' || c == '\t')
}

fn scan_markdown_paren_target(rest: &str) -> Option<usize> {
    if !rest.starts_with('(') {
        return None;
    }
    let mut depth = 1usize;
    let mut escaped = false;
    for (pos, c) in rest[1..].char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(1 + pos + 1);
            }
        } else if is_newline(c) {
            return None;
        }
    }
    None
}

fn scan_markdown_ref_target(rest: &str) -> Option<usize> {
    if !rest.starts_with('[') {
        return None;
    }
    let mut escaped = false;
    for (pos, c) in rest[1..].char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == ']' {
            return Some(1 + pos + 1);
        } else if c == '[' || c == '{' || c == '}' || is_newline(c) {
            return None;
        }
    }
    None
}

fn scan_bracket_at(body: &str, start: usize) -> Option<BracketScan> {
    let mut close = None;
    for (pos, c) in body[start + 1..].char_indices() {
        if c == ']' {
            close = Some(start + 1 + pos);
            break;
        }
        if c == '[' || is_newline(c) {
            return None;
        }
    }
    let close = close?;
    let end = close + 1;
    let raw_inner = &body[start + 1..close];
    let rest = &body[end..];
    if let Some(target_len) = scan_markdown_paren_target(rest) {
        return Some(BracketScan::SkipTo(end + target_len));
    }
    if let Some(ref_len) = scan_markdown_ref_target(rest) {
        return Some(BracketScan::SkipTo(end + ref_len));
    }
    if at_line_start(body, start) && rest.starts_with(':') {
        return Some(BracketScan::SkipTo(end));
    }
    if matches!(raw_inner, " " | "x" | "X") {
        return Some(BracketScan::SkipTo(end));
    }
    if raw_inner
        .chars()
        .any(|c| matches!(c, '{' | '}' | '"' | '\\'))
    {
        return None;
    }
    let name = trim(raw_inner);
    if !(1..=40).contains(&name.chars().count()) {
        return None;
    }
    Some(BracketScan::Placeholder {
        end,
        name: name.into(),
    })
}

pub fn find_bracket_placeholders(body: &str) -> Vec<(usize, usize, String)> {
    static LEGACY_PARAMETER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{\{([^\n\r\x0B\x0C\u{85}\u{2028}\u{2029}]*?)\}\}").unwrap());
    let legacy_spans: BTreeMap<usize, usize> = LEGACY_PARAMETER
        .find_iter(body)
        .map(|m| (m.start(), m.end()))
        .collect();

    let mut result = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < body.len() {
        if let Some(&end) = legacy_spans.get(&i) {
            i = end;
            continue;
        }
        if bytes[i] == b'{' {
            let mut quoted = false;
            let mut escaped = false;
            let mut close = None;
            for (pos, c) in body[i + 1..].char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' && quoted {
                    escaped = true;
                } else if c == '"' {
                    quoted = !quoted;
                } else if c == '}' && !quoted {
                    close = Some(i + 1 + pos);
                    break;
                }
            }
            i = close.map(|j| j + 1).unwrap_or(body.len());
            continue;
        }
        if bytes[i] == b'[' {
            if let Some(scan) = scan_bracket_at(body, i) {
                match scan {
                    BracketScan::Placeholder { end, name } => {
                        result.push((i, end, name));
                        i = end;
                    }
                    BracketScan::SkipTo(end) => {
                        i = end;
                    }
                }
                continue;
            }
            i += 1;
            continue;
        }
        i += body[i..].chars().next().unwrap().len_utf8();
    }
    result
}

fn unshifted_anonymous_keys(
    draft: &Entry,
    insert_loc: usize,
    replaced_end: usize,
    inserted_anonymous: bool,
) -> Option<BTreeSet<String>> {
    if draft.body_type != BodyType::Template || draft.syntax != Syntax::Standard {
        return Some(BTreeSet::new());
    }
    if !draft.parameters.iter().any(|p| p.key.starts_with("a:")) {
        return None;
    }
    let prior = draft.parsed(false);
    let mut affected = inserted_anonymous;
    let mut unshifted = BTreeSet::new();
    for p in &prior.parameters {
        if !p.key.starts_with("a:") {
            continue;
        }
        let strictly_before = p.ranges.iter().all(|r| r.location + r.length <= insert_loc);
        let overlapped = replaced_end > insert_loc
            && p.ranges
                .iter()
                .any(|r| r.location < replaced_end && r.location + r.length > insert_loc);
        if strictly_before && !overlapped {
            unshifted.insert(nfc(&p.key));
        } else if overlapped || p.ranges.iter().any(|r| r.location >= insert_loc) {
            affected = true;
        }
    }
    affected.then_some(unshifted)
}

fn apply_insertion(
    draft: &mut Entry,
    range: Option<[usize; 2]>,
    insertion: &str,
    inserted_anonymous: bool,
) -> Result<(usize, usize, bool)> {
    if draft.syntax != Syntax::Standard {
        return Err("请先明确切换到模板及动态字段语法。".into());
    }
    let promoted = draft.body_type == BodyType::PlainText;
    let insert_loc = range.map_or_else(|| draft.body.encode_utf16().count(), |[loc, _]| loc);
    let replaced_end = range
        .and_then(|[loc, len]| loc.checked_add(len))
        .unwrap_or(insert_loc);
    let keep_anon = unshifted_anonymous_keys(draft, insert_loc, replaced_end, inserted_anonymous);
    let next_caret = insert_at_utf16(&mut draft.body, range, insertion)?;
    draft.body_type = BodyType::Template;
    if let Some(unshifted) = keep_anon {
        draft
            .parameters
            .retain(|p| !p.key.starts_with("a:") || unshifted.contains(&nfc(&p.key)));
    }
    Ok((next_caret, insert_loc, promoted))
}

fn resolve_inserted_anonymous(
    body: &str,
    insert_loc: usize,
    is_required: bool,
    default_value: Option<String>,
    options: Vec<String>,
) -> Result<Parameter> {
    let fresh = parser::parse(body, false, false, false, vec![]);
    let key = fresh.tokens.iter().find_map(|t| match &t.kind {
        parser::Kind::Parameter(k) if t.range.location == insert_loc && k.starts_with("a:") => {
            Some(k.clone())
        }
        _ => None,
    });
    let Some(key) = key else {
        if let Some(error) = fresh
            .diagnostics
            .into_iter()
            .find(|d| d.severity == "error")
        {
            return Err(error.message);
        }
        return Err("插入位置无效。".into());
    };
    let name = fresh
        .parameters
        .iter()
        .find(|p| p.key == key)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "参数 1".into());
    Ok(Parameter {
        key,
        name,
        is_required,
        default_value,
        options,
    })
}

fn insertion_status(promoted: bool) -> String {
    if promoted {
        "已插入并切换为动态模板，保存后生效。".into()
    } else {
        "已插入，保存后生效。".into()
    }
}

fn temporal_tag(args: &Value) -> String {
    let mut text = format!("{{{}", args["kind"].as_str().unwrap_or(""));
    let format = args["format"].as_str().unwrap_or("");
    let offset = args["offset"].as_str().unwrap_or("");
    if !format.is_empty() {
        text.push_str(&format!(" format={}", parser::quoted(format)))
    }
    if !trim(offset).is_empty() {
        text.push_str(&format!(" offset={}", parser::quoted(offset)))
    }
    text + "}"
}

fn starter_pack(mut next: Library, ids: [String; 3]) -> Result<Value> {
    if ids.iter().any(|id| !valid_id(id)) {
        return Err("invalid_uuid".into());
    }
    let mut seen_ids = BTreeSet::new();
    if ids.iter().any(|id| !seen_ids.insert(id.to_uppercase())) {
        return Err("条目 ID 重复。".into());
    }
    let specs = [
        (
            ids[0].to_uppercase(),
            "今日日期 · Today",
            ";today",
            Category::General,
            "{date format=\"yyyy-MM-dd\"}",
            vec![],
        ),
        (
            ids[1].to_uppercase(),
            "引用剪贴板整理 · Summarize Clipboard",
            ";clip",
            Category::Prompt,
            "请帮我提炼下面这段内容的核心观点，并用 3 条要点列出：\n\n{clipboard}",
            vec![],
        ),
        (
            ids[2].to_uppercase(),
            "写作思辨伙伴 · Brainstorm",
            ";brainstorm",
            Category::Prompt,
            "我想写一个关于 {argument name=\"主题\"} 的内容，但思路还不清晰。请先用你自己的话复述我的想法，指出我可能忽略的视角，并像挑剔的读者一样追问我。先不要直接代写正文。\n\n我现在的初步想法：",
            vec![Parameter {
                key: "n:主题".into(),
                name: "主题".into(),
                is_required: true,
                default_value: None,
                options: vec![],
            }],
        ),
    ];
    let mut tracker = AutomaticConflictTracker::from_entries(&next.entries);
    let mut added_count = 0usize;
    let mut first_id: Option<String> = None;
    for (id, title, trigger, category, body, parameters) in specs {
        if !tracker.try_register_immediate(trigger) {
            continue;
        }
        let mut entry = Entry::new(id.clone(), title.into(), body.into());
        entry.body_type = BodyType::Template;
        entry.syntax = Syntax::Standard;
        entry.category = category;
        entry.trigger = Some(trigger.into());
        entry.invocation_mode = Invocation::Automatic;
        entry.expansion_mode = Expansion::Immediate;
        entry.tags = vec!["示例".into()];
        entry.parameters = parameters;
        if first_id.is_none() {
            first_id = Some(id);
        }
        next.entries.push(entry);
        added_count += 1;
    }
    validate(&next)?;
    let status = match added_count {
        0 => "示例触发词与现有条目冲突，未添加新条目。".to_owned(),
        3 => "已添加 3 条开箱即用示例，可直接输入 ;today、;clip 或 ;brainstorm 体验。".to_owned(),
        n => format!("已添加 {n} 条示例，已跳过触发词冲突的条目。"),
    };
    Ok(json!({
        "library": next,
        "addedCount": added_count,
        "firstId": first_id,
        "status": status,
    }))
}

pub fn dispatch(operation: &str, args: Value) -> Result<Value> {
    if operation == "editor_detect_brackets" {
        if args["pending"].as_bool().unwrap_or(false) {
            return Ok(json!(Vec::<String>::new()));
        }
        let body = args["body"].as_str().unwrap_or("");
        return Ok(json!(bracket_names(body)));
    }
    if operation == "editor_starter_pack" {
        return starter_pack(
            decode(args["library"].clone())?,
            decode(args["ids"].clone())?,
        );
    }
    if operation == "editor_disabled_apps" {
        let mut values: Vec<String> = decode(args["values"].clone())?;
        let text = args["text"].as_str().unwrap_or("");
        if args["remove"] == true {
            values.retain(|value| !case_contains(std::slice::from_ref(value), text));
        } else {
            static BUNDLE_ID: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9.-]*$").unwrap());
            let value = trim(text).to_lowercase();
            if !value.contains('.') || !BUNDLE_ID.is_match(&value) {
                return Err("请输入应用的完整 bundle ID，例如 com.apple.TextEdit。".into());
            }
            if !case_contains(&values, &value) {
                values.push(value);
            }
        }
        return Ok(json!(values));
    }
    if operation == "editor_enable_automatic_all" {
        let library: Library = decode(args["library"].clone())?;
        return automatic_plan(&library);
    }
    let draft: Entry = decode(args["draft"].clone())?;
    if operation == "editor_presentation" {
        return Ok(presentation(&draft, args["diagnostics"] == true));
    }
    if operation == "editor_save" {
        let parsed = draft.parsed(false);
        return save_plan(decode(args["library"].clone())?, draft, &parsed);
    }
    let edit = edit(draft, &args)?;
    Ok(json!({"draft":edit.draft,"status":edit.status,"caret":edit.caret}))
}

fn automatic_plan(library: &Library) -> Result<Value> {
    let result = enable_automatic_entries(library);
    validate(&result.library)?;
    let status = match (result.enabled_count, result.skipped_conflict_count) {
        (0, 0) => "没有待启用的自动触发词条目。".to_owned(),
        (0, conflicts) => format!("没有可启用的条目，跳过 {conflicts} 条冲突触发词。"),
        (enabled, 0) => format!("已为 {enabled} 条触发词启用自动展开。"),
        (enabled, conflicts) => {
            format!("已为 {enabled} 条触发词启用自动展开，跳过 {conflicts} 条冲突触发词。")
        }
    };
    Ok(json!({
        "library": result.library,
        "enabledCount": result.enabled_count,
        "skippedConflictCount": result.skipped_conflict_count,
        "skippedInvalidCount": result.skipped_invalid_count,
        "enabledIds": result.enabled_ids,
        "skippedConflictIds": result.skipped_conflict_ids,
        "status": status,
    }))
}

fn save_plan(mut library: Library, mut draft: Entry, parsed: &parser::Parsed) -> Result<Value> {
    if draft.review_state.is_none() {
        if let Some(d) = parsed.diagnostics.iter().find(|d| d.severity == "error") {
            return Err(d.message.clone());
        }
    }
    if draft.import_source.is_some() && !draft.import_compatibility().is_empty() {
        draft.review_state = Some(Review::Pending)
    }
    if draft.trigger.as_ref().is_some_and(|s| s.is_empty()) {
        draft.trigger = None
    }
    if let Some(e) = library
        .entries
        .iter_mut()
        .find(|e| e.id.eq_ignore_ascii_case(&draft.id))
    {
        *e = draft.clone()
    } else {
        library.entries.push(draft.clone())
    }
    validate(&library)?;
    let status = if draft.review_state.is_some() {
        "已保存为待处理；修正并启用前不能执行。"
    } else {
        match draft.invocation_mode {
            Invocation::Automatic => "已保存，自动展开立即生效。",
            Invocation::Candidate => "已保存。候选调用在重新部署后生效。",
            Invocation::SearchOnly => "已保存。",
        }
    };
    Ok(json!({"draft":draft,"library":library,"status":status}))
}

struct Edit {
    draft: Entry,
    parsed: Option<parser::Parsed>,
    status: Option<String>,
    caret: Option<usize>,
}

fn edit(mut draft: Entry, args: &Value) -> Result<Edit> {
    let mut status: Option<String> = None;
    let mut caret: Option<usize> = None;
    let mut check = false;
    match args["action"].as_str().unwrap_or("") {
        "new" => {
            draft = Entry::new(
                crate::storage::host::next_uuid_v4(),
                String::new(),
                String::new(),
            );
            draft.category = decode(args["category"].clone())?;
        }
        "title" => draft.title = decode(args["text"].clone())?,
        "pin" => draft.is_pinned = !draft.is_pinned,
        "exposure" => {
            draft.exposed_to_agents = (draft.exposed_to_agents != Some(true)).then_some(true)
        }
        "standard" => draft.syntax = Syntax::Standard,
        "expansion" => draft.expansion_mode = decode(args["mode"].clone())?,
        "type" => draft.body_type = decode(args["type"].clone())?,
        "remove_tag" => {
            let index: usize = decode(args["index"].clone())?;
            if index >= draft.tags.len() {
                return Err("invalid_index".into());
            }
            draft.tags.remove(index);
        }
        "duplicate" => {
            draft = draft.duplicated(crate::storage::host::next_uuid_v4());
            status = Some("副本尚未保存。".into());
        }
        "plain" => {
            super::import::plain(&mut draft);
            status = Some("已明确转为普通文本，所有标记按字面保留；保存后生效。".into());
        }
        "enable" => {
            if !super::import::enable(&mut draft) {
                return Err(
                    "仍有未支持或有歧义的语法，请继续修正；按字面使用请明确转为普通文本。".into(),
                );
            }
            status = Some("已通过语法核对，保存后启用；已移除正文中不再使用的参数设置。".into());
        }
        "trigger" => {
            let text = args["text"].as_str().unwrap_or("");
            let next = if text.is_empty() {
                None
            } else {
                Some(text.to_owned())
            };
            if draft.trigger != next {
                draft.trigger = next;
                draft.candidate_aliases.clear();
                match draft.trigger.as_deref() {
                    None => {
                        draft.invocation_mode = Invocation::SearchOnly;
                    }
                    Some(t)
                        if draft.invocation_mode == Invocation::SearchOnly
                            && automatic_valid(t) =>
                    {
                        draft.invocation_mode = Invocation::Automatic;
                        draft.expansion_mode = Expansion::Immediate;
                    }
                    _ => {}
                }
            }
        }
        "invocation" => {
            let mode: Invocation = decode(args["mode"].clone())?;
            if mode == Invocation::Automatic && draft.invocation_mode != Invocation::Automatic {
                draft.expansion_mode = Expansion::Immediate
            }
            draft.invocation_mode = mode;
            if mode != Invocation::Candidate {
                draft.candidate_aliases.clear()
            }
        }
        "category" => {
            draft.category = decode(args["category"].clone())?;
        }
        "tag" => {
            let tag = trim(args["text"].as_str().unwrap_or(""));
            if !tag.is_empty() && !case_contains(&draft.tags, tag) {
                draft.tags.push(tag.into())
            }
        }
        "body" => {
            let body = args["text"].as_str().unwrap_or("");
            if draft.body.as_bytes() != body.as_bytes() {
                draft.body = body.into();
                if draft.parameters.iter().any(|p| p.key.starts_with("a:")) {
                    draft.parameters.retain(|p| !p.key.starts_with("a:"));
                    status=Some("正文已修改：匿名参数设置已重置，请重新核对必填、默认值和选项。命名参数设置保留。".into())
                }
            }
        }
        "dynamic" | "temporal" => {
            let range: Option<[usize; 2]> = decode(args["range"].clone())?;
            let text = if args["action"] == "temporal" {
                temporal_tag(args)
            } else {
                args["text"].as_str().unwrap_or("").into()
            };
            let (next_caret, _, promoted) = apply_insertion(&mut draft, range, &text, false)?;
            caret = Some(next_caret);
            check = true;
            status = Some(insertion_status(promoted));
        }
        "insert_parameter" => {
            let range: Option<[usize; 2]> = decode(args["range"].clone())?;
            let required = args["required"].as_bool().unwrap_or(true);
            let default_value: Option<String> = decode(args["defaultValue"].clone())?;
            let opts = options(args["options"].as_str().unwrap_or(""));
            let name = trim(args["name"].as_str().unwrap_or(""));
            let anonymous = name.is_empty();
            let placeholder = Parameter {
                key: if anonymous {
                    String::new()
                } else {
                    format!("n:{name}")
                },
                name: if anonymous {
                    String::new()
                } else {
                    name.into()
                },
                is_required: required,
                default_value: default_value.clone(),
                options: opts.clone(),
            };
            let insertion = field(&placeholder, anonymous);
            let (next_caret, insert_loc, promoted) =
                apply_insertion(&mut draft, range, &insertion, anonymous)?;
            let definition = if anonymous {
                resolve_inserted_anonymous(&draft.body, insert_loc, required, default_value, opts)?
            } else {
                placeholder
            };
            draft
                .parameters
                .retain(|p| nfc(&p.key) != nfc(&definition.key));
            draft.parameters.push(definition);
            caret = Some(next_caret);
            check = true;
            status = Some(insertion_status(promoted));
        }
        "update_parameter" => {
            let required = args["required"].as_bool().unwrap_or(true);
            let default_value: Option<String> = decode(args["defaultValue"].clone())?;
            let opts = options(args["options"].as_str().unwrap_or(""));
            let p: parser::Parameter = decode(args["parameter"].clone())?;
            let anonymous = p.key.starts_with("a:");
            let definition = Parameter {
                key: p.key.clone(),
                name: p.name.clone(),
                is_required: required,
                default_value,
                options: opts,
            };
            if !p.legacy {
                for range in p.ranges.iter().rev() {
                    let bytes = crate::utf16_range(&draft.body, range.location, range.length)
                        .ok_or("参数无效。")?;
                    draft
                        .body
                        .replace_range(bytes, &field(&definition, anonymous));
                }
            }
            draft
                .parameters
                .retain(|p| nfc(&p.key) != nfc(&definition.key));
            draft.parameters.push(definition);
            check = true;
            status = Some("参数设置已更新，保存后生效。".into());
        }
        "convert_brackets" => {
            if draft.review_state.is_some() {
                return Err("待处理条目请先完成语法核对。".into());
            }
            if draft.syntax != Syntax::Standard {
                return Err("请先明确切换到模板及动态字段语法。".into());
            }
            let matches = find_bracket_placeholders(&draft.body);
            if !matches.is_empty() {
                let count = matches.len();
                for (start, end, name) in matches.iter().rev() {
                    let replacement = format!("{{argument name={}}}", parser::quoted(name));
                    draft.body.replace_range(*start..*end, &replacement);
                }
                draft.body_type = BodyType::Template;
                for (_, _, name) in matches {
                    let key = format!("n:{name}");
                    if !draft.parameters.iter().any(|p| nfc(&p.key) == nfc(&key)) {
                        draft.parameters.push(Parameter {
                            key,
                            name,
                            is_required: true,
                            default_value: None,
                            options: vec![],
                        });
                    }
                }
                check = true;
                status = Some(format!("已将 {count} 处占位符转为可填参数，保存后生效。"));
            }
        }
        _ => return Err("unknown_editor_action".into()),
    }
    let parse_changed = check
        || matches!(
            args["action"].as_str(),
            Some("new" | "body" | "type" | "standard" | "plain" | "enable")
        );
    let parsed = parse_changed.then(|| draft.parsed(false));
    if check {
        let parsed = parsed.as_ref().expect("checked edits require a parse");
        if let Some(error) = parsed.diagnostics.iter().find(|d| d.severity == "error") {
            return Err(error.message.clone());
        }
    }
    Ok(Edit {
        draft,
        parsed,
        status,
        caret,
    })
}

fn bracket_names(body: &str) -> Vec<String> {
    let mut names = Vec::new();
    for (_, _, name) in find_bracket_placeholders(body) {
        if !case_contains(&names, &name) {
            names.push(name);
        }
    }
    names
}

fn presentation(draft: &Entry, diagnostics: bool) -> Value {
    let trigger = trim(draft.trigger.as_deref().unwrap_or_default());
    let valid = automatic_valid(trigger);
    let status = match draft.invocation_mode {
        Invocation::Automatic => json!({"automatic":{"_0":trigger}}),
        Invocation::Candidate => json!({"candidate":{"_0":trigger}}),
        Invocation::SearchOnly => {
            let candidate = format!(";{trigger}");
            let suggestion =
                (!trigger.is_empty() && !valid && automatic_valid(&candidate)).then_some(candidate);
            json!({"searchOnly":{"suggestion":suggestion}})
        }
    };
    let advanced = draft.invocation_mode == Invocation::Candidate
        || (draft.invocation_mode == Invocation::Automatic
            && draft.expansion_mode != Expansion::Immediate)
        || draft.syntax == Syntax::LegacyDoubleBraces
        || draft.tags.iter().any(|t| t != "示例")
        || draft.exposed_to_agents == Some(true)
        || draft.review_state.is_some();
    json!({"triggerStatus":status,"automaticValid":valid,"hasAdvancedSettings":advanced,
        "showPreviewSection":draft.body_type==BodyType::Template||diagnostics})
}

pub struct Editor {
    library: Library,
    draft: Entry,
    parsed: parser::Parsed,
}
impl Editor {
    pub(super) fn new(args: Value) -> Result<Self> {
        let mut draft = Entry::new(
            crate::storage::host::next_uuid_v4(),
            String::new(),
            String::new(),
        );
        if let Some(category) = args.get("category") {
            draft.category = decode(category.clone())?;
        }
        Ok(Self {
            library: Library::default(),
            parsed: draft.parsed(false),
            draft,
        })
    }

    fn unsaved(&self) -> bool {
        let draft = &self.draft;
        if let Some(saved) = self.library.entries.iter().find(|e| e.id == draft.id) {
            return saved != draft;
        }
        !draft.title.is_empty()
            || !draft.body.is_empty()
            || draft.trigger.is_some()
            || !draft.tags.is_empty()
            || draft.is_pinned
    }

    fn snapshot(&self) -> Value {
        let names = if self.draft.syntax == Syntax::Standard && self.draft.review_state.is_none() {
            bracket_names(&self.draft.body)
        } else {
            vec![]
        };
        let issues = if self.draft.review_state.is_some() {
            self.draft.import_compatibility()
        } else {
            vec![]
        };
        let mut overrides = json!({});
        if self.draft.review_state.is_some() && self.draft.import_source.is_some() {
            overrides[UNSUPPORTED] = json!(PENDING_UNSUPPORTED);
        }
        json!({"draft":self.draft,"diagnosticOverrides":overrides,"parsed":self.parsed,"unsaved":self.unsaved(),"brackets":names,
            "issues":issues,"presentation":presentation(&self.draft,!self.parsed.diagnostics.is_empty())})
    }

    pub(super) fn event(&mut self, event: &str, mut args: Value) -> Result<Value> {
        match event {
            "snapshot" => Ok(self.snapshot()),
            "library" => {
                self.library = decode(args["library"].take())?;
                Ok(
                    json!({"tags":tags(&self.library.entries),"unsaved":self.unsaved(),
                    "count":enable_automatic_entries(&self.library).enabled_count}),
                )
            }
            "filter" => {
                let entries = filtered(
                    &self.library.entries,
                    args["query"].as_str().unwrap_or_default(),
                    args["tag"].as_str(),
                    args["promptOnly"] == true,
                );
                Ok(json!(entries.iter().map(|e| &e.id).collect::<Vec<_>>()))
            }
            "select" | "replace" => {
                self.draft = if event == "select" {
                    self.library
                        .entries
                        .iter()
                        .find(|e| args["id"] == e.id)
                        .cloned()
                        .ok_or("missing_entry")?
                } else {
                    decode(args["draft"].take())?
                };
                self.parsed = self.draft.parsed(false);
                Ok(self.snapshot())
            }
            "edit" => {
                let edit = edit(self.draft.clone(), &args)?;
                self.draft = edit.draft;
                if let Some(parsed) = edit.parsed {
                    self.parsed = parsed;
                }
                let mut view = self.snapshot();
                view["caret"] = json!(edit.caret);
                view["status"] = json!(edit.status);
                Ok(view)
            }
            "render" => super::render_args(&self.parsed, &args),
            "editor_save" => save_plan(self.library.clone(), self.draft.clone(), &self.parsed),
            "editor_enable_automatic_all" => automatic_plan(&self.library),
            "editor_starter_pack" => {
                starter_pack(self.library.clone(), decode(args["ids"].take())?)
            }
            _ => Err("invalid_event".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_at_utf16_handles_append_replace_chinese_emoji_and_invalid_ranges() {
        let mut body = "中😀尾".to_owned();
        assert_eq!(insert_at_utf16(&mut body, None, "{clipboard}").unwrap(), 15);
        assert_eq!(body, "中😀尾{clipboard}");

        let mut mid = "中😀尾".to_owned();
        assert_eq!(insert_at_utf16(&mut mid, Some([3, 0]), "新").unwrap(), 4);
        assert_eq!(mid, "中😀新尾");

        let mut replaced = "中😀尾".to_owned();
        assert_eq!(
            insert_at_utf16(&mut replaced, Some([1, 2]), "字").unwrap(),
            2
        );
        assert_eq!(replaced, "中字尾");

        let mut split = "中😀尾".to_owned();
        assert_eq!(
            insert_at_utf16(&mut split, Some([2, 0]), "x").unwrap_err(),
            "插入位置无效。"
        );
        assert_eq!(split, "中😀尾");
        assert_eq!(
            insert_at_utf16(&mut split, Some([1, 1]), "x").unwrap_err(),
            "插入位置无效。"
        );
        assert_eq!(
            insert_at_utf16(&mut split, Some([5, 0]), "x").unwrap_err(),
            "插入位置无效。"
        );
    }

    #[test]
    fn find_bracket_placeholders_excludes_markdown_checkboxes_tags_and_invalid_shapes() {
        let forty = "甲".repeat(40);
        let forty_one = "乙".repeat(41);
        let body = format!(
            concat!(
                "[姓名] [ 主题 ] [{forty}] [{forty_one}] [] [ ] [x] [X] ",
                "[文档](https://example.com/a(b)) ",
                "[参考][ref1] [折叠][] ",
                "{{[legacy]}} {{argument name=\"a}}b\" default=\"[inside]\"}} ",
                "[a\nb] [a{{b] [a}}b] [a\"b] [a\\b] [外[内]]\n",
                "[ref]: https://example.com\n",
                "  [ref2]: /docs\n",
                "正文 [结尾] (说明)"
            ),
            forty = forty,
            forty_one = forty_one
        );
        let found = find_bracket_placeholders(&body);
        let names: Vec<&str> = found.iter().map(|(_, _, n)| n.as_str()).collect();
        assert_eq!(names, vec!["姓名", "主题", forty.as_str(), "内", "结尾"]);
        for (start, end, _) in found {
            assert!(body[start..end].starts_with('['));
            assert!(body[start..end].ends_with(']'));
        }
    }
}
