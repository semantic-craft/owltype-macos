//! Host delivery owns the two write slots, binding lifetime and UTF-16 cursor intent.
//! The native adapter supplies observations and executes effects; no platform callbacks here.
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

type Range = [u64; 2];
fn range(v: &Value) -> Option<Range> {
    let r: Range = serde_json::from_value(v.clone()).ok()?;
    (r[0] < i64::MAX as u64 && r[1] < i64::MAX as u64 && r[0].checked_add(r[1])? < i64::MAX as u64)
        .then_some(r)
}
fn end(r: Range) -> Range {
    [r[0] + r[1], 0]
}
fn inserted(text: &str, base: u64) -> Option<Range> {
    range(&json!([base, text.encode_utf16().count()]))
}
fn boundary(text: &str, offset: u64) -> bool {
    let mut n = 0;
    if offset == 0 {
        return true;
    }
    for s in text.graphemes(true) {
        n += s.encode_utf16().count() as u64;
        if n == offset {
            return true;
        }
    }
    false
}
fn no_mark(f: &Value) -> bool {
    f["marked"][0].as_u64() == Some(i64::MAX as u64)
        || range(&f["marked"]).is_some_and(|r| r[1] == 0)
}
fn outcome(s: &str) -> Value {
    json!({"outcome":s})
}

#[derive(Default)]
pub struct Delivery {
    source: Option<Value>,
    invalid: bool,
    reserved: bool,
    dispatched: bool,
    write_pending: Option<String>,
    immediate: bool,
    preparation: Option<String>,
    committed: Option<Range>,
    presenting: bool,
    suspended: bool,
    result: Option<Value>,
    origin: Option<Range>,
    revision: u64,
    selection: Option<Range>,
    preparation_pending: bool,
    verify_pending: bool,
    move_pending: bool,
    effect_pending: Option<String>,
    selection_required: bool,
    selection_set_pending: bool,
    selection_poll_pending: bool,
    selection_remaining: u32,
    selection_token: u64,
}
impl Delivery {
    pub fn new(args: Value) -> Self {
        let source = args.get("source").filter(|s| !s.is_null()).cloned();
        let committed = source
            .as_ref()
            .filter(|s| s["committed"] == true)
            .and_then(|s| range(&s["range"]));
        Self {
            source,
            committed,
            preparation: committed.map(|_| "ready".into()),
            immediate: true,
            ..Self::default()
        }
    }
    fn ready(&self, f: &Value) -> bool {
        !self.invalid && !self.reserved && f["sourceValid"] == true && f["rejection"].is_null()
    }
    fn valid(&self, f: &Value) -> bool {
        !self.invalid && f["sourceValid"] == true && f["rejection"].is_null()
    }
    fn confirmed(&self, text: &str, r: Range, f: &Value) -> bool {
        self.valid(f)
            && f["ranges"] == true
            && f["text"].as_str() == Some(text)
            && range(&f["selection"]) == Some(end(r))
            && no_mark(f)
    }
    fn owns(&self, f: &Value) -> bool {
        let Some(s) = &self.source else {
            return false;
        };
        let Some(r) = range(&s["range"]) else {
            return false;
        };
        let text = s["marked"].as_str().unwrap_or("");
        self.ready(f)
            && f["ranges"] == true
            && !text.is_empty()
            && text.encode_utf16().count() as u64 == r[1]
            && range(&f["marked"]) == Some(r)
            && range(&f["selection"]) == Some(end(r))
            && f["text"] == s["marked"]
    }
    fn original_matches(&self, f: &Value, selected: bool) -> bool {
        let Some(r) = self.committed else {
            return false;
        };
        self.valid(f)
            && f["ranges"] == true
            && f["replace"] == true
            && no_mark(f)
            && range(&f["selection"]) == Some(if selected { r } else { end(r) })
            && self
                .source
                .as_ref()
                .is_some_and(|s| f["text"] == s["original"])
    }
    fn wait_for_selection(&mut self) -> Value {
        self.selection_token = self.selection_token.wrapping_add(1);
        self.selection_poll_pending = true;
        json!({"action":"wait_selection", "token":self.selection_token, "origin":self.origin})
    }
    fn selection_failure(&mut self, reason: &str) -> Value {
        self.invalid = true;
        self.selection_poll_pending = false;
        self.effect_pending = None;
        outcome(reason)
    }
    fn poll_selection(&mut self, f: &Value) -> Value {
        if !self.selection_poll_pending || f["token"].as_u64() != Some(self.selection_token) {
            return json!({"ignored":true});
        }
        // Consume this callback before examining facts or authorizing any subsequent effect.
        self.selection_poll_pending = false;
        if self.invalid || f["sourceValid"] != true || f["revision"].as_u64() != Some(self.revision)
        {
            return self.selection_failure("targetChanged");
        }
        if let Some(reason) = f["rejection"]
            .as_str()
            .filter(|s| *s != "unverifiableTarget")
        {
            return self.selection_failure(reason);
        }
        if self.original_matches(f, true) {
            self.effect_pending = Some("result".into());
            return json!({"action":"insert", "origin":self.origin});
        }
        let r = self.committed.unwrap();
        let changed_selection = range(&f["selection"]).is_some_and(|s| s != r && s != end(r));
        let changed_text = f
            .get("text")
            .is_some_and(|t| Some(t) != self.source.as_ref().map(|s| &s["original"]));
        if changed_selection || changed_text || (f["ranges"] == true && !no_mark(f)) {
            return self.selection_failure("targetChanged");
        }
        if self.selection_remaining == 0 {
            return self.selection_failure("selectionNotPrepared");
        }
        self.selection_remaining -= 1;
        self.wait_for_selection()
    }
    pub fn event(&mut self, event: &str, f: Value) -> Result<Value, String> {
        Ok(match event {
            "invalid" => json!(self.invalid),
            "reserved" => json!(self.reserved),
            "immediate" => json!(self.immediate),
            "end_immediate" => {
                self.immediate = false;
                json!(true)
            }
            "invalidate" => {
                self.invalid = true;
                self.presenting = false;
                self.suspended = false;
                json!(true)
            }
            "ready" => json!(self.ready(&f)),
            "restore" => json!(
                self.source.is_none()
                    || (!self.invalid && f["sourceValid"] == true && f["canRestore"] == true)
            ),
            "presentation" => {
                let allowed = self.source.is_some()
                    && self.preparation.as_deref() == Some("ready")
                    && !self.invalid;
                if allowed {
                    self.presenting = f["active"] == true;
                }
                json!(allowed)
            }
            "application" => {
                if f["original"] != true && f["presentation"] != true {
                    self.invalid = true;
                }
                json!(true)
            }
            "deactivate" => {
                self.suspended = self.preparation.as_deref() == Some("ready")
                    && !self.invalid
                    && f["canRestore"] == true
                    && (self.presenting || f["presentationFocused"] == true);
                if !self.suspended {
                    self.invalid = true;
                }
                json!(true)
            }
            "activate" => {
                if !self.suspended
                    || f["sourceValid"] != true
                    || (!f["rejection"].is_null() && f["rejection"] != "unverifiableTarget")
                {
                    self.invalid = true;
                }
                self.suspended = false;
                json!(true)
            }
            "read_range" => {
                if let Some(r) = self.committed {
                    json!(r)
                } else if let Some(s) = &self.source {
                    s["range"].clone()
                } else {
                    f["marked"].clone()
                }
            }
            "prepare" => {
                if self.source.is_none() {
                    return Ok(outcome("ready"));
                }
                if let Some(p) = &self.preparation {
                    return Ok(outcome(p));
                }
                if !self.owns(&f) {
                    self.invalid = true;
                    self.preparation = Some("originalNotPreserved".into());
                    outcome("originalNotPreserved")
                } else {
                    self.preparation = Some("originalAttemptedUnverified".into());
                    self.preparation_pending = true;
                    self.effect_pending = Some("original".into());
                    self.revision = f["revision"].as_u64().unwrap_or(0);
                    let s = self.source.as_ref().unwrap();
                    json!({"text":s["original"],"origin":s["range"]})
                }
            }
            "prepared" => {
                if !self.preparation_pending {
                    return Ok(json!({"ignored":true}));
                }
                self.preparation_pending = false;
                let s = self.source.as_ref().ok_or("invalid_event")?;
                let text = s["original"].as_str().unwrap_or("");
                let r = range(&s["range"]).and_then(|r| inserted(text, r[0]));
                if self.ready(&f)
                    && f["revision"].as_u64() == Some(self.revision)
                    && r.is_some_and(|r| self.confirmed(text, r, &f))
                {
                    self.committed = r;
                    self.preparation = Some("ready".into());
                    outcome("ready")
                } else {
                    self.invalid = true;
                    outcome("originalAttemptedUnverified")
                }
            }
            "result_begin" => {
                if self.reserved {
                    json!(false)
                } else {
                    self.result = Some(json!({"text":"", "cursorOffset":f["cursorOffset"]}));
                    json!(true)
                }
            }
            "result_chunk" => {
                if self.reserved {
                    json!(false)
                } else {
                    let result = self.result.as_mut().ok_or("invalid_event")?;
                    let Value::String(text) = &mut result["text"] else {
                        return Err("invalid_event".into());
                    };
                    text.push_str(f["text"].as_str().ok_or("invalid_request")?);
                    json!(true)
                }
            }
            "plan" => {
                if !self.ready(&f) {
                    return Ok(outcome(if self.reserved {
                        "targetChanged"
                    } else {
                        f["rejection"].as_str().unwrap_or("targetChanged")
                    }));
                }
                let result = self.result.clone().ok_or("invalid_event")?;
                let mut replacement = None;
                let origin = if let Some(s) = &self.source {
                    if let Some(r) = self.committed {
                        if f["replace"] != true
                            || !self.confirmed(s["original"].as_str().unwrap_or(""), r, &f)
                        {
                            return Ok(outcome("targetChanged"));
                        }
                        replacement = Some(r);
                        Some(r)
                    } else {
                        if !self.owns(&f) {
                            return Ok(outcome("targetChanged"));
                        }
                        range(&s["range"])
                    }
                } else if !result["cursorOffset"].is_null() && f["ranges"] == true {
                    let selection = range(&f["selection"]);
                    if no_mark(&f) {
                        selection
                    } else {
                        range(&f["marked"]).filter(|r| {
                            selection.is_some_and(|s| s[0] >= r[0] && s[0] + s[1] <= r[0] + r[1])
                                && f["text"]
                                    .as_str()
                                    .is_some_and(|t| t.encode_utf16().count() as u64 == r[1])
                        })
                    }
                } else {
                    None
                };
                self.reserved = true;
                self.selection_required = replacement.is_some() && f["needsSelection"] == true;
                self.effect_pending = Some(
                    if self.selection_required {
                        "selection"
                    } else {
                        "result"
                    }
                    .into(),
                );
                self.verify_pending = false;
                self.origin = origin;
                self.revision = f["revision"].as_u64().unwrap_or(0);
                self.result = Some(result.clone());
                json!({"action":if self.selection_required { "select" } else { "insert" },
                    "origin":origin,"replacement":replacement})
            }
            "selection_set" => {
                if !self.selection_set_pending {
                    return Ok(json!({"ignored":true}));
                }
                self.selection_set_pending = false;
                if f["accepted"] != true {
                    self.selection_failure("selectionNotPrepared")
                } else {
                    self.selection_remaining = 7;
                    self.wait_for_selection()
                }
            }
            "selection_poll" => self.poll_selection(&f),
            "write_receipt" => {
                let kind = f["kind"].as_str().unwrap_or("");
                if self.write_pending.as_deref() != Some(kind) {
                    return Ok(json!({"ignored":true}));
                }
                self.write_pending = None;
                if f["dispatched"] != true {
                    self.invalid = true;
                    if kind == "original" {
                        self.preparation_pending = false;
                        self.preparation = Some("originalNotPreserved".into());
                        outcome("originalNotPreserved")
                    } else {
                        outcome("targetChanged")
                    }
                } else if kind == "result" {
                    self.dispatched = true;
                    self.verify_pending = self.origin.is_some();
                    if self.verify_pending {
                        json!({})
                    } else if f["confirmed"] == true {
                        outcome("confirmed")
                    } else {
                        outcome("attemptedUnverified")
                    }
                } else {
                    json!({})
                }
            }
            "verify" => {
                if !self.dispatched || !self.verify_pending {
                    return Ok(json!({"ignored":true}));
                }
                self.verify_pending = false;
                let result = self.result.as_ref().ok_or("invalid_event")?;
                let text = result["text"].as_str().unwrap_or("");
                let r = self.origin.and_then(|o| inserted(text, o[0]));
                if !r.is_some_and(|r| self.confirmed(text, r, &f)) {
                    outcome("attemptedUnverified")
                } else if result["cursorOffset"].is_null() {
                    outcome("confirmed")
                } else {
                    let offset = result["cursorOffset"].as_u64();
                    if !offset.is_some_and(|o| boundary(text, o)) {
                        outcome("positionUnverified")
                    } else {
                        let r = r.unwrap();
                        self.selection = range(&f["selection"]);
                        self.revision = f["revision"].as_u64().unwrap_or(0);
                        self.move_pending = true;
                        self.effect_pending = Some("cursor".into());
                        json!({"target":[r[0]+offset.unwrap(),0],"inserted":r})
                    }
                }
            }
            "admit" => {
                let kind = f["kind"].as_str().unwrap_or("");
                let pending = self.effect_pending.take();
                if pending.as_deref() == Some(kind)
                    && self.valid(&f)
                    && f["revision"].as_u64() == Some(self.revision)
                    && (kind != "selection" || self.original_matches(&f, false))
                    && (kind != "result"
                        || self.committed.is_none()
                        || self.original_matches(&f, self.selection_required))
                    && (kind != "result"
                        || self.committed.is_none()
                        || (f["needsSelection"] == true) == self.selection_required)
                {
                    if kind == "selection" {
                        self.selection_set_pending = true;
                    }
                    if kind == "original" || kind == "result" {
                        self.write_pending = Some(kind.into());
                    }
                    json!({})
                } else {
                    self.invalid = true;
                    match kind {
                        "original" => {
                            self.preparation_pending = false;
                            self.preparation = Some("originalNotPreserved".into());
                            outcome("originalNotPreserved")
                        }
                        "cursor" => {
                            self.move_pending = false;
                            outcome("positionUnverified")
                        }
                        _ => {
                            self.verify_pending = false;
                            outcome(f["rejection"].as_str().unwrap_or("targetChanged"))
                        }
                    }
                }
            }
            "moved" => {
                if !self.move_pending {
                    return Ok(outcome("positionUnverified"));
                }
                self.move_pending = false;
                if !self.valid(&f) || f["revision"].as_u64() != Some(self.revision) {
                    outcome("positionUnverified")
                } else if f["moved"] == true && f["selection"] == f["target"] {
                    outcome("positioned")
                } else if range(&f["selection"]) == self.selection {
                    outcome("leftAtEnd")
                } else {
                    outcome("positionUnverified")
                }
            }
            _ => return Err("invalid_event".into()),
        })
    }
}

/// Focus restoration policy is separate from native application identity and timer callbacks.
/// Each poll consumes a token, so repeated or superseded callbacks cannot dispatch again.
#[derive(Default)]
pub struct Focus {
    capture_attempted: bool,
    active: bool,
    remaining: u32,
    token: u64,
}
impl Focus {
    pub fn event(&mut self, event: &str, facts: Value) -> Result<Value, String> {
        let effect = |action: &str, token: u64| json!({"action":action,"token":token});
        Ok(match event {
            "capture" => {
                self.capture_attempted = true;
                json!(true)
            }
            "drop" => {
                self.capture_attempted = false;
                json!(true)
            }
            "restore" => {
                self.capture_attempted = false;
                json!(facts["target"] == true)
            }
            "begin" => {
                let needed = self.capture_attempted;
                self.capture_attempted = false;
                self.token = self.token.wrapping_add(1);
                self.active = false;
                if facts["host"] != true || (needed && facts["target"] != true) {
                    effect("missing", self.token)
                } else if facts["pending"] != true {
                    effect("ignore", self.token)
                } else if facts["target"] != true {
                    effect("dispatch", self.token)
                } else {
                    self.active = true;
                    self.remaining = 40;
                    effect("restore", self.token)
                }
            }
            "poll" => {
                if !self.active || facts["token"].as_u64() != Some(self.token) {
                    return Ok(effect("ignore", self.token));
                }
                self.token = self.token.wrapping_add(1);
                if facts["pending"] != true {
                    self.active = false;
                    effect("ignore", self.token)
                } else if (facts["restored"] == true && facts["ready"] == true)
                    || self.remaining == 0
                {
                    self.active = false;
                    effect(
                        if facts["restored"] == true {
                            "dispatch"
                        } else {
                            "focusNotRestored"
                        },
                        self.token,
                    )
                } else {
                    self.remaining -= 1;
                    effect("wait", self.token)
                }
            }
            _ => return Err("invalid_event".into()),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    CaretInsertion,
    SelectionReplacement,
}

impl DeliveryMode {
    pub fn from_raw(raw: &str) -> Self {
        match raw {
            "caretInsertion" => Self::CaretInsertion,
            _ => Self::SelectionReplacement,
        }
    }
}

pub fn sequence_for_mode(
    mode: &str,
    cached: &str,
    has_imk: bool,
    prefer_paste: bool,
) -> Vec<String> {
    let delivery_mode = DeliveryMode::from_raw(mode);
    let mut all: Vec<String> = match delivery_mode {
        DeliveryMode::CaretInsertion => {
            let mut base = Vec::new();
            if has_imk && !prefer_paste {
                base.push("imkInsert".into());
            }
            if prefer_paste {
                base.push("paste".into());
                base.push("axSelectedText".into());
            } else {
                base.push("axSelectedText".into());
                base.push("paste".into());
            }
            base.push("clipboardOnly".into());
            base
        }
        DeliveryMode::SelectionReplacement => {
            if prefer_paste {
                vec![
                    "paste".into(),
                    "axSelectedText".into(),
                    "clipboardOnly".into(),
                ]
            } else {
                vec![
                    "axSelectedText".into(),
                    "paste".into(),
                    "clipboardOnly".into(),
                ]
            }
        }
    };
    if !prefer_paste {
        if let Some(i) = all.iter().position(|v| v == cached) {
            let v = all.remove(i);
            all.insert(0, v);
        }
    }
    all
}

#[derive(Default)]
pub struct Inserter {
    cache: std::collections::HashMap<String, String>,
    key: String,
    sequence: Vec<String>,
    index: usize,
    done: bool,
}

impl Inserter {
    pub fn event(&mut self, event: &str, a: Value) -> Result<Value, String> {
        match event {
            "begin" => {
                self.key = a["bundleID"].as_str().unwrap_or("").into();
                let mode = a["mode"].as_str().unwrap_or("selectionReplacement");
                let has_imk = a["hasIMK"] == true;
                let prefer_paste = a["preferPaste"] == true;
                let cached = self.cache.get(&self.key).map_or("", String::as_str);
                self.sequence = sequence_for_mode(mode, cached, has_imk, prefer_paste);
                self.index = 0;
                self.done = false;
            }
            "result" => {
                if !self.done {
                    if a["success"] == true {
                        if let Some(strategy) = self.sequence.get(self.index) {
                            self.cache.insert(self.key.clone(), strategy.clone());
                        }
                        self.done = true;
                    } else {
                        self.index += 1;
                    }
                }
            }
            _ => return Err("invalid_event".into()),
        }
        Ok(json!({"strategy":self.sequence.get(self.index),"done":self.done}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_delivery_inserter_supports_caret_and_selection_modes() {
        let mut inserter = Inserter::default();
        let begin_sel = inserter
            .event(
                "begin",
                json!({"bundleID": "com.apple.TextEdit", "mode": "selectionReplacement"}),
            )
            .unwrap();
        assert_eq!(begin_sel["strategy"], "axSelectedText");
        assert_eq!(begin_sel["done"], false);

        let failed_ax = inserter.event("result", json!({"success": false})).unwrap();
        assert_eq!(failed_ax["strategy"], "paste");
        assert_eq!(failed_ax["done"], false);

        let succeeded_paste = inserter.event("result", json!({"success": true})).unwrap();
        assert_eq!(succeeded_paste["done"], true);

        // Cached strategy is promoted on the next selection replacement for the same bundleID.
        let cached_begin = inserter
            .event(
                "begin",
                json!({"bundleID": "com.apple.TextEdit", "mode": "selectionReplacement"}),
            )
            .unwrap();
        assert_eq!(cached_begin["strategy"], "paste");

        // Caret insertion with IMK places imkInsert first when not preferring paste.
        let caret_seq = sequence_for_mode("caretInsertion", "", true, false);
        assert_eq!(
            caret_seq,
            vec!["imkInsert", "axSelectedText", "paste", "clipboardOnly"]
        );
    }

    fn base_facts() -> Value {
        json!({
            "sourceValid": true,
            "rejection": Value::Null,
            "revision": 0,
            "ranges": true,
            "replace": true,
            "marked": [i64::MAX, 0],
            "selection": [0, 0],
            "text": "",
            "needsSelection": false
        })
    }

    fn merge_facts(extra: Value) -> Value {
        let mut f = base_facts();
        if let (Some(dst), Some(src)) = (f.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        f
    }

    #[test]
    fn delivery_marked_candidate_uses_marked_start_with_interior_caret_and_ignores_late_duplicates() {
        let mut d = Delivery::new(json!({}));
        assert_eq!(d.event("result_begin", json!({"cursorOffset": 3})).unwrap(), json!(true));
        assert_eq!(d.event("result_chunk", json!({"text": "中😀尾"})).unwrap(), json!(true));

        let plan = d
            .event(
                "plan",
                merge_facts(json!({"marked": [1, 3], "selection": [2, 0], "text": ";;a"})),
            )
            .unwrap();
        assert_eq!(plan["action"], "insert");
        assert_eq!(plan["origin"], json!([1, 3]));
        assert!(plan["replacement"].is_null());

        // Second delivery attempt on reserved machine is refused cleanly.
        assert_eq!(d.event("result_begin", json!({"cursorOffset": 0})).unwrap(), json!(false));
        assert_eq!(d.event("plan", base_facts()).unwrap()["outcome"], "targetChanged");

        assert_eq!(d.event("admit", merge_facts(json!({"kind": "result"}))).unwrap(), json!({}));
        assert_eq!(
            d.event("write_receipt", json!({"kind": "result", "dispatched": true})).unwrap(),
            json!({})
        );

        let verify = d
            .event(
                "verify",
                merge_facts(json!({"text": "中😀尾", "selection": [5, 0]})),
            )
            .unwrap();
        assert_eq!(verify["inserted"], json!([1, 4]));
        assert_eq!(verify["target"], json!([4, 0]));

        assert_eq!(d.event("admit", merge_facts(json!({"kind": "cursor"}))).unwrap(), json!({}));
        assert_eq!(
            d.event(
                "moved",
                merge_facts(json!({"moved": true, "selection": [4, 0], "target": [4, 0]})),
            )
            .unwrap()["outcome"],
            "positioned"
        );

        // Late duplicate verify/moved callbacks never emit a second cursor effect.
        assert_eq!(
            d.event("verify", merge_facts(json!({"text": "中😀尾", "selection": [5, 0]}))).unwrap(),
            json!({"ignored": true})
        );
        assert_eq!(
            d.event(
                "moved",
                merge_facts(json!({"moved": true, "selection": [4, 0], "target": [4, 0]})),
            )
            .unwrap()["outcome"],
            "positionUnverified"
        );
    }

    #[test]
    fn delivery_readback_failure_and_left_at_end_cursor_invariants() {
        let mut d = Delivery::new(json!({}));
        d.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        d.event("result_chunk", json!({"text": "正文"})).unwrap();
        d.event("plan", merge_facts(json!({"selection": [1, 0]}))).unwrap();
        d.event("admit", merge_facts(json!({"kind": "result"}))).unwrap();
        d.event("write_receipt", json!({"kind": "result", "dispatched": true})).unwrap();

        // Host has not reflected the insert yet -> unverified, no move requested.
        let unverified = d
            .event("verify", merge_facts(json!({"text": "old", "selection": [1, 0]})))
            .unwrap();
        assert_eq!(unverified["outcome"], "attemptedUnverified");
        assert!(unverified["target"].is_null());

        // When verify succeeds but cursor move fails leaving selection at inserted end -> leftAtEnd.
        let mut d2 = Delivery::new(json!({}));
        d2.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        d2.event("result_chunk", json!({"text": "正文"})).unwrap();
        d2.event("plan", merge_facts(json!({"selection": [1, 0]}))).unwrap();
        d2.event("admit", merge_facts(json!({"kind": "result"}))).unwrap();
        d2.event("write_receipt", json!({"kind": "result", "dispatched": true})).unwrap();
        let verify2 = d2
            .event("verify", merge_facts(json!({"text": "正文", "selection": [3, 0]})))
            .unwrap();
        assert_eq!(verify2["target"], json!([2, 0]));
        d2.event("admit", merge_facts(json!({"kind": "cursor"}))).unwrap();
        assert_eq!(
            d2.event(
                "moved",
                merge_facts(json!({"moved": false, "selection": [3, 0], "target": [2, 0]})),
            )
            .unwrap()["outcome"],
            "leftAtEnd"
        );
    }

    #[test]
    fn delivery_changed_original_or_lost_proof_aborts_without_append_fallback() {
        let source = json!({
            "original": ";;dynamic ",
            "marked": ";;dyn",
            "range": [7, 5],
            "committed": false
        });
        let prepare_ok = |d: &mut Delivery| {
            let prep = d
                .event(
                    "prepare",
                    merge_facts(json!({"marked": [7, 5], "selection": [12, 0], "text": ";;dyn"})),
                )
                .unwrap();
            assert_eq!(prep["text"], ";;dynamic ");
            assert_eq!(prep["origin"], json!([7, 5]));
            assert_eq!(d.event("admit", merge_facts(json!({"kind": "original"}))).unwrap(), json!({}));
            assert_eq!(
                d.event("write_receipt", json!({"kind": "original", "dispatched": true})).unwrap(),
                json!({})
            );
            assert_eq!(
                d.event(
                    "prepared",
                    merge_facts(json!({"text": ";;dynamic ", "selection": [17, 0]})),
                )
                .unwrap()["outcome"],
                "ready"
            );
        };

        let tamper_cases = [
            merge_facts(json!({"text": ";;changed ", "selection": [17, 0]})),
            merge_facts(json!({"text": ";;dynamic ", "selection": [0, 0]})),
            merge_facts(json!({"text": ";;dynamic ", "selection": [17, 0], "marked": [17, 1]})),
            merge_facts(json!({"text": ";;dynamic ", "selection": [17, 0], "replace": false})),
            merge_facts(json!({"text": ";;dynamic ", "selection": [17, 0], "sourceValid": false})),
        ];

        for tampered in tamper_cases {
            let mut d = Delivery::new(json!({"source": source}));
            prepare_ok(&mut d);
            d.event("result_begin", json!({"cursorOffset": 6})).unwrap();
            d.event("result_chunk", json!({"text": "result"})).unwrap();
            let outcome = d.event("plan", tampered).unwrap()["outcome"].clone();
            assert_eq!(outcome, "targetChanged");
        }

        // Tampering between plan and admit("result") also aborts before dispatch.
        let mut d_late = Delivery::new(json!({"source": source}));
        prepare_ok(&mut d_late);
        d_late.event("result_begin", json!({"cursorOffset": 6})).unwrap();
        d_late.event("result_chunk", json!({"text": "result"})).unwrap();
        let plan = d_late
            .event(
                "plan",
                merge_facts(json!({"text": ";;dynamic ", "selection": [17, 0]})),
            )
            .unwrap();
        assert_eq!(plan["action"], "insert");
        let admit = d_late
            .event(
                "admit",
                merge_facts(json!({"kind": "result", "text": ";;changed ", "selection": [17, 0]})),
            )
            .unwrap();
        assert_eq!(admit["outcome"], "targetChanged");
    }

    #[test]
    fn delivery_streams_large_multibyte_chunks_across_65k_boundary() {
        let mut d = Delivery::new(json!({}));
        assert_eq!(d.event("result_begin", json!({"cursorOffset": 25_001})).unwrap(), json!(true));
        let half = "你".repeat(25_000);
        assert!(half.len() > 65_536);
        assert_eq!(d.event("result_chunk", json!({"text": half})).unwrap(), json!(true));
        assert_eq!(d.event("result_chunk", json!({"text": format!("{half}😀")})).unwrap(), json!(true));

        let plan = d.event("plan", merge_facts(json!({"selection": [2, 0]}))).unwrap();
        assert_eq!(plan["action"], "insert");
        assert_eq!(plan["origin"], json!([2, 0]));

        assert_eq!(d.event("admit", merge_facts(json!({"kind": "result"}))).unwrap(), json!({}));
        assert_eq!(
            d.event("write_receipt", json!({"kind": "result", "dispatched": true})).unwrap(),
            json!({})
        );
        let full = format!("{half}{half}😀");
        // 50,000 CJK chars (1 UTF-16 unit each) + 1 emoji (2 UTF-16 units) = 50,002 units.
        let verify = d
            .event(
                "verify",
                merge_facts(json!({"text": full, "selection": [50_004, 0]})),
            )
            .unwrap();
        assert_eq!(verify["inserted"], json!([2, 50_002]));
        assert_eq!(verify["target"], json!([25_003, 0]));
    }

    #[test]
    fn delivery_selection_poll_ignores_stale_tokens_retries_and_bounds_exhaustion() {
        let source = json!({
            "original": ";;a",
            "range": [1, 3],
            "committed": true
        });
        let base_doc = merge_facts(json!({
            "text": ";;a",
            "selection": [4, 0],
            "needsSelection": true
        }));

        let mut d = Delivery::new(json!({"source": source}));
        d.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        d.event("result_chunk", json!({"text": "前后"})).unwrap();
        let plan = d.event("plan", base_doc.clone()).unwrap();
        assert_eq!(plan["action"], "select");
        assert_eq!(d.event("admit", merge_facts(json!({
            "kind": "selection",
            "text": ";;a",
            "selection": [4, 0],
            "needsSelection": true
        }))).unwrap(), json!({}));

        let wait1 = d.event("selection_poll", merge_facts(json!({
            "text": ";;a",
            "selection": [4, 0],
            "needsSelection": true
        }))).unwrap();
        assert_eq!(wait1["ignored"], true); // selection_set has not run yet

        let poll1 = d.event("selection_set", json!({"accepted": true})).unwrap();
        assert_eq!(poll1["action"], "wait_selection");
        let token1 = poll1["token"].as_u64().unwrap();

        // Stale token ignored without advancing state.
        assert_eq!(
            d.event("selection_poll", merge_facts(json!({
                "token": token1 + 99,
                "text": ";;a",
                "selection": [4, 0]
            }))).unwrap(),
            json!({"ignored": true})
        );

        // Matching token while host still reports end caret retries with token + 1.
        let poll2 = d.event("selection_poll", merge_facts(json!({
            "token": token1,
            "text": ";;a",
            "selection": [4, 0]
        }))).unwrap();
        assert_eq!(poll2["action"], "wait_selection");
        let token2 = poll2["token"].as_u64().unwrap();
        assert_ne!(token2, token1);

        // Once selection becomes [1, 3], delivery authorizes insert; replaying old token is ignored.
        let ready_insert = d.event("selection_poll", merge_facts(json!({
            "token": token2,
            "text": ";;a",
            "selection": [1, 3]
        }))).unwrap();
        assert_eq!(ready_insert["action"], "insert");
        assert_eq!(ready_insert["origin"], json!([1, 3]));
        assert_eq!(
            d.event("selection_poll", merge_facts(json!({
                "token": token2,
                "text": ";;a",
                "selection": [1, 3]
            }))).unwrap(),
            json!({"ignored": true})
        );

        // Separate session: exhausting all 7 retries stops with selectionNotPrepared.
        let mut d_exhaust = Delivery::new(json!({"source": source}));
        d_exhaust.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        d_exhaust.event("result_chunk", json!({"text": "前后"})).unwrap();
        d_exhaust.event("plan", base_doc.clone()).unwrap();
        d_exhaust.event("admit", merge_facts(json!({
            "kind": "selection",
            "text": ";;a",
            "selection": [4, 0],
            "needsSelection": true
        }))).unwrap();
        let mut next = d_exhaust.event("selection_set", json!({"accepted": true})).unwrap();
        for _ in 0..7 {
            assert_eq!(next["action"], "wait_selection");
            let tok = next["token"].as_u64().unwrap();
            next = d_exhaust.event("selection_poll", merge_facts(json!({
                "token": tok,
                "text": ";;a",
                "selection": [4, 0]
            }))).unwrap();
        }
        assert_eq!(next["action"], "wait_selection");
        let final_tok = next["token"].as_u64().unwrap();
        let exhausted = d_exhaust.event("selection_poll", merge_facts(json!({
            "token": final_tok,
            "text": ";;a",
            "selection": [4, 0]
        }))).unwrap();
        assert_eq!(exhausted["outcome"], "selectionNotPrepared");
    }

    #[test]
    fn delivery_focus_shift_invalidation_vs_verified_parameter_panel_roundtrip() {
        let source = json!({"original": ";;a", "range": [1, 3], "committed": true});

        // External non-presentation app invalidates even if user switches back.
        let mut ext = Delivery::new(json!({"source": source}));
        assert_eq!(
            ext.event("application", json!({"original": false, "presentation": false})).unwrap(),
            json!(true)
        );
        assert_eq!(
            ext.event("application", json!({"original": true, "presentation": false})).unwrap(),
            json!(true)
        );
        assert_eq!(ext.event("ready", base_facts()).unwrap(), json!(false));
        ext.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        ext.event("result_chunk", json!({"text": "结果"})).unwrap();
        assert_eq!(
            ext.event("plan", merge_facts(json!({"text": ";;a", "selection": [4, 0]}))).unwrap()["outcome"],
            "targetChanged"
        );

        // Verified parameter panel deactivate -> activate keeps session valid.
        let mut panel = Delivery::new(json!({"source": source}));
        panel.event("deactivate", json!({"canRestore": true, "presentationFocused": true})).unwrap();
        panel.event("activate", json!({"sourceValid": true, "rejection": Value::Null})).unwrap();
        assert_eq!(panel.event("ready", base_facts()).unwrap(), json!(true));
        panel.event("result_begin", json!({"cursorOffset": 1})).unwrap();
        panel.event("result_chunk", json!({"text": "结果"})).unwrap();
        assert_eq!(
            panel.event("plan", merge_facts(json!({"text": ";;a", "selection": [4, 0]}))).unwrap()["action"],
            "insert"
        );
    }

    #[test]
    fn delivery_without_origin_honors_confirmed_dispatch_flag() {
        let mut confirmed = Delivery::new(json!({}));
        confirmed.event("result_begin", json!({"cursorOffset": Value::Null})).unwrap();
        confirmed.event("result_chunk", json!({"text": "展开结果"})).unwrap();
        let plan = confirmed.event("plan", merge_facts(json!({"ranges": false}))).unwrap();
        assert_eq!(plan["action"], "insert");
        assert!(plan["origin"].is_null());
        assert_eq!(confirmed.event("admit", merge_facts(json!({"kind": "result"}))).unwrap(), json!({}));
        assert_eq!(
            confirmed
                .event("write_receipt", json!({"kind": "result", "dispatched": true, "confirmed": true}))
                .unwrap()["outcome"],
            "confirmed"
        );

        let mut unverified = Delivery::new(json!({}));
        unverified.event("result_begin", json!({"cursorOffset": Value::Null})).unwrap();
        unverified.event("result_chunk", json!({"text": "展开结果"})).unwrap();
        unverified.event("plan", merge_facts(json!({"ranges": false}))).unwrap();
        unverified.event("admit", merge_facts(json!({"kind": "result"}))).unwrap();
        assert_eq!(
            unverified
                .event("write_receipt", json!({"kind": "result", "dispatched": true}))
                .unwrap()["outcome"],
            "attemptedUnverified"
        );
    }
}
