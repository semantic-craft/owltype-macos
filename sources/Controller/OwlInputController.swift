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
import Carbon

final class OwlInputController: IMKInputController {
  // seam: was private; internal so OwlInputController+Session.swift can reach it across files.
  static var unknownAppCnt: UInt = 0

  // seam: was private; internal so the Menu/EngineUpdate/Lifecycle/Session extensions can reach it across files.
  weak var client: IMKTextInput? {
    didSet {
      if oldValue !== client {
        engineSession?.interruptDollarFragment()
        enrichment.onCompositionCleared()
        punctuation.onFocusLost()
      }
    }
  }
  var templateHostGeneration: UInt64 = 0
  var isHandlingKeyEvent = false
  var hostEventGeneration: UInt64 = 0
  weak var pendingTemplateDelivery: OwlTemplateHostDelivery?
  let automaticRecognizer = OwlAutomaticExpansionRecognizer()
  var automaticTarget: OwlAutomaticExpansionTarget?
  private(set) var automaticApplyingClientAction = false
  var automaticEpoch: UInt64 = 0
  var templateInvocationPresenter: (OwlTemplateInvocation) -> Void = { invocation in
    MainActor.assumeIsolated { OwlPromptFillSheet.shared.begin(invocation: invocation) }
  }
  let punctuation = OwlHostPunctuationCoordinator()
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

  var secureEventInputEnabled: () -> Bool = { IsSecureEventInputEnabled() }
  var privacyStateProvider: () -> OwlClientPrivacyState = { OwlClientPrivacyState.current() }
  private(set) lazy var enrichment = OwlCandidateEnrichmentCoordinator(
    session: { [weak self] in self?.engineSession },
    refreshEngine: { [weak self] in self?.engineUpdate() },
    refreshPanel: { [weak self] in self?.refreshCandidatePanel($0) },
    isSecureInputGated: { [weak self] in self?.isSecureInputGated() ?? true },
    precedingText: { [weak self] in self?.precedingCandidateText() }
  )

  // Tokens of the block-based NotificationCenter observers registered in init. Block observers are
  // NOT covered by `removeObserver(self)` — the token must be removed explicitly in deinit, or every
  // dead controller (one per input session, in a process that lives for weeks) stays registered in
  // NotificationCenter forever and observer count grows without bound.
  private var notificationTokens: [NSObjectProtocol] = []

  func withAutomaticClientAction(_ body: () -> Void) {
    let previous = automaticApplyingClientAction
    automaticApplyingClientAction = true
    defer { automaticApplyingClientAction = previous }
    body()
  }

  override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
    guard let event = event else { return false }
    if event.cgEvent?.getIntegerValueField(.eventSourceUserData) == OwlHostPunctuationCoordinator.postedEventTag { return false }
    if event.type == .keyUp {
      return false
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
      engineSession?.interruptDollarFragment()
      currentApp = app
      updateAppOptions()
    }
    ensurePreferredSchemaForIdleSession()
    syncPinnedWords()
    if let handled = handleBeforeClassification(event) { return handled }

    return apply(event: OwlKeyEvent(event: event, lastModifiers: lastModifiers))
  }

  private func handleBeforeClassification(_ event: NSEvent) -> Bool? {
    if event.type == .keyDown {
      if !event.modifierFlags.isDisjoint(with: [.control, .option, .command]) {
        engineSession?.interruptDollarFragment()
        engineSession?.disarmShiftTap()
      } else if engineSession?.isInDollarFragment == true || event.characters == "$" {
        let privacy = privacyStateProvider()
        if privacy.isSecureInputEnabled || privacy.isPasswordLike || privacy.isPrivacyModeRequested {
          if automaticRecognizer.isRecognizing { discardAutomaticExpansion() }
          engineSession?.interruptDollarFragment()
          engineSession?.disarmShiftTap()
          return false
        }
      }
      if handleCandidateDeletionHotKey(event) || handlePinHotKey(event) { return true }
    }

    if engineSession?.isInDollarFragment != true {
      if let handled = handleNativePairedClosing(event) { return handled }
      if handleAutomaticExpansion(event) {
        engineSession?.disarmShiftTap()
        return true
      }
    }
    if handleInterceptedKeyDown(event) {
      engineSession?.interruptDollarFragment()
      return true
    }
    return nil
  }

  private func handleInterceptedKeyDown(_ event: NSEvent) -> Bool {
    // 全局热键的唯一路径（#118）: 快捷短语面板与划词菜单召唤只在法墨为活跃输入法时有意义 —— 此时
    // 每个 keyDown 本来就流经这里，直接匹配。绝不可回退到 Carbon RegisterEventHotKey：在本 IMK
    // 进程它注册返回 noErr 后窗口服务器会全局吞掉该组合，但事件永不进程内派发（真机实证）——
    // 热键不响应，还把组合键从所有应用（包括本匹配器）手里偷走。
    guard event.type == .keyDown else { return false }
    if handleGlobalHotKeyViaIMK(event) { return true }
    return false
  }

  private func applyModifiers(_ event: OwlKeyEvent) -> Bool {
    guard lastModifiers != event.modifierFlags else { return true }
    let changes = lastModifiers.symmetricDifference(event.modifierFlags)
    let shouldFinish = changes.contains(.capsLock) || engineSession?.willToggleASCIIMode(on: event) == true
    var handled = false
    OwlAutomaticExpansionControllerEntry.processModifiers(pending: automaticRecognizer.buffer, shouldFinish: shouldFinish,
      finishSemicolon: { finishAutomaticExpansion(replaySemicolon: true) }, process: {
        if !changes.isDisjoint(with: event.modifierFlags) || changes.contains(.capsLock) {
          punctuation.resetSmart()
        }
        punctuation.endKey()
        handled = engineSession?.route(.init(event))?.handled ?? false
      })
    lastModifiers = event.modifierFlags
    if !refreshAutomaticExpansionAfterModifiers() { engineUpdate() }
    return handled
  }

  private func apply(event: OwlKeyEvent) -> Bool {
    switch event.type {
    case .flagsChanged:
      return applyModifiers(event)
    case .keyDown where event.modifierFlags.contains(.command):
      enrichment.onKeyAction()
      _ = engineSession?.route(.init(event))
      engineUpdate()
      flushPendingPairedClosing()
      return false
    case .keyDown:
      guard let (engineKeycode, engineModifiers) = event.hostKey else {
        engineSession?.interruptDollarFragment()
        return false
      }
      if handlePanelSelection(engineKeycode, modifiers: engineModifiers) { return true }
      enrichment.onKeyAction(editing: true)
      let deleteInsidePair = punctuation.deletesInsidePair(engineKeycode, inFragment: engineSession?.isInDollarFragment == true)
      let handled = processKey(engineKeycode, modifiers: engineModifiers, event: event)
      if deleteInsidePair && !handled {
        // Let the host delete the preceding literal, not the marked closing.
        show(preedit: "", selRange: NSRange(location: 0, length: 0), caretPos: 0)
        return false
      }
      engineUpdate()
      if !handled, (engineModifiers & (kControlMask.rawValue | kAltMask.rawValue)) != 0 {
        flushPendingPairedClosing()
      }
      enrichment.afterInput(engineKeycode)
      return handled

    case .other:
      engineSession?.interruptDollarFragment()
      return false
    }
  }

  private func handlePanelSelection(_ keycode: UInt32, modifiers: UInt32) -> Bool {
    guard enrichment.hasSelection else { return false }
    let startsFragment = keycode == UInt32(XK_dollar) && engineSession?.acceptsDollarFragment(modifiers: modifiers) == true
    let selectionKey = startsFragment ? UInt32(XK_space) : keycode
    guard let token = enrichment.selection(keycode: selectionKey, modifiers: modifiers) else { return false }
    if !selectCandidate(token) { return true }
    return !startsFragment
  }

  func selectCandidate(_ index: Int) -> Bool {
    guard let engineSession else { return false }
    enrichment.onKeyAction()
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
    enrichment.onKeyAction()
    let success = engineSession.selectCandidateAbsolute(index)
    if success {
      engineUpdate()
    }
    return success
  }

  func selectCandidate(_ token: OwlCandidateToken) -> Bool {
    if token.source == .ai {
      guard let text = enrichment.aiText(for: token) else { return false }
      commitAICandidate(text: text)
      return true
    }
    guard let engineSession else { return false }
    enrichment.onKeyAction()
    let success = engineSession.selectCandidate(token)
    if success {
      engineUpdate()
    }
    return success
  }

  func page(up: Bool) -> Bool {
    guard let engineSession else { return false }
    enrichment.onKeyAction()
    let handled = engineSession.changePage(up: up)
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
        self.enrichment.rerankPreferencesDidChange()
      } else {
        DispatchQueue.main.async { [weak self] in self?.enrichment.rerankPreferencesDidChange() }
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

  private func deliverLiteralKey(_ key: UInt32) -> Bool {
    if punctuation.hasPendingClosing { consumeCommittedText() }
    guard let literal = punctuation.literalInsidePair(key), let client else { return false }
    apply(.insertText(literal), client: client)
    preedit = ""
    return true
  }

  private func syncKeyNavigationStyle(_ engineSession: OwlRustSession) {
    let styleFlags = engineRuntime.styleFlags
    if styleFlags.linear != engineSession.option(.linear) {
      engineSession.setOption(.linear, styleFlags.linear, notify: false)
    }
    if styleFlags.vertical != engineSession.option(.vertical) {
      engineSession.setOption(.vertical, styleFlags.vertical, notify: false)
    }
  }

  func processKey(_ engineKeycode: UInt32, modifiers engineModifiers: UInt32, event: OwlKeyEvent? = nil) -> Bool {
    guard let engineSession else { return false }
    let fragment = (engineSession.isInDollarFragment || engineKeycode == UInt32(XK_dollar))
      && engineSession.acceptsDollarFragment(modifiers: engineModifiers)
    if fragment {
      punctuation.resetSmart()
      punctuation.endKey()
    } else {
      if handleSmartPunctuation(engineKeycode, modifiers: engineModifiers) { return true }
    }

    syncKeyNavigationStyle(engineSession)
    debugLiveInputTrace("process before schema=\(engineSession.status()?.schemaId ?? "<nil>")")
    let processTrace = OwlLatencyTrace.begin("session.process")
    defer { OwlLatencyTrace.end("session.process", processTrace) }
    guard let event else {
      return engineSession.processEngineKey(keycode: engineKeycode, modifiers: engineModifiers)
    }
    guard let result = engineSession.route(.init(event), onSlash: {
      punctuation.endKey()
      if let preview = engineSession.composition()?.commitTextPreview, !preview.isEmpty { commit(string: preview) }
      flushPendingPairedClosing()
    }) else { return false }
    if result.literal { return deliverLiteralKey(engineKeycode) }
    if result.resumed {
      _ = handleSmartPunctuation(engineKeycode, modifiers: engineModifiers, afterDollar: true)
      if let closing = flushPendingPairedClosing() {
        consumeCommittedText(skipping: closing)
      }
    }
    let handled = result.handled
    debugLiveInputTrace("process after handled=\(handled) schema=\(engineSession.status()?.schemaId ?? "<nil>")")

    if !handled { punctuation.notePassthrough(engineKeycode, modifiers: engineModifiers) }
    return handled
  }

  deinit {
    discardAutomaticExpansion()
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
    destroySession()
  }
}
