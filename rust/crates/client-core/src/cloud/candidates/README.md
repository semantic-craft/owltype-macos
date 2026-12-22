# candidates

## Overview
This module defines configuration preferences, HTTP request descriptors, strict validation rules, response-path extraction, and an in-process response cache for cloud candidate providers. It decouples request construction and response parsing from network transport by returning validated `CloudHttpRequest` descriptors and consuming raw response byte slices without performing network I/O. It supports Google input-tools and user-configured custom HTTP GET/POST endpoints, including isolated English-mode context requests.

## Interface
- enum CloudCandidateSource (Google, Custom) with serde snake_case [provider.rs:CloudCandidateSource]
- enum CloudHttpMethod (Get, Post) with serde UPPERCASE [provider.rs:CloudHttpMethod]
- enum CloudResponseFormat (Candidates, Google, JsonPath) with serde snake_case [provider.rs:CloudResponseFormat]
- struct CloudCandidatePreferences with Default and serde(default) [provider.rs:CloudCandidatePreferences]
- CloudCandidatePreferences::validate(&self) -> bool [provider.rs:CloudCandidatePreferences::validate]
- CloudCandidatePreferences::identity(&self) -> String (SHA-256 hex digest of serialized config) [provider.rs:CloudCandidatePreferences::identity]
- CloudCandidatePreferences::recipient(&self) -> String [provider.rs:CloudCandidatePreferences::recipient]
- fn valid_endpoint(endpoint: &str) -> bool [provider.rs:valid_endpoint]
- struct CloudHttpRequest [provider.rs:CloudHttpRequest]
- CloudHttpRequest::validate(&self) -> bool [provider.rs:CloudHttpRequest::validate]
- fn build_request(config: &CloudCandidatePreferences, query: &str, japanese: bool) -> Option<CloudHttpRequest> [provider.rs:build_request]
- fn build_english_request(config: &CloudCandidatePreferences, input: &str, context: &str) -> Option<CloudHttpRequest> [provider.rs:build_english_request]
- fn parse_response(request: &CloudHttpRequest, body: &[u8]) -> Option<String> [provider.rs:parse_response]

## Invariants
- CloudCandidatePreferences::validate bounds timeout_ms to 100..=10_000, endpoint <= 2048 bytes, body_template <= 4096 bytes, headers_json <= 4096 bytes (JSON BTreeMap<=16 entries, sum of lengths<=4096, passing valid_headers), and valid_path(response_path) [provider.rs:CloudCandidatePreferences::validate]
- For CloudCandidateSource::Custom, validate rejects {query} in the endpoint authority host, validates endpoint.replace("{query}", "query") via valid_endpoint, requires Post body_template to be a JSON object, and requires {query} in either endpoint or a JSON string within body_template [provider.rs:CloudCandidatePreferences::validate]
- valid_endpoint rejects empty strings, text failing crate::text::is_bounded_text(2048), backslashes, spaces, invalid URLs, invalid crate::endpoint::valid_endpoint_shape, non-https/http schemes, and restricts http to localhost, 127.0.0.1, or [::1] (with optional :port) [provider.rs:valid_endpoint]
- valid_headers enforces <= 18 entries, total name+value length <= 4352, non-empty ASCII HTTP token names <= 128 bytes with case-insensitive uniqueness, ASCII bounded values <= 4096, and rejects host, cookie, cookie2, content-length, connection, transfer-encoding, proxy-authorization, proxy-connection, and accept-encoding [provider.rs:valid_headers]
- valid_path requires a non-empty dot-separated path <= 128 bytes with <= 16 non-empty segments of ASCII alphanumeric, '_', or '-' [provider.rs:valid_path]
- CloudHttpRequest::validate enforces valid_endpoint(&url), valid_headers(&headers), body_utf8 <= 8192 bytes, timeout_ms in 100..=10_000, 0 < connect_timeout_ms <= timeout_ms, max_response_bytes == MAX_RESPONSE, valid_path(&response_path), 64-hex-char provider_id and cache_key, optional cached_response <= MAX_RESPONSE, and empty body_utf8 unless method is Post [provider.rs:CloudHttpRequest::validate]
- build_english_request restricts execution to CloudCandidateSource::Custom, strictly ASCII-alphabetic input, and context passing is_bounded_text_with_options(context, 16 * 1024, true) [provider.rs:build_english_request]
- build_request_for_input requires valid_cloud_input(query) and config.validate(), forces Get/Google/empty-custom-headers for Google, substitutes URL-encoded {query} in custom URLs and unencoded {query} in JSON strings for Post bodies, injects/overrides mode="english" and context in Post body or Get query params, and adds Accept/Content-Type application/json only if absent case-insensitively [provider.rs:build_request_for_input]
- parse_response fails closed if !request.validate() or body.len() > MAX_RESPONSE, forces CloudResponseFormat::Candidates when body matches request.cached_response, and validates extracted candidate text via is_bounded_text within MAX_CANDIDATE and non-empty after trim [provider.rs:parse_response]
- Cache keys hash {provider_id}:{japanese}:{query} or {provider_id}:english:{query}:{context} with SHA-256 hex; cache hits expire after 600s and misses after 60s, expired entries are pruned on read, and the map clears before insert when cache.len() >= super::MAX_CACHE_ENTRIES [provider.rs:build_request_for_input]

## Side Effects
- No network, disk, or OS/UI I/O is performed; only process-global in-memory mutex state is mutated [provider.rs:CACHE]
- build_request_for_input initializes and locks static CACHE (OnceLock<Mutex<HashMap<String, (Option<String>, Instant)>>>) when cache_enabled is true, pruning expired entries via retain and populating request.cached_response on hit [provider.rs:build_request_for_input]
- parse_response initializes and locks CACHE when request.cache_enabled && request.cached_response.is_none(), clearing the map if cache.len() >= super::MAX_CACHE_ENTRIES and inserting the parsed Option<String> with a 600s (Some) or 60s (None) deadline [provider.rs:parse_response]

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-client-core`
