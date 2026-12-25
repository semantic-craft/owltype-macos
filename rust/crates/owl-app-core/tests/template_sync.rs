use owl_app_core::storage_dispatch::dispatch_storage;
use owl_app_core::template::library::{
    validate, BodyType, Entry, Expansion, Invocation, Library,
};
use owl_app_core::template::rule as template_rule;
use owl_app_core::template::sync::{
    ReplicaEntry, ReplicaEnvelope, ReplicaTombstone, SyncState,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

const DEV_A: &str = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA";
const DEV_B: &str = "BBBBBBBB-BBBB-4BBB-8BBB-BBBBBBBBBBBB";

const ID_1: &str = "11111111-1111-4111-8111-111111111111";
const ID_2: &str = "22222222-2222-4222-8222-222222222222";
const ID_3: &str = "33333333-3333-4333-8333-333333333333";
const ID_4: &str = "44444444-4444-4444-8444-444444444444";
const ID_5: &str = "55555555-5555-4555-8555-555555555555";
const ID_6: &str = "66666666-6666-4666-8666-666666666666";

fn temp_data_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "owl-app-core-sync-{label}-{}-{}",
        std::process::id(),
        owl_app_core::storage::host::next_uuid_v4()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn auto_entry(id: &str, title: &str, body: &str, trigger: &str, body_type: BodyType) -> Entry {
    let mut e = Entry::new(id.to_owned(), title.to_owned(), body.to_owned());
    e.body_type = body_type;
    e.trigger = Some(trigger.to_owned());
    e.invocation_mode = Invocation::Automatic;
    e.expansion_mode = Expansion::Immediate;
    e
}

fn starter_pack(ids: [&str; 3]) -> Library {
    Library {
        format_version: 1,
        entries: vec![
            auto_entry(
                ids[0],
                "今日日期",
                "{date format=\"yyyy-MM-dd\"}",
                ";today",
                BodyType::Template,
            ),
            auto_entry(
                ids[1],
                "引用剪贴板",
                "> {clipboard}",
                ";clip",
                BodyType::Template,
            ),
            auto_entry(
                ids[2],
                "头脑风暴",
                "请帮我围绕 {argument name=\"主题\"} 头脑风暴。",
                ";brainstorm",
                BodyType::Template,
            ),
        ],
    }
}

fn read_state(dir: &Path) -> SyncState {
    let raw = fs::read(dir.join("owl_template_sync_state.json")).unwrap();
    serde_json::from_slice(&raw).unwrap()
}

fn read_library(dir: &Path) -> Library {
    let raw = fs::read(dir.join("owl_templates.json")).unwrap();
    serde_json::from_slice(&raw).unwrap()
}

// R7: Cross-UUID first-sync deduplication for starter packs across 2 Macs.
#[test]
fn r7_cross_uuid_starter_pack_first_sync_converges_cleanly() {
    let dir_a = temp_data_dir("r7-a");
    let dir_b = temp_data_dir("r7-b");
    let a_path = dir_a.to_str().unwrap();
    let b_path = dir_b.to_str().unwrap();

    // Mac A and Mac B independently installed the exact same 3 starter entries under distinct UUIDs.
    dispatch_storage(
        a_path,
        "library_save",
        json!({"library": starter_pack([ID_4, ID_5, ID_6]), "expected": Value::Null}),
        None,
    )
    .unwrap();
    dispatch_storage(
        b_path,
        "library_save",
        json!({"library": starter_pack([ID_1, ID_2, ID_3]), "expected": Value::Null}),
        None,
    )
    .unwrap();

    // Round 1: Mac B exports first.
    let (res_b1, committed_b1) = dispatch_storage(
        b_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_B,
            "deviceName": "Helios",
            "nowMs": 10_000,
            "localLibraryMtimeMs": 9_000,
            "replicas": []
        }),
        None,
    )
    .unwrap();
    assert!(!committed_b1);
    assert_eq!(res_b1["replicaShouldWrite"], true);
    let rep_b1 = res_b1["replicaJson"].as_str().unwrap().to_owned();

    // Round 1: Mac A reconciles with Mac B's replica -> deduplicates onto min_id (ID_1, ID_2, ID_3).
    let (res_a1, committed_a1) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "Karios",
            "nowMs": 10_500,
            "localLibraryMtimeMs": 8_000,
            "replicas": [
                {"fileName": format!("{DEV_B}.json"), "rawJson": rep_b1, "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(committed_a1);
    assert_eq!(res_a1["summary"]["deduplicatedCount"], 3);
    assert_eq!(res_a1["summary"]["triggerConflictsDemoted"], 0);
    let rep_a1 = res_a1["replicaJson"].as_str().unwrap().to_owned();

    let lib_a = read_library(&dir_a);
    assert!(validate(&lib_a).is_ok());
    assert_eq!(lib_a.entries.len(), 3);
    assert!(lib_a
        .entries
        .iter()
        .all(|e| e.invocation_mode == Invocation::Automatic));
    let ids_a: Vec<&str> = lib_a.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids_a, vec![ID_1, ID_2, ID_3]);

    // Round 2 on Mac B seeing Mac A's replica: converges with zero demotions, zero duplicates.
    let (res_b2, committed_b2) = dispatch_storage(
        b_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_B,
            "deviceName": "Helios",
            "nowMs": 11_000,
            "localLibraryMtimeMs": 9_000,
            "replicas": [
                {"fileName": format!("{DEV_B}.json"), "rawJson": rep_b1, "readError": null},
                {"fileName": format!("{DEV_A}.json"), "rawJson": rep_a1, "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(!committed_b2);
    assert_eq!(res_b2["summary"]["triggerConflictsDemoted"], 0);
    let rep_b2 = res_b2["replicaJson"].as_str().unwrap().to_owned();

    // Round 2 on Mac A seeing Mac B's updated replica: fixed point, zero writes!
    let (res_a2, committed_a2) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "Karios",
            "nowMs": 12_000,
            "localLibraryMtimeMs": 10_500,
            "replicas": [
                {"fileName": format!("{DEV_A}.json"), "rawJson": rep_a1, "readError": null},
                {"fileName": format!("{DEV_B}.json"), "rawJson": rep_b2, "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(!committed_a2);
    assert_eq!(res_a2["localLibraryChanged"], false);
    assert_eq!(res_a2["localStateChanged"], false);
    assert_eq!(res_a2["replicaShouldWrite"], false);
    assert!(res_a2["replicaJson"].is_null());

    let _ = fs::remove_dir_all(dir_a);
    let _ = fs::remove_dir_all(dir_b);
}

// R8: Trigger / candidate / alias / immediate-prefix conflict projection reaches fixed point in 1 round.
#[test]
fn r8_trigger_conflicts_demote_and_converge_without_ping_pong() {
    let dir_a = temp_data_dir("r8-a");
    let dir_b = temp_data_dir("r8-b");
    let a_path = dir_a.to_str().unwrap();
    let b_path = dir_b.to_str().unwrap();

    // Mac A: ';hi' (older), 'mail' candidate (older)
    let mut cand_a = Entry::new(ID_3.into(), "Mail A".into(), "body A".into());
    cand_a.trigger = Some("mail".into());
    cand_a.invocation_mode = Invocation::Candidate;
    cand_a.candidate_aliases = vec!["vmail".into()];
    let lib_a_init = Library {
        format_version: 1,
        entries: vec![
            auto_entry(ID_1, "Hi A", "hello A", ";hi", BodyType::PlainText),
            cand_a,
        ],
    };
    dispatch_storage(
        a_path,
        "library_save",
        json!({"library": lib_a_init, "expected": Value::Null}),
        None,
    )
    .unwrap();

    // Mac B: ';hi' (newer, different content), 'mail' candidate (newer, different content)
    let mut cand_b = Entry::new(ID_4.into(), "Mail B".into(), "body B".into());
    cand_b.trigger = Some("mail".into());
    cand_b.invocation_mode = Invocation::Candidate;
    let lib_b_init = Library {
        format_version: 1,
        entries: vec![
            auto_entry(ID_2, "Hi B", "hello B", ";hi", BodyType::PlainText),
            cand_b,
        ],
    };
    dispatch_storage(
        b_path,
        "library_save",
        json!({"library": lib_b_init, "expected": Value::Null}),
        None,
    )
    .unwrap();

    let (rb1, _) = dispatch_storage(
        b_path,
        "template_sync_reconcile",
        json!({"deviceId": DEV_B, "deviceName": "B", "nowMs": 5_000, "localLibraryMtimeMs": 4_000, "replicas": []}),
        None,
    )
    .unwrap();
    let rep_b1 = rb1["replicaJson"].as_str().unwrap().to_owned();

    let (ra1, committed_a1) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "A",
            "nowMs": 5_100,
            "localLibraryMtimeMs": 2_000,
            "replicas": [{"fileName": format!("{DEV_B}.json"), "rawJson": rep_b1, "readError": null}]
        }),
        None,
    )
    .unwrap();
    assert!(committed_a1);
    assert_eq!(ra1["summary"]["triggerConflictsDemoted"], 2);
    assert_eq!(ra1["warnings"].as_array().unwrap().len(), 2);
    let rep_a1 = ra1["replicaJson"].as_str().unwrap().to_owned();

    let merged_a = read_library(&dir_a);
    assert!(validate(&merged_a).is_ok());
    assert_eq!(merged_a.entries.len(), 4);
    let e1 = merged_a.entries.iter().find(|e| e.id == ID_1).unwrap();
    assert_eq!(e1.invocation_mode, Invocation::SearchOnly);
    assert_eq!(e1.trigger.as_deref(), Some(";hi"));
    assert_eq!(e1.body, "hello A");
    let e3 = merged_a.entries.iter().find(|e| e.id == ID_3).unwrap();
    assert_eq!(e3.invocation_mode, Invocation::SearchOnly);
    assert!(e3.candidate_aliases.is_empty());

    // Mac A re-reconciles even before Mac B updates -> zero ping-pong, zero writes!
    let (ra2, committed_a2) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "A",
            "nowMs": 5_200,
            "localLibraryMtimeMs": 5_100,
            "replicas": [
                {"fileName": format!("{DEV_A}.json"), "rawJson": rep_a1, "readError": null},
                {"fileName": format!("{DEV_B}.json"), "rawJson": rep_b1, "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(!committed_a2);
    assert_eq!(ra2["localLibraryChanged"], false);
    assert_eq!(ra2["localStateChanged"], false);
    assert_eq!(ra2["replicaShouldWrite"], false);

    let _ = fs::remove_dir_all(dir_a);
    let _ = fs::remove_dir_all(dir_b);
}

// R9: exposedToAgents stays strictly machine-local across export, local toggle, remote edit, and dedup.
#[test]
fn r9_exposed_to_agents_is_strictly_machine_local() {
    let dir_a = temp_data_dir("r9-a");
    let a_path = dir_a.to_str().unwrap();

    let mut e1 = auto_entry(ID_1, "AgentSnippet", "v1", ";ag", BodyType::PlainText);
    e1.exposed_to_agents = Some(true);
    dispatch_storage(
        a_path,
        "library_save",
        json!({"library": {"formatVersion": 1, "entries": [e1]}, "expected": Value::Null}),
        None,
    )
    .unwrap();

    let (r1, _) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({"deviceId": DEV_A, "deviceName": "MacA", "nowMs": 1_000, "localLibraryMtimeMs": 900, "replicas": []}),
        None,
    )
    .unwrap();
    let rep_a1 = r1["replicaJson"].as_str().unwrap().to_owned();
    assert!(!rep_a1.contains("exposedToAgents"));
    let ts_before = read_state(&dir_a).entries[ID_1].updated_at_ms;

    // Toggle exposedToAgents locally from Some(true) -> Some(false): no updatedAtMs bump, no replica rewrite.
    let mut e1_off = auto_entry(ID_1, "AgentSnippet", "v1", ";ag", BodyType::PlainText);
    e1_off.exposed_to_agents = Some(false);
    dispatch_storage(
        a_path,
        "library_save",
        json!({"library": {"formatVersion": 1, "entries": [e1_off]}, "expected": Value::Null, "nowMs": 2_000}),
        None,
    )
    .unwrap();
    assert_eq!(read_state(&dir_a).entries[ID_1].updated_at_ms, ts_before);

    let (r2, _) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": 3_000,
            "localLibraryMtimeMs": 2_000,
            "replicas": [{"fileName": format!("{DEV_A}.json"), "rawJson": rep_a1, "readError": null}]
        }),
        None,
    )
    .unwrap();
    assert_eq!(r2["replicaShouldWrite"], false);
    assert_eq!(read_library(&dir_a).entries[0].exposed_to_agents, Some(false));

    // Re-expose locally, then receive remote update to ID_1 AND a new remote ID_2 (even if crafted with exposedToAgents: true).
    let mut e1_on = auto_entry(ID_1, "AgentSnippet", "v1", ";ag", BodyType::PlainText);
    e1_on.exposed_to_agents = Some(true);
    dispatch_storage(
        a_path,
        "library_save",
        json!({"library": {"formatVersion": 1, "entries": [e1_on]}, "expected": Value::Null, "nowMs": 3_500}),
        None,
    )
    .unwrap();

    let e1_remote = auto_entry(ID_1, "AgentSnippet", "v2-remote", ";ag", BodyType::PlainText);
    let mut e2_remote = auto_entry(ID_2, "RemoteNew", "r2", ";rn", BodyType::PlainText);
    e2_remote.exposed_to_agents = Some(true); // malicious/crafted remote replica
    let remote_env = ReplicaEnvelope {
        format_version: 1,
        device_id: DEV_B.into(),
        device_name: "MacB".into(),
        exported_at_ms: 4_000,
        entries: vec![
            ReplicaEntry { entry: e1_remote, updated_at_ms: 4_000, updated_by_device_id: DEV_B.into() },
            ReplicaEntry { entry: e2_remote, updated_at_ms: 4_000, updated_by_device_id: DEV_B.into() },
        ],
        tombstones: vec![],
    };
    let (r3, committed_3) = dispatch_storage(
        a_path,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": 5_000,
            "localLibraryMtimeMs": 3_500,
            "replicas": [
                {"fileName": format!("{DEV_A}.json"), "rawJson": rep_a1, "readError": null},
                {"fileName": format!("{DEV_B}.json"), "rawJson": serde_json::to_string(&remote_env).unwrap(), "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(committed_3);
    assert!(!r3["replicaJson"].as_str().unwrap().contains("exposedToAgents"));
    let lib = read_library(&dir_a);
    let saved_1 = lib.entries.iter().find(|e| e.id == ID_1).unwrap();
    let saved_2 = lib.entries.iter().find(|e| e.id == ID_2).unwrap();
    assert_eq!(saved_1.body, "v2-remote");
    assert_eq!(saved_1.exposed_to_agents, Some(true));
    assert_eq!(saved_2.exposed_to_agents, None);

    // Dedup preserves Some(true) when local losing UUID had exposedToAgents == Some(true).
    let mut local_dup = auto_entry(ID_4, "Dedup", "same", ";dd", BodyType::PlainText);
    local_dup.exposed_to_agents = Some(true);
    let remote_dup = auto_entry(ID_3, "Dedup", "same", ";dd", BodyType::PlainText);
    let dedup_res = template_rule(
        "sync_merge",
        json!({
            "localLibrary": {"formatVersion": 1, "entries": [local_dup]},
            "localState": null,
            "localLibraryMtimeMs": 1_000,
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": 2_000,
            "ownReplicaRaw": null,
            "remoteReplicas": [{
                "fileName": format!("{DEV_B}.json"),
                "rawJson": serde_json::to_string(&ReplicaEnvelope {
                    format_version: 1,
                    device_id: DEV_B.into(),
                    device_name: "MacB".into(),
                    exported_at_ms: 1_500,
                    entries: vec![ReplicaEntry { entry: remote_dup, updated_at_ms: 1_500, updated_by_device_id: DEV_B.into() }],
                    tombstones: vec![]
                }).unwrap(),
                "readError": null
            }]
        }),
    )
    .unwrap();
    assert_eq!(dedup_res["mergedLibrary"]["entries"][0]["id"], ID_3);
    assert_eq!(dedup_res["mergedLibrary"]["entries"][0]["exposedToAgents"], true);

    let _ = fs::remove_dir_all(dir_a);
}

// R10: Legacy formatVersion: 1 migration preserves exact raw UTF-8 (NFD e\u{301}) without rewriting owl_templates.json.
#[test]
fn r10_legacy_format_v1_migration_preserves_exact_utf8_bytes() {
    let dir = temp_data_dir("r10");
    let data_dir = dir.to_str().unwrap();

    let nfd_body = "Cafe\u{0301} raw bytes";
    let e = Entry::new(ID_1.into(), "NFD".into(), nfd_body.into());
    let lib = Library {
        format_version: 1,
        entries: vec![e],
    };
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": lib, "expected": Value::Null}),
        None,
    )
    .unwrap();
    let raw_before = fs::read(dir.join("owl_templates.json")).unwrap();
    assert!(!dir.join("owl_template_sync_state.json").exists());

    let (res, committed) = dispatch_storage(
        data_dir,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": 50_000,
            "localLibraryMtimeMs": 42_000,
            "replicas": []
        }),
        None,
    )
    .unwrap();
    assert!(!committed);
    assert_eq!(res["localLibraryChanged"], false);
    assert_eq!(res["localStateChanged"], true);

    let raw_after = fs::read(dir.join("owl_templates.json")).unwrap();
    assert_eq!(raw_before, raw_after);
    let loaded = read_library(&dir);
    assert_eq!(loaded.format_version, 1);
    assert_eq!(loaded.entries[0].body, nfd_body);

    let state = read_state(&dir);
    assert_eq!(state.entries[ID_1].updated_at_ms, 42_000);
    assert_eq!(state.entries[ID_1].updated_by_device_id, DEV_A);

    let _ = fs::remove_dir_all(dir);
}

// R11: Corrupt remote replicas skipped with warning; corrupt local library aborts safely; corrupt local sync state rebuilds.
#[test]
fn r11_corrupt_remote_and_local_safety() {
    let dir = temp_data_dir("r11");
    let data_dir = dir.to_str().unwrap();

    let e1 = auto_entry(ID_1, "Keep", "safe", ";keep", BodyType::PlainText);
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": {"formatVersion": 1, "entries": [e1]}, "expected": Value::Null}),
        None,
    )
    .unwrap();

    // Corrupt local sync state file.
    fs::write(dir.join("owl_template_sync_state.json"), b"{corrupt json").unwrap();

    // Build 5 bad remote replicas: readError, truncated JSON, wrong formatVersion, duplicate IDs, invalid entry.
    let wrong_ver = serde_json::to_string(&ReplicaEnvelope {
        format_version: 2,
        device_id: DEV_B.into(),
        device_name: "B".into(),
        exported_at_ms: 100,
        entries: vec![],
        tombstones: vec![],
    })
    .unwrap();
    let dup_ids = serde_json::to_string(&ReplicaEnvelope {
        format_version: 1,
        device_id: DEV_B.into(),
        device_name: "B".into(),
        exported_at_ms: 100,
        entries: vec![
            ReplicaEntry {
                entry: Entry::new(ID_2.into(), "A".into(), "a".into()),
                updated_at_ms: 100,
                updated_by_device_id: DEV_B.into(),
            },
            ReplicaEntry {
                entry: Entry::new(ID_2.into(), "B".into(), "b".into()),
                updated_at_ms: 100,
                updated_by_device_id: DEV_B.into(),
            },
        ],
        tombstones: vec![],
    })
    .unwrap();
    let overlap_tomb = serde_json::to_string(&ReplicaEnvelope {
        format_version: 1,
        device_id: DEV_B.into(),
        device_name: "B".into(),
        exported_at_ms: 100,
        entries: vec![ReplicaEntry {
            entry: Entry::new(ID_2.into(), "A".into(), "a".into()),
            updated_at_ms: 100,
            updated_by_device_id: DEV_B.into(),
        }],
        tombstones: vec![ReplicaTombstone {
            id: ID_2.into(),
            deleted_at_ms: 100,
            deleted_by_device_id: DEV_B.into(),
        }],
    })
    .unwrap();
    let bad_entry = serde_json::to_string(&ReplicaEnvelope {
        format_version: 1,
        device_id: DEV_B.into(),
        device_name: "B".into(),
        exported_at_ms: 100,
        entries: vec![ReplicaEntry {
            entry: Entry::new(ID_2.into(), "   ".into(), "body".into()), // empty trimmed title!
            updated_at_ms: 100,
            updated_by_device_id: DEV_B.into(),
        }],
        tombstones: vec![],
    })
    .unwrap();

    let (res, committed) = dispatch_storage(
        data_dir,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": 10_000,
            "localLibraryMtimeMs": 9_000,
            "replicas": [
                {"fileName": "r1.json", "rawJson": null, "readError": "read_failed"},
                {"fileName": "r2.json", "rawJson": "{truncated", "readError": null},
                {"fileName": "r3.json", "rawJson": wrong_ver, "readError": null},
                {"fileName": "r4.json", "rawJson": dup_ids, "readError": null},
                {"fileName": "r5.json", "rawJson": overlap_tomb, "readError": null},
                {"fileName": "r6.json", "rawJson": bad_entry, "readError": null}
            ]
        }),
        None,
    )
    .unwrap();
    assert!(!committed);
    assert_eq!(res["summary"]["remoteReplicasSkipped"], 6);
    assert_eq!(res["summary"]["remoteReplicasRead"], 0);
    let warnings: Vec<&str> = res["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    assert!(warnings.contains(&"本地同步状态已自动重建"));
    assert!(warnings.contains(&"已跳过损坏的远端副本：r1.json"));
    assert!(warnings.contains(&"已跳过损坏的远端副本：r6.json"));
    assert_eq!(read_library(&dir).entries.len(), 1);
    assert_eq!(read_state(&dir).device_id, DEV_A);

    // Corrupt local owl_templates.json -> must abort with Err("library_unavailable") and write nothing.
    let corrupt_bytes = b"not valid library json";
    fs::write(dir.join("owl_templates.json"), corrupt_bytes).unwrap();
    let state_before = fs::read(dir.join("owl_template_sync_state.json")).unwrap();
    let err = dispatch_storage(
        data_dir,
        "template_sync_reconcile",
        json!({"deviceId": DEV_A, "deviceName": "MacA", "nowMs": 20_000, "localLibraryMtimeMs": null, "replicas": []}),
        None,
    )
    .unwrap_err();
    assert_eq!(err, "library_unavailable");
    assert_eq!(fs::read(dir.join("owl_templates.json")).unwrap(), corrupt_bytes);
    assert_eq!(fs::read(dir.join("owl_template_sync_state.json")).unwrap(), state_before);

    let _ = fs::remove_dir_all(dir);
}

// R12: Storage mutation hooks (library_save, library_delete, import_commit).
#[test]
fn r12_storage_mutation_hooks_update_sync_state_only_when_present() {
    let dir = temp_data_dir("r12");
    let data_dir = dir.to_str().unwrap();

    // 1. Sync NOT enabled -> library_save / import_commit / library_delete NEVER create sync state.
    let e1 = auto_entry(ID_1, "One", "body1", ";one", BodyType::PlainText);
    let e2 = auto_entry(ID_2, "Two", "body2", ";two", BodyType::PlainText);
    let lib1 = Library { format_version: 1, entries: vec![e1.clone()] };
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": lib1, "expected": Value::Null, "nowMs": 1_000}),
        None,
    )
    .unwrap();
    assert!(!dir.join("owl_template_sync_state.json").exists());

    dispatch_storage(
        data_dir,
        "import_commit",
        json!({"plan": {"baseline": lib1, "additions": [e2.clone()]}, "nowMs": 1_500}),
        None,
    )
    .unwrap();
    assert!(!dir.join("owl_template_sync_state.json").exists());

    let lib12 = Library { format_version: 1, entries: vec![e1.clone(), e2.clone()] };
    dispatch_storage(
        data_dir,
        "library_delete",
        json!({"id": ID_2, "expected": lib12, "nowMs": 1_800}),
        None,
    )
    .unwrap();
    assert!(!dir.join("owl_template_sync_state.json").exists());

    // 2. Enable sync via initial reconcile -> sync state file now exists.
    dispatch_storage(
        data_dir,
        "template_sync_reconcile",
        json!({"deviceId": DEV_A, "deviceName": "MacA", "nowMs": 2_000, "localLibraryMtimeMs": 1_800, "replicas": []}),
        None,
    )
    .unwrap();
    assert!(dir.join("owl_template_sync_state.json").exists());

    // library_save updates ID_1 timestamp immediately.
    let e1_edited = auto_entry(ID_1, "One", "body1-edited", ";one", BodyType::PlainText);
    let lib_edited = Library { format_version: 1, entries: vec![e1_edited.clone()] };
    dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": lib_edited, "expected": lib1, "nowMs": 3_000}),
        None,
    )
    .unwrap();
    let st_after_save = read_state(&dir);
    assert_eq!(st_after_save.entries[ID_1].updated_at_ms, 3_000);
    assert_eq!(st_after_save.entries[ID_1].updated_by_device_id, DEV_A);

    // import_commit records newly imported ID_2 immediately.
    dispatch_storage(
        data_dir,
        "import_commit",
        json!({"plan": {"baseline": lib_edited, "additions": [e2.clone()]}, "nowMs": 4_000}),
        None,
    )
    .unwrap();
    let st_after_import = read_state(&dir);
    assert_eq!(st_after_import.entries[ID_1].updated_at_ms, 3_000);
    assert_eq!(st_after_import.entries[ID_2].updated_at_ms, 4_000);

    // library_delete records tombstone for ID_2 immediately.
    let lib_both = Library { format_version: 1, entries: vec![e1_edited, e2] };
    dispatch_storage(
        data_dir,
        "library_delete",
        json!({"id": ID_2, "expected": lib_both, "nowMs": 5_000}),
        None,
    )
    .unwrap();
    let st_after_del = read_state(&dir);
    assert!(!st_after_del.entries.contains_key(ID_2));
    assert_eq!(st_after_del.tombstones[ID_2].deleted_at_ms, 5_000);
    assert_eq!(st_after_del.tombstones[ID_2].deleted_by_device_id, DEV_A);

    let _ = fs::remove_dir_all(dir);
}

// Regression (P1 #2): Sidecar sync state I/O failure after owl_templates.json commit is non-fatal.
#[test]
fn regression_sidecar_io_error_does_not_fail_library_save_or_suppress_commit() {
    let dir = temp_data_dir("sidecar-err");
    let data_dir = dir.to_str().unwrap();

    let target = dir.join("decoy.json");
    fs::write(&target, b"{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, dir.join("owl_template_sync_state.json")).unwrap();

    let e1 = auto_entry(ID_1, "One", "body1", ";one", BodyType::PlainText);
    let lib1 = Library { format_version: 1, entries: vec![e1] };
    let (res, committed) = dispatch_storage(
        data_dir,
        "library_save",
        json!({"library": lib1, "expected": Value::Null, "nowMs": 1_000}),
        None,
    )
    .expect("symlinked/unreadable sidecar must not fail library_save");
    assert_eq!(res, json!(true));
    assert!(committed, "library_committed effect must still fire");
    assert_eq!(read_library(&dir).entries.len(), 1);

    let _ = fs::remove_dir_all(dir);
}

// Regression (P0 #2 via dispatch_storage): evictedPlaceholderCount prevents tombstone pruning.
#[test]
fn regression_storage_reconcile_honors_evicted_placeholder_count_for_tombstone_gc() {
    let dir = temp_data_dir("evicted-gc");
    let data_dir = dir.to_str().unwrap();

    let deleted_at = 1_000_000u64;
    let state = SyncState {
        format_version: 1,
        device_id: DEV_A.into(),
        entries: std::collections::BTreeMap::new(),
        tombstones: std::collections::BTreeMap::from([(
            ID_1.into(),
            owl_app_core::template::sync::SyncTombstoneMeta {
                deleted_at_ms: deleted_at,
                deleted_by_device_id: DEV_A.into(),
            },
        )]),
    };
    fs::write(
        dir.join("owl_template_sync_state.json"),
        serde_json::to_vec_pretty(&state).unwrap(),
    )
    .unwrap();

    let (res, _) = dispatch_storage(
        data_dir,
        "template_sync_reconcile",
        json!({
            "deviceId": DEV_A,
            "deviceName": "MacA",
            "nowMs": deleted_at + owl_app_core::template::sync::TOMBSTONE_TTL_MS + 10_000,
            "localLibraryMtimeMs": null,
            "replicas": [],
            "evictedPlaceholderCount": 1
        }),
        None,
    )
    .unwrap();
    assert_eq!(res["localStateChanged"], false);
    assert!(read_state(&dir).tombstones.contains_key(ID_1));

    let _ = fs::remove_dir_all(dir);
}
