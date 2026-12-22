# include

## Overview
Declares the C ABI (`extern "C"`) exported by `owl-msime-ffi` for macOS host integration, covering stateless JSON string/punctuation transforms, `OwlMsimeSession` IME lifecycle and key/action routing, local candidate reranking, and `OwlAppSession` / `owl_app_*` transport functions. Header documentation also specifies thread-affinity, path/content-ID validation, non-recycled handle safety, dictionary generation layout under `<user_data_dir>`, and `owl_msime_string_free` ownership contracts; no implementation bodies reside in this header.

## Interface
- [owl_msime_ffi.h:OWL_MSIME_FFI_H] Header guard macro and extern "C" linkage block including <stdbool.h> and <stdint.h>.
- [owl_msime_ffi.h:owl_msime_simplified_to_traditional_json] char *owl_msime_simplified_to_traditional_json(const char *text) for OpenCC s2t JSON-string transform.
- [owl_msime_ffi.h:owl_msime_smart_punctuation_json] char *owl_msime_smart_punctuation_json(const char *request) for host punctuation policy JSON transport.
- [owl_msime_ffi.h:OwlMsimeSession] Opaque session handle struct typedef (typedef struct OwlMsimeSession OwlMsimeSession).
- [owl_msime_ffi.h:owl_msime_session_create_with_auxiliary_resources] Creates OwlMsimeSession * from resources_dir, auxiliary_resources_dir, user_data_dir, cache_dir, content_id, page_size, and error_out.
- [owl_msime_ffi.h:OwlMsimeKeyEvent] Key event C struct with flags, last_flags, characters, ignoring, key_code, event_type, and 14 mode/state booleans (ascii through fragment).
- [owl_msime_ffi.h:owl_msime_session_key_json] char *owl_msime_session_key_json(OwlMsimeSession *session, OwlMsimeKeyEvent event) for synchronous key routing.
- [owl_msime_ffi.h:owl_msime_session_destroy] void owl_msime_session_destroy(OwlMsimeSession *session) to destroy an IME session.
- [owl_msime_ffi.h:owl_msime_engine_finalize] bool owl_msime_engine_finalize(void) to close process-wide journal, personal-context, and local-mode DB connections.
- [owl_msime_ffi.h:owl_msime_session_handle_action_json] char *owl_msime_session_handle_action_json(OwlMsimeSession *session, const char *action_json) for session actions.
- [owl_msime_ffi.h:owl_msime_session_snapshot_json] char *owl_msime_session_snapshot_json(const OwlMsimeSession *session) for session state snapshots.
- [owl_msime_ffi.h:owl_msime_session_configure_rerank_json] char *owl_msime_session_configure_rerank_json(OwlMsimeSession *session, const char *config_json) for local rerank model config.
- [owl_msime_ffi.h:owl_msime_session_rerank_status_json] char *owl_msime_session_rerank_status_json(OwlMsimeSession *session) returning reranker status JSON.
- [owl_msime_ffi.h:owl_msime_session_start_settled_rerank_json] char *owl_msime_session_start_settled_rerank_json(OwlMsimeSession *session) returning pending token JSON or result.
- [owl_msime_ffi.h:owl_msime_session_poll_settled_rerank_json] char *owl_msime_session_poll_settled_rerank_json(OwlMsimeSession *session, uint64_t token, bool accept) for settled rerank polling.
- [owl_msime_ffi.h:owl_msime_string_free] void owl_msime_string_free(char *ptr) to release FFI-allocated UTF-8 strings and error_out messages.
- [owl_msime_ffi.h:owl_app_abi_version] uint32_t owl_app_abi_version(void) returning the owl_app ABI version.
- [owl_msime_ffi.h:owl_app_call] char *owl_app_call(uint32_t abi_version, const uint8_t *request, size_t length) versioned byte-buffer RPC entrypoint.
- [owl_msime_ffi.h:owl_app_keyboard_can_apply] uint8_t owl_app_keyboard_can_apply(uint8_t requires_idle, uint8_t composing).
- [owl_msime_ffi.h:owl_app_keyboard_schema_idle_action] uint32_t owl_app_keyboard_schema_idle_action(uint8_t current_matches, uint8_t failed_matches).
- [owl_msime_ffi.h:owl_app_keyboard_refresh] uint32_t owl_app_keyboard_refresh(uint8_t pending, uint8_t composing).
- [owl_msime_ffi.h:owl_msime_host_callback] Callback typedef const char *(*owl_msime_host_callback)(void *context, const char *request).
- [owl_msime_ffi.h:owl_msime_host_effect_call] char *owl_msime_host_effect_call(uint32_t abi_version, const uint8_t *request, size_t length, void *context, owl_msime_host_callback callback).
- [owl_msime_ffi.h:OwlAppSession] Opaque struct typedef OwlAppSession with owl_app_session_new, owl_app_session_call, and owl_app_session_free.

## Invariants
- [owl_msime_ffi.h:owl_msime_simplified_to_traditional_json] NULL input or invalid UTF-8 returns NULL; does not access user state.
- [owl_msime_ffi.h:OwlMsimeSession] Opaque, non-recycled token that must never be dereferenced; session operations and destruction must run on the creating thread (foreign-thread calls fail closed), and stale handles cannot target a later session even after allocator reuse.
- [owl_msime_ffi.h:owl_msime_session_create_with_auxiliary_resources] resources_dir must directly contain msime-pinyin.db and msime-english.db; content_id must be 1..128 bytes of [0-9A-Za-z_-]; user_data_dir and cache_dir must be exact non-overlapping absolute roots; auxiliary_resources_dir is never written and must not overlap writable roots.
- [owl_msime_ffi.h:OwlMsimeKeyEvent] event_type uses NSEvent keyDown (10), flagsChanged (12), or 0 (synthetic replay); characters and ignoring hold the first Unicode scalar or UINT32_MAX if absent; armed and fragment must be passed back until host-reset.
- [owl_msime_ffi.h:owl_msime_engine_finalize] Requires all sessions to be destroyed first; returns false without modifying caches while any session is live, closes caches and returns true once all sessions are gone, and is safe to call repeatedly.
- [owl_msime_ffi.h:owl_msime_session_configure_rerank_json] Both keyboard and settled rerank models default to disabled; configured model paths must be absolute, regular non-symlink files at most 64 MiB; models load on worker threads so config/keystrokes never read models synchronously.
- [owl_msime_ffi.h:owl_msime_session_poll_settled_rerank_json] Must run on the session thread; callers must pass accept=false when the initiating composition is no longer current.
- [owl_msime_ffi.h:owl_msime_string_free] Heap-allocated UTF-8 strings returned by FFI JSON calls and non-NULL error_out strings must be freed via owl_msime_string_free.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-msime-ffi`
