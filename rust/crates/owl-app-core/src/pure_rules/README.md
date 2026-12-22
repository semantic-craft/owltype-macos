# pure_rules

## Overview
The pure_rules module encapsulates stateless, deterministic business and input-processing rules for the macOS IME and companion app inside owl-app-core. Each submodule implements pure functions (key event translation, CJK spacing, dollar-fragment tracking, hotkey validation, emoji catalog/recents, onboarding checks, app input memory, forced finalization, logout prompt verdicts, and TIS/LS diagnostics), while PureRule::dispatch exposes most of them over a serde-tagged JSON RPC/FFI boundary.

## Interface
- [mod.rs:PureRule] Serde-tagged (tag="rule", content="args", snake_case, deny_unknown_fields) enum with 21 rule variants and [mod.rs:PureRule::dispatch] returning Result<Value, String>; re-exports 10 public submodules ([mod.rs:app_input_memory]..[mod.rs:user_action]).
- [app_input_memory.rs:initial_mode] and [app_input_memory.rs:should_remember] compute per-app ASCII mode defaults and persistence eligibility from bundle IDs and current mode state.
- [commit_transform.rs:apply_commit_transform] inserts spaces between CJK and Latin/digit boundaries according to spacing flags and an optional previous char.
- [dollar_fragment.rs:Step] (Literal, Backspace, Resume) and [dollar_fragment.rs:advance] drive a token-stack state machine for shell-style $ fragments.
- [emoji.rs:Glyph], [emoji.rs:emoji_catalog], [emoji.rs:emoji_search], and [emoji.rs:recents_push] expose static emoji/symbol/kaomoji/punct catalogs, substring search, and capped deduplicating recent lists.
- [forced_finalize.rs:commit_text] selects non-empty preview text or falls back to raw input.
- [hotkey.rs:CONTROL_KEY], [hotkey.rs:OPTION_KEY], [hotkey.rs:SHIFT_KEY], [hotkey.rs:CMD_KEY], [hotkey.rs:ALLOWED_MODIFIER_BITS], and [hotkey.rs:RecordedHotKey] define modifier bitmasks and validated hotkey pairs.
- [hotkey.rs:is_letter_keycode], [hotkey.rs:letter_name], [hotkey.rs:keycode_from_letter], [hotkey.rs:validate_hotkey], [hotkey.rs:encode_hotkey], [hotkey.rs:decode_hotkey], and [hotkey.rs:hotkey_matches] convert letter keycodes, validate/serialize/decode hotkey strings, and match NSEvent flags.
- [input_source_diag.rs:TisSourceState], [input_source_diag.rs:LayerResult], [input_source_diag.rs:TisDiagnosis], and [input_source_diag.rs:classify_tis_diagnosis] classify 6-layer macOS TIS input-source health into OWL-TIS-001..006 codes.
- [input_source_diag.rs:LsBundleClaim], [input_source_diag.rs:LsClaimReport], and [input_source_diag.rs:classify_ls_claims] classify Launch Services bundle-claim conflicts (OWL-LS-001, OWL-LS-002).
- [logout_prompt.rs:RecheckDecision], [logout_prompt.rs:should_suggest], [logout_prompt.rs:recheck_decision], [logout_prompt.rs:safe_verdict], [logout_prompt.rs:activation_verdict], and [logout_prompt.rs:classify_logout_error] evaluate logout-recovery prompts, safety/activation tick verdicts, and AppleEvent error codes.
- [onboarding_practice.rs:TARGET], [onboarding_practice.rs:is_complete], and [onboarding_practice.rs:hint] check onboarding practice completion against "你好，法墨" and report mixed-input hints.
- [user_action.rs:RawKeyEvent] and [user_action.rs:UserAction] (KeyDown, FlagsChanged, FlagsUnchanged, CommandPassthrough, Ignored) define raw macOS key event inputs and classified engine actions.
- [user_action.rs:K_SHIFT_MASK]..[user_action.rs:K_RELEASE_MASK], [user_action.rs:NS_CAPS_LOCK_FLAG]..[user_action.rs:NS_COMMAND_FLAG], and [user_action.rs:MODIFIER_KEYCODES] expose engine modifier masks, NSEvent modifier flags, and macOS modifier keycodes.
- [user_action.rs:osx_modifiers_to_engine], [user_action.rs:infer_modifier_keycode], [user_action.rs:classify_key_fields], [user_action.rs:osx_keycode_to_engine], and [user_action.rs:classify_user_action] translate macOS key events and virtual keycodes to X11-style engine keycodes/modifiers.

## Invariants
- [mod.rs:PureRule] enforces deny_unknown_fields on deserialized rule payloads; [mod.rs:PureRule::dispatch] uses only the first char of previous in CommitTransformApply, returns Err("invalid_hotkey") when HotkeyEncode fails validation, and does not expose [mod.rs:dollar_fragment] as a PureRule variant.
- [app_input_memory.rs:should_remember] returns true only when enabled, app contains '.', !app.starts_with("UnknownApp"), and current_mode != Some(ascii).
- [commit_transform.rs:BoundaryKind::from_char] classifies only CJK ideograph ranges (0x3400..=0x9FFF, 0xF900..=0xFAFF, 0x20000..=0x2FA1F), ASCII letters, and ASCII digits; whitespace resets boundary tracking and [commit_transform.rs:apply_commit_transform] never emits consecutive trailing spaces.
- [dollar_fragment.rs:advance] maps keypad digits (0xffb0..=0xffb9) and keypad decimal (0xffae) to ASCII, enforces MAX_DEPTH=32 ([dollar_fragment.rs:MAX_DEPTH]), and [dollar_fragment.rs:expression] falls back to Step::Resume if token exceeds MAX_DEPTH, does not begin with ')' or '}', or contains bytes outside ")}\\'\"`" (clearing stack if push exceeds MAX_DEPTH).
- [emoji.rs:emoji_search] returns an empty Vec when trimmed query is empty; [emoji.rs:recents_push] removes existing exact matches of item, prepends item at index 0, and truncates to cap.
- [hotkey.rs:validate_hotkey] rejects non-letter keycodes, bits outside ALLOWED_MODIFIER_BITS (0x1b00), and combos with fewer than 2 modifier bits (modifiers.count_ones() < 2); [hotkey.rs:decode_hotkey] checks legacy_presets before '+' parsing; [hotkey.rs:hotkey_matches] compares only NSEvent modifier bits 17..=20.
- [input_source_diag.rs:TisSourceState] and [input_source_diag.rs:LsBundleClaim] enforce deny_unknown_fields; [input_source_diag.rs:classify_tis_diagnosis] emits 6 ordered layers (register, enumerate, enable, select, menuVisible, clientAttach), maps an active disabled source to select-layer OWL-TIS-004, and derives first_failing_layer/code from the first layer with ok == Some(false).
- [input_source_diag.rs:classify_ls_claims] prioritizes OWL-LS-002 (missing/empty team_id) over OWL-LS-001 (claim_count > 1) and sorts output claims lexicographically by path.
- [logout_prompt.rs:should_suggest] requires non-empty current matching failed_version; [logout_prompt.rs:recheck_decision] returns Recovered only when error is None and unmet is Some empty slice; [logout_prompt.rs:safe_verdict] prioritizes blocked reasons as login_window > composing (blocked_ticks < stale_composition_ticks) > input_busy (idle < idle_threshold) > safe.
- [onboarding_practice.rs:is_complete] requires text == target, has_owl_commit == true, has_other_source == false, and has_marked_text == false.
- [user_action.rs:RawKeyEvent] enforces deny_unknown_fields; [user_action.rs:classify_key_fields] emits CommandPassthrough for keyDown with NS_COMMAND_FLAG, returns FlagsUnchanged when last_modifiers == modifier_flags, and infers unmapped modifier keycodes via [user_action.rs:infer_modifier_keycode] (returning handled: true with empty events if inference yields None).
- [user_action.rs:osx_keycode_to_engine] uppercases ASCII lowercase characters when shift != caps and returns 0x00ff_ffff (XK_VoidSymbol) for unmapped keycodes.

## Side Effects
- None

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p owl-app-core`
