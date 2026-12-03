#![allow(unsafe_code)] // These tests exercise the native ABI.

use owl_msime_ffi::{
    owl_app_abi_version, owl_app_call, owl_app_session_call, owl_app_session_free,
    owl_app_session_new, owl_msime_host_effect_call, owl_msime_session_destroy,
    owl_msime_session_handle_action_json, owl_msime_session_snapshot_json,
    owl_msime_simplified_to_traditional_json, owl_msime_smart_punctuation_json,
    owl_msime_string_free,
};
use serde_json::{json, Value};
use std::ffi::{c_char, CStr};
use std::ptr::{null, null_mut, without_provenance_mut};

fn take_json(result: *mut c_char) -> Value {
    assert!(!result.is_null());
    unsafe {
        let decoded = serde_json::from_slice(CStr::from_ptr(result).to_bytes());
        owl_msime_string_free(result);
        decoded.unwrap()
    }
}

#[test]
fn app_call_rejects_bad_envelopes_and_preserves_escaped_nul() {
    let call = |input: &[u8]| unsafe {
        take_json(owl_app_call(
            owl_app_abi_version(),
            input.as_ptr(),
            input.len(),
        ))
    };
    let deep = format!(
        "{{\"operation\":\"provider_rule\",\"rule\":\"trim\",\"args\":{}0{}}}",
        "[".repeat(256),
        "]".repeat(256)
    );
    for invalid in [
        &b"{\"operation\":\"\xff\"}"[..],
        b"{\"operation\":\"resource_catalog\"}\0",
        b"{\"operation\":\"not_an_opcode\"}",
        deep.as_bytes(),
    ] {
        assert_eq!(call(invalid), json!({"ok":false,"error":"invalid_request"}));
    }

    // A valid non-storage envelope just over the 32 MiB control-call limit.
    let mut oversized = br#"{"operation":"resource_catalog"}"#.to_vec();
    oversized.resize(32 * 1024 * 1024 + 1, b' ');
    assert_eq!(
        call(&oversized),
        json!({"ok":false,"error":"invalid_request"})
    );

    let escaped = br#"{"operation":"provider_rule","rule":"trim","args":{"text":" a\u0000b "}}"#;
    assert_eq!(call(escaped), json!({"ok":true,"value":"a\0b"}));
}

#[test]
fn app_session_rejects_null_handles_and_aliasing_and_keeps_json_nul() {
    let version = owl_app_abi_version();
    let request = br#"{"kind":"providerStream","args":{}}"#;
    let mut output = null_mut();
    unsafe {
        let missing = owl_app_session_new(version, null(), 1, &mut output);
        assert!(missing.is_null());
        assert_eq!(take_json(output)["error"], "invalid_request");
        assert_eq!(
            take_json(owl_msime_host_effect_call(
                version,
                request.as_ptr(),
                request.len(),
                null_mut(),
                None
            ))["error"],
            "invalid_request"
        );
        assert_eq!(
            take_json(owl_app_session_call(
                null_mut(),
                request.as_ptr(),
                request.len(),
                null()
            ))["error"],
            "invalid_request"
        );

        let init = br#"{"kind":"providerStream","args":{"responses":true}}"#;
        let session = owl_app_session_new(version, init.as_ptr(), init.len(), &mut output);
        assert!(!session.is_null());
        assert_eq!(take_json(output)["ok"], true);
        assert_eq!(
            take_json(owl_app_session_call(
                session,
                request.as_ptr(),
                request.len(),
                session
            ))["error"],
            "invalid_request"
        );
        let frame = b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"a\\u0000b\"}\n";
        let event = json!({"event":"consume","args":{"bytes":frame.as_slice()}}).to_string();
        let result = take_json(owl_app_session_call(
            session,
            event.as_ptr(),
            event.len(),
            null(),
        ));
        owl_app_session_free(session);
        owl_app_session_free(null_mut());
        assert_eq!(result["value"]["deltas"], json!(["a\0b"]));
    }
}

#[test]
fn input_ffi_rejects_missing_handles_and_invalid_c_strings() {
    // Input session handles are opaque integer tokens, not dereferenced pointers.
    let missing = without_provenance_mut(usize::MAX);
    for result in [
        owl_msime_session_snapshot_json(null()),
        owl_msime_session_handle_action_json(missing, null()),
    ] {
        assert_eq!(take_json(result)["error"], "session is null or destroyed");
    }
    owl_msime_session_destroy(missing);
    unsafe {
        assert!(owl_msime_smart_punctuation_json(null()).is_null());
        assert!(owl_msime_smart_punctuation_json(c"\xff".as_ptr()).is_null());
        assert!(owl_msime_simplified_to_traditional_json(c"\xff".as_ptr()).is_null());
        assert_eq!(
            take_json(owl_msime_simplified_to_traditional_json(
                c"\"a\\u0000b\"".as_ptr()
            )),
            "a\0b"
        );
    }
}
