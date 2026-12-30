#ifndef OWL_MSIME_FFI_H
#define OWL_MSIME_FFI_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Pinned upstream OpenCC s2t JSON-string input/output. Free with owl_msime_string_free.
 * NULL input or invalid UTF-8 returns NULL. Does not access user state. */
char *owl_msime_simplified_to_traditional_json(const char *text);

/* Host punctuation policy JSON transport; free with owl_msime_string_free. */
char *owl_msime_smart_punctuation_json(const char *request);

/* Opaque, non-recycled token. Never dereference it. Session operations and
 * destruction must run on the creating thread. Foreign-thread calls fail closed;
 * stale calls/destroy cannot target a later session, even after allocator reuse.
 */
typedef struct OwlMsimeSession OwlMsimeSession;

/*
 * Prepares an upstream dictionary generation and creates one session over it.
 * resources_dir must contain msime-pinyin.db and msime-english.db directly.
 * The generation is created at
 * <user_data_dir>/dictionaries/<content_id>, while the persistent journal is
 * <user_data_dir>/msime_user.db. content_id is 1...128 bytes of
 * [0-9A-Za-z_-]. user_data_dir and cache_dir must be exact, non-overlapping
 * absolute roots.
 *
 * On failure returns NULL and, when error_out is non-NULL, stores a newly
 * allocated UTF-8 message released by owl_msime_string_free.
 * resources_dir supplies the main/English dictionaries to stage and replay.
 * auxiliary_resources_dir supplies bundled catalogs (including msime-others.db),
 * is never written, and must not overlap writable roots. Existing generations
 * need not be rebuilt when the application supplies updated auxiliary catalogs.
 */
OwlMsimeSession *owl_msime_session_create_with_auxiliary_resources(
    const char *resources_dir,
    const char *auxiliary_resources_dir,
    const char *user_data_dir,
    const char *cache_dir,
    const char *content_id,
    uint32_t page_size,
    char **error_out
);

/* NSEvent keyDown (10) or flagsChanged (12), with the first Unicode scalar
 * of each string or UINT32_MAX if absent. Type 0 is reserved for synthetic
 * replay. Pass back armed/fragment until the host resets them. */
typedef struct {
    uint64_t flags;
    uint64_t last_flags;
    uint32_t characters;
    uint32_t ignoring;
    uint16_t key_code;
    uint8_t event_type;
    bool ascii;
    bool full_shape;
    bool linear;
    bool shuangpin;
    bool shift_switch;
    bool old_caps;
    bool slash_menu;
    bool angle_menu;
    bool select23;
    bool minus_equals;
    bool brackets;
    bool comma_period;
    bool armed;
    bool fragment;
} OwlMsimeKeyEvent;

/* One synchronous routing step. Free the JSON result with owl_msime_string_free. */
char *owl_msime_session_key_json(OwlMsimeSession *session, OwlMsimeKeyEvent event);

void owl_msime_session_destroy(OwlMsimeSession *session);

/* Trim shared caches and unload idle rerankers without destroying sessions.
 * NULL visits all sessions owned by the calling thread. Compositions are
 * preserved. The next input loads enabled models asynchronously. */
void owl_msime_release_idle_memory(OwlMsimeSession *session);

/*
 * Releases process-wide journal, personal-context and local-mode database
 * connections. Destroy every session first. While any session remains live,
 * this returns false without changing a cache. Once all sessions are gone it
 * closes the caches and returns true. Repeated calls are safe.
 */
bool owl_msime_engine_finalize(void);

char *owl_msime_session_handle_action_json(
    OwlMsimeSession *session,
    const char *action_json
);

char *owl_msime_session_snapshot_json(
    const OwlMsimeSession *session
);

/*
 * Optional local candidate reranking. Models load on worker threads; configuration
 * and keystrokes never read the model synchronously. All functions return a newly
 * allocated UTF-8 JSON string released with owl_msime_string_free.
 *
 * configure_rerank_json accepts:
 * {
 *   "keyboard": {"enabled": bool, "path": "/absolute/file",
 *                "source": "...", "version": "...", "expected_sha256": "..."},
 *   "settled":  {...}
 * }
 * Both models default to disabled. The path must be absolute, a regular
 * non-symlink file, and at most 64 MiB.
 *
 * start_settled_rerank_json may return {"status":"pending","token":N}.
 * poll_settled_rerank_json must run on the session thread. Pass accept=false
 * when the composition that started the job is no longer current.
 */
char *owl_msime_session_configure_rerank_json(
    OwlMsimeSession *session,
    const char *config_json
);

char *owl_msime_session_rerank_status_json(
    OwlMsimeSession *session
);

char *owl_msime_session_start_settled_rerank_json(
    OwlMsimeSession *session
);

char *owl_msime_session_poll_settled_rerank_json(
    OwlMsimeSession *session,
    uint64_t token,
    bool accept
);

void owl_msime_string_free(char *ptr);

uint32_t owl_app_abi_version(void);
char *owl_app_call(uint32_t abi_version, const uint8_t *request, size_t length);
uint8_t owl_app_keyboard_can_apply(uint8_t requires_idle, uint8_t composing);
uint32_t owl_app_keyboard_schema_idle_action(uint8_t current_matches, uint8_t failed_matches);
uint32_t owl_app_keyboard_refresh(uint8_t pending, uint8_t composing);

typedef const char *(*owl_msime_host_callback)(void *context, const char *request);
char *owl_msime_host_effect_call(uint32_t abi_version, const uint8_t *request, size_t length,
                                 void *context, owl_msime_host_callback callback);

typedef struct OwlAppSession OwlAppSession;
OwlAppSession *owl_app_session_new(uint32_t version, const uint8_t *request, size_t length, char **response);
char *owl_app_session_call(OwlAppSession *session, const uint8_t *request, size_t length);
void owl_app_session_free(OwlAppSession *session);

#ifdef __cplusplus
}
#endif

#endif /* OWL_MSIME_FFI_H */
