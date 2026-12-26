//
//  OwlInputController+Session.swift
//  Owltype
//
//  Single responsibility: the engine session lifecycle (create / app-options / destroy)
//  and chord-typing accumulation (timer + key buffer) for OwlInputController.
//  Moved verbatim out of OwlInputController.swift (god-object shrink, 2026-06-20);
//  no logic edits.
//

import InputMethodKit
import Foundation
import ApplicationServices
import Carbon

extension OwlInputController {

  func debugLiveInputTrace(_ message: @autoclosure () -> String) {
    OwlLiveInputTrace.write(message)
  }

  func createSession() {
    enrichment.onTeardown()
    let app = client?.bundleIdentifier() ?? {
      OwlInputController.unknownAppCnt &+= 1
      return "UnknownApp\(OwlInputController.unknownAppCnt)"
    }()
    currentApp = app
    let newSession = engineRuntime.engine.createSession()
    engineSession = newSession
    schemaId = ""
    pinnedWordsRevision = nil

    if newSession.isValid {
      let preferredSchema = OwlKeyboardPreferences.preferredSchemaID
      let selected = newSession.selectSchema(preferredSchema)
      debugLiveInputTrace("createSession preferred=\(preferredSchema) select=\(selected) status=\(newSession.status()?.schemaId ?? "<nil>")")
      if selected {
        schemaId = preferredSchema
      }
      // Record/clear the idle-key backoff marker: a failed preferred select here enters the "known
      // degraded" state so `ensurePreferredSchemaForIdleSession` won't retry it every keystroke.
      // Silent (no user notification) — createSession runs on every focus change; only the explicit
      // picker (`OwlApplicationDelegate.selectSchema`) surfaces a user-facing failure.
      knownFailedSchemaID = OwlSchemaSelectionGate.markerAfterAttempt(preferred: preferredSchema, selected: selected)
      setEngineOption(.fullShape, OwlKeyboardPreferences.defaultFullShape, notify: false)
      updateAppOptions()
      setTraditionalOutputOptions(OwlKeyboardPreferences.traditionalOutput, notify: false)
      setEngineOption(.emojiSuggestion, OwlEmojiPreferences.candidateEmojiEnabled, notify: false)
      syncPinnedWords()
    }
    // Register as a LIVE controller so the fast settings-apply path can force this session to
    // reload the freshly-deployed `build/` (weak membership; deinit/destroy drops it). Idempotent.
    engineRuntime.registerLiveController(self)
  }

  /// Guard the first real key after activation/update against the engine restoring an older schema
  /// from `user.yaml`. The session is still idle here, so switching does not discard user input.
  func ensurePreferredSchemaForIdleSession() {
    guard let engineSession, engineSession.isValid else { return }
    let preferredSchema = OwlKeyboardPreferences.preferredSchemaID
    guard !preferredSchema.isEmpty else { return }
    guard owl_app_keyboard_can_apply(1, hasInFlightComposition ? 1 : 0) != 0 else { return }
    let currentSchema = engineSession.status()?.schemaId ?? schemaId
    switch OwlSchemaSelectionGate.idleAction(current: currentSchema, preferred: preferredSchema, knownFailed: knownFailedSchemaID) {
    case .alreadyActive:
      schemaId = currentSchema
      debugLiveInputTrace("ensurePreferred idle current=\(currentSchema) preferred=\(preferredSchema) noop")
    case .skipKnownFailed:
      // Back off: this preferred id already failed select() and config hasn't changed since. No
      // engine call, no per-key trace. The marker clears when a session recreate / config apply
      // re-runs createSession (or a later attempt succeeds).
      return
    case .attempt:
      let ascii = engineSession.option(.asciiMode)
      let selected = engineSession.selectSchema(preferredSchema)
      if selected { engineSession.setOption(.asciiMode, ascii, notify: false) }
      knownFailedSchemaID = OwlSchemaSelectionGate.markerAfterAttempt(preferred: preferredSchema, selected: selected)
      debugLiveInputTrace("ensurePreferred idle current=\(currentSchema) preferred=\(preferredSchema) select=\(selected) after=\(engineSession.status()?.schemaId ?? "<nil>")")
      if selected {
        schemaId = preferredSchema
        pinnedWordsRevision = nil
        syncPinnedWords()
        engineRuntime.loadSettings()
      }
    }
  }

  func updateAppOptions() {
    if currentApp == "" {
      return
    }
    guard let engineSession else { return }
    let fallback = OwlRustSchemaMap.initialASCIIMode(
      forApp: currentApp,
      englishBundleIDs: OwlKeyboardPreferences.appEnglishBundleIDs,
      defaultASCIIMode: OwlKeyboardPreferences.defaultAsciiMode
    )
    let restored = OwlAppInputMemory.shared.initialMode(app: currentApp, fallback: fallback)
    if engineSession.option(.asciiMode) != restored {
      engineSession.setOption(.asciiMode, restored, notify: false)
    }
    appModeObservation.seed(restored)
  }

  func destroySession() {
    punctuation.resetSmart()
    finishAutomaticExpansion(replaySemicolon: false)
    enrichment.onTeardown()
    // print("[DEBUG] destroySession:")
    engineSession?.destroy()
    engineSession = nil
  }

  /// Resource-generation switches cannot use `rawInput` replay: Rust keeps partially selected
  /// phrase progress outside that string. The generation handoff therefore waits for an idle
  /// composition instead of recreating this session mid-selection.
  var hasInFlightComposition: Bool {
    guard let engineSession, engineSession.isValid else { return false }
    if punctuation.hasPendingClosing { return true }
    if let input = engineSession.input(), !input.isEmpty { return true }
    guard let composition = engineSession.composition() else { return false }
    return !composition.preedit.isEmpty
  }

  /// Fast settings-apply re-entry (Track 2, PR3; live-session-reload rewrite, 2026-06-22).
  /// Called for every LIVE controller after a `deploy_config_file` refreshed the compiled
  /// `build/`, or for a queued Rust generation switch after the last live session becomes idle.
  /// The latter reaches this code only from an outermost `engineUpdate` / next-key boundary, never
  /// from the middle of `handle` / `processKey`.
  ///
  /// WHY destroy rather than `select_schema(sameId)`: a same-id reselect does NOT force the engine
  /// to rebuild the cached `Schema` for that id, so the running session kept the OLD
  /// `menu/page_size` (the 8→5-not-applying bug). The old full `deploy()` only worked because
  /// `EngineRuntime.shutdown()` destroyed every session → the next keystroke `createSession` read fresh
  /// `build/`. We reproduce ONLY that "force the session to re-read build/" effect, WITHOUT
  /// tearing down the engine (no dict/octagram rebuild → still sub-second).
  ///
  /// Two cases, per the PRD decision (2026-06-22):
  ///
  /// - ACTIVE controller (`replayComposition == true`): the one with the visible composition.
  ///   It must refresh IMMEDIATELY so the panel re-renders under the new config (no retype):
  ///     1. capture the current rawInput BEFORE teardown clears it,
  ///     2. `destroySession()` + `createSession()` — the fresh session reads the new `build/`
  ///        (its `client` is live, so per-app options + `currentApp` are derived correctly),
  ///     3. restore the captured `schemaId` (a fresh session defaults to `schema_list`'s first
  ///        entry, so without this a 五笔/双拼 user would be kicked back to 拼音),
  ///     4. replay the captured rawInput + `engineUpdate()` so the panel re-renders with the
  ///        user's preedit intact.
  ///
  /// - BACKGROUND controller (`replayComposition == false`): a controller for an app that is NOT
  ///   front-most. We DESTROY ONLY — we do NOT eagerly `createSession()`. A backgrounded
  ///   controller has had `deactivateServer` set its `client = nil`, so an eager `createSession()`
  ///   would derive `currentApp = "UnknownApp<n>"` (losing the app's per-app ascii_mode/options
  ///   and bumping the UnknownApp counter). Destroy-only is both safe and sufficient: the
  ///   controller's `handle()` hot path already recreates the session (`engineSession?.isValid != true →
  ///   createSession()`) on its NEXT keystroke, by which point its `client` is live again, so the
  ///   fresh session reads the new `build/` AND derives the correct per-app options. The schema is
  ///   re-derived by the delegate's per-client schema selection on reactivation.
  ///
  /// No-op when there is no live session.
  ///
  /// - Parameter replayComposition: true only for the ACTIVE controller. Background controllers
  ///   pass `false` (destroy-only, lazy recreate on their next keystroke).
  func reapplyConfigToLiveSession(replayComposition: Bool) {
    guard let engineSession, engineSession.isValid else { return }

    // Background or deactivated controller: destroy only. The next keystroke's `handle()`
    // recreates the session with a live `client`, reading fresh settings and deriving the real
    // app bundle ID instead of minting `UnknownApp<n>`.
    guard replayComposition && client != nil else {
      destroySession()
      return
    }

    let capturedSchema = schemaId
    let rawInput = engineSession.input() ?? ""

    // Active controller: force the session to re-read the freshly-deployed build/ by recreating
    // it (a same-id reselect would NOT pick up the new page_size). Recreating resets `schemaId`
    // to "". The active controller's `client` is live, so per-app options derive correctly.
    destroySession()
    createSession()
    guard let fresh = self.engineSession, fresh.isValid else { return }

    // A fresh session defaults to schema_list's first entry — restore the user's active schema
    // so the reload doesn't kick them off 五笔/双拼. This re-reads build/<id>.schema.yaml in place.
    if !capturedSchema.isEmpty {
      switchLiveSessionSchema(to: capturedSchema)
    }

    // Replay the in-flight composition so the panel re-renders under the new config without a
    // retype. (`switchLiveSessionSchema` already ran `engineUpdate`, but it rendered an empty
    // composition; replay + a final `engineUpdate` restores the user's preedit.)
    if !rawInput.isEmpty {
      replayRawInput(rawInput)
      engineUpdate()
    }
  }

  /// Re-feed a previously-captured rawInput string to the live session so the composition
  /// is rebuilt under the new config. Off the keystroke hot path (only the fast-apply path
  /// and tests call it). Each ASCII byte is fed as its own rime keysym (lowercase letters /
  /// digits map 1:1 to their codepoint); non-ASCII is skipped — Owltype's raw input codes are
  /// ASCII. No-op on empty input.
  func replayRawInput(_ rawInput: String) {
    guard let engineSession, engineSession.isValid, !rawInput.isEmpty else { return }
    for scalar in rawInput.unicodeScalars where scalar.isASCII {
      _ = engineSession.process(keycode: scalar.value, modifiers: 0)
    }
  }

  /// Switch the active controller's LIVE session to a DIFFERENT schema (输入方式/双拼 picker),
  /// without a full `deploy()`. `select_schema(newId)` re-reads the already-built
  /// `build/<newId>.schema.yaml` in place (no dict/octagram rebuild; clears the composition).
  /// Updates the cached `schemaId` ONLY when the select actually lands, and re-renders. Off the IMK
  /// keystroke hot path. Returns `.noLiveSession` when there is no live session (the next
  /// `createSession` will pick up the switched schema, which the engine remembers via the
  /// transient-session select the delegate also performs); `.selectFailed` when `select_schema`
  /// returns false (e.g. `build/<id>.schema.yaml` not compiled) — in that case `schemaId` is left
  /// untouched so the cache never claims a schema the engine isn't actually on (设置显示拼音/打字出五笔).
  @discardableResult
  func switchLiveSessionSchema(to id: String) -> SchemaSwitchResult {
    guard !id.isEmpty, let engineSession, engineSession.isValid else { return .noLiveSession }
    enrichment.invalidateSettledRerankForAction()
    finishAutomaticExpansion(replaySemicolon: false)
    let ascii = engineSession.option(.asciiMode)
    let selected = engineSession.selectSchema(id)   // re-reads build/<id>.schema.yaml in place; clears composition
    knownFailedSchemaID = OwlSchemaSelectionGate.markerAfterAttempt(preferred: id, selected: selected)
    if selected {
      engineSession.setOption(.asciiMode, ascii, notify: false)
      schemaId = id                        // only cache the id the engine actually switched to
      pinnedWordsRevision = nil
      syncPinnedWords()
    } else {
      debugLiveInputTrace("switchLiveSessionSchema id=\(id) select=false — schemaId NOT updated (no cache poisoning)")
    }
    if client != nil && engineRuntime.activatedInputController === self {
      engineUpdate()                           // render the engine's true post-select state either way
    }
    return selected ? .ok : .selectFailed(schemaID: id)
  }
}

// MARK: - Engine options

/// Option read/write/toggle helpers and the derived status-flags tuple used by the menu
/// builder and toggle actions (merged from the former `+RimeOptions` file).
extension OwlInputController {
  typealias EngineStatusFlags = (asciiMode: Bool, traditional: Bool, asciiPunct: Bool, fullShape: Bool)

  func currentEngineStatusFlags() -> EngineStatusFlags {
    guard let engineSession, engineSession.isValid, let status = engineSession.status() else { return (false, false, false, false) }
    return (status.isASCIIMode, currentTraditionalOutputEnabled(), status.isASCIIPunct, status.isFullShape)
  }

  func setEngineOption(_ option: EngineOption, _ enabled: Bool, notify: Bool = true) {
    guard let engineSession, engineSession.isValid else { return }
    engineSession.setOption(option, enabled, notify: notify)
  }

  func toggleEngineOption(_ option: EngineOption) {
    guard let engineSession, engineSession.isValid else { return }
    engineSession.setOption(option, !engineSession.option(option))
    engineUpdate()
  }

  func optionValue(_ option: EngineOption) -> Bool {
    guard let engineSession, engineSession.isValid else { return false }
    return engineSession.option(option)
  }

  func currentTraditionalOutputEnabled() -> Bool {
    optionValue(.traditional)
  }

  func setTraditionalOutputOptions(_ traditional: Bool, notify: Bool = true) {
    setEngineOption(.traditional, traditional, notify: notify)
  }

  func precedingCandidateText() -> String? {
    var preContext: String?
    if let client = self.client {
      let decisions = clientCapabilityDecisions(for: client)
      if decisions.selectedRange.allowed, decisions.surroundingText.allowed {
        let selected = client.selectedRange()
        if selected.location != NSNotFound, selected.location > 0 {
          // IMK ranges count UTF-16 units. Exclude the live marked composition, which
          // is already sent as rawInput, and never include text after the selection.
          let marked = client.markedRange()
          let end = marked.location != NSNotFound && marked.location >= 0
            ? min(selected.location, marked.location) : selected.location
          let length = min(end, 200)
          if length > 0 {
            let range = NSRange(location: end - length, length: length)
            if let str = client.attributedSubstring(from: range)?.string, !str.isEmpty {
              preContext = String(str.suffix(100))
            }
          }
        }
      }
    }
    return preContext
  }

  func refreshCandidatePanel(_ params: OwlPanelCompositionParams) {
    showPanel(
      preedit: params.preedit,
      cursor: params.cursor,
      selStart: params.selStart,
      selEnd: params.selEnd,
      candidates: params.candidates,
      comments: params.comments,
      labels: params.labels,
      highlighted: params.highlighted,
      page: params.page,
      lastPage: params.lastPage,
      pageSize: params.pageSize
    )
  }

  func isSecureInputGated() -> Bool {
    if IsSecureEventInputEnabled() { return true }
    let privacy = privacyStateProvider()
    if privacy.isSecureInputEnabled || privacy.isPasswordLike { return true }
    if let app = NSWorkspace.shared.frontmostApplication,
       OwlAccessibilitySettings.isTargetTrusted(bundleIdentifier: app.bundleIdentifier), !app.isTerminated {
      let axApp = AXUIElementCreateApplication(app.processIdentifier)
      var ref: CFTypeRef?
      if AXUIElementCopyAttributeValue(axApp, kAXFocusedUIElementAttribute as CFString, &ref) == .success,
         let ref, CFGetTypeID(ref) == AXUIElementGetTypeID() {
        let element = ref as! AXUIElement
        var subrole: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXSubroleAttribute as CFString, &subrole) == .success,
           let subroleStr = subrole as? String,
           subroleStr == (kAXSecureTextFieldSubrole as String) {
          return true
        }
      }
    }
    return false
  }

  func commitAICandidate(text: String) {
    clearHostComposition()
    enrichment.onCompositionCleared()
    commit(string: text)
    engineSession?.clearComposition()
    engineUpdate()
  }
}
