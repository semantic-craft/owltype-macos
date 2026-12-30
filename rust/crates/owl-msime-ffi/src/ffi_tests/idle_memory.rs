use super::*;
use crate::ffi_tests::support::*;
use crate::sessions::with_session;
use crate::{
    owl_msime_release_idle_memory, owl_msime_session_destroy, owl_msime_session_key_json,
    OwlMsimeKeyEvent,
};

// A zero-block safetensors model exercises the real loader, including I8
// dequantization on macOS, without depending on shipped weights.
fn write_model(path: &Path) {
    let header = json!({
        "__metadata__": {
            "config": r#"{"vocab":4,"n_layer":0,"n_head":1,"n_embd":2,"context":8}"#,
            "vocab": r#"["<pad>","<bos>","<unk>","你"]"#
        },
        "tok.weight": {"dtype":"I8","shape":[4,2],"data_offsets":[0,8]},
        "tok.weight.scale": {"dtype":"F32","shape":[4],"data_offsets":[8,24]},
        "pos.weight": {"dtype":"F32","shape":[8,2],"data_offsets":[24,88]},
        "ln_f.weight": {"dtype":"F32","shape":[2],"data_offsets":[88,96]},
        "ln_f.bias": {"dtype":"F32","shape":[2],"data_offsets":[96,104]}
    })
    .to_string();
    let mut data = (header.len() as u64).to_le_bytes().to_vec();
    data.extend(header.as_bytes());
    data.resize(data.len() + 104, 0);
    fs::write(path, data).unwrap();
}

#[test]
fn idle_memory_rollback_parity() {
    const FLAG: &str = "OWLTYPE_NO_IDLE_SESSION_RECLAIM";
    // Avoid mutating the process environment alongside concurrent Rust tests.
    if std::env::var_os("OWL_TEST_IDLE_CHILD").is_none() {
        for rollback in [true, false] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "rerank::idle_memory::idle_memory_rollback_parity",
                    "--nocapture",
                ])
                .env("OWL_TEST_IDLE_CHILD", "1")
                .env_remove(FLAG);
            if rollback {
                child.env(FLAG, "1");
            }
            assert!(child.status().unwrap().success());
        }
        return;
    }
    let rollback = std::env::var(FLAG).as_deref() == Ok("1");
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().canonicalize().unwrap();
    let resources = build_minimal_test_resources(&dir.join("resources"));
    let path = dir.join("model.bin");
    write_model(&path);
    let setting = json!({"enabled": true, "path": path});
    let config = json!({"keyboard": setting, "settled": setting}).to_string();
    let handles = [0, 1, 2].map(|id| {
        let (handle, error) = create_with_explicit_roots(
            &resources.join(msime_engine::assets::MAIN_DICTIONARY),
            &resources,
            &dir.join("user"),
            &dir.join(format!("cache-{id}")),
            &dir.join(format!("dict-{id}")),
        );
        assert!(error.is_none(), "{error:?}");
        assert_eq!(configure_rerank(handle, &config)["ok"], true);
        for kind in ["keyboard", "settled"] {
            assert_eq!(
                wait_for_rerank_state(handle, kind, "ready")[kind]["attached"],
                true
            );
        }
        handle
    });
    let workers = || {
        handles
            .iter()
            .filter(|&&handle| {
                with_session(handle, |s| {
                    s.rerank
                        .settled_worker
                        .as_ref()
                        .is_some_and(|worker| !worker.thread.is_finished())
                })
                .unwrap()
            })
            .count()
    };
    let first = handles[0];
    let (loaded, weights) = with_session(first, |s| {
        let model = s.rerank.settled.ready.as_ref().unwrap();
        (Arc::downgrade(model), Arc::downgrade(&model.model))
    })
    .unwrap();
    let counts = || (workers(), loaded.strong_count(), weights.strong_count());
    let before = counts();
    assert_eq!(before, (3, 6, 7));

    let key = OwlMsimeKeyEvent {
        characters: 'n' as u32,
        ..Default::default()
    };
    let press = || call_json(owl_msime_session_key_json(first, key));
    assert_eq!(press()["handled"], true);
    let composing = call_snapshot(first);
    owl_msime_release_idle_memory(first);
    assert_eq!(call_snapshot(first).generation, composing.generation);
    assert_eq!(counts(), before);
    assert!(call_action(first, r#"{"op":"clear"}"#).ok);

    let status = rerank_status(first);
    owl_msime_release_idle_memory(std::ptr::null_mut());
    owl_msime_release_idle_memory(std::ptr::null_mut());
    let after = counts();
    println!("rollback={rollback} (workers, LoadedModel, SentenceModel) {before:?} -> {after:?}");
    if rollback {
        assert_eq!(after, before);
        assert_eq!(rerank_status(first), status);
    } else {
        assert_eq!(after, (0, 0, 0));
        assert_eq!(rerank_status(first)["settled"]["state"], "idle");
    }
    let result = press();
    let frame = &result["frame"];
    assert_eq!(frame["raw_input"], composing.raw_input);
    assert_eq!(frame["candidates"][0]["text"], "你");
    let generation = frame["generation"].as_u64().unwrap();
    // A status query would attach the model before the click gets to apply_pending.
    with_session(first, |s| s.rerank.wait_for_load("keyboard")).unwrap();
    let selected = call_action(
        first,
        &format!(r#"{{"op":"select_token","index":0,"generation":{generation}}}"#),
    );
    assert!(selected.ok);
    assert!(selected.consumed, "rollback={rollback}");
    assert_eq!(selected.committed_text.as_deref(), Some("你"));

    for kind in ["keyboard", "settled"] {
        assert_eq!(
            wait_for_rerank_state(first, kind, "ready")[kind]["attached"],
            true
        );
    }
    let resumed = with_session(first, |s| {
        let model = s.rerank.settled.ready.as_ref().unwrap();
        (Arc::strong_count(model), Arc::strong_count(&model.model))
    })
    .unwrap();
    let reloaded = (workers(), resumed.0, resumed.1);
    println!("after next key: {reloaded:?}");
    assert_eq!(reloaded, if rollback { before } else { (1, 2, 3) });
    for handle in handles {
        owl_msime_session_destroy(handle);
    }
    assert_eq!(loaded.strong_count(), 0);
    assert_eq!(weights.strong_count(), 0);
}
