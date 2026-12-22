# provider

## Overview
The `provider` module implements AI model and search provider profile management, credential-staged persistence transactions, and vendor-specific HTTP/SSE/search wire rules for `owl-app-core`. Its `model`, `search`, and `wire` submodules act as pure rule engines exposed via `provider::rule`, while `store::dispatch` orchestrates stateful profile CRUD, workspace endpoint updates, and a two-phase secret/verification lifecycle against a `storage::host::Host` effect boundary. Complementing these modules, `provider_catalog.json` provides a static catalog of five built-in LLM provider presets (`qwen`, `doubao`, `openai`, `gemini`, `deepseek`)—including display names, API endpoints, default models, and key hints—alongside curated model arrays for Qwen and MiniMax.

## Interface
- [mod.rs:rule] `pub fn rule(op: &str, args: Value) -> Value` routes rule operations across `model::rule`, `search::rule`, and `wire::rule`.
- [mod.rs:store] `pub mod store` and crate-internal modules [mod.rs:search] (`pub(crate) mod search`) and [mod.rs:wire] (`pub(crate) mod wire`).
- [model.rs:rule] Handles ops `curatedModels`, `routing`, `catalog`, `profileDefaults`, `secretName`, `formProvider`, `inferred`, `workspace`, `workspaceEndpoint`, `storedWorkspaceEndpoint`, `resolvedWorkspace`; embeds `provider_catalog.json` via [model.rs:catalog].
- [model.rs:normalize] `pub fn normalize(raw: Value) -> Result<Value, String>`, [model.rs:inferred] `pub fn inferred(p: &Value) -> String`, [model.rs:known] `pub fn known(id: &str) -> bool`, [model.rs:secret_name] `pub fn secret_name(id: &str) -> String`, [model.rs:s] `pub fn s<'a>(v: &'a Value, key: &str) -> &'a str`.
- [model.rs:workspace_host] `pub fn workspace_host(raw: &str) -> Option<String>`, [model.rs:prepare_workspace] `pub fn prepare_workspace(raw: &str) -> Option<String>`, [model.rs:workspace_endpoint] `pub fn workspace_endpoint(host: &str) -> String`.
- [search.rs:rule] Handles ops `searchPath` (`/v1/tools/search`), `searchChannel` (`deepSeek` or `none`), `searchBody`, `searchParse`, `groundingPrompt`, `footer`.
- [search.rs:numbered] `pub(crate) fn numbered(results: &[Value]) -> String` formats numbered grounding entries for prompts.
- [store.rs:dispatch] `pub fn dispatch<H: Host>(h: &mut H, op: &str, a: Value) -> Result<Value>` (strips optional `provider_` prefix) for ops `profiles`, `defaultProfile`, `keyState`, `probeKey`, `probeSucceeded`, `upsert`, `replace`, `applyWorkspace`, `setDefault`, `remove`.
- [wire.rs:rule] Handles ops `authPlan`, `authKey`, `canonicalModel`, `modelsURL`, `modelsParse`, `modelsMerge`, `probeOutcome`, `completionParse`, `isHTTPS`, `numberedRewrite`, `trim`, `dialect`, `thinking`, `responsesBody`, `responsesPath`, `errorDetail`, `refusal`, `refusalMessage`, `errorMessage`, `sanitize`, `retry`, `purpose`, `chatBody`, `httpAccepted`, `retryDelay`, `chatStreamPlan`, `probeBody`.
- [wire.rs:dialect] `pub fn dialect(id: &str, model: &str, host: &str) -> Option<&'static str>`, [wire.rs:body] `pub fn body(a: &Value) -> Value`, [wire.rs:input] `pub fn input(role: &str, text: &str, d: &str) -> Value`, [wire.rs:responses] `pub fn responses(root: &Value) -> Value`.
- [wire.rs:error_detail] `pub fn error_detail(root: &Value) -> Value`, [wire.rs:refusal] `pub fn refusal(code: &str) -> Option<&'static str>`, [wire.rs:max_attempts] `pub fn max_attempts(purpose: &str) -> usize`.
- [wire.rs:thinking] `pub(crate) fn thinking(id: &str, model: &str) -> Value` and [wire.rs:effective_temperature] `pub(crate) fn effective_temperature(model: &str, value: Value) -> Value`.
- [wire.rs:Stream] `pub struct Stream` with `Stream::new(responses: bool) -> Self` and `Stream::event(&mut self, event: &str, a: Value) -> Result<Value, String>` (`consume`, `finish`, `cancel` events returning `{deltas, isFinished, failure}`).
- Top-level JSON schema object defining `presets`, `qwenModels`, and `minimaxModels` [provider_catalog.json:presets] [provider_catalog.json:qwenModels] [provider_catalog.json:minimaxModels]
- Preset entry fields `id`, `displayName`, `endpoint`, `model`, and `keyHint` across 5 entries (`qwen`, `doubao`, `openai`, `gemini`, `deepseek`) [provider_catalog.json:presets]
- `qwenModels` string array (`qwen3.8-flash`, `qwen3.7-plus`, `qwen3.7-max`) [provider_catalog.json:qwenModels]
- `minimaxModels` string array (`MiniMax-M3.1-Flash`, `MiniMax-M3`) [provider_catalog.json:minimaxModels]

## Invariants
- [model.rs:normalize] Requires JSON object with string `id` and `endpoint`, populates defaults (`kind="openai_compatible"`, `displayName="Provider"`, `secretName=owltype.provider.<id>.apiKey`), enforces field types (`isDefault` bool, `createdAt` number, `providerID` optional string/null), and strips unknown keys.
- [model.rs:workspace_host] Accepts only `ws-<id>.cn-beijing.maas.aliyuncs.com` (or bare `ws-<id>`) where `<id>` is non-empty `[a-z0-9-]`, rejecting non-`https://` schemes, `@` userinfo, `:port`, whitespace, control chars, and `\`.
- [model.rs:rule] `curatedModels` preserves any non-empty `current` model at index 0 without duplicates.
- [search.rs:parse] Validates root object and vendor schema (`ResponseMetadata.Error`/`Result.ErrorCode` for doubao, `results` object array otherwise), filtering out entries without `http*` URLs or with empty `title`.
- [search.rs:rule] `searchBody` clamps `DocCount` to `1..=20` (100-grapheme trimmed query) for doubao and `count` to `1..=50` (128-grapheme whitespace-collapsed query via [search.rs:query]) otherwise; `searchParse` scrubs bytes `< 0x20` to `0x20` for doubao before JSON decoding.
- [search.rs:cited] Matches 1-based `[N]` citations within `1..=results.len()` deduplicated in order of appearance; [search.rs:rule] `footer` falls back to up to 3 top results when no citations match.
- [store.rs:read_file] Requires JSON object with optional integer `schemaVersion` (default 1), parses `createdAt` via `date_parse`, runs `normalize`, and rejects profiles whose `endpoint` fails `url_facts`.
- [store.rs:defaults] Guarantees at most one profile has `isDefault == true` (selected by explicit `preferred`, existing default, or first profile); [store.rs:sorted] orders profiles by `createdAt` ascending then `id` ascending.
- [store.rs:dispatch] `upsert` rejects blank names and non-HTTPS endpoints; `replace` and `applyWorkspace` return `needsReplacementKey` if `keyEmpty == true` and [store.rs:replacement] detects a scheme/host/port origin change; `setDefault` requires `model::known(&inferred(profile))`.
- [store.rs:commit] Stages new `secretName` keys before `mutate`, rolls back staged keys on `secret_write` failure, and on `mutate` error rereads persisted profiles to classify `Commit::Landed` vs `Commit::Failed` before cleaning unused staged keys.
- [store.rs:settle] Clears verification markers on newly staged keys and deletes/clears replaced `secretName` entries only if no saved profile still references them.
- [wire.rs:Stream] Splits SSE lines on `\n` across arbitrary byte-chunk boundaries, requires `data:` prefix, terminates and clears buffer on `[DONE]` or `response.completed`/`response.incomplete`/`response.failed`/`error`, and ignores non-UTF-8 or non-JSON lines.
- [wire.rs:rule] `completionParse` requires HTTP 200..=299 and object root, validates Chat Completions `choices[*].message.content` strings and integer `usage` fields, and flags missing or empty `responses` text as `"empty"`.
- [wire.rs:rule] `numberedRewrite` deduplicates trimmed non-empty lines/candidates by Unicode NFC (`icu_normalizer::ComposingNormalizer::new_nfc`); `sanitize` masks provided `key` (>= 8 graphemes) and `(sk|ak|key)-...` tokens with `***` and caps output at `limit` graphemes (default 160).
- [wire.rs:effective_temperature] Drops `temperature` for `gemini-3.8-flash` (also enforced in [wire.rs:rule] `chatStreamPlan`); `probeBody` swaps `max_tokens` for `max_completion_tokens` when `thinking` includes `reasoning_split`.

## Side Effects
- [store.rs:read_file] Invokes `provider_read`, `date_parse`, and `url_facts` effects through `storage::host::Host`.
- [store.rs:write] Invokes `date_format` and `provider_write` effects to serialize and persist `schemaVersion: 1` profile JSON.
- [store.rs:commit] Mutates native secret storage via `secret_write` (staging `"typed"` references) and `secret_delete` (rollback on failed stage/mutate).
- [store.rs:settle] Clears verification state via `verification_clear` and deletes orphaned secrets via `secret_delete`.
- [store.rs:apply_probe] Reads `probe_take`, `secret_read`, and `key_digest` effects and mutates verification state via `verification_mark`.
- [store.rs:dispatch] Triggers `workspace_write`, `probe_set`, `secret_read`, `verification_get`, `verification_mark`, `key_digest`, `url_facts`, and `now` effects across `keyState`, `probeKey`, `probeSucceeded`, `upsert`, `replace`, `applyWorkspace`, `setDefault`, and `remove`.
- [wire.rs:Stream] Mutates in-memory `Stream` instance fields (`buffer`, `finished`, `failure`) in `Stream::event` (no disk, network, or host I/O in `model.rs`, `search.rs`, or `wire.rs`).

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-app-core`
