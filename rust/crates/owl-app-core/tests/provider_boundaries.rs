use owl_app_core::{provider::rule, AppSession};
use serde_json::json;

#[test]
fn sse_handles_byte_splits_malformed_lines_and_done() {
    let mut stream = AppSession::create("providerStream", json!({"responses":false})).unwrap();
    let frame = "data: {\"choices\":[{\"delta\":{\"content\":\"中👩‍⚖️\"}}]}\r\n";
    let mut bytes = b"data: {\ndata: \xff\n".to_vec();
    bytes.extend_from_slice(frame.as_bytes());
    // A prefix of the sentinel is not terminal, and neither is an unframed marker.
    bytes.extend_from_slice(b"[DONE]\ndata: [DO");
    let mut deltas = Vec::new();
    for byte in bytes {
        let result = stream
            .event("consume", json!({"bytes":[byte]}), None)
            .unwrap();
        assert_eq!(result["isFinished"], false);
        assert!(result["failure"].is_null());
        deltas.extend(result["deltas"].as_array().unwrap().iter().cloned());
    }
    assert_eq!(deltas, [json!("中👩‍⚖️")]);
    let after_done = format!("NE]\r\n\r\n{frame}");
    let result = stream
        .event("consume", json!({"bytes":after_done.as_bytes()}), None)
        .unwrap();
    assert_eq!(result["isFinished"], true);
    assert_eq!(result["deltas"], json!([]));
}

#[test]
fn sanitization_redacts_keys_next_to_unicode_before_truncation() {
    assert_eq!(
        rule(
            "sanitize",
            json!({
                "message": "错误sk-FAKE_123!失败AK-SYNTHETIC&密钥key-TEST.123 custom-test-secret",
                "key": "custom-test-secret"
            })
        ),
        "错误***!失败***&密钥*** ***"
    );
    assert_eq!(
        rule("sanitize", json!({"message":"错误sk-FAKE_123", "limit":5})),
        "错误***"
    );
}

#[test]
fn malformed_responses_usage_cannot_overflow_cache_miss() {
    let bytes = serde_json::to_vec(&json!({
        "output":[{"type":"message","content":[{"type":"output_text","text":"ok"}]}],
        "usage":{"input_tokens":i64::MAX,"input_tokens_details":{"cached_tokens":-1}}
    }))
    .unwrap();
    let parsed = rule("completionParse", json!({"bytes":bytes,"responses":true}));
    assert_eq!(parsed["text"], "ok");
    assert_eq!(parsed["usage"]["promptCacheMissTokens"], i64::MAX);
}

#[test]
fn malformed_responses_usage_cannot_overflow_total() {
    for total in [json!(42), json!(null)] {
        let bytes = serde_json::to_vec(&json!({
            "output":[],
            "usage":{"input_tokens":i64::MAX,"output_tokens":1,"total_tokens":total}
        }))
        .unwrap();
        let parsed = rule("completionParse", json!({"bytes":bytes,"responses":true}));
        assert_eq!(
            parsed["usage"]["totalTokens"],
            total.as_i64().unwrap_or(i64::MAX)
        );
    }
}
