use owl_app_core::storage_dispatch::dispatch_storage;
use owl_app_core::template::library::{
    automatic_valid, enable_automatic_entries, validate, BodyType, Entry, Expansion, Invocation,
    Library, Review,
};
use owl_app_core::template::parser::{parse, render, Kind};
use owl_app_core::template::rule as template_rule;
use owl_app_core::template::session::Session;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[test]
fn nested_and_unclosed_legacy_delimiters_preserve_source() {
    let body = "前{{outer{{inner}}}} 后{{unclosed";
    for legacy in [false, true] {
        let parsed = parse(body, false, legacy, false, vec![]);
        assert_eq!(
            parsed
                .tokens
                .iter()
                .map(|t| t.raw.as_str())
                .collect::<String>(),
            body
        );
        assert_eq!(parsed.parameters.len(), 1);
        assert_eq!(parsed.parameters[0].key, "n:outer{{inner");
        let last = parsed.tokens.last().unwrap();
        assert!(matches!(last.kind, Kind::Literal));
        assert!(last.raw.ends_with("{{unclosed"));
    }
}

#[test]
fn template_ranges_are_utf16_and_expansion_is_single_pass() {
    let body = "👩\u{200d}💻\u{200b}{{a}}{cursor}🤖{{b}}";
    let parsed = parse(body, false, false, false, vec![]);
    let fields: Vec<_> = parsed
        .tokens
        .iter()
        .filter(|t| matches!(t.kind, Kind::Parameter(_)))
        .map(|t| (t.range.location, t.range.length))
        .collect();
    assert_eq!(fields, [(6, 5), (21, 5)]);
    let values = BTreeMap::from([("n:a".into(), "{{b}}".into()), ("n:b".into(), "替".into())]);
    let result = render(
        &parsed,
        &values,
        "notRequested",
        None,
        false,
        &BTreeMap::new(),
    );
    assert!(result.diagnostics.is_empty());
    assert!(result.missing_keys.is_empty());
    assert_eq!(result.preview_text, "👩\u{200d}💻\u{200b}{{b}}🤖替");
    assert_eq!(result.cursor_offset, Some(11));
}

#[test]
fn large_template_keeps_the_last_field_after_many_utf8_boundaries() {
    let prefix = "界🤖\u{200b}".repeat(32_768);
    let parsed = parse(
        &format!("{prefix}{{{{last}}}}"),
        false,
        false,
        false,
        vec![],
    );
    assert_eq!(parsed.tokens.len(), 2);
    assert_eq!(parsed.tokens[0].raw, prefix);
    let field = &parsed.tokens[1];
    assert_eq!((field.range.location, field.range.length), (131_072, 8));
    assert!(matches!(&field.kind, Kind::Parameter(key) if key == "n:last"));
}

fn entry_with(
    id: &str,
    title: &str,
    body: &str,
    trigger: Option<&str>,
    invocation: Invocation,
    expansion: Expansion,
) -> Entry {
    let mut e = Entry::new(id.into(), title.into(), body.into());
    e.trigger = trigger.map(str::to_owned);
    e.invocation_mode = invocation;
    e.expansion_mode = expansion;
    e
}

fn auto_entry(id: &str, trigger: &str, expansion: Expansion) -> Entry {
    entry_with(
        id,
        trigger,
        &format!("body:{trigger}"),
        Some(trigger),
        Invocation::Automatic,
        expansion,
    )
}

fn temp_data_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "owl-app-core-{label}-{}-{}",
        std::process::id(),
        owl_app_core::storage::host::next_uuid_v4()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn step_args(input: &str, text: Option<&str>) -> Value {
    json!({
        "owner": 1,
        "input": input,
        "text": text,
        "bundle": "test.host",
        "session": 1,
        "ascii": false,
        "schema": "rime_ice",
        "engine": {
            "valid": true,
            "input": "",
            "preedit": "",
            "candidates": 0,
            "preview": ""
        }
    })
}

fn new_auto_engine(entries: &[Entry]) -> Session {
    let mut engine = Session::create("automaticExpansion", Value::Null).unwrap();
    engine
        .event(
            "publish",
            json!({"entries": entries, "enabled": true, "disabled": []}),
        )
        .unwrap();
    engine
}

fn feed_text(engine: &mut Session, text: &str) -> Value {
    let mut last = json!({"kind": "pass"});
    for ch in text.chars() {
        last = engine
            .event("step", step_args("text", Some(&ch.to_string())))
            .unwrap();
    }
    last
}

#[test]
fn recognition_is_scoped_to_owner_app_engine_and_publication() {
    let entry = auto_entry(
        "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
        ";a",
        Expansion::Immediate,
    );
    let mut engine = new_auto_engine(std::slice::from_ref(&entry));
    for change in ["bundle", "session", "schema", "input", "revision"] {
        assert_eq!(feed_text(&mut engine, ";")["kind"], "mark");
        let mut next = step_args("text", Some("a"));
        match change {
            "bundle" => next["bundle"] = json!("other.host"),
            "session" => next["session"] = json!(2),
            "schema" => next["schema"] = json!("wubi86"),
            "input" => next["engine"]["input"] = Value::Null,
            _ => {
                engine
                    .event(
                        "publish",
                        json!({"entries":[entry],"enabled":true,"disabled":[]}),
                    )
                    .unwrap();
            }
        }
        let restored = engine.event("step", next).unwrap();
        assert_eq!(restored["kind"], "restore", "{change}");
        assert_eq!(restored["text"], ";");
        assert_eq!(restored["replay"], false);
        assert_eq!(restored["consume"], false);
        assert_eq!(
            engine.event("take_pending", json!({"owner":1})).unwrap(),
            ""
        );
    }
    feed_text(&mut engine, ";");
    let mut other = step_args("text", Some("a"));
    other["owner"] = json!(2);
    assert_eq!(engine.event("step", other).unwrap()["kind"], "pass");
    assert_eq!(feed_text(&mut engine, "a")["kind"], "invoke");
}

#[test]
fn automatic_valid_accepts_symbol_prefixes_and_rejects_invalid_shapes() {
    let long_two_prefix = format!(";;{}", "a".repeat(64));
    let long_one_prefix = format!(";{}", "a".repeat(64));
    for valid in [
        ";system1",
        ";;system1",
        ";;idea",
        "/eli5",
        ":shrug",
        "\\tex",
        "::wave",
        "//todo",
        "\\\\cmd",
        ";Ab_1-",
        long_two_prefix.as_str(),
        long_one_prefix.as_str(),
    ] {
        assert!(automatic_valid(valid), "expected valid trigger: {valid}");
        assert_eq!(
            template_rule("library_automatic_valid", json!({"text": valid})).unwrap(),
            json!(true)
        );
    }

    for invalid in [
        "",
        ";",
        ";;",
        "/",
        ":",
        "\\",
        ";;;a",
        "///a",
        "system1",
        "ds-cc",
        ";a b",
        ";;a.",
        ";a:b",
        ";;空",
    ] {
        assert!(!automatic_valid(invalid), "expected invalid trigger: {invalid}");
        assert_eq!(
            template_rule("library_automatic_valid", json!({"text": invalid})).unwrap(),
            json!(false)
        );
    }
}

#[test]
fn legacy_long_automatic_trigger_loads_indexes_and_saves() {
    let dir = temp_data_dir("legacy-long-trigger");
    let data_dir = dir.to_str().unwrap();
    let trigger = ";;abcdefghijklmnopqrstuvwxyz12345";
    let legacy = Library {
        entries: vec![auto_entry(
            "30000000-0000-0000-0000-000000000002",
            trigger,
            Expansion::Immediate,
        )],
        ..Library::default()
    };
    fs::write(
        dir.join("owl_templates.json"),
        serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    let (loaded, _) = dispatch_storage(data_dir, "library_load", json!({}), None)
        .expect("legacy trigger must load");
    let mut library: Library = serde_json::from_value(loaded).unwrap();
    validate(&library).unwrap();
    let mut engine = new_auto_engine(&library.entries);
    assert_eq!(feed_text(&mut engine, trigger)["kind"], "invoke");

    library.entries[0].title = "Renamed".into();
    let saved = dispatch_storage(data_dir, "library_save", json!({"library": library}), None);
    let reloaded = dispatch_storage(data_dir, "library_load", json!({}), None);
    let _ = fs::remove_dir_all(dir);
    assert!(saved.unwrap().1);
    assert_eq!(reloaded.unwrap().0["entries"][0]["trigger"], trigger);
}

#[test]
fn recognizer_supports_generalized_prefixes_and_replays_single_prefix_on_miss() {
    let entries = vec![
        auto_entry(
            "11111111-1111-1111-1111-111111111111",
            ";system1",
            Expansion::Immediate,
        ),
        auto_entry(
            "22222222-2222-2222-2222-222222222222",
            ";;idea",
            Expansion::Immediate,
        ),
        auto_entry(
            "33333333-3333-3333-3333-333333333333",
            "/eli5",
            Expansion::Immediate,
        ),
        auto_entry(
            "44444444-4444-4444-4444-444444444444",
            ":shrug",
            Expansion::Immediate,
        ),
        auto_entry(
            "55555555-5555-5555-5555-555555555555",
            "::wave",
            Expansion::Immediate,
        ),
        auto_entry(
            "66666666-6666-6666-6666-666666666666",
            "\\tex",
            Expansion::DelimiterKeep,
        ),
    ];
    let mut engine = Session::create("automaticExpansion", Value::Null).unwrap();
    let published = engine
        .event(
            "publish",
            json!({"entries": entries, "enabled": true, "disabled": ["TEST.DISABLED"]}),
        )
        .unwrap();
    assert_eq!(published["prefixes"], json!(["/", ":", ";", "\\"]));
    assert_eq!(published["empty"], json!(false));
    assert_eq!(
        engine
            .event("allows", json!({"bundle": "test.host"}))
            .unwrap(),
        json!(true)
    );
    assert_eq!(
        engine
            .event("allows", json!({"bundle": "test.disabled"}))
            .unwrap(),
        json!(false)
    );

    for trigger in [";system1", ";;idea", "/eli5", ":shrug", "::wave"] {
        let step = feed_text(&mut engine, trigger);
        assert_eq!(step["kind"], "invoke", "trigger {trigger}");
        assert_eq!(step["trailing"], "");
        assert_eq!(step["original"], trigger);
        assert!(step["token"].as_u64().is_some());
    }

    // Delimiter mode accepts ':' as a delimiter even when ':' is also a registered prefix.
    assert_eq!(
        feed_text(&mut engine, "\\tex"),
        json!({"kind": "mark", "text": "\\tex"})
    );
    let delim_step = engine.event("step", step_args("text", Some(":"))).unwrap();
    assert_eq!(delim_step["kind"], "invoke");
    assert_eq!(delim_step["trailing"], ":");
    assert_eq!(delim_step["original"], "\\tex:");
    assert_eq!(delim_step["marked"], "\\tex");

    // IMK can temporarily detach the client while a parameter sheet has focus.
    let mut check = json!({"token":delim_step["token"], "session":1, "ascii":false,
        "schema":"rime_ice", "live":true, "bundle":null});
    assert_eq!(engine.event("check_invocation", check.clone()).unwrap(), true);
    check["bundle"] = json!("test.host");
    assert_eq!(engine.event("check_invocation", check.clone()).unwrap(), true);
    check["ascii"] = json!(true);
    assert_eq!(engine.event("check_invocation", check.clone()).unwrap(), false);
    check["ascii"] = json!(false);
    assert_eq!(engine.event("check_invocation", check).unwrap(), false, "a mode switch cannot revive");

    // Single ';' followed by a non-matching letter replays ';' and does not consume 'n' (Chinese typing).
    assert_eq!(
        feed_text(&mut engine, ";"),
        json!({"kind": "mark", "text": ";"})
    );
    assert_eq!(
        engine.event("step", step_args("text", Some("n"))).unwrap(),
        json!({"kind": "restore", "replay": true, "text": ";", "consume": false})
    );

    // Single '/' followed by a non-matching letter replays '/' without consuming 'h'.
    assert_eq!(
        feed_text(&mut engine, "/"),
        json!({"kind": "mark", "text": "/"})
    );
    assert_eq!(
        engine.event("step", step_args("text", Some("h"))).unwrap(),
        json!({"kind": "restore", "replay": true, "text": "/", "consume": false})
    );

    // Multi-char miss consumes the failing ASCII key and flushes literally without replay.
    assert_eq!(
        feed_text(&mut engine, ";sy"),
        json!({"kind": "mark", "text": ";sy"})
    );
    assert_eq!(
        engine.event("step", step_args("text", Some("z"))).unwrap(),
        json!({"kind": "restore", "replay": false, "text": ";syz", "consume": true})
    );

    // Backspace to empty clears; escape restores and consumes escape.
    assert_eq!(
        feed_text(&mut engine, ";s"),
        json!({"kind": "mark", "text": ";s"})
    );
    assert_eq!(
        engine.event("step", step_args("backspace", None)).unwrap(),
        json!({"kind": "mark", "text": ";"})
    );
    assert_eq!(
        engine.event("step", step_args("backspace", None)).unwrap(),
        json!({"kind": "clear"})
    );
    assert_eq!(
        feed_text(&mut engine, "/e"),
        json!({"kind": "mark", "text": "/e"})
    );
    assert_eq!(
        engine.event("step", step_args("escape", None)).unwrap(),
        json!({"kind": "restore", "replay": false, "text": "/e", "consume": true})
    );

    // Unregistered prefix passes straight through with zero interception.
    let mut semi_only = new_auto_engine(&[auto_entry(
        "11111111-1111-1111-1111-111111111111",
        ";system1",
        Expansion::Immediate,
    )]);
    assert_eq!(feed_text(&mut semi_only, "/"), json!({"kind": "pass"}));

    // Immediate match reports marked prefix without terminal char and full original trigger.
    let imm_step = feed_text(&mut semi_only, ";system1");
    assert_eq!(imm_step["kind"], "invoke");
    assert_eq!(imm_step["original"], ";system1");
    assert_eq!(imm_step["marked"], ";system");
    assert_eq!(imm_step["trailing"], "");

    // Target change mid-recognition restores pending text as stale without consuming the key.
    assert_eq!(
        feed_text(&mut semi_only, ";sys"),
        json!({"kind": "mark", "text": ";sys"})
    );
    let mut flipped = step_args("text", Some("t"));
    flipped["ascii"] = json!(true);
    assert_eq!(
        semi_only.event("step", flipped).unwrap(),
        json!({"kind": "restore", "replay": false, "text": ";sys", "consume": false})
    );
}

#[test]
fn editor_trigger_auto_switch_and_save_messages_match_mode() {
    let base_entry = Entry::new(
        "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(),
        "System 1".into(),
        "hello".into(),
    );

    // Typing a valid automatic trigger auto-switches SearchOnly -> Automatic + Immediate.
    let edited = template_rule(
        "editor_edit",
        json!({"action": "trigger", "draft": base_entry, "text": ";system1"}),
    )
    .unwrap();
    let draft: Entry = serde_json::from_value(edited["draft"].clone()).unwrap();
    assert_eq!(draft.trigger.as_deref(), Some(";system1"));
    assert_eq!(draft.invocation_mode, Invocation::Automatic);
    assert_eq!(draft.expansion_mode, Expansion::Immediate);

    let saved_auto = template_rule(
        "editor_save",
        json!({"draft": draft, "library": Library::default()}),
    )
    .unwrap();
    assert_eq!(saved_auto["status"], "已保存，自动展开立即生效。");

    // Clearing trigger resets invocation mode to SearchOnly.
    let cleared = template_rule(
        "editor_edit",
        json!({"action": "trigger", "draft": saved_auto["draft"], "text": ""}),
    )
    .unwrap();
    let cleared_draft: Entry = serde_json::from_value(cleared["draft"].clone()).unwrap();
    assert!(cleared_draft.trigger.is_none());
    assert_eq!(cleared_draft.invocation_mode, Invocation::SearchOnly);

    let saved_search = template_rule(
        "editor_save",
        json!({"draft": cleared_draft, "library": Library::default()}),
    )
    .unwrap();
    assert_eq!(saved_search["status"], "已保存。");

    // Bare non-symbol trigger stays SearchOnly.
    let bare = template_rule(
        "editor_edit",
        json!({"action": "trigger", "draft": base_entry, "text": "ds-cc"}),
    )
    .unwrap();
    let bare_draft: Entry = serde_json::from_value(bare["draft"].clone()).unwrap();
    assert_eq!(bare_draft.invocation_mode, Invocation::SearchOnly);

    // Candidate mode preserves the redeploy status notice.
    let candidate = entry_with(
        "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
        "Mail",
        "mail body",
        Some("mail1"),
        Invocation::Candidate,
        Expansion::DelimiterDrop,
    );
    let saved_candidate = template_rule(
        "editor_save",
        json!({"draft": candidate, "library": Library::default()}),
    )
    .unwrap();
    assert_eq!(saved_candidate["status"], "已保存。候选调用在重新部署后生效。");
}

#[test]
fn editor_enable_automatic_all_promotes_valid_entries_and_skips_conflicts() {
    let existing_delim = auto_entry(
        "10000000-0000-0000-0000-000000000001",
        ";d",
        Expansion::DelimiterKeep,
    );
    let existing_imm = auto_entry(
        "10000000-0000-0000-0000-000000000002",
        ";x",
        Expansion::Immediate,
    );
    let ok_1 = entry_with(
        "20000000-0000-0000-0000-000000000001",
        "System1",
        "body",
        Some(";system1"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let ok_after_delim = entry_with(
        "20000000-0000-0000-0000-000000000002",
        "LongerThanDelim",
        "body",
        Some(";doc"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let conflict_with_imm_prefix = entry_with(
        "20000000-0000-0000-0000-000000000003",
        "ConflictsWithX",
        "body",
        Some(";xy"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let conflict_dup = entry_with(
        "20000000-0000-0000-0000-000000000004",
        "DupSystem1",
        "body",
        Some(";system1"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let conflict_batch_prefix = entry_with(
        "20000000-0000-0000-0000-000000000005",
        "PrefixOfBatch",
        "body",
        Some(";sys"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let bare = entry_with(
        "20000000-0000-0000-0000-000000000006",
        "Bare",
        "body",
        Some("ds-cc"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    let mut pending = entry_with(
        "20000000-0000-0000-0000-000000000007",
        "Pending",
        "{unsupported}",
        Some("/pending"),
        Invocation::SearchOnly,
        Expansion::DelimiterDrop,
    );
    pending.body_type = BodyType::Template;
    pending.review_state = Some(Review::Pending);

    let library = Library {
        format_version: 1,
        entries: vec![
            existing_delim,
            existing_imm,
            ok_1.clone(),
            ok_after_delim.clone(),
            conflict_with_imm_prefix.clone(),
            conflict_dup.clone(),
            conflict_batch_prefix.clone(),
            bare,
            pending,
        ],
    };

    let migrated = enable_automatic_entries(&library);
    assert!(validate(&migrated.library).is_ok());
    assert_eq!(migrated.enabled_count, 2);
    assert_eq!(migrated.skipped_conflict_count, 3);
    assert_eq!(migrated.skipped_invalid_count, 2);
    assert_eq!(migrated.enabled_ids, vec![ok_1.id.clone(), ok_after_delim.id.clone()]);
    assert_eq!(
        migrated.skipped_conflict_ids,
        vec![
            conflict_with_imm_prefix.id.clone(),
            conflict_dup.id.clone(),
            conflict_batch_prefix.id.clone(),
        ]
    );

    let rpc = template_rule("editor_enable_automatic_all", json!({"library": library})).unwrap();
    assert_eq!(rpc["enabledCount"], 2);
    assert_eq!(rpc["skippedConflictCount"], 3);
    assert_eq!(rpc["skippedInvalidCount"], 2);
    assert!(rpc["status"].as_str().unwrap().contains("2"));
    assert!(rpc["status"].as_str().unwrap().contains("3"));
}

#[test]
fn raycast_import_enables_valid_automatic_triggers_safely() {
    let dir = temp_data_dir("raycast-auto");
    let data_dir = dir.to_str().unwrap();

    // Seed baseline with an existing automatic trigger ';base'.
    let baseline = Library {
        format_version: 1,
        entries: vec![auto_entry(
            "30000000-0000-0000-0000-000000000001",
            ";base",
            Expansion::Immediate,
        )],
    };
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": baseline, "expected": Value::Null}),
        None,
    )
    .unwrap();

    let payload = serde_json::to_vec(&json!([
        {"name": "System1", "text": "sys body", "keyword": ";system1"},
        {"name": "Slash", "text": "eli5 body", "keyword": "/eli5"},
        {"name": "PrefixConflictInBatch", "text": "longer", "keyword": ";system10"},
        {"name": "PrefixConflictBaseline", "text": "longer base", "keyword": ";base2"},
        {"name": "Bare", "text": "bare body", "keyword": "ds-cc"},
        {"name": "Pending", "text": "{unsupported}", "keyword": ";pending"},
    ]))
    .unwrap();

    let (preview, _) = dispatch_storage(
        data_dir,
        "import_preview",
        json!({"bytes": payload}),
        None,
    )
    .unwrap();

    let rows = preview["rows"].as_array().unwrap();
    assert_eq!(rows[0]["entry"]["invocationMode"], "automatic");
    assert_eq!(rows[0]["entry"]["expansionMode"], "immediate");
    assert_eq!(rows[1]["entry"]["invocationMode"], "automatic");
    assert_eq!(rows[1]["entry"]["expansionMode"], "immediate");
    assert_eq!(rows[2]["entry"]["invocationMode"], "searchOnly");
    assert_eq!(rows[3]["entry"]["invocationMode"], "searchOnly");
    assert_eq!(rows[4]["entry"]["invocationMode"], "searchOnly");
    assert_eq!(rows[5]["entry"]["invocationMode"], "searchOnly");

    // Validation and commit succeed with zero prefix errors.
    let message = template_rule("import_message", json!({"preview": preview})).unwrap();
    assert!(message["message"].is_null());

    // Toggling automatic off and back on via import_set_automatic is clean and idempotent.
    let toggled_off = template_rule(
        "import_set_automatic",
        json!({"preview": preview, "enabled": false}),
    )
    .unwrap();
    assert_eq!(toggled_off["rows"][0]["entry"]["invocationMode"], "searchOnly");
    assert_eq!(toggled_off["rows"][1]["entry"]["invocationMode"], "searchOnly");

    let toggled_on = template_rule(
        "import_set_automatic",
        json!({"preview": toggled_off, "enabled": true}),
    )
    .unwrap();
    assert_eq!(toggled_on["rows"][0]["entry"]["invocationMode"], "automatic");
    assert_eq!(toggled_on["rows"][1]["entry"]["invocationMode"], "automatic");
    assert_eq!(toggled_on["rows"][2]["entry"]["invocationMode"], "searchOnly");

    // Changing an automatic row's trigger to a non-automatic keyword downgrades it to SearchOnly.
    let edited = template_rule(
        "import_change",
        json!({"preview": toggled_on, "index": 0, "action": "trigger", "trigger": "mycode"}),
    )
    .unwrap();
    assert_eq!(edited["rows"][0]["entry"]["invocationMode"], "searchOnly");

    // Explicit opt-out via enableAutomatic=false leaves all entries SearchOnly.
    let (opt_out, _) = dispatch_storage(
        data_dir,
        "import_preview",
        json!({"bytes": payload, "enableAutomatic": false}),
        None,
    )
    .unwrap();
    assert_eq!(opt_out["rows"][0]["entry"]["invocationMode"], "searchOnly");
    assert_eq!(opt_out["rows"][1]["entry"]["invocationMode"], "searchOnly");

    // Committing the default preview saves a valid library.
    let (committed, did_commit) = dispatch_storage(
        data_dir,
        "import_commit",
        json!({"preview": preview}),
        None,
    )
    .unwrap();
    assert!(did_commit);
    let saved: Library = serde_json::from_value(committed).unwrap();
    assert!(validate(&saved).is_ok());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn raycast_trigger_edit_respects_auto_enable_and_selected_conflicts() {
    let dir = temp_data_dir("raycast-trigger-edit");
    let payload = serde_json::to_vec(&json!([
        {"name": "Plain", "text": "body", "keyword": "plain"},
        {"name": "Existing", "text": "existing", "keyword": "/ask"},
    ]))
    .unwrap();
    let (enabled, _) = dispatch_storage(
        dir.to_str().unwrap(),
        "import_preview",
        json!({"bytes": payload, "enableAutomatic": true}),
        None,
    )
    .unwrap();
    let _ = fs::remove_dir_all(dir);
    let edit = |preview: &Value, trigger| {
        template_rule(
            "import_change",
            json!({"preview": preview, "index": 0, "action": "trigger", "trigger": trigger}),
        )
        .unwrap()["rows"][0]["entry"]
            .clone()
    };
    let promoted = edit(&enabled, "/eli5");
    assert_eq!(promoted["invocationMode"], "automatic");
    assert_eq!(promoted["expansionMode"], "immediate");
    assert_eq!(edit(&enabled, "/asking")["invocationMode"], "searchOnly");

    let disabled = template_rule(
        "import_set_automatic",
        json!({"preview": enabled, "enabled": false}),
    )
    .unwrap();
    assert_eq!(edit(&disabled, "/eli5")["invocationMode"], "searchOnly");

    let mut skipped = enabled;
    skipped["rows"][1]["selected"] = json!(false);
    assert_eq!(edit(&skipped, "/asking")["invocationMode"], "automatic");
}

#[test]
fn raycast_trigger_edit_keeps_candidate_mode_when_automatic_is_enabled() {
    let dir = temp_data_dir("raycast-candidate-edit");
    let bytes = serde_json::to_vec(&json!([
        {"name": "Candidate", "text": "Body", "keyword": "valid1"},
    ]))
    .unwrap();
    let (mut preview, _) = dispatch_storage(
        dir.to_str().unwrap(),
        "import_preview",
        json!({"bytes": bytes, "enableAutomatic": true}),
        None,
    )
    .unwrap();
    fs::remove_dir_all(dir).unwrap();
    preview["rows"][0]["entry"]["invocationMode"] = json!(Invocation::Candidate);
    let edited = template_rule(
        "import_change",
        json!({"preview": preview, "index": 0, "action": "trigger", "trigger": "/new"}),
    )
    .unwrap();
    assert_eq!(edited["rows"][0]["entry"]["trigger"], "/new");
    assert_eq!(
        edited["rows"][0]["entry"]["invocationMode"],
        json!(Invocation::Candidate)
    );
}

#[test]
fn raycast_edit_of_automatic_trigger_downgrades_when_it_conflicts_with_baseline() {
    let dir = temp_data_dir("raycast-edit-conflict");
    let data_dir = dir.to_str().unwrap();
    let baseline = Library {
        format_version: 1,
        entries: vec![auto_entry(
            "30000000-0000-0000-0000-000000000002",
            "/ask",
            Expansion::Immediate,
        )],
    };
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": baseline, "expected": Value::Null}),
        None,
    )
    .unwrap();
    let bytes = serde_json::to_vec(&json!([
        {"name": "Explain", "text": "Body", "keyword": "/eli5"},
    ]))
    .unwrap();
    let (preview, _) =
        dispatch_storage(data_dir, "import_preview", json!({"bytes": bytes}), None).unwrap();
    assert_eq!(preview["rows"][0]["entry"]["invocationMode"], "automatic");
    let edited = template_rule(
        "import_change",
        json!({"preview": preview, "index": 0, "action": "trigger", "trigger": "/asking"}),
    )
    .unwrap();
    let commit = dispatch_storage(data_dir, "import_commit", json!({"preview": edited}), None);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(edited["rows"][0]["entry"]["invocationMode"], "searchOnly");
    let (committed, did_commit) = commit.unwrap();
    assert!(did_commit);
    let saved: Library = serde_json::from_value(committed).unwrap();
    assert_eq!(saved.entries.len(), 2);
    assert!(validate(&saved).is_ok());
}

#[test]
fn editor_cursor_insertion_and_plaintext_promotion_preserve_utf16_and_guard_legacy() {
    let mut plain = Entry::new(
        "40000000-0000-0000-0000-000000000001".into(),
        "Cursor".into(),
        "中😀尾".into(),
    );
    assert!(plain.body_type == BodyType::PlainText);

    // 1. Auto-promote PlainText + Standard on dynamic insertion at UTF-16 offset 3 (after "中😀").
    let dyn_res = template_rule(
        "editor_edit",
        json!({
            "action": "dynamic",
            "draft": plain,
            "text": "{clipboard}",
            "range": [3, 0]
        }),
    )
    .unwrap();
    assert_eq!(dyn_res["status"], "已插入并切换为动态模板，保存后生效。");
    assert_eq!(dyn_res["caret"], 3 + "{clipboard}".encode_utf16().count());
    let promoted_draft: Entry = serde_json::from_value(dyn_res["draft"].clone()).unwrap();
    assert!(promoted_draft.body_type == BodyType::Template);
    assert_eq!(promoted_draft.body, "中😀{clipboard}尾");

    // 2. Subsequent insertion on an already-Template entry returns non-promotion status.
    let temporal_res = template_rule(
        "editor_edit",
        json!({
            "action": "temporal",
            "draft": promoted_draft,
            "kind": "date",
            "format": "yyyy-MM-dd",
            "offset": "+1d",
            "range": [dyn_res["caret"], 1]
        }),
    )
    .unwrap();
    assert_eq!(temporal_res["status"], "已插入，保存后生效。");
    let temporal_draft: Entry = serde_json::from_value(temporal_res["draft"].clone()).unwrap();
    assert_eq!(
        temporal_draft.body,
        "中😀{clipboard}{date format=\"yyyy-MM-dd\" offset=\"+1d\"}"
    );
    assert_eq!(
        temporal_res["caret"],
        temporal_draft.body.encode_utf16().count()
    );

    // 3. PlainText + Standard also auto-promotes on temporal and insert_parameter (with None range).
    let plain_temporal = template_rule(
        "editor_edit",
        json!({
            "action": "temporal",
            "draft": plain,
            "kind": "time",
            "format": "",
            "offset": ""
        }),
    )
    .unwrap();
    assert_eq!(
        plain_temporal["status"],
        "已插入并切换为动态模板，保存后生效。"
    );
    assert_eq!(plain_temporal["draft"]["bodyType"], "template");
    assert_eq!(plain_temporal["draft"]["body"], "中😀尾{time}");
    assert_eq!(
        plain_temporal["caret"],
        "中😀尾{time}".encode_utf16().count()
    );

    let plain_param = template_rule(
        "editor_edit",
        json!({
            "action": "insert_parameter",
            "draft": plain,
            "name": "主题",
            "required": false,
            "defaultValue": "默认",
            "options": "默认, 备选",
            "range": [1, 2]
        }),
    )
    .unwrap();
    assert_eq!(plain_param["status"], "已插入并切换为动态模板，保存后生效。");
    assert_eq!(plain_param["draft"]["bodyType"], "template");
    assert_eq!(
        plain_param["draft"]["body"],
        "中{argument name=\"主题\" default=\"默认\" options=\"默认, 备选\"}尾"
    );

    // 4. Reject surrogate split and out-of-bounds UTF-16 ranges.
    for bad_range in [json!([2, 0]), json!([1, 1]), json!([99, 0])] {
        let err = template_rule(
            "editor_edit",
            json!({
                "action": "dynamic",
                "draft": plain,
                "text": "{clipboard}",
                "range": bad_range
            }),
        )
        .unwrap_err();
        assert_eq!(err, "插入位置无效。");
    }

    // 5. LegacyDoubleBraces must never auto-promote on PlainText or Template.
    plain.syntax = owl_app_core::template::library::Syntax::LegacyDoubleBraces;
    for action in [
        json!({"action": "dynamic", "draft": plain, "text": "{clipboard}"}),
        json!({"action": "temporal", "draft": plain, "kind": "date", "format": "", "offset": ""}),
        json!({"action": "insert_parameter", "draft": plain, "name": "x", "required": true, "defaultValue": Value::Null, "options": ""}),
    ] {
        let err = template_rule("editor_edit", action).unwrap_err();
        assert_eq!(err, "请先明确切换到模板及动态字段语法。");
    }
}

#[test]
fn editor_insert_anonymous_parameter_before_existing_resets_stale_a_and_keeps_named() {
    let mut draft = Entry::new(
        "40000000-0000-0000-0000-000000000002".into(),
        "Anon".into(),
        "前{argument name=\"保留\"}中{argument}后".into(),
    );
    draft.body_type = BodyType::Template;
    draft.parameters = vec![
        owl_app_core::template::library::Parameter {
            key: "n:保留".into(),
            name: "保留".into(),
            is_required: false,
            default_value: Some("原值".into()),
            options: vec![],
        },
        owl_app_core::template::library::Parameter {
            key: "a:1".into(),
            name: "参数 1".into(),
            is_required: false,
            default_value: None,
            options: vec![],
        },
    ];

    // Insert anonymous parameter at offset 0 (before existing {argument}).
    let edited = template_rule(
        "editor_edit",
        json!({
            "action": "insert_parameter",
            "draft": draft,
            "name": "",
            "required": false,
            "defaultValue": "新",
            "options": "",
            "range": [0, 0]
        }),
    )
    .unwrap();
    let next: Entry = serde_json::from_value(edited["draft"].clone()).unwrap();
    assert_eq!(
        next.body,
        "{argument default=\"新\"}前{argument name=\"保留\"}中{argument}后"
    );
    assert_eq!(edited["caret"], "{argument default=\"新\"}".encode_utf16().count());

    // Named parameter is intact; old a:1 was reset and new a:1 holds the new settings; no duplicate a: keys.
    let named = next.parameters.iter().find(|p| p.key == "n:保留").unwrap();
    assert!(!named.is_required);
    assert_eq!(named.default_value.as_deref(), Some("原值"));

    let anon_defs: Vec<_> = next
        .parameters
        .iter()
        .filter(|p| p.key.starts_with("a:"))
        .collect();
    assert_eq!(anon_defs.len(), 1);
    assert_eq!(anon_defs[0].key, "a:1");
    assert!(!anon_defs[0].is_required);
    assert_eq!(anon_defs[0].default_value.as_deref(), Some("新"));

    // Parsed result stays consistent with zero errors/warnings and saves cleanly.
    let parsed = next.parsed(false);
    assert!(parsed.diagnostics.is_empty());
    assert_eq!(parsed.parameters.len(), 3);
    assert_eq!(parsed.parameters[0].key, "a:1");
    assert!(!parsed.parameters[0].is_required);
    assert_eq!(parsed.parameters[2].key, "a:2");
    assert!(parsed.parameters[2].is_required);

    let lib = Library {
        format_version: 1,
        entries: vec![next],
    };
    assert!(validate(&lib).is_ok());

    // Appending an anonymous parameter at the end preserves existing unshifted a:1.
    let base_from_saved = lib.entries[0].clone();
    let appended = template_rule(
        "editor_edit",
        json!({
            "action": "insert_parameter",
            "draft": base_from_saved,
            "name": "",
            "required": false,
            "defaultValue": "尾",
            "options": ""
        }),
    )
    .unwrap();
    let appended_draft: Entry = serde_json::from_value(appended["draft"].clone()).unwrap();
    let keys: Vec<_> = appended_draft
        .parameters
        .iter()
        .map(|p| p.key.as_str())
        .collect();
    assert_eq!(keys, vec!["n:保留", "a:1", "a:3"]);
    assert!(appended_draft.parsed(false).diagnostics.is_empty());

    // Replacing existing a:1 with {clipboard} resets shifted a:3 cleanly while keeping n:保留.
    let replaced_a1 = template_rule(
        "editor_edit",
        json!({
            "action": "dynamic",
            "draft": appended_draft,
            "text": "{clipboard}",
            "range": [0, "{argument default=\"新\"}".encode_utf16().count()]
        }),
    )
    .unwrap();
    let replaced_draft: Entry = serde_json::from_value(replaced_a1["draft"].clone()).unwrap();
    assert_eq!(
        replaced_draft
            .parameters
            .iter()
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>(),
        vec!["n:保留"]
    );
    assert!(replaced_draft.parsed(false).diagnostics.is_empty());

    // Inserting an anonymous parameter inside an existing {argument name="..."} tag is rejected.
    let inside_tag_err = template_rule(
        "editor_edit",
        json!({
            "action": "insert_parameter",
            "draft": draft,
            "name": "",
            "required": true,
            "defaultValue": Value::Null,
            "options": "",
            "range": [3, 0]
        }),
    )
    .unwrap_err();
    assert_eq!(inside_tag_err, "插入位置无效。");
}

#[test]
fn editor_category_brackets_detection_and_conversion_rules() {
    let mut draft = Entry::new(
        "40000000-0000-0000-0000-000000000003".into(),
        "Brackets".into(),
        "你好 [Name] 和 [name] 以及 [e\u{301}] 和 [\u{00e9}]，[收件人 (中文)]，还有 ![图](https://example.com/a.png) [文档](https://example.com) [ref][1] [ ] [x] [X] {argument name=\"[已存在]\"}。\n[1]: https://example.com".into(),
    );

    // 1. Category toggle via editor_edit (and rejection of invalid category).
    assert!(template_rule(
        "editor_edit",
        json!({"action": "category", "draft": draft, "category": "invalid"})
    )
    .is_err());
    let cat = template_rule(
        "editor_edit",
        json!({"action": "category", "draft": draft, "category": "prompt"}),
    )
    .unwrap();
    assert_eq!(cat["draft"]["category"], "prompt");
    draft = serde_json::from_value(cat["draft"].clone()).unwrap();

    // 2. Bracket detection deduplicates case-insensitively with NFC and honors pending=true.
    let detected = template_rule(
        "editor_detect_brackets",
        json!({"body": draft.body, "pending": false}),
    )
    .unwrap();
    assert_eq!(detected, json!(["Name", "e\u{301}", "收件人 (中文)"]));

    let pending_detected = template_rule(
        "editor_detect_brackets",
        json!({"body": draft.body, "pending": true}),
    )
    .unwrap();
    assert_eq!(pending_detected, json!([]));

    // 3. Preserve existing Parameter with matching nfc(&p.key) while converting right-to-left.
    draft.parameters.push(owl_app_core::template::library::Parameter {
        key: "n:Name".into(),
        name: "Name".into(),
        is_required: false,
        default_value: Some("默认值".into()),
        options: vec![],
    });
    let converted = template_rule(
        "editor_edit",
        json!({"action": "convert_brackets", "draft": draft}),
    )
    .unwrap();
    assert_eq!(converted["status"], "已将 5 处占位符转为可填参数，保存后生效。");
    let next: Entry = serde_json::from_value(converted["draft"].clone()).unwrap();
    assert!(next.body_type == BodyType::Template);
    assert!(next.body.contains("你好 {argument name=\"Name\"} 和 {argument name=\"name\"}"));
    assert!(next.body.contains("{argument name=\"收件人 (中文)\"}"));
    assert!(next.body.contains("![图](https://example.com/a.png) [文档](https://example.com) [ref][1] [ ] [x] [X] {argument name=\"[已存在]\"}"));
    assert!(next.body.contains("\n[1]: https://example.com"));

    // Existing n:Name settings preserved; n:e\u{301} and n:\u{00e9} collapsed via NFC.
    let param_keys: Vec<_> = next.parameters.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(
        param_keys,
        vec!["n:Name", "n:name", "n:e\u{301}", "n:收件人 (中文)"]
    );
    assert!(!next.parameters[0].is_required);
    assert_eq!(next.parameters[0].default_value.as_deref(), Some("默认值"));
    assert!(next.parameters[2].is_required);
    assert!(next.parsed(false).diagnostics.is_empty());

    // 4. Converting when 0 placeholders match is a no-op (keeps PlainText, status null).
    let noop_draft = Entry::new(
        "40000000-0000-0000-0000-000000000004".into(),
        "NoBrackets".into(),
        "仅普通文本 [a](b) [x]".into(),
    );
    let noop = template_rule(
        "editor_edit",
        json!({"action": "convert_brackets", "draft": noop_draft}),
    )
    .unwrap();
    assert_eq!(noop["draft"]["bodyType"], "plainText");
    assert!(noop["status"].is_null());

    // 5. Pending review and legacy syntax are rejected on convert_brackets.
    let mut pending = draft.clone();
    pending.review_state = Some(Review::Pending);
    assert!(template_rule(
        "editor_edit",
        json!({"action": "convert_brackets", "draft": pending})
    )
    .is_err());

    let mut legacy = draft;
    legacy.syntax = owl_app_core::template::library::Syntax::LegacyDoubleBraces;
    assert_eq!(
        template_rule(
            "editor_edit",
            json!({"action": "convert_brackets", "draft": legacy})
        )
        .unwrap_err(),
        "请先明确切换到模板及动态字段语法。"
    );
}

#[test]
fn editor_starter_pack_installs_valid_entries_and_skips_trigger_conflicts() {
    let ids = [
        "50000000-0000-0000-0000-000000000001",
        "50000000-0000-0000-0000-000000000002",
        "50000000-0000-0000-0000-000000000003",
    ];
    let installed = template_rule(
        "editor_starter_pack",
        json!({"library": Library::default(), "ids": ids}),
    )
    .unwrap();
    assert_eq!(installed["addedCount"], 3);
    assert_eq!(installed["firstId"], ids[0]);
    assert!(installed["status"].as_str().unwrap().contains('3'));

    let lib: Library = serde_json::from_value(installed["library"].clone()).unwrap();
    assert!(validate(&lib).is_ok());
    assert_eq!(lib.entries.len(), 3);
    assert_eq!(lib.entries[0].title, "今日日期 · Today");
    assert_eq!(lib.entries[0].trigger.as_deref(), Some(";today"));
    assert_eq!(lib.entries[0].tags, vec!["示例"]);
    assert_eq!(lib.entries[1].trigger.as_deref(), Some(";clip"));
    assert_eq!(lib.entries[2].trigger.as_deref(), Some(";brainstorm"));
    assert_eq!(lib.entries[2].parameters.len(), 1);
    assert_eq!(lib.entries[2].parameters[0].key, "n:主题");
    assert!(lib.entries[2].parsed(false).diagnostics.is_empty());

    // Installing again on the same library skips all 3 colliding triggers cleanly.
    let second_ids = [
        "50000000-0000-0000-0000-000000000011",
        "50000000-0000-0000-0000-000000000012",
        "50000000-0000-0000-0000-000000000013",
    ];
    let second = template_rule(
        "editor_starter_pack",
        json!({"library": lib, "ids": second_ids}),
    )
    .unwrap();
    assert_eq!(second["addedCount"], 0);
    assert!(second["firstId"].is_null());
    let second_lib: Library = serde_json::from_value(second["library"].clone()).unwrap();
    assert_eq!(second_lib.entries.len(), 3);

    // Prefix conflict on ";to" (Immediate) skips only ";today" and installs ";clip" + ";brainstorm".
    let partial_base = Library {
        format_version: 1,
        entries: vec![auto_entry(
            "50000000-0000-0000-0000-000000000020",
            ";to",
            Expansion::Immediate,
        )],
    };
    let partial = template_rule(
        "editor_starter_pack",
        json!({"library": partial_base, "ids": second_ids}),
    )
    .unwrap();
    assert_eq!(partial["addedCount"], 2);
    assert_eq!(partial["firstId"], second_ids[1]);
    let partial_lib: Library = serde_json::from_value(partial["library"].clone()).unwrap();
    assert!(validate(&partial_lib).is_ok());
    assert_eq!(partial_lib.entries.len(), 3);

    // Invalid UUID is rejected cleanly.
    assert!(template_rule(
        "editor_starter_pack",
        json!({
            "library": Library::default(),
            "ids": ["not-a-uuid", second_ids[1], second_ids[2]]
        })
    )
    .is_err());
}
