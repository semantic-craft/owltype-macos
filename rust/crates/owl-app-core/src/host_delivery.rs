//! Host delivery owns single-dispatch admission, binding lifetime and UTF-16 cursor intent.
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
    invalid: bool,
    reserved: bool,
    write_pending: bool,
    immediate: bool,
    rebind_polls: u8,
    result: Option<Value>,
    origin: Option<Range>,
    revision: u64,
    selection: Option<Range>,
    verify_pending: bool,
    move_pending: bool,
    effect_pending: Option<String>,
}

impl Delivery {
    pub fn new(args: Value) -> Self {
        Self {
            // Never reinterpret a legacy range replacement as a caret insertion.
            invalid: !args["source"].is_null(),
            immediate: true,
            ..Self::default()
        }
    }

    fn ready(&self, f: &Value) -> bool {
        !self.reserved && self.valid(f)
    }
    fn valid(&self, f: &Value) -> bool {
        !self.invalid && f["rejection"].is_null()
    }
    fn confirmed(&self, text: &str, r: Range, f: &Value) -> bool {
        self.valid(f)
            && f["ranges"] == true
            && f["text"].as_str() == Some(text)
            && range(&f["selection"]) == Some(end(r))
            && no_mark(f)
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
                json!(true)
            }
            "ready" => {
                if !self.ready(&f) {
                    json!(false)
                } else if f["awaitingRebind"] == true && self.rebind_polls < 6 {
                    self.rebind_polls += 1;
                    json!(false)
                } else {
                    json!(true)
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
                let result = self.result.as_ref().ok_or("invalid_event")?;
                let origin = if !result["cursorOffset"].is_null() && f["ranges"] == true {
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
                self.effect_pending = Some("result".into());
                self.origin = origin;
                self.revision = f["revision"].as_u64().unwrap_or(0);
                json!({"action":"insert", "origin":origin})
            }
            "write_receipt" => {
                if !self.write_pending || f["kind"] != "result" {
                    return Ok(json!({"ignored":true}));
                }
                self.write_pending = false;
                if f["dispatched"] != true {
                    self.invalid = true;
                    outcome("targetChanged")
                } else if self.origin.is_some() {
                    self.verify_pending = true;
                    json!({})
                } else if f["confirmed"] == true {
                    outcome("confirmed")
                } else {
                    outcome("attemptedUnverified")
                }
            }
            "verify" => {
                if !self.verify_pending {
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
                {
                    if kind == "result" {
                        self.write_pending = true;
                    }
                    json!({})
                } else {
                    self.invalid = true;
                    match kind {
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
                    self.remaining = facts["maxPolls"]
                        .as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(40);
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
                    || facts["terminated"] == true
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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum DeliveryMode {
    CaretInsertion,
    SelectionReplacement,
}

fn sequence_for_mode(
    mode: DeliveryMode,
    paste_first: bool,
    has_imk: bool,
    prefer_paste: bool,
) -> &'static [&'static str] {
    match mode {
        DeliveryMode::CaretInsertion if has_imk && !prefer_paste => {
            &["imkInsert", "paste", "clipboardOnly"]
        }
        DeliveryMode::CaretInsertion => &["paste", "clipboardOnly"],
        DeliveryMode::SelectionReplacement if prefer_paste || paste_first => {
            &["paste", "axSelectedText", "clipboardOnly"]
        }
        DeliveryMode::SelectionReplacement => &["axSelectedText", "paste", "clipboardOnly"],
    }
}

// Native effects can reenter. Return a complete plan and key receipts by bundle
// so a nested insertion cannot advance or overwrite another call's in-flight plan.
#[derive(Default)]
pub struct Inserter {
    paste_first: std::collections::HashSet<String>,
}

impl Inserter {
    pub fn event(&mut self, event: &str, a: Value) -> Result<Value, String> {
        let key = a["bundleID"].as_str().unwrap_or("");
        match event {
            "strategies" => {
                let mode = serde_json::from_value(a["mode"].clone()).map_err(|_| "invalid_mode")?;
                let paste_first = self.paste_first.contains(key);
                Ok(json!(sequence_for_mode(
                    mode,
                    paste_first,
                    a["hasIMK"] == true,
                    a["preferPaste"] == true
                )))
            }
            "selection_success" => {
                if !key.is_empty() {
                    match a["strategy"].as_str() {
                        Some("paste") => {
                            self.paste_first.insert(key.into());
                        }
                        Some("axSelectedText") => {
                            self.paste_first.remove(key);
                        }
                        _ => {}
                    }
                }
                Ok(json!(true))
            }
            _ => Err("invalid_event".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_winner_is_scoped_to_bundle_and_mode() {
        let mut inserter = Inserter::default();
        let selection = json!({"mode":"selectionReplacement", "bundleID":"notes"});
        let caret = json!({"mode":"caretInsertion", "bundleID":"notes", "hasIMK":true});
        assert_eq!(
            inserter.event("strategies", selection.clone()).unwrap()[0],
            "axSelectedText"
        );
        inserter
            .event(
                "selection_success",
                json!({"bundleID":"notes","strategy":"paste"}),
            )
            .unwrap();
        assert_eq!(
            inserter.event("strategies", selection.clone()).unwrap()[0],
            "paste"
        );
        assert_eq!(inserter.event("strategies", caret).unwrap()[0], "imkInsert");
        inserter
            .event(
                "selection_success",
                json!({"bundleID":"notes","strategy":"axSelectedText"}),
            )
            .unwrap();
        assert_eq!(
            inserter.event("strategies", selection).unwrap()[0],
            "axSelectedText"
        );
    }

    #[test]
    fn caret_never_replaces_selection_or_promotes_a_previous_fallback() {
        assert_eq!(
            sequence_for_mode(DeliveryMode::CaretInsertion, true, true, false),
            ["imkInsert", "paste", "clipboardOnly"]
        );
        for (has_imk, prefer_paste) in [(false, false), (true, true)] {
            assert_eq!(
                sequence_for_mode(DeliveryMode::CaretInsertion, false, has_imk, prefer_paste),
                ["paste", "clipboardOnly"]
            );
        }
        assert_eq!(
            sequence_for_mode(DeliveryMode::SelectionReplacement, false, true, false),
            ["axSelectedText", "paste", "clipboardOnly"]
        );
    }

    #[test]
    fn focus_uses_requested_budget_and_consumes_each_poll_once() {
        let mut focus = Focus::default();
        let start = focus
            .event(
                "begin",
                json!({"host":true,"target":true,"pending":true,"maxPolls":1}),
            )
            .unwrap();
        let poll = |token: &Value| json!({"token":token,"pending":true,"restored":false});
        let wait = focus.event("poll", poll(&start["token"])).unwrap();
        assert_eq!(wait["action"], "wait");
        assert_eq!(
            focus.event("poll", poll(&start["token"])).unwrap()["action"],
            "ignore"
        );
        assert_eq!(
            focus.event("poll", poll(&wait["token"])).unwrap()["action"],
            "focusNotRestored"
        );
        assert_eq!(
            focus.event("poll", poll(&wait["token"])).unwrap()["action"],
            "ignore"
        );
    }

    fn base_facts() -> Value {
        json!({
            "rejection": Value::Null,
            "revision": 0,
            "ranges": true,
            "marked": [i64::MAX, 0],
            "selection": [0, 0],
            "text": ""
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
    fn delivery_marked_candidate_uses_marked_start_with_interior_caret_and_ignores_late_duplicates()
    {
        let mut d = Delivery::new(json!({}));
        assert_eq!(
            d.event("result_begin", json!({"cursorOffset": 3})).unwrap(),
            json!(true)
        );
        assert_eq!(
            d.event("result_chunk", json!({"text": "中😀尾"})).unwrap(),
            json!(true)
        );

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
        assert_eq!(
            d.event("result_begin", json!({"cursorOffset": 0})).unwrap(),
            json!(false)
        );
        assert_eq!(
            d.event("plan", base_facts()).unwrap()["outcome"],
            "targetChanged"
        );

        assert_eq!(
            d.event("admit", merge_facts(json!({"kind": "result"})))
                .unwrap(),
            json!({})
        );
        assert_eq!(
            d.event(
                "write_receipt",
                json!({"kind": "result", "dispatched": true})
            )
            .unwrap(),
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

        assert_eq!(
            d.event("admit", merge_facts(json!({"kind": "cursor"})))
                .unwrap(),
            json!({})
        );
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
            d.event(
                "verify",
                merge_facts(json!({"text": "中😀尾", "selection": [5, 0]}))
            )
            .unwrap(),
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
        d.event("plan", merge_facts(json!({"selection": [1, 0]})))
            .unwrap();
        d.event("admit", merge_facts(json!({"kind": "result"})))
            .unwrap();
        d.event(
            "write_receipt",
            json!({"kind": "result", "dispatched": true}),
        )
        .unwrap();

        // Host has not reflected the insert yet -> unverified, no move requested.
        let unverified = d
            .event(
                "verify",
                merge_facts(json!({"text": "old", "selection": [1, 0]})),
            )
            .unwrap();
        assert_eq!(unverified["outcome"], "attemptedUnverified");
        assert!(unverified["target"].is_null());

        // When verify succeeds but cursor move fails leaving selection at inserted end -> leftAtEnd.
        let mut d2 = Delivery::new(json!({}));
        d2.event("result_begin", json!({"cursorOffset": 1}))
            .unwrap();
        d2.event("result_chunk", json!({"text": "正文"})).unwrap();
        d2.event("plan", merge_facts(json!({"selection": [1, 0]})))
            .unwrap();
        d2.event("admit", merge_facts(json!({"kind": "result"})))
            .unwrap();
        d2.event(
            "write_receipt",
            json!({"kind": "result", "dispatched": true}),
        )
        .unwrap();
        let verify2 = d2
            .event(
                "verify",
                merge_facts(json!({"text": "正文", "selection": [3, 0]})),
            )
            .unwrap();
        assert_eq!(verify2["target"], json!([2, 0]));
        d2.event("admit", merge_facts(json!({"kind": "cursor"})))
            .unwrap();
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
    fn delivery_rechecks_binding_before_dispatch() {
        for facts in [json!({"revision":1}), json!({"rejection":"secureInput"})] {
            let mut d = Delivery::new(json!({}));
            d.event("result_begin", json!({"cursorOffset": 1})).unwrap();
            d.event("result_chunk", json!({"text":"中"})).unwrap();
            d.event("plan", base_facts()).unwrap();
            let mut latest = merge_facts(facts);
            latest["kind"] = json!("result");
            let denial = d.event("admit", latest).unwrap();
            assert!(matches!(
                denial["outcome"].as_str(),
                Some("targetChanged" | "secureInput")
            ));
            assert_eq!(
                d.event("write_receipt", json!({"kind":"result","dispatched":true}))
                    .unwrap()["ignored"],
                true
            );
        }
    }

    #[test]
    fn delivery_streams_large_multibyte_chunks_across_65k_boundary() {
        let mut d = Delivery::new(json!({}));
        assert_eq!(
            d.event("result_begin", json!({"cursorOffset": 25_001}))
                .unwrap(),
            json!(true)
        );
        let half = "你".repeat(25_000);
        assert!(half.len() > 65_536);
        assert_eq!(
            d.event("result_chunk", json!({"text": half})).unwrap(),
            json!(true)
        );
        assert_eq!(
            d.event("result_chunk", json!({"text": format!("{half}😀")}))
                .unwrap(),
            json!(true)
        );

        let plan = d
            .event("plan", merge_facts(json!({"selection": [2, 0]})))
            .unwrap();
        assert_eq!(plan["action"], "insert");
        assert_eq!(plan["origin"], json!([2, 0]));

        assert_eq!(
            d.event("admit", merge_facts(json!({"kind": "result"})))
                .unwrap(),
            json!({})
        );
        assert_eq!(
            d.event(
                "write_receipt",
                json!({"kind": "result", "dispatched": true})
            )
            .unwrap(),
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
    fn delivery_without_origin_honors_confirmed_dispatch_flag() {
        let mut confirmed = Delivery::new(json!({}));
        confirmed
            .event("result_begin", json!({"cursorOffset": Value::Null}))
            .unwrap();
        confirmed
            .event("result_chunk", json!({"text": "展开结果"}))
            .unwrap();
        let plan = confirmed
            .event("plan", merge_facts(json!({"ranges": false})))
            .unwrap();
        assert_eq!(plan["action"], "insert");
        assert!(plan["origin"].is_null());
        assert_eq!(
            confirmed
                .event("admit", merge_facts(json!({"kind": "result"})))
                .unwrap(),
            json!({})
        );
        assert_eq!(
            confirmed
                .event(
                    "write_receipt",
                    json!({"kind": "result", "dispatched": true, "confirmed": true})
                )
                .unwrap()["outcome"],
            "confirmed"
        );

        let mut unverified = Delivery::new(json!({}));
        unverified
            .event("result_begin", json!({"cursorOffset": Value::Null}))
            .unwrap();
        unverified
            .event("result_chunk", json!({"text": "展开结果"}))
            .unwrap();
        unverified
            .event("plan", merge_facts(json!({"ranges": false})))
            .unwrap();
        unverified
            .event("admit", merge_facts(json!({"kind": "result"})))
            .unwrap();
        assert_eq!(
            unverified
                .event(
                    "write_receipt",
                    json!({"kind": "result", "dispatched": true})
                )
                .unwrap()["outcome"],
            "attemptedUnverified"
        );
    }
}
