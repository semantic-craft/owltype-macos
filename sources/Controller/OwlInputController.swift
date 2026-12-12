//
//  OwlInputController.swift
//  Owltype
//
//  Created by Leo Liu on 5/7/24.
//
//  Core (god-object shrink, 2026-06-20): stored state, the IMK key-event hot path
//  (`handle()` / `processKey`), candidate navigation, and the controller's init/deinit.
//  Cohesive clusters live in same-module extension files:
//    OwlInputController+Menu.swift       — menu() + @objc actions
//    OwlInputController+EngineUpdate.swift  — engineUpdate/commit/show/showPanel
//    OwlInputController+Lifecycle.swift   — IMK lifecycle overrides + notification handlers
//    OwlInputController+Session.swift     — the engine session + chord typing
//    OwlInputController+Session.swift — EngineOption helpers
//

import InputMethodKit

struct OwlPanelCompositionParams {
  let preedit: String
  let cursor: Int
  let selStart: Int
  let selEnd: Int
  let candidates: [String]
  let comments: [String]
  let labels: [String]
  let highlighted: Int
  let page: Int
  let lastPage: Bool
  let pageSize: Int
}

final class OwlInputController: IMKInputController {
  // seam: was private; internal so OwlInputController+Session.swift can reach it across files.
  static var unknownAppCnt: UInt = 0

  // seam: was private; internal so the Menu/EngineUpdate/Lifecycle/Session extensions can reach it across files.
  weak var client: IMKTextInput? {
    didSet {
      if oldValue !== client { engineSession?.dollarFragment.reset() }
    }
  }
  var templateHostGeneration: UInt64 = 0
  var isHandlingKeyEvent = false
  var hostEventGeneration: UInt64 = 0
  weak var pendingTemplateDelivery: OwlTemplateHostDelivery?
  let automaticRecognizer = OwlAutomaticExpansionRecognizer()
  var automaticTarget: OwlAutomaticExpansionTarget?
  var automaticApplyingClientAction = false
  var automaticEpoch: UInt64 = 0
  var templateInvocationPresenter: (OwlTemplateInvocation) -> Void = { invocation in
    MainActor.assumeIsolated { OwlPromptFillSheet.shared.begin(invocation: invocation) }
  }
  let smartPunctuation = OwlSmartPunctuation()
  var pendingPairedClosing: String?
  var pairedClosings: [String] = []
  var punctuationKeyInFlight: UInt32?
  /// The engine runtime this controller composes against: it vends sessions and holds the
  /// config cache, style flags and the live-session registry. IMKServer constructs controllers,
  /// so the process's runtime is injected here at init, the single composition point.
  let engineRuntime: EngineRuntime
  /// The current composition's Session, vended by `engineRuntime.engine`. `nil` (or `!isValid`)
  /// means "no live session — recreate before use". Swappable so tests can inject a fake.
  /// All access is on the IMK input thread.
  var engineSession: OwlRustSession?
  // seam: was private; internal so OwlInputController+EngineUpdate.swift / +Lifecycle.swift can reach it across files.
  var preedit: String = ""
  // seam: was private; internal so OwlInputController+EngineUpdate.swift can reach it across files.
  var selRange: NSRange = .empty
  // seam: was private; internal so OwlInputController+EngineUpdate.swift can reach it across files.
  var caretPos: Int = 0
  // Cross-commit auto-spacing seed: the trailing char of the last inserted text, threaded into
  // OwlCommitTransform so a space lands at a 中文|英文 boundary that spans two commits. Reset on
  // deactivateServer (focus change). seam: internal for +EngineUpdate.swift / +Lifecycle.swift.
  // ponytail: goes stale if the cursor moves (arrow/click/manual space) between commits — query the
  // document via the client instead if that ever becomes a real complaint.
  var lastCommittedCharacter: Character?
  private var lastModifiers: NSEvent.ModifierFlags = .init()
  // seam: was private; internal so OwlInputController+EngineUpdate.swift / +Session.swift can reach it across files.
  var schemaId: String = ""
  // 07-07-schema-consistency-guard: the last preferredSchemaID whose `select_schema` failed and has
  // NOT been cleared by a later success / session recreate. Drives `OwlSchemaSelectionGate`'s
  // idle-key backoff so a doomed select isn't retried on every keystroke. nil = none known-failed.
  // Off the IMK hot path (only touched by createSession / ensurePreferred / switchLiveSessionSchema).
  var knownFailedSchemaID: String?
  // seam: was private; internal so OwlInputController+EngineUpdate.swift can reach it across files.
  var inlinePreedit = false
  // seam: was private; internal so OwlInputController+EngineUpdate.swift can reach it across files.
  var inlineCandidate = false
  // 多行的「本次组字翻过页」旗标（2026-07-28 翻页才展开）：showPanel 见 page > 0 时置位，
  // 组字结束（空 menu 的 showPanel）复位。展开后整个组字期内保持——翻回第一页、追打字母
  // 都不收起；只有提交/清空才回到单行。只被 showPanel 读写，不在按键判定路径上。
  var scrollDidPage = false
  // 首轮旗标同步哨兵（2026-07-12 B3 破闩锁）：inline 旗标改为每轮 engineUpdate 重算。false = 尚未同步。
  var styleFlagsSynced = false
  // seam: was private; internal so OwlInputController+Session.swift can reach it across files.
  var currentApp: String = ""
  var appModeObservation = OwlAppModeObservation()
  var pinnedWordsRevision: UInt64?
  // ponytail: dev perf埋点 — log the very first real keystroke of the process once
  // (cold first-key latency: incl. first createSession + get_context + panel show).
  private static var loggedFirstKey = false
  private static var recordedFirstHostKeyEvent = false

  // B8: per-lane supervisor for the explicit AI menu actions (off the IMK hot path). A new request
  // on a lane cancels the prior in-flight one on that lane so a superseded DeepSeek/local request
  // stops instead of running to completion (wasted tokens); cancelled on session teardown / deinit.
  // seam: internal so OwlInputController+Menu.swift / +Lifecycle.swift can reach it across files.
  let aiTasks = OwlLaneTasks()

  // Settled reranking is owned by this controller/session. Timers run on the IMK thread's
  // run loop; the Rust model forward pass itself runs on its own worker.
  var settledRerankDebounceTimer: Timer?
  var settledRerankPollTimer: Timer?
  var settledRerankJob: (token: UInt64, ticket: OwlSettledRerankTicket, actionEpoch: UInt64)?
  var settledRerankActionEpoch: UInt64 = 0
  var settledRerankNow: () -> UInt64 = { DispatchTime.now().uptimeNanoseconds }
  var settledRerankLastInputAt: UInt64?
  var settledRerankWaitingForDrain = false
  var applyingSettledRerank = false

  // AI candidate association is owned by this controller/session (#392).
  var aiCandidateDebounceTimer: Timer?
  var aiCandidateActionEpoch: UInt64 = 0
  var activeAICandidates: [String] = []
  var activeAICandidateTicket: OwlAICandidateTicket?
  var activeAICandidateSlot: Int?
  var activeJevRerankIndex: Int?
  var activeJevRerankTicket: OwlAICandidateTicket?
  var activeJevLocalCandidates: [String] = []
  var currentHighlightedCandidateIndex: Int = 0
  var lastPanelComposition: OwlPanelCompositionParams?
  var aiCandidateService: (any OwlAICandidateServiceProtocol)?
  var privacyStateProvider: () -> OwlClientPrivacyState = { OwlClientPrivacyState.current() }
  var lastComposedCandidates: [CandidateViewModel] = []

  // Tokens of the block-based NotificationCenter observers registered in init. Block observers are
  // NOT covered by `removeObserver(self)` — the token must be removed explicitly in deinit, or every
  // dead controller (one per input session, in a process that lives for weeks) stays registered in
  // NotificationCenter forever and observer count grows without bound.
  private var notificationTokens: [NSObjectProtocol] = []

  override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
    guard let event = event else { return false }
    if event.cgEvent?.getIntegerValueField(.eventSourceUserData) == OwlSmartPunctuation.postedEventTag { return false }
    if event.type == .keyUp {
      return MainActor.assumeIsolated { OwlVoiceInputCoordinator.shared.handleKeyEvent(event) }
    }
    let wasHandlingKeyEvent = isHandlingKeyEvent
    isHandlingKeyEvent = true
    if event.type == .keyDown { hostEventGeneration &+= 1 }
    defer {
      isHandlingKeyEvent = wasHandlingKeyEvent
    }
    if event.type == .keyDown { pendingTemplateDelivery?.invalidate() }
    OwlLatencyTrace.event("key.received")
    let handleTrace = OwlLatencyTrace.begin("handle")
    defer { OwlLatencyTrace.end("handle", handleTrace) }
    if !Self.recordedFirstHostKeyEvent {
      Self.recordedFirstHostKeyEvent = true
      OwlActivationHealth.recordHostKeyEventOnce()
    }
    debugLiveInputTrace("handle enter type=\(event.type.rawValue) hasClient=\(sender != nil)")
    let perfFirstKey = Self.loggedFirstKey ? nil : OwlPerf.mark()
    defer { if let perfFirstKey { OwlPerf.since(perfFirstKey, "firstkey.handle"); Self.loggedFirstKey = true } }

    // Return true to indicate the key input was received and dealt with. Key processing will not
    // continue in that case (the system will not deliver a key down event to the application).
    // Returning false means the original key down will be passed on to the client.

    if self.client == nil {
      self.client = sender as? IMKTextInput
    }
    if engineSession?.isValid != true {
      createSession()
      if engineSession?.isValid != true {
        return false
      }
    }
    // Bind before draining a queued refresh so it recreates this active session instead of
    // tearing it down as a background controller.
    if self.client != nil { engineRuntime.activatedInputController = self }
    // A Rust resource switch that arrived mid-composition is queued. If the host or a
    // previous command already completed it, switch before this key reaches the old session.
    MainActor.assumeIsolated {
      engineRuntime.applyPendingLiveSessionRefreshIfIdle()
    }

    if let incoming = sender as? IMKTextInput, let previous = self.client, incoming !== previous {
      finishPairBeforeChangingClient(to: incoming)
      // The old field is no longer the target; never recover into the new field.
      templateHostGeneration &+= 1
      automaticEpoch &+= 1
      discardAutomaticExpansion()
    }
    self.client ?= sender as? IMKTextInput
    if let app = client?.bundleIdentifier(), currentApp != app {
      engineSession?.dollarFragment.reset()
      currentApp = app
      updateAppOptions()
    }
    ensurePreferredSchemaForIdleSession()
    syncPinnedWords()
    if let handled = handleBeforeClassification(event) { return handled }

    // PURE pipeline (task 06-22): de-platform the NSEvent → classify (pure) → feed the engine.
    let action = OwlUserActionClassifier.classify(OwlKeyEvent(event: event, lastModifiers: lastModifiers))
    debugLiveInputTrace("handle classified type=\(event.type.rawValue)")
    return apply(userAction: action)
  }

  private func handleBeforeClassification(_ event: NSEvent) -> Bool? {
    if event.type == .keyDown {
      if !event.modifierFlags.isDisjoint(with: [.control, .option, .command]) {
        engineSession?.dollarFragment.reset()
        engineSession?.disarmShiftTap()
      } else if engineSession?.dollarFragment.isActive == true || event.characters == "$" {
        let privacy = privacyStateProvider()
        if privacy.isSecureInputEnabled || privacy.isPasswordLike || privacy.isPrivacyModeRequested {
          if automaticRecognizer.isRecognizing { discardAutomaticExpansion() }
          engineSession?.dollarFragment.reset()
          engineSession?.disarmShiftTap()
          return false
        }
      }
      if handleCandidateDeletionHotKey(event) || handlePinHotKey(event) { return true }
    }

    if engineSession?.dollarFragment.isActive != true {
      if let handled = handleNativePairedClosing(event) { return handled }
      if handleAutomaticExpansion(event) {
        engineSession?.disarmShiftTap()
        return true
      }
    }
    if handleInterceptedKeyDown(event) {
      engineSession?.dollarFragment.reset()
      return true
    }
    return nil
  }

  private func handleInterceptedKeyDown(_ event: NSEvent) -> Bool {
    if MainActor.assumeIsolated({ OwlVoiceInputCoordinator.shared.handleKeyEvent(event) }) {
      return true
    }
    // 全局热键的唯一路径（#118）: 快捷短语面板与划词菜单召唤只在法墨为活跃输入法时有意义 —— 此时
    // 每个 keyDown 本来就流经这里，直接匹配。绝不可回退到 Carbon RegisterEventHotKey：在本 IMK
    // 进程它注册返回 noErr 后窗口服务器会全局吞掉该组合，但事件永不进程内派发（真机实证）——
    // 热键不响应，还把组合键从所有应用（包括本匹配器）手里偷走。
    guard event.type == .keyDown else { return false }
    if handleGlobalHotKeyViaIMK(event) { return true }
    return false
  }

  /// Feed a classified `OwlUserAction` to the engine (the only stateful step) and refresh IMK.
  /// This is the controller-side dispatch of the pure classification: it performs the
  /// `processKey` side effects in the same order the old `handle()` switch did, stores the new
  /// `lastModifiers`, and runs `engineUpdate()`. Returns the same `handled` value the old code did.
  private func apply(userAction action: OwlUserAction) -> Bool {
    switch action {
    case .flagsUnchanged:
      return true

    case let .flagsChanged(capsLockRevert, events, updateLastModifiers, handled):
      // print("[DEBUG] FLAGSCHANGED modifiers: \(updateLastModifiers)")
      var capsLockHandled = false
      let shouldFinish = capsLockRevert != nil || (engineSession?.willToggleASCIIModeOnModifierEvents(events) ?? false)
      OwlAutomaticExpansionControllerEntry.processModifiers(pending: automaticRecognizer.buffer, shouldFinish: shouldFinish,
        finishSemicolon: { finishAutomaticExpansion(replaySemicolon: true) }, process: {
        if let revert = capsLockRevert {
          capsLockHandled = processKey(revert.keycode, modifiers: revert.modifiers)
        }
        for event in events {
          _ = processKey(event.keycode, modifiers: event.modifiers)
        }
      })
      lastModifiers = updateLastModifiers
      if !refreshAutomaticExpansionAfterModifiers() { engineUpdate() }
      // `handled` mirrors the original: true only for the couldn't-infer bail; false on the
      // normal modifier path so the host app still receives the modifier event. Caps Lock may
      // additionally be consumed by the session when good_old_caps_lock is off.
      return handled || capsLockHandled

    case let .keyDown(engineKeycode, engineModifiers):
      if handlePanelSelection(engineKeycode, modifiers: engineModifiers) { return true }
      activeJevRerankIndex = nil
      activeJevRerankTicket = nil
      activeJevLocalCandidates = []
      invalidateSettledRerankForAction()
      invalidateAICandidateForAction()
      let deleteInsidePair = engineKeycode == UInt32(XK_BackSpace) && pendingPairedClosing != nil
        && engineSession?.dollarFragment.isActive == true
      let handled = processKey(engineKeycode, modifiers: engineModifiers)
      if deleteInsidePair && !handled {
        // Let the host delete the preceding literal, not the marked closing.
        show(preedit: "", selRange: NSRange(location: 0, length: 0), caretPos: 0)
        return false
      }
      engineUpdate()
      if !handled, (engineModifiers & (kControlMask.rawValue | kAltMask.rawValue)) != 0 {
        flushPendingPairedClosing()
      }
      if shouldArmSettledRerank(after: engineKeycode) {
        armSettledRerankAfterInput()
      }
      armAICandidateAfterInput()
      return handled

    case .commandPassthrough:
      invalidateSettledRerankForAction()
      invalidateAICandidateForAction()
      engineSession?.finishNativeComposition(onFocusLoss: false)
      engineUpdate()
      flushPendingPairedClosing()
      return false

    case .ignored:
      engineSession?.dollarFragment.reset()
      return false
    }
  }

  private func handlePanelSelection(_ keycode: UInt32, modifiers: UInt32) -> Bool {
    guard activeAICandidateSlot != nil || activeJevRerankIndex != nil else { return false }
    let startsFragment = keycode == UInt32(XK_dollar) && engineSession?.acceptsDollarFragment(modifiers: modifiers) == true
    let selectionKey = startsFragment ? UInt32(XK_space) : keycode
    if shouldInterceptForAICandidate(keycode: selectionKey, modifiers: modifiers) {
      commitActiveAICandidate()
    } else if let slot = shouldInterceptForJevRerank(keycode: selectionKey, modifiers: modifiers) {
      let model = lastComposedCandidates[slot]
      if model.token.candidateID == 999_999, let aiText = activeAICandidates.first {
        commitAICandidate(text: aiText)
      } else if !selectCandidate(model.token) {
        return true
      }
    } else {
      return false
    }
    return !startsFragment
  }

  func selectCandidate(_ index: Int) -> Bool {
    guard let engineSession else { return false }
    invalidateSettledRerankForAction()
    invalidateAICandidateForAction()
    let success = engineSession.selectCandidate(index)
    if success {
      engineUpdate()
    }
    return success
  }

  /// Commit a candidate by its absolute index into the whole candidate list — the 多行后页行
  /// click path, where the clicked candidate is visible but not on the engine's current page.
  func selectCandidateAbsolute(_ index: Int) -> Bool {
    guard let engineSession else { return false }
    invalidateSettledRerankForAction()
    invalidateAICandidateForAction()
    let success = engineSession.selectCandidateAbsolute(index)
    if success {
      engineUpdate()
    }
    return success
  }

  func selectCandidate(_ token: OwlCandidateToken) -> Bool {
    guard let engineSession else { return false }
    invalidateSettledRerankForAction()
    invalidateAICandidateForAction()
    let success = engineSession.selectCandidate(token)
    if success {
      engineUpdate()
    }
    return success
  }

  // swiftlint:disable:next identifier_name
  func page(up: Bool) -> Bool {
    guard let engineSession else { return false }
    invalidateSettledRerankForAction()
    invalidateAICandidateForAction()
    var handled = false
    handled = engineSession.changePage(up: up)
    if handled {
      engineUpdate()
    }
    return handled
  }

  override init!(server: IMKServer!, delegate: Any!, client: Any!) {
    self.client = client as? IMKTextInput
    self.engineRuntime = NSApp.owlAppDelegate.runtime
    // print("[DEBUG] initWithServer: \(server ?? .init()) delegate: \(delegate ?? "nil") client:\(client ?? "nil")")
    super.init(server: server, delegate: delegate, client: client)
    debugLiveInputTrace("controller init hasClient=\(client != nil)")
    createSession()

    notificationTokens.append(NotificationCenter.default.addObserver(
      forName: OwlAutomaticExpansionRuntime.willChange,
      object: OwlAutomaticExpansionRuntime.shared,
      queue: nil
    ) { [weak self] _ in
      Self.handleInputNotificationOnMain { [weak self] in self?.finishAutomaticExpansion(replaySemicolon: true) }
    })

    // Listen for ASCII mode toggle notifications
    notificationTokens.append(NotificationCenter.default.addObserver(
      forName: .init("OwlSetASCIIModeNotification"),
      object: nil,
      queue: nil
    ) { [weak self] notification in
      guard let enabled = notification.object as? Bool else { return }
      Self.handleInputNotificationOnMain { [weak self] in self?.handleASCIIModeToggle(enabled) }
    })

    // Listen for ASCII mode status requests
    notificationTokens.append(NotificationCenter.default.addObserver(
      forName: .init("OwlReportASCIIModeNotification"),
      object: nil,
      queue: nil
    ) { [weak self] _ in
      Self.handleInputNotificationOnMain { [weak self] in self?.reportASCIIMode() }
    })
    notificationTokens.append(NotificationCenter.default.addObserver(
      forName: .owlRerankPreferencesDidChange,
      object: nil,
      queue: nil
    ) { [weak self] _ in
      guard let self else { return }
      if Thread.isMainThread {
        self.rerankPreferencesDidChange()
      } else {
        DispatchQueue.main.async { [weak self] in self?.rerankPreferencesDidChange() }
      }
    })
  }

  private static func handleInputNotificationOnMain(_ action: @escaping @MainActor () -> Void) {
    // Main-thread publishers rely on willChange finishing before they replace the index.
    if Thread.isMainThread {
      MainActor.assumeIsolated { action() }
    } else {
      DispatchQueue.main.async { action() }
    }
  }

  private func deliverLiteralKey(_ key: UInt32, session: OwlRustSession) -> Bool {
    if pendingPairedClosing != nil { consumeCommittedText() }
    pairedClosings.removeAll()
    lastCommittedCharacter = nil
    guard pendingPairedClosing != nil, let client, key != UInt32(XK_BackSpace) else { return false }
    let character: Character? = switch key {
    case UInt32(XK_space): " "
    case UInt32(XK_KP_Decimal): "."
    default: session.asciiKeyCharacter(for: key)
    }
    guard let character else { return false }
    // The closing is IMK marked text. Replace it and let engineUpdate mark it again
    // after the literal, even in clients that prohibit reading the selection.
    apply(.insertText(String(character)), client: client)
    preedit = ""
    return true
  }

  func processKey(_ engineKeycode: UInt32, modifiers engineModifiers: UInt32) -> Bool {
    guard let engineSession else { return false }
    let fragment = engineSession.routeDollarKey(engineKeycode, modifiers: engineModifiers)
    if let fragment {
      smartPunctuation.reset()
      punctuationKeyInFlight = nil
      if let handled = fragment.handled { return handled || deliverLiteralKey(engineKeycode, session: engineSession) }
    }
    trackNativePunctuationKey(engineKeycode, modifiers: engineModifiers)
    if handleSmartPunctuation(engineKeycode, modifiers: engineModifiers, afterDollar: fragment == .resume) { return true }

    // '/' → English, globally & schema-agnostically (programming convenience), unless the user
    // explicitly enabled the slash symbol menu. That opt-in lets the event fall through to Rime's
    // punctuator candidate list without committing the composition or changing ascii_mode.
    // A bare slash in Chinese mode commits the highlighted candidate (commit_text_preview),
    // flips to ASCII mode, then FALLS THROUGH to `engineSession.process` below so the slash is emitted
    // as a literal ASCII '/': in ASCII mode the engine either rejects it (the host types '/') or
    // commits it (engineUpdate inserts '/') — either path yields exactly one ASCII slash. Sits
    // above the active schema, so pinyin / wubi / any schema behave identically. The bare-slash
    // gate is the pure `OwlKeycode.slashSwitchesToEnglish` (unit-tested).
    if OwlKeycode.slashSwitchesToEnglish(
      keycode: engineKeycode,
      modifiers: engineModifiers,
      asciiMode: engineSession.option(.asciiMode),
      symbolMenuEnabled: OwlKeyboardPreferences.slashSymbolMenu
    ) {
      punctuationKeyInFlight = nil
      if let preview = engineSession.composition()?.commitTextPreview, !preview.isEmpty {
        commit(string: preview)
        engineSession.clearComposition()
      }
      flushPendingPairedClosing()
      engineSession.setOption(.asciiMode, true)
    }

    // with linear candidate list, arrow keys may behave differently.
    let styleFlags = engineRuntime.styleFlags
    if styleFlags.linear != engineSession.option(.linear) {
      engineSession.setOption(.linear, styleFlags.linear, notify: false)
    }
    // with vertical text, arrow keys may behave differently.
    if styleFlags.vertical != engineSession.option(.vertical) {
      engineSession.setOption(.vertical, styleFlags.vertical, notify: false)
    }

    debugLiveInputTrace("process before schema=\(engineSession.status()?.schemaId ?? "<nil>")")
    let processTrace = OwlLatencyTrace.begin("session.process")
    let handled = engineSession.processEngineKey(keycode: engineKeycode, modifiers: engineModifiers)
    OwlLatencyTrace.end("session.process", processTrace)
    if fragment == .resume, let closing = pendingPairedClosing {
      flushPendingPairedClosing()
      consumeCommittedText(skipping: closing)
    }
    debugLiveInputTrace("process after handled=\(handled) schema=\(engineSession.status()?.schemaId ?? "<nil>")")

    if !handled, engineKeycode >= 32, engineKeycode < 127,
       (engineModifiers & (kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue | kReleaseMask.rawValue)) == 0 {
      smartPunctuation.shadow = UnicodeScalar(engineKeycode).map(String.init)
      smartPunctuation.expectedCaret = nil
    }
    return handled
  }

  deinit {
    discardAutomaticExpansion()
    resetSettledRerankRuntime()
    resetAICandidateRuntime()
    // B8: cancel any in-flight AI lane tasks for this session (nonisolated deinit — `cancelAll()`
    // only calls `Task.cancel()`, which is thread safe and needs no main actor).
    aiTasks.cancelAll()
    // Unregister the block observers from init (see notificationTokens); removeObserver(token) is
    // thread safe, fine from a nonisolated deinit.
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
    destroySession()
  }
}
