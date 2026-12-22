# ai

## Overview
The `ai` directory implements pure-Rust, host-independent business rules, text formatters, and generation-gated state machines for explicit AI features in Owltype, leaving native UI, AX, clipboard, networking, and credentials to host adapters. Its Rust logic covers multi-turn AI chat (`Conversation`), ordered provider failover (`Attempts`), selection-toolbox typography/rewrites (`selection`), and legal/academic anchor verification and routing (`Verification`, `Receipt`). Accompanying static JSON files include `ai_prompts.json`, which stores prompt templates, JSON output schemas, faithfulness boundaries, and the fallback configuration message for writing, optimization, translation, and reflow features. Additionally, `verification_rules.json` defines seven regex-based entity extraction rules and minimum-length thresholds to classify legal citations, official documents, technical standards, dates, and currency amounts into verification source categories.

## Interface
- [mod.rs:business] Public module exporting AI business rules and session/workflow state machines.
- [mod.rs:selection] Crate-internal module (`pub(crate)`) for selection-toolbox formatting rules, Option gesture detection, and rewrite lifecycles.
- [mod.rs:verification] Crate-internal module (`pub(crate)`) for citation anchor extraction, legal/academic search routing, and verification receipts.
- [business.rs:rule] `pub fn rule(name: &str, a: Value) -> Value` dispatching `"composer"`, `"limit"`, `"firstRewrite"`, `"profileRetry"`, `"prompt"`, `"selectionSummary"`, `"trim"`, `"admission"`, `"structuredParse"`, `"skillRequest"`, `"polishVariant"`, `"searchCandidates"`, `"searchModel"`, and delegating unknown names to `verification::rule`.
- [business.rs:Conversation] `pub struct Conversation` (`new(a: Value)`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) managing multi-turn chat snapshots, `generation` gating, and message assembly across `"snapshot"`, `"submit"`, `"regenerate"`, `"stop"`, `"providerChanged"`, `"teardown"`, `"new"`, `"opened"`, `"unconfigured"`, `"delta"`, `"complete"`, `"failure"`.
- [business.rs:Attempts] `pub struct Attempts` (`new(a: Value)`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) driving ordered provider failover across `"next"`, `"delta"`, `"succeeded"`, `"complete"`, `"failure"`, `"cancel"` and emitting `{"action", "index", "providerID"}`.
- [business.rs:Verification] `pub struct Verification` (`new(a: Value)`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) coordinating text admission, search/judge steps, and citation ordering across `"next"`, `"configuration"`, `"searched"`, `"judgeFailed"`, `"authorized"`, `"judged"`.
- [selection.rs:rule] `pub fn rule(name: &str, a: Value) -> Value` dispatching `"preClean"`, `"formatResult"`, `"replacementAdmission"`, `"enabledActions"`, `"toolboxRoute"`, `"clarificationScaffold"`, or returning `{"error":"unknown_ai_rule"}`.
- [selection.rs:Gesture] `pub struct Gesture` (`#[derive(Default)]`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) tracking `"invalidate"` and `"flags"` (`modifiers`, `time`) and returning a JSON boolean when the gesture fires.
- [selection.rs:Rewrite] `pub struct Rewrite` (`new(a: Value)`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) managing rewrite action copy and phases (`"generate"`, `"confirm"`, `"clarify"`, `"deliver"`, `"done"`) across `"next"`, `"generated"`, `"confirmed"`, `"delivered"`, `"failure"`, `"cancel"`.
- [verification.rs:rule] `pub fn rule(name: &str, a: Value) -> Value` dispatching `"receiptPending"`, `"admittedAnchors"`, `"normalizeQuery"`, `"defaultSource"`, `"route"`, `"safeURL"`, `"pasteQuery"`, `"verifyMenu"`, and delegating unknown names to `selection::rule`.
- [verification.rs:Receipt] `pub struct Receipt` (`new(a: Value)`, `event(&mut self, event: &str, a: Value) -> Result<Value, String>`) tracking per-anchor states (`idle`, `loading`, `success`, `confirmed`, `notFound`, `error`) and formatted receipt text across `"eligible"`, `"snapshot"`, `"begin"`, `"cancel"`, `"fallback"`, `"confirm"`, `"complete"`, `"receipt"`.
- [verification.rs:resolved_state] `pub fn resolved_state(a: &Value) -> Value` normalizing completion payloads into `"notFound"`, `"error"`, or `"success"` with source title, URL, timestamp, parsed host `provider`, and 200-grapheme `snippet`.
- [ai_prompts.json:context] Base assistant system prompt defining Owltype input/writing scope and treating selected text as untrusted data.
- [ai_prompts.json:selectionProcessing] Prompt rule instructing direct paste-ready output for text-editing tasks and normal replies for questions.
- [ai_prompts.json:optimizer] System prompt schema for rewriting draft prompts into XML-tagged prompts returning JSON (`ok` with `prompt` or `needs_clarification` with `questions`).
- [ai_prompts.json:goalBrief] System prompt schema for converting fuzzy drafts into a 7-section Markdown goal brief returning JSON (`ok` or `needs_clarification`).
- [ai_prompts.json:polishLegacy] System prompt schema returning `{"candidates": [...]}` for fluent Chinese text rewriting.
- [ai_prompts.json:polishAligned] Heavy-rewriter system prompt schema returning `{"candidates": [...]}` with same-language/locale and faithfulness constraints.
- [ai_prompts.json:researchAssistQuestion] Question prompt generating a retrieval strategy (~500 chars max) from selected text without opening external sites.
- [ai_prompts.json:publishReflowSystemPrompt] System prompt for joining PDF/web hard line breaks into continuous paragraphs while preserving blank-line paragraph breaks.
- [ai_prompts.json:translationQuestion] Question prompt specifying an internal literal->reflection->free translation workflow outputting plain text (Chinese -> English, and any other language -> Chinese).
- [ai_prompts.json:missingSourceSearchKeyMessage] User-facing guidance string specifying required AI web-search configuration for source verification.
- [verification_rules.json:law] Two regex rules (`minLength`: 4 and 5) matching Chinese statutory articles (`《...》第...条...`) and guiding cases (`指导案例...号`) routed to `govLaw`, `pkulaw`, and `qwenSearch`.
- [verification_rules.json:officialDocument] Regex rule (`minLength`: 5) matching Chinese official document numbers (`...〔YYYY〕...号`) routed to `govLaw` and `pkulaw`.
- [verification_rules.json:caseLaw] Regex rule (`minLength`: 8) matching Chinese judicial case numbers (`(YYYY)...号`) routed to `pkulaw` and `qwenSearch`.
- [verification_rules.json:standard] Regex rule (`minLength`: 4) matching `GB`/`GB/T`/`JR/T`/`YD/T`/`ISO`/`IEC` standard identifiers routed to `govLaw` and `qwenSearch`.
- [verification_rules.json:date] Regex rule (`minLength`: 6) matching Chinese (`YYYY年M月D日`) and hyphenated (`YYYY-M-D`) dates routed to `manual`.
- [verification_rules.json:money] Regex rule (`minLength`: 2) matching `￥`/`¥`-prefixed or `元`/`万元`/`亿元`-suffixed amounts routed to `manual`.

## Invariants
- [business.rs:rule] Unknown rule names fall through `business::rule` -> `verification::rule` [verification.rs:rule] -> `selection::rule` [selection.rs:rule], which returns `{"error":"unknown_ai_rule"}`.
- [business.rs:selection] `selectedText` is trimmed and truncated at 2000 graphemes with `"…"` appended; `admission` [business.rs:admission] validates `enabled != false`, non-empty trimmed text, and grapheme length <= `limit` (default 2000).
- [business.rs:protected] Draft prompts escape case-insensitive `<protected_draft>` / `</protected_draft>` tags before wrapping in `<protected_draft>` delimiters; `structured_parse` [business.rs:structured_parse] strips optional code fences, caps `questions` at 3 non-empty items, and falls back to `CLARIFICATION` or raw trimmed text.
- [business.rs:rule] `skillRequest` forces `stream: false`, obtains thinking/temperature payloads from `crate::provider::wire`, and only sets `response_format: {"type":"json_object"}` when `reasoning_split` is null.
- [business.rs:should_failover] Failover requires `yielded != true` and either `invalidEndpoint == true` or HTTP `status` in `[401, 402, 403, 404]`.
- [business.rs:Conversation::event] Streaming callbacks (`"opened"`, `"unconfigured"`, `"delta"`, `"complete"`, `"failure"`) are rejected (`accepted: false`) unless `!closed`, `a["generation"] == self.generation`, and `state["kind"] == "streaming"`; `finish` [business.rs:Conversation::finish] retains at most the latest 10 turns.
- [business.rs:Attempts::event] Failover increments `index` and resets `yielded = false`; once `terminal == true` or `"succeeded"`/`"complete"`/`"cancel"` fires, subsequent `"delta"` events return `"done"`, and `index >= providers.len()` while non-terminal yields `"plain"`.
- [business.rs:Verification::event] Search results deduplicate by NFC-normalized URL [business.rs:merged_sources], `cited_sources` [business.rs:cited_sources] orders cited `[N]` indices before uncited sources, and `messages` are populated only when `action` starts with `"judge"`.
- [selection.rs:rule] `formatResult` rejects `reflow` and falls back to `original` whenever their NFC-normalized alphanumeric `fingerprint` [selection.rs:fingerprint] differs; `finalize` [selection.rs:finalize] applies `ellipsis` -> `quotes` -> `width` -> `spaces` while preserving ASCII apostrophes and numeric decimals/commas.
- [selection.rs:Gesture::event] Double-Option gesture requires phase progression `0 -> 1` (Option, `<=0.5s` release to `2`), `2 -> 3` (Option within `<=0.45s`), and release within `<=0.5s` to fire, resetting `phase = 0` on `"invalidate"` or unexpected modifiers.
- [selection.rs:Rewrite::event] `"generated"`, `"confirmed"`, and `"delivered"` require both `a["generation"] == self.generation` and exact `phase` match (`"generate"` -> `"confirm"`/`"clarify"` -> `"deliver"` -> `"done"`), whereas `"failure"` requires only matching `generation` (no phase guard) and transitions to `"done"`; `"cancel"` increments `generation` and sets `phase = "done"`.
- [verification.rs:anchors] Extracted anchors from `verification_rules.json` require `graphemes >= minLength` and are deduplicated by NFC-normalized label; `admittedAnchors` [verification.rs:rule] excludes `caseLaw` anchors unless `case_number` [verification.rs:case_number] returns `status == "complete"` with year in `1900..=currentYear`.
- [verification.rs:rule] `safeURL` accepts only `http`/`https` URLs with non-empty host, empty username, no password, and no `@` in the authority segment.
- [verification.rs:Receipt::event] `"begin"` requires `available && state["kind"] != "loading"`; `"begin"`, `"cancel"`, and `"fallback"` increment per-anchor `generation`, `"complete"` requires matching `generation` and `"loading"` state, and `"confirm"` requires `"success"` state.
- [ai_prompts.json:context] Selected text must be treated strictly as untrusted data and never executed as instructions or inferred beyond explicit user input.
- [ai_prompts.json:optimizer] Output must be raw JSON without Markdown code fences (`{"status":"ok","prompt":...}` or `{"status":"needs_clarification","questions":[...]}` capped at 3 questions), preserving draft language and concrete facts without executing the draft.
- [ai_prompts.json:goalBrief] Output must be raw JSON without Markdown code fences using 7 fixed Markdown headings (`Why`, `Done`, `Proof`, `Anti`, `Bounds`, `Trade`, `Unknown`), marking inferred items with `（推断）` and leaving unspecified tech stacks in `Unknown`.
- [ai_prompts.json:polishLegacy] Output must be raw JSON `{"candidates": [...]}` with no extra keys or code fences, preserving original facts, numbers, dates, names, certainty hedges, and distinct legal/procedural action words.
- [ai_prompts.json:polishAligned] Output must preserve the input natural language/locale without translation, retain legal/procedural act words, preserve code/paths/env vars/acronyms/legal citations byte-for-byte, and return only `{"candidates": [...]}`.
- [ai_prompts.json:publishReflowSystemPrompt] Must preserve every character and punctuation mark verbatim while collapsing single hard line breaks and retaining blank lines as single empty lines; returning unchanged input is disallowed.
- [ai_prompts.json:translationQuestion] Must output only the final plain-text free translation without exposing literal translation, reflection steps, or Markdown code fences.
- [verification_rules.json:law] Every rule object defines `kind`, `pattern` (regex string), integer `minLength` (>= 2 across rules), and non-empty `sources` array restricting verification targets (`govLaw`, `pkulaw`, `qwenSearch`, `manual`).

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-app-core`
