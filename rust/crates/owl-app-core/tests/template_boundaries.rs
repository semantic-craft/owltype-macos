use owl_app_core::storage_dispatch::dispatch_storage;
use owl_app_core::template::library::{
    automatic_valid, enable_automatic_entries, validate, BodyType, Entry, Expansion, Invocation,
    Library, Review,
};
use owl_app_core::template::parser::{parse, render, Kind};
use owl_app_core::template::rule as template_rule;
use owl_app_core::template::session::{rule as session_rule, Session};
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

fn feed_text(recognizer: &mut Session, index: &Session, text: &str, can_start: bool) -> Value {
    let mut last = json!({"kind": "pass"});
    for ch in text.chars() {
        last = recognizer
            .event(
                "consume",
                json!({"input": "text", "text": ch.to_string(), "canStart": can_start}),
                Some(index),
            )
            .unwrap();
    }
    last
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
    let index = Session::create("index", json!(library.entries)).unwrap();
    let mut recognizer = Session::create("recognizer", Value::Null).unwrap();
    assert_eq!(
        feed_text(&mut recognizer, &index, trigger, true)["kind"],
        "invoke"
    );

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
    let index = Session::create("index", json!(entries)).unwrap();
    let mut index_mut = Session::create("index", json!(entries)).unwrap();
    assert_eq!(
        index_mut
            .event("has_prefix", json!({"text": ";"}), None)
            .unwrap(),
        json!(true)
    );
    assert_eq!(
        index_mut
            .event("has_prefix", json!({"text": "/"}), None)
            .unwrap(),
        json!(true)
    );
    assert_eq!(
        index_mut
            .event("has_prefix", json!({"text": "a"}), None)
            .unwrap(),
        json!(false)
    );
    assert_eq!(
        index_mut.event("prefixes", Value::Null, None).unwrap(),
        json!(["/", ":", ";", "\\"])
    );

    let mut recognizer = Session::create("recognizer", Value::Null).unwrap();
    for trigger in [";system1", ";;idea", "/eli5", ":shrug", "::wave"] {
        let step = feed_text(&mut recognizer, &index, trigger, true);
        assert_eq!(step["kind"], "invoke", "trigger {trigger}");
        assert_eq!(step["trigger"], trigger);
        assert!(step["delimiter"].is_null());
    }

    // Delimiter mode accepts ':' as a delimiter even when ':' is also a registered prefix.
    assert_eq!(
        feed_text(&mut recognizer, &index, "\\tex", true),
        json!({"kind": "mark", "text": "\\tex"})
    );
    let delim_step = recognizer
        .event(
            "consume",
            json!({"input": "text", "text": ":", "canStart": true}),
            Some(&index),
        )
        .unwrap();
    assert_eq!(delim_step["kind"], "invoke");
    assert_eq!(delim_step["trigger"], "\\tex");
    assert_eq!(delim_step["delimiter"], ":");

    // Single ';' followed by a non-matching letter replays ';' and does not consume 'n' (Chinese typing).
    assert_eq!(
        feed_text(&mut recognizer, &index, ";", true),
        json!({"kind": "mark", "text": ";"})
    );
    assert_eq!(
        recognizer
            .event(
                "consume",
                json!({"input": "text", "text": "n", "canStart": true}),
                Some(&index),
            )
            .unwrap(),
        json!({"kind": "restore", "replay": true, "text": ";", "consume": false})
    );

    // Single '/' followed by a non-matching letter replays '/' without consuming 'h'.
    assert_eq!(
        feed_text(&mut recognizer, &index, "/", true),
        json!({"kind": "mark", "text": "/"})
    );
    assert_eq!(
        recognizer
            .event(
                "consume",
                json!({"input": "text", "text": "h", "canStart": true}),
                Some(&index),
            )
            .unwrap(),
        json!({"kind": "restore", "replay": true, "text": "/", "consume": false})
    );

    // Multi-char miss consumes the failing ASCII key and flushes literally without replay.
    assert_eq!(
        feed_text(&mut recognizer, &index, ";sy", true),
        json!({"kind": "mark", "text": ";sy"})
    );
    assert_eq!(
        recognizer
            .event(
                "consume",
                json!({"input": "text", "text": "z", "canStart": true}),
                Some(&index),
            )
            .unwrap(),
        json!({"kind": "restore", "replay": false, "text": ";syz", "consume": true})
    );

    // Backspace to empty clears; escape restores and consumes escape.
    assert_eq!(
        feed_text(&mut recognizer, &index, ";s", true),
        json!({"kind": "mark", "text": ";s"})
    );
    assert_eq!(
        recognizer
            .event("consume", json!({"input": "backspace"}), Some(&index))
            .unwrap(),
        json!({"kind": "mark", "text": ";"})
    );
    assert_eq!(
        recognizer
            .event("consume", json!({"input": "backspace"}), Some(&index))
            .unwrap(),
        json!({"kind": "clear", "text": ""})
    );
    assert_eq!(
        feed_text(&mut recognizer, &index, "/e", true),
        json!({"kind": "mark", "text": "/e"})
    );
    assert_eq!(
        recognizer
            .event("consume", json!({"input": "escape"}), Some(&index))
            .unwrap(),
        json!({"kind": "restore", "replay": false, "text": "/e", "consume": true})
    );

    // Unregistered prefix passes straight through with zero interception.
    let semi_only = Session::create(
        "index",
        json!([auto_entry(
            "11111111-1111-1111-1111-111111111111",
            ";system1",
            Expansion::Immediate,
        )]),
    )
    .unwrap();
    assert_eq!(
        feed_text(&mut recognizer, &semi_only, "/", true),
        json!({"kind": "pass"})
    );

    // Source validation accepts new single-prefix triggers.
    let source = session_rule(
        "source",
        json!({
            "pending": false,
            "invocation": "automatic",
            "entryTrigger": ";system1",
            "mode": "immediate",
            "trigger": ";system1",
            "delimiter": Value::Null,
            "start": 0,
            "marked": ";system",
        }),
    );
    assert_eq!(source["valid"], json!(true));
    assert_eq!(source["original"], json!(";system1"));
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
