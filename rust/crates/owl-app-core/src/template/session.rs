//! Ephemeral template sessions. No platform callbacks or storage on the event path.
use super::library::{automatic_index, AutomaticNode, Entry, Expansion};
use super::parser::{self, Diagnostic, Evaluation, Parsed, TemporalFact};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use unicode_segmentation::UnicodeSegmentation;

pub enum Session {
    Import(Box<super::import::ReviewSession>),
    Picker(Box<super::picker::Picker>),
    Editor(Box<super::editor::Editor>),
    AutomaticExpansion(AutomaticExpansion),
    Invocation(Box<Invocation>),
}

impl Session {
    pub fn create(kind: &str, args: Value) -> Result<Self, String> {
        match kind {
            "raycastImport" => Ok(Self::Import(Box::new(super::import::ReviewSession::new(
                args,
            )?))),
            "templatePicker" => Ok(Self::Picker(Box::new(super::picker::Picker::new(args)?))),
            "templateEditor" => Ok(Self::Editor(Box::new(super::editor::Editor::new(args)?))),
            "automaticExpansion" => Ok(Self::AutomaticExpansion(AutomaticExpansion::new())),
            "invocation" => Ok(Self::Invocation(Box::new(Invocation::new(args)?))),
            _ => Err("invalid_request".into()),
        }
    }

    pub fn event(&mut self, event: &str, args: Value) -> Result<Value, String> {
        match self {
            Self::AutomaticExpansion(engine) => engine.event(event, args),
            Self::Editor(state) => state.event(event, args),
            Self::Picker(state) => state.event(event, args),
            Self::Import(state) => state.event(event, args),
            Self::Invocation(invocation) => invocation.event(event, args),
        }
    }
}

#[derive(PartialEq)]
struct Target {
    session: u64,
    ascii: bool,
    schema: String,
    bundle: String,
}

impl Target {
    fn matches_invocation(&self, args: &Value) -> bool {
        // A sheet may detach IMK until host delivery rebinds the original application.
        // Explicit null means detached. A different live app permanently retires the match.
        args["session"].as_u64() == Some(self.session)
            && args["ascii"].as_bool() == Some(self.ascii)
            && args["schema"] == self.schema
            && (args.get("bundle") == Some(&Value::Null)
                || args["bundle"]
                    .as_str()
                    .is_some_and(|id| id.to_lowercase() == self.bundle))
    }

    fn read(args: &Value) -> Option<Self> {
        Some(Self {
            session: args["session"].as_u64()?,
            ascii: args["ascii"].as_bool()?,
            schema: args["schema"].as_str()?.into(),
            bundle: args["bundle"].as_str()?.to_lowercase(),
        })
    }
}

struct Recognition {
    buffer: String,
    path: Vec<usize>,
    target: Target,
    revision: u64,
}

impl Recognition {
    fn restore(self, consume: bool, stale: bool) -> Value {
        json!({"kind":"restore", "text":self.buffer, "consume":consume,
               "replay":!stale && self.buffer.len() == 1})
    }
}

struct InvocationLease {
    entry_id: String,
    target: Target,
}

/// Cohesive automatic-expansion engine owning the published trie, bundle policy,
/// per-entry versions, active preedit recognitions, and one-way invocation leases.
pub struct AutomaticExpansion {
    revision: u64,
    enabled: bool,
    disabled: BTreeSet<String>,
    nodes: Vec<AutomaticNode>,
    entries: BTreeMap<String, Value>,
    versions: BTreeMap<String, u64>,
    recognitions: BTreeMap<u64, Recognition>,
    next_invocation_token: u64,
    invocations: BTreeMap<u64, InvocationLease>,
}

impl AutomaticExpansion {
    fn new() -> Self {
        Self {
            revision: 0,
            enabled: false,
            disabled: BTreeSet::new(),
            nodes: vec![AutomaticNode::default()],
            entries: BTreeMap::new(),
            versions: BTreeMap::new(),
            recognitions: BTreeMap::new(),
            next_invocation_token: 0,
            invocations: BTreeMap::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    fn prefixes(&self) -> Vec<String> {
        self.nodes[0]
            .children
            .keys()
            .filter_map(|k| k.parse::<u8>().ok())
            .map(|b| (b as char).to_string())
            .collect()
    }

    fn snapshot(&self) -> Value {
        json!({
            "revision": self.revision,
            "enabled": self.enabled,
            "empty": self.is_empty(),
            "prefixes": self.prefixes(),
            "disabled": self.disabled,
        })
    }

    fn allows_bundle(&self, bundle: Option<&str>) -> bool {
        self.enabled
            && !self.is_empty()
            && bundle
                .is_some_and(|id| !id.is_empty() && !self.disabled.contains(&id.to_lowercase()))
    }

    fn publish(&mut self, args: Value) -> Result<Value, String> {
        let entries: Vec<Entry> =
            serde_json::from_value(args["entries"].clone()).map_err(|_| "invalid_request")?;
        let raw_disabled: Vec<String> =
            serde_json::from_value(args["disabled"].clone()).map_err(|_| "invalid_request")?;
        let next_nodes = automatic_index(&entries)?;
        let next_entries: BTreeMap<String, Value> = entries
            .into_iter()
            .map(|e| (e.id.clone(), json!(e)))
            .collect();

        self.revision = self.revision.wrapping_add(1);
        for id in self.entries.keys().chain(next_entries.keys()) {
            if self.entries.get(id) != next_entries.get(id) {
                self.versions.insert(id.clone(), self.revision);
            }
        }
        self.entries = next_entries;
        self.nodes = next_nodes;

        let enabled = args["enabled"] == true;
        let disabled: BTreeSet<String> =
            raw_disabled.into_iter().map(|s| s.to_lowercase()).collect();
        if self.enabled != enabled || self.disabled != disabled {
            self.invocations.clear();
        } else {
            // Unrelated edits leave a preview usable. Changing its entry even once retires it.
            self.invocations
                .retain(|_, lease| self.versions.get(&lease.entry_id) != Some(&self.revision));
        }
        self.enabled = enabled;
        self.disabled = disabled;
        Ok(self.snapshot())
    }

    fn mark(&mut self, owner: u64, rec: Recognition) -> Value {
        let result = json!({"kind":"mark", "text":rec.buffer});
        self.recognitions.insert(owner, rec);
        result
    }

    fn step(&mut self, args: Value) -> Result<Value, String> {
        let owner = args["owner"].as_u64().ok_or("invalid_request")?;
        let input = args["input"].as_str().unwrap_or("");
        let text = args["text"].as_str().unwrap_or("");
        let target = Target::read(&args);
        let engine = &args["engine"];
        let idle = engine["valid"] == true && engine["input"] == "";
        let byte = match text.as_bytes() {
            [b] => Some(*b),
            _ => None,
        };
        let child = |node: usize| self.nodes[node].children.get(&byte?.to_string()).copied();

        let Some(mut rec) = self.recognitions.remove(&owner) else {
            if input != "text"
                || !idle
                || engine["preedit"] != ""
                || engine["candidates"] != 0
                || engine["preview"] != ""
                || !self.allows_bundle(args["bundle"].as_str())
            {
                return Ok(json!({"kind":"pass"}));
            }
            let (Some(target), Some(next)) = (target, child(0)) else {
                return Ok(json!({"kind":"pass"}));
            };
            return Ok(self.mark(
                owner,
                Recognition {
                    buffer: text.into(),
                    path: vec![next],
                    target,
                    revision: self.revision,
                },
            ));
        };
        // Publication replaces the trie. Never follow an old path into the new nodes.
        if rec.revision != self.revision || target.as_ref() != Some(&rec.target) || !idle {
            return Ok(rec.restore(false, true));
        }
        match input {
            "backspace" => {
                rec.buffer.pop();
                rec.path.pop();
                return Ok(if rec.path.is_empty() {
                    json!({"kind":"clear"})
                } else {
                    self.mark(owner, rec)
                });
            }
            "escape" | "interrupt" => return Ok(rec.restore(input == "escape", false)),
            "text" => {}
            _ => return Err("invalid_event".into()),
        }

        let node = *rec.path.last().expect("active trigger has a prefix");
        let (entry, delimiter) = if let Some(next) = child(node) {
            rec.buffer.push_str(text);
            rec.path.push(next);
            let Some(entry) = self.nodes[next]
                .entry
                .as_ref()
                .filter(|e| e.expansion_mode == Expansion::Immediate)
            else {
                return Ok(self.mark(owner, rec));
            };
            (entry, None)
        } else if matches!(
            text,
            " " | "\t" | "\n" | "," | "." | "?" | "!" | ":" | "，" | "。" | "？" | "！" | "："
        ) {
            let Some(entry) = self.nodes[node]
                .entry
                .as_ref()
                .filter(|e| e.expansion_mode != Expansion::Immediate)
            else {
                return Ok(rec.restore(false, false));
            };
            (entry, Some(text))
        } else {
            let consume = rec.buffer.len() > 1
                && byte.is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
            if consume {
                rec.buffer.push_str(text);
            }
            return Ok(rec.restore(consume, false));
        };

        self.next_invocation_token = self.next_invocation_token.wrapping_add(1);
        let token = self.next_invocation_token;
        self.invocations.insert(
            token,
            InvocationLease {
                entry_id: entry.id.clone(),
                target: rec.target,
            },
        );
        let trigger = rec.buffer;
        // Immediate triggers are ASCII and their final key has never been marked.
        let marked = if delimiter.is_none() {
            &trigger[..trigger.len() - 1]
        } else {
            &trigger
        };
        let suffix = delimiter.unwrap_or("");
        let trailing = if entry.expansion_mode == Expansion::DelimiterKeep {
            suffix
        } else {
            ""
        };
        Ok(json!({"kind":"invoke", "entry":entry, "token":token,
                  "original":format!("{trigger}{suffix}"), "marked":marked, "trailing":trailing}))
    }

    fn event(&mut self, event: &str, args: Value) -> Result<Value, String> {
        match event {
            "publish" => self.publish(args),
            "empty" => Ok(json!(self.is_empty())),
            "allows" => Ok(json!(self.allows_bundle(args["bundle"].as_str()))),
            "step" => self.step(args),
            "take_pending" => {
                let owner = args["owner"].as_u64().ok_or("invalid_request")?;
                let text = self
                    .recognitions
                    .remove(&owner)
                    .map(|r| r.buffer)
                    .unwrap_or_default();
                Ok(json!(text))
            }
            "check_invocation" => {
                let Some(token) = args["token"].as_u64() else {
                    return Ok(json!(false));
                };
                let valid = args["live"] == true
                    && self
                        .invocations
                        .get(&token)
                        .is_some_and(|lease| lease.target.matches_invocation(&args));
                if !valid {
                    self.invocations.remove(&token);
                }
                Ok(json!(valid))
            }
            "release_invocation" => {
                if let Some(token) = args["token"].as_u64() {
                    self.invocations.remove(&token);
                }
                Ok(json!(true))
            }
            "entry_binding" => {
                let id = args["id"].as_str().unwrap_or("").to_uppercase();
                let version = self.versions.get(&id).copied().unwrap_or(0);
                let selected = serde_json::from_value::<Entry>(args["entry"].clone())
                    .map_err(|_| "invalid_request")?;
                // Unregistered synthetic entries work until the ID has been published.
                let matches = self
                    .entries
                    .get(&id)
                    .map_or(version == 0, |e| json!(selected) == *e);
                Ok(json!({"version": version.to_string(), "matches": matches.to_string()}))
            }
            _ => Err("invalid_event".into()),
        }
    }
}

pub struct Invocation {
    parsed: Parsed,
    legacy: bool,
    body: String,
    trailing: String,
    preview: bool,
    context: Option<Value>,
    context_failed: bool,
    allow_empty: bool,
    started: bool,
    phase: String,
    dispatched: bool,
    result: Value,
    generation: u64,
    binding: Value,
    valid: bool,
    invalidated: bool,
}

impl Invocation {
    fn new(args: Value) -> Result<Self, String> {
        Ok(Self {
            parsed: serde_json::from_value(args["parsed"].clone())
                .map_err(|_| "invalid_request")?,
            legacy: args["legacy"] == true,
            body: args["body"].as_str().unwrap_or("").into(),
            trailing: args["trailing"].as_str().unwrap_or("").into(),
            preview: args["preview"] == true,
            context: None,
            context_failed: false,
            allow_empty: false,
            started: false,
            phase: "awaiting".into(),
            dispatched: false,
            result: Value::Null,
            generation: 0,
            binding: expected_binding(args["binding"].clone()),
            valid: true,
            invalidated: false,
        })
    }

    fn awaiting(&self) -> bool {
        self.phase == "awaiting" && self.valid
    }

    fn evaluate(&self, values: Value) -> Evaluation {
        if !self.awaiting() {
            return Evaluation {
                preview_text: self.result["text"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.body.clone() + &self.trailing),
                diagnostics: vec![Diagnostic {
                    severity: "error".into(),
                    range: Default::default(),
                    message: "本次调用已结束，请重新调用模板。".into(),
                }],
                missing_keys: vec![],
                needs_empty_clipboard_decision: false,
                cursor_offset: None,
            };
        }
        if self.context_failed {
            let mut diagnostics = self.parsed.diagnostics.clone();
            diagnostics.push(Diagnostic {
                severity: "error".into(),
                range: Default::default(),
                message: "模板数据超出处理范围或无法读取，请缩短内容后重试。".into(),
            });
            return Evaluation {
                preview_text: self.body.clone() + &self.trailing,
                diagnostics,
                missing_keys: vec![],
                needs_empty_clipboard_decision: false,
                cursor_offset: None,
            };
        }
        let values = self
            .parsed
            .parameters
            .iter()
            .filter_map(|p| {
                values[if self.legacy { &p.name } else { &p.key }]
                    .as_str()
                    .map(|v| (p.key.clone(), v.into()))
            })
            .collect();
        let context = self.context.as_ref().unwrap_or(&Value::Null);
        let temporal: BTreeMap<String, TemporalFact> =
            serde_json::from_value(context["temporal"].clone()).unwrap_or_default();
        let mut result = parser::render(
            &self.parsed,
            &values,
            context["clipboard"].as_str().unwrap_or("notRequested"),
            context["clipboard_text"].as_str(),
            self.allow_empty,
            &temporal,
        );
        let ready = is_ready(&result);
        result.preview_text.push_str(&self.trailing);
        if ready
            && result
                .cursor_offset
                .is_some_and(|offset| !boundary(&result.preview_text, offset))
        {
            result.diagnostics.push(Diagnostic {
                severity: "error".into(),
                range: Default::default(),
                message: "光标位置与保留的分隔符组成同一字符，请调整模板。".into(),
            });
        }
        result
    }

    fn event(&mut self, event: &str, args: Value) -> Result<Value, String> {
        let accepted = match event {
            "awaiting" => return Ok(json!(self.awaiting())),
            "invalidated" => return Ok(json!(self.invalidated)),
            "fail" => {
                // A native fact that cannot cross the ABI is a visible evaluation error,
                // not cancellation. Keep presentation/cancellation available and never
                // recapture or silently truncate that context into a deliverable result.
                if self.awaiting() && self.context.is_none() {
                    self.context_failed = true;
                    true
                } else {
                    false
                }
            }
            "evaluate" => return Ok(json!(self.evaluate(args["values"].clone()))),
            "initial" => {
                return Ok(json!(self
                    .parsed
                    .parameters
                    .iter()
                    .filter_map(|p| self.parsed.initial_values.get(&p.key).map(|v| (
                        if self.legacy {
                            p.name.clone()
                        } else {
                            p.key.clone()
                        },
                        v.clone()
                    )))
                    .collect::<BTreeMap<_, _>>()))
            }
            "needs_context" => {
                return Ok(json!(
                    self.awaiting()
                        && !self.context_failed
                        && self.context.is_none()
                        && !self
                            .parsed
                            .diagnostics
                            .iter()
                            .any(|d| d.severity == "error")
                ))
            }
            "freeze" => {
                if self.awaiting() && self.context.is_none() {
                    self.context = Some(args);
                    true
                } else {
                    false
                }
            }
            "empty" => {
                if self.awaiting()
                    && self.context.as_ref().is_some_and(|c| {
                        matches!(c["clipboard"].as_str(), Some("empty" | "nonText"))
                            || (c["clipboard"] == "text" && c["clipboard_text"] == "")
                    })
                {
                    self.allow_empty = true;
                    true
                } else {
                    false
                }
            }
            "allow_empty" => return Ok(json!(self.allow_empty)),
            "start" => {
                if self.awaiting() && !self.started {
                    self.started = true;
                    true
                } else {
                    false
                }
            }
            "immediate" => {
                let result = self.evaluate(args["values"].clone());
                return Ok(json!(
                    !self.preview
                        && self.parsed.parameters.is_empty()
                        && result.diagnostics.is_empty()
                        && is_ready(&result)
                ));
            }
            "prepare" => {
                return Ok(json!(
                    self.awaiting()
                        && !self
                            .parsed
                            .diagnostics
                            .iter()
                            .any(|d| d.severity == "error")
                ))
            }
            "confirm" => {
                let evaluation = self.evaluate(args["values"].clone());
                if self.awaiting() && is_ready(&evaluation) {
                    self.phase = "delivering".into();
                    self.generation += 1;
                    self.result = json!({"text":evaluation.preview_text,"cursorOffset":evaluation.cursor_offset});
                    self.context = None;
                    true
                } else {
                    false
                }
            }
            "dispatch" => {
                if self.phase == "delivering" && self.valid && !self.dispatched {
                    self.dispatched = true;
                    true
                } else {
                    false
                }
            }
            "pending" => {
                return Ok(json!(
                    self.phase == "delivering" && self.valid && !self.dispatched
                ))
            }
            "complete" => {
                if self.phase == "delivering"
                    && args["generation"].as_u64() == Some(self.generation)
                    && self.valid
                {
                    self.phase = "completed".into();
                    true
                } else {
                    false
                }
            }
            "cancel" => {
                if self.phase == "awaiting" || (self.phase == "delivering" && !self.dispatched) {
                    self.phase = "cancelled".into();
                    self.generation += 1;
                    self.context = None;
                    true
                } else {
                    false
                }
            }
            "binding" => {
                self.valid &= args == self.binding;
                if !self.valid {
                    self.context = None;
                    if self.phase == "awaiting" || self.phase == "delivering" {
                        self.phase = "cancelled".into();
                        self.invalidated = true;
                        self.generation += 1;
                    }
                }
                return Ok(json!(self.valid));
            }
            "snapshot" => {
                return Ok(
                    json!({"phase":self.phase,"result":self.result,"generation":self.generation}),
                )
            }
            _ => return Err("invalid_event".into()),
        };
        Ok(json!(accepted))
    }
}

fn is_ready(e: &Evaluation) -> bool {
    parser::ready(
        &e.diagnostics
            .iter()
            .map(|d| d.severity.clone())
            .collect::<Vec<_>>(),
        e.missing_keys.len(),
        e.needs_empty_clipboard_decision,
    )
}

fn boundary(text: &str, offset: usize) -> bool {
    let mut units = 0;
    if offset == 0 {
        return true;
    }
    for g in text.graphemes(true) {
        units += g.encode_utf16().count();
        if units == offset {
            return true;
        }
        if units > offset {
            return false;
        }
    }
    false
}

fn expected_binding(mut facts: Value) -> Value {
    if let Some(map) = facts.as_object_mut() {
        if map.contains_key("matches") {
            map.insert("matches".into(), json!("true"));
        }
    }
    facts
}

#[cfg(test)]
mod projection_tests {
    use super::*;
    use crate::AppSession;

    #[test]
    fn editor_keeps_last_accepted_draft_and_renders_cached_parse() {
        let mut editor = AppSession::create("templateEditor", json!({})).unwrap();
        let edit = |action: &str, text: &str| json!({"action":action,"text":text});
        let view = editor.event("edit", edit("trigger", "abc")).unwrap();
        assert_eq!(
            view["presentation"]["triggerStatus"]["searchOnly"]["suggestion"],
            ";abc"
        );
        editor.event("edit", edit("body", "😀")).unwrap();
        assert!(editor
            .event(
                "edit",
                json!({"action":"dynamic","range":[1,0],"text":"{cursor}"})
            )
            .is_err());
        let view = editor.event("snapshot", json!({})).unwrap();
        assert_eq!(view["draft"]["body"], "😀");
        assert_eq!(view["unsaved"], true);
        assert_eq!(
            editor
                .event("render", json!({"values":{},"temporal":{}}))
                .unwrap()["previewText"],
            "😀"
        );
    }

    #[test]
    fn picker_clamps_against_cached_matches() {
        let rows = json!([
            {"id":"1","display":"A","searchText":"Alpha"},
            {"id":"2","display":"B","searchText":"Beta"}
        ]);
        let mut picker = AppSession::create("templatePicker", json!({"rows":rows})).unwrap();
        assert_eq!(
            picker.event("query", json!({"query":"bet"})).unwrap()["visible"],
            json!([1])
        );
        assert_eq!(
            picker.event("move", json!({"delta":10})).unwrap()["selection"],
            0
        );
        assert_eq!(
            picker.event("query", json!({"query":"missing"})).unwrap()["selection"],
            -1
        );
    }

    #[test]
    fn import_reassesses_selection_and_preserves_identity() {
        let bytes = br#"[{"name":"A","text":"a"},{"name":"A","text":"a"}]"#.to_vec();
        let args = json!({"baseline":{"formatVersion":1,"entries":[]},"bytes":bytes});
        let mut review = AppSession::create("raycastImport", args).unwrap();
        let view = review.event("snapshot", json!({})).unwrap();
        assert_eq!(view["assessment"]["selectedIndices"], json!([0]));
        let next = review
            .event("select", json!({"index":0,"selected":false}))
            .unwrap();
        assert_eq!(next["assessment"]["duplicates"], json!({}));
        review
            .event("select", json!({"index":1,"selected":true}))
            .unwrap();
        let plan = review.event("commit", json!({})).unwrap();
        assert_eq!(plan["additions"][0]["id"], view["rows"][1]["entry"]["id"]);
    }
}
