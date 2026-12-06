import AppKit
import ApplicationServices
import InputMethodKit
import os

enum OwlHostDeliveryMode: String, Codable, Equatable, Sendable {
  case caretInsertion
  case selectionReplacement
}

enum OwlInsertStrategy: String, Codable, Equatable, Sendable {
  case imkInsert        // IMK client direct caret insertion
  case axSelectedText   // AX selection writeback
  case paste            // Clipboard + simulated ⌘V paste
  case clipboardOnly    // Clipboard copy-only terminal fallback
}

enum OwlInsertOutcome: Equatable, Sendable {
  case inserted(OwlInsertStrategy)
  case copiedToClipboard
  case failed(String)
}

enum OwlPasteInserter {
  private struct ActiveRestore {
    let original: OwlPasteboardSnapshot
    let expectedChangeCount: Int
    let token: String

    func owns(_ pasteboard: NSPasteboard) -> Bool {
      pasteboard.changeCount == expectedChangeCount && pasteboard.string(forType: transientTokenType) == token
    }
  }

  private static let transientType = NSPasteboard.PasteboardType("org.nspasteboard.TransientType")
  private static let transientTokenType = NSPasteboard.PasteboardType("im.owltype.transient-paste")
  private static let restoreState = OSAllocatedUnfairLock(initialState: [String: ActiveRestore]())

  static func userVisibleString(from pasteboard: NSPasteboard = .general) -> String? {
    restoreState.withLockUnchecked { state in
      guard let active = state[pasteboard.name.rawValue], active.owns(pasteboard) else {
        return pasteboard.string(forType: .string)
      }
      return active.original.plainText
    }
  }

  static func paste(
    _ text: String,
    pasteboard: NSPasteboard = .general,
    preflightPostEvent: () -> Bool = { CGPreflightPostEventAccess() },
    canPost: () -> Bool = { true },
    targetPID: pid_t? = nil,
    postKey: (() -> Bool)? = nil,
    scheduleRestore: (@escaping () -> Void) -> Void = { DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: $0) },
    writeItem: (NSPasteboard, NSPasteboardItem) -> Bool = { $0.writeObjects([$1]) }
  ) -> Bool {
    guard preflightPostEvent() else { return false }
    let name = pasteboard.name.rawValue
    let token = UUID().uuidString
    let prepared = restoreState.withLockUnchecked { state -> Bool in
      if state[name]?.owns(pasteboard) == true { return false }
      state.removeValue(forKey: name)
      let originalCount = pasteboard.changeCount
      let saved = OwlPasteboardSnapshot(from: pasteboard)
      let item = NSPasteboardItem()
      guard item.setString(text, forType: .string), item.setData(Data(), forType: transientType),
            item.setString(token, forType: transientTokenType), pasteboard.changeCount == originalCount else { return false }
      let clearedCount = pasteboard.clearContents()
      let active = ActiveRestore(original: saved, expectedChangeCount: clearedCount, token: token)
      guard pasteboard.changeCount == clearedCount else { return false }
      guard writeItem(pasteboard, item) else {
        saved.restore(to: pasteboard, ifUnchangedSince: clearedCount)
        return false
      }
      guard active.owns(pasteboard) else { return false }
      state[name] = active
      return true
    }
    guard prepared else { return false }
    // Live AX checks can reenter. The marker keeps this paste reserved while the lock is released.
    let targetAllowed = canPost()
    let posted = restoreState.withLockUnchecked { state -> Bool in
      guard targetAllowed, let active = state[name], active.token == token, active.owns(pasteboard),
            postKey?() ?? postCommandV(targetPID: targetPID, preflightPostEvent: preflightPostEvent) else {
        restoreIfCurrent(token, pasteboard: pasteboard, state: &state)
        return false
      }
      return true
    }
    guard posted else { return false }
    scheduleRestore {
      restoreState.withLockUnchecked { state in
        restoreIfCurrent(token, pasteboard: pasteboard, state: &state)
      }
    }
    return true
  }

  private static func restoreIfCurrent(_ token: String, pasteboard: NSPasteboard, state: inout [String: ActiveRestore]) {
    let name = pasteboard.name.rawValue
    guard let active = state[name], active.token == token else { return }
    state.removeValue(forKey: name)
    guard active.owns(pasteboard) else { return }
    let clearedCount = pasteboard.clearContents()
    active.original.restore(to: pasteboard, ifUnchangedSince: clearedCount)
  }

  static func copyOnly(_ text: String, pasteboard: NSPasteboard = .general) -> Bool {
    restoreState.withLockUnchecked { state in
      let name = pasteboard.name.rawValue
      guard state[name]?.owns(pasteboard) != true else { return false }
      state.removeValue(forKey: name)
      pasteboard.clearContents()
      return pasteboard.setString(text, forType: .string)
    }
  }

  static func postCommandV(
    targetPID: pid_t? = nil,
    preflightPostEvent: () -> Bool = { CGPreflightPostEventAccess() },
    postToPID: (CGEvent, pid_t) -> Void = { $0.postToPid($1) },
    postGlobal: (CGEvent) -> Void = { $0.post(tap: .cghidEventTap) }
  ) -> Bool {
    guard preflightPostEvent(), let source = CGEventSource(stateID: .combinedSessionState) else { return false }
    let vKey = CGKeyCode(9)
    guard let keyDown = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: true),
          let keyUp = CGEvent(keyboardEventSource: source, virtualKey: vKey, keyDown: false) else {
      return false
    }
    keyDown.flags = .maskCommand
    keyUp.flags = .maskCommand
    if let targetPID {
      postToPID(keyDown, targetPID)
      postToPID(keyUp, targetPID)
    } else {
      postGlobal(keyDown)
      postGlobal(keyUp)
    }
    return true
  }
}

/// One invocation's text ownership. Original-input preservation and result delivery each have
/// one write slot. AX is used only for existing-permission field identity and cursor selection.
final class OwlTemplateHostDelivery {
  struct AutomaticSource {
    let originalInput: String
    let markedRange: NSRange
    let markedText: String
    let isValid: () -> Bool
    var committed = false
  }

  /// Inject the same boundaries used by production; tests assert content/geometry and write counts.
  struct Access {
    var rejection: (Bool) -> OwlTemplateDeliveryOutcome.Reason?
    var rangeIsCurrent: () -> Bool
    var revision: () -> UInt64
    var selection: () -> NSRange?
    var marked: () -> NSRange?
    var text: (NSRange) -> String?
    /// True only when the native insert call was made; this is not host acceptance.
    var insert: (String, NSRange?) -> Bool
    var canReplace: () -> Bool
    var move: (NSRange, NSRange, String) -> Bool
    var isPresentationFocused: () -> Bool = { false }
    var canRestore: () -> Bool = { true }
    /// Runs the post-insert checks once the host has processed the insert. The host may need this
    /// process to answer while it handles the insert, so production waits a turn; tests run inline.
    var settle: (@escaping () -> Void) -> Void = { $0() }
    var needsSelectionPreparation: () -> Bool = { false }
    /// Capture native field references before admission. The returned closure only executes AXSet.
    var selectionWriter: () -> ((NSRange) -> Bool)? = { nil }
    var nextTurn: (@escaping () -> Void) -> Void = { $0() }
  }

  struct HostApp {
    let processIdentifier: pid_t
    let bundleIdentifier: String?
    let isTerminated: () -> Bool
    let isActive: () -> Bool

    init(_ app: NSRunningApplication) {
      processIdentifier = app.processIdentifier
      bundleIdentifier = app.bundleIdentifier
      isTerminated = { app.isTerminated }
      isActive = { app.isActive }
    }

    init(processIdentifier: pid_t = 99_999, bundleIdentifier: String?,
         isTerminated: @escaping () -> Bool = { false }, isActive: @escaping () -> Bool = { true }) {
      self.processIdentifier = processIdentifier
      self.bundleIdentifier = bundleIdentifier
      self.isTerminated = isTerminated
      self.isActive = isActive
    }
  }

  struct Environment {
    var hostApp: HostApp?
    var preeditAutomaticValidity: (() -> Bool)?
    var focusedField: ((NSRunningApplication) -> Field?)?
    var privacy: (() -> OwlClientPrivacyState)?
    var paste: ((String) -> Bool)?
    var pasteSettle: ((@escaping () -> Void) -> Void)?
    var cursorMove: ((Field, NSRange, NSRange, String) -> Bool)?
    var strictVerifiedDelivery: Bool = false
  }

  private weak var controller: OwlInputController?
  private weak var client: IMKTextInput?
  private var generation: UInt64 = 0
  private var application: NSRunningApplication?
  private var hostApp: HostApp?
  struct Field { let element: AXUIElement; let isSecure: Bool }
  private var field: Field?
  private var access: Access!
  private let source: AutomaticSource?
  private let strictVerifiedDelivery: Bool
  private let preeditAutomaticValidity: (() -> Bool)?
  private let focusedFieldReader: (NSRunningApplication) -> Field?
  private let cursorMove: ((Field, NSRange, NSRange, String) -> Bool)?
  private let privacyProvider: () -> OwlClientPrivacyState
  private let pasteAction: ((String) -> Bool)?
  private let pasteSettle: (@escaping () -> Void) -> Void
  private var imkRebindPollsRemaining = 6
  private weak var presentationWindow: NSWindow?
  private var activationObserver: NSObjectProtocol?
  private static let readLimit = 65_536

  init(controller: OwlInputController, client: IMKTextInput?, automaticSource: AutomaticSource? = nil,
       boundField: Field? = nil, boundApplication: NSRunningApplication? = nil,
       environment: Environment = .init()) {
    self.controller = controller
    self.client = client
    source = automaticSource
    strictVerifiedDelivery = environment.strictVerifiedDelivery
    preeditAutomaticValidity = environment.preeditAutomaticValidity
    focusedFieldReader = environment.focusedField ?? { Self.focusedField($0) }
    cursorMove = environment.cursorMove
    privacyProvider = environment.privacy ?? { [weak controller] in controller?.privacyStateProvider() ?? OwlClientPrivacyState.current() }
    pasteAction = environment.paste
    pasteSettle = environment.pasteSettle ?? { action in
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.04, execute: action)
    }
    generation = controller.templateHostGeneration
    field = boundField
    let app = boundApplication ?? NSWorkspace.shared.frontmostApplication
    application = app?.processIdentifier == ProcessInfo.processInfo.processIdentifier ? nil : app
    hostApp = environment.hostApp ?? application.map(HostApp.init)
    captureInitialField()
    access = Access(
      rejection: { [weak self] immediate in
        guard let self else { return .missingHost }; return self.liveRejection(immediate: immediate)
      },
      rangeIsCurrent: { [weak self] in self?.nativeRangesAllowed() == true },
      // Read the bound controller and client at call time: delivery may re-bind them.
      revision: { [weak self] in self?.controller?.templateHostGeneration ?? UInt64.max },
      selection: { [weak self] in self?.nativeSelection() },
      marked: { [weak self] in self?.nativeMarked() },
      text: { [weak self] range in self?.nativeText(range) },
      insert: { [weak self] text, range in
        guard let controller = self?.controller, let client = self?.client else { return false }
        let previous = controller.automaticApplyingClientAction
        controller.automaticApplyingClientAction = true
        defer { controller.automaticApplyingClientAction = previous }
        if let range {
          controller.apply(.insertTextInRange(text, replacementRange: range), client: client)
        } else { controller.apply(.insertText(text), client: client) }
        return true
      }, canReplace: { [weak self] in self?.nativeReplacementAllowed() == true },
      move: { [weak self] target, inserted, text in self?.moveCursor(target, inserted: inserted, text: text) == true },
      isPresentationFocused: { [weak self] in self?.presentationWindow?.isKeyWindow == true },
      canRestore: { [weak self] in
        guard let self, let front = NSWorkspace.shared.frontmostApplication else { return false }
        return front.processIdentifier == self.hostApp?.processIdentifier ||
          (front.processIdentifier == ProcessInfo.processInfo.processIdentifier && self.presentationWindow?.isKeyWindow == true)
      },
      settle: { [weak self] next in self?.awaitReadableHost(polls: Self.settlePolls, next) },
      needsSelectionPreparation: { false },
      selectionWriter: { nil },
      nextTurn: { next in DispatchQueue.main.asyncAfter(deadline: .now() + 0.025, execute: next) })
    if automaticSource != nil {
      controller.pendingTemplateDelivery?.invalidate()
      controller.pendingTemplateDelivery = self
      activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
        forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] notification in
          guard let self, let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
          self.applicationDidActivate(isOriginal: app.processIdentifier == self.hostApp?.processIdentifier,
            isPresentation: app.processIdentifier == ProcessInfo.processInfo.processIdentifier && self.presentationWindow?.isKeyWindow == true)
        }
    }
  }

  deinit { if let activationObserver { NSWorkspace.shared.notificationCenter.removeObserver(activationObserver) } }

  private lazy var core: OwlAppSession = try! OwlAppSession("delivery", args: ["source": source.map {
    ["original": $0.originalInput, "marked": $0.markedText, "range": [$0.markedRange.location, $0.markedRange.length], "committed": $0.committed] as [String: Any]
  } as Any? ?? NSNull()])
  private var immediate: Bool { core.call("immediate") }
  private var invalid: Bool { core.call("invalid") }
  private var resultReserved: Bool { core.call("reserved") }

  private struct Effect: Decodable {
    var action: String?
    var token: UInt64?
    var outcome: String?
    var ignored: Bool?
    var text: String?
    var origin: [Int]?
    var replacement: [Int]?
    var target: [Int]?
    var inserted: [Int]?
  }
  private static func nativeRange(_ value: [Int]?) -> NSRange? {
    guard let value, value.count == 2 else { return nil }
    return NSRange(location: value[0], length: value[1])
  }
  private static func wireRange(_ value: NSRange?) -> Any {
    value.map { [$0.location, $0.length] } as Any? ?? NSNull()
  }
  private func facts(read range: NSRange? = nil, planning: Bool = false) -> [String: Any] {
    if invalid { return ["sourceValid": false, "rejection": "targetChanged"] }
    let rejection = access.rejection(immediate)
    let ranges = access.rangeIsCurrent()
    let marked = ranges ? access.marked() : nil
    var facts: [String: Any] = ["sourceValid": source?.isValid() ?? true,
      "rejection": rejection?.rawValue as Any? ?? NSNull(), "revision": access.revision(),
      "ranges": ranges, "marked": Self.wireRange(marked),
      "selection": Self.wireRange(ranges ? access.selection() : nil), "replace": access.canReplace(),
      "needsSelection": access.needsSelectionPreparation()]
    var requested = range
    if planning {
      let raw: [Int]? = core.call("read_range", ["marked": Self.wireRange(marked)])
      requested = Self.nativeRange(raw)
    }
    if ranges, let requested, OwlTemplateCursorPlacement.valid(requested), requested.length <= Self.readLimit,
       let text = access.text(requested), text.utf16.count == requested.length { facts["text"] = text }
    // AX/text queries can reenter. Always finish with the live binding, after every planning read.
    facts["rejection"] = (invalid ? OwlTemplateDeliveryOutcome.Reason.targetChanged : access.rejection(immediate))?.rawValue as Any? ?? NSNull()
    facts["sourceValid"] = source?.isValid() ?? true
    facts["revision"] = access.revision()
    return facts
  }
  /// Final native binding sample occurs after planning reads, before each native effect.
  private func admit(_ kind: String, read range: NSRange? = nil) -> Effect {
    var observation = range.map { facts(read: $0) } ?? [:]
    let rejection = invalid ? OwlTemplateDeliveryOutcome.Reason.targetChanged : access.rejection(immediate)
    observation["kind"] = kind
    observation["sourceValid"] = source?.isValid() ?? true
    observation["rejection"] = rejection?.rawValue as Any? ?? NSNull()
    observation["revision"] = access.revision()
    let effect: Effect = core.call("admit", observation)
    traceEffect("admit_" + kind, effect)
    return effect
  }
  private static func outcome(_ code: String?) -> OwlTemplateDeliveryOutcome {
    switch code {
    case "confirmed": return .confirmed
    case "positioned": return .confirmedWithCursor(.positioned)
    case "leftAtEnd": return .confirmedWithCursor(.leftAtEnd)
    case "positionUnverified": return .confirmedWithCursor(.positionUnverified)
    case "attemptedUnverified": return .attemptedUnverified
    default: return .notAttempted(.init(rawValue: code ?? "") ?? .targetChanged)
    }
  }
  private static func preparation(_ code: String?) -> OwlTemplatePresentationPreparation {
    switch code {
    case "ready": return .ready
    case "originalAttemptedUnverified": return .originalAttemptedUnverified
    default: return .originalNotAttempted(.init(rawValue: code ?? "") ?? .originalNotPreserved)
    }
  }
  func endImmediateDelivery(captureDelayedField: Bool = true, _ completion: (() -> Void)? = nil) {
    let needsDelayedCapture = captureDelayedField && immediate && preeditAutomaticValidity != nil && !resultReserved
    let _: Bool = core.call("end_immediate")
    if needsDelayedCapture {
      captureInitialField(completion: completion)
    } else if let completion {
      finishFieldCapture(completion)
    }
  }
  func invalidate() {
    Self.trace("id=\(ObjectIdentifier(self)) invalidated")
    let _: Bool = core.call("invalidate")
  }
  func mayRestoreFocus() -> Bool {
    core.call("restore", ["sourceValid": source?.isValid() ?? true, "canRestore": access.canRestore()])
  }
  func presentationTransition(window: NSWindow, active: Bool) {
    let accepted: Bool = core.call("presentation", ["active": active])
    if accepted { presentationWindow = window }
  }
  func applicationDidActivate(isOriginal: Bool, isPresentation: Bool) {
    let _: Bool = core.call("application", ["original": isOriginal, "presentation": isPresentation])
  }
  func hostWillDeactivate() {
    let _: Bool = core.call("deactivate", ["canRestore": access.canRestore(), "presentationFocused": access.isPresentationFocused()])
  }
  func hostDidActivate() {
    let _: Bool = core.call("activate", ["sourceValid": source?.isValid() ?? true,
      "rejection": access.rejection(false)?.rawValue as Any? ?? NSNull()])
  }
  func isReadyForDelivery() -> Bool {
    let rejection = access.rejection(immediate)
    if rejection == nil, source == nil, !immediate, !isPreeditImmediateActive(),
       let bundleID = hostApp?.bundleIdentifier,
       policyAllowsRanges(forBundleID: bundleID),
       !canUseNativeIMKDelivery(forBundleID: bundleID),
       imkRebindPollsRemaining > 0 {
      imkRebindPollsRemaining -= 1
      return false
    }
    return core.call("ready", ["sourceValid": source?.isValid() ?? true,
      "rejection": rejection?.rawValue as Any? ?? NSNull()])
  }

  func prepareForPresentation(completion: @escaping (OwlTemplatePresentationPreparation) -> Void) {
    let effect: Effect = core.call("prepare", facts(planning: true))
    if let code = effect.outcome { completion(Self.preparation(code)); return }
    guard let text = effect.text, let origin = Self.nativeRange(effect.origin) else {
      completion(.originalNotAttempted(.originalNotPreserved)); return
    }
    if let code = admit("original").outcome { completion(Self.preparation(code)); return }
    let dispatched = access.insert(text, nil)
    Self.trace("original_write dispatched=\(dispatched)")
    let receipt: Effect = core.call("write_receipt", ["kind": "original", "dispatched": dispatched])
    traceEffect("original_receipt", receipt)
    guard receipt.ignored != true else { return }
    if let code = receipt.outcome { completion(Self.preparation(code)); return }
    let finish = { [self] in
      let range = OwlTemplateCursorPlacement.insertedRange(text: text, base: origin.location)
      let result: Effect = core.call("prepared", facts(read: range))
      guard result.ignored != true else { return }
      completion(Self.preparation(result.outcome))
    }
    access.settle(finish)
  }

  func deliver(_ result: OwlTemplateInvocation.Result, beforeNativeWrite: @escaping () -> Bool = { true },
               completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    guard !invalid else { completion(.notAttempted(.targetChanged)); return }
    if !immediate { rebindToActivatedClient(bundleID: hostApp?.bundleIdentifier) }
    if !shouldUseIMKDelivery() {
      deliverViaPaste(result, beforeNativeWrite: beforeNativeWrite, completion: completion)
      return
    }
    // Stream UTF-8 scalar chunks: expanded output may exceed the bounded request ABI.
    let accepted: Bool = core.call("result_begin", ["cursorOffset": result.cursorOffset as Any? ?? NSNull()])
    guard accepted else { completion(.notAttempted(.targetChanged)); return }
    var chunk = String()
    for scalar in result.text.unicodeScalars {
      chunk.unicodeScalars.append(scalar)
      if chunk.utf8.count >= 65_536 {
        let _: Bool = core.call("result_chunk", ["text": chunk]); chunk = ""
      }
    }
    if !chunk.isEmpty { let _: Bool = core.call("result_chunk", ["text": chunk]) }
    let effect: Effect = core.call("plan", facts(planning: true))
    performDelivery(effect, result: result, beforeNativeWrite: beforeNativeWrite, completion: completion)
  }

  private func deliverViaPaste(_ result: OwlTemplateInvocation.Result, beforeNativeWrite: @escaping () -> Bool,
                               completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    if let reason = liveRejection(immediate: false) {
      completion(.notAttempted(reason))
      return
    }
    let accepted: Bool = core.call("result_begin", ["cursorOffset": NSNull()])
    guard accepted else { completion(.notAttempted(.targetChanged)); return }
    let plan: Effect = core.call("plan", ["sourceValid": true, "rejection": NSNull(), "revision": 0,
      "ranges": false, "marked": NSNull(), "selection": NSNull(), "replace": false, "needsSelection": false])
    traceEffect("paste_plan", plan)
    guard plan.ignored != true else { return }
    if let code = plan.outcome { completion(Self.outcome(code)); return }
    pasteSettle { [self] in
      guard !invalid else { completion(.notAttempted(.targetChanged)); return }
      if let reason = liveRejection(immediate: false) {
        invalidate(); completion(.notAttempted(reason)); return
      }
      let admission: Effect = core.call("admit", ["kind": "result", "sourceValid": true, "rejection": NSNull(), "revision": 0])
      traceEffect("paste_admit", admission)
      if let code = admission.outcome { completion(Self.outcome(code)); return }
      guard beforeNativeWrite() else { completion(.notAttempted(.targetChanged)); return }
      var rejection: OwlTemplateDeliveryOutcome.Reason?
      let pasted = pasteAction?(result.text) ?? OwlPasteInserter.paste(result.text, canPost: { [self] in
        rejection = invalid ? .targetChanged : liveRejection(immediate: false)
        return rejection == nil
      }, targetPID: hostApp?.processIdentifier)
      Self.trace("paste_write dispatched=\(pasted)")
      let receipt: Effect = core.call("write_receipt", ["kind": "result", "dispatched": pasted, "confirmed": true])
      traceEffect("paste_receipt", receipt)
      guard receipt.ignored != true else { return }
      completion(pasted ? Self.outcome(receipt.outcome ?? "confirmed") : .notAttempted(rejection ?? .missingHost))
    }
  }

  private func performDelivery(_ effect: Effect, result: OwlTemplateInvocation.Result,
                               beforeNativeWrite: () -> Bool,
                               completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    traceEffect("delivery", effect)
    guard effect.ignored != true else { return }
    if let code = effect.outcome { completion(Self.outcome(code)); return }
    let origin = Self.nativeRange(effect.origin)
    if let code = admit("result", read: origin).outcome { completion(Self.outcome(code)); return }
    let replacement = Self.nativeRange(effect.replacement)
    guard beforeNativeWrite() else { completion(.notAttempted(.targetChanged)); return }
    let dispatched = access.insert(result.text, replacement)
    Self.trace("result_write dispatched=\(dispatched) explicit_range=\(replacement != nil)")
    let receipt: Effect = core.call("write_receipt", [
      "kind": "result",
      "dispatched": dispatched,
      "confirmed": !strictVerifiedDelivery && source == nil && origin == nil
    ])
    traceEffect("result_receipt", receipt)
    guard receipt.ignored != true else { return }
    if let code = receipt.outcome { completion(Self.outcome(code)); return }
    guard let origin else { completion(.attemptedUnverified); return }
    verifyDelivery(result, origin: origin, completion: completion)
  }

  private func verifyDelivery(_ result: OwlTemplateInvocation.Result, origin: NSRange,
                              completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    let verify = { [self] in
      let inserted = OwlTemplateCursorPlacement.insertedRange(text: result.text, base: origin.location)
      let effect: Effect = core.call("verify", facts(read: inserted))
      traceEffect("verify", effect)
      guard effect.ignored != true else { return }
      if let code = effect.outcome { completion(Self.outcome(code)); return }
      guard let target = Self.nativeRange(effect.target), let inserted = Self.nativeRange(effect.inserted) else {
        completion(.confirmedWithCursor(.positionUnverified)); return
      }
      if let code = admit("cursor").outcome { completion(Self.outcome(code)); return }
      let moved = access.move(target, inserted, result.text)
      var observation = facts()
      observation["target"] = Self.wireRange(target); observation["moved"] = moved
      let outcome: Effect = core.call("moved", observation)
      traceEffect("cursor", outcome)
      completion(Self.outcome(outcome.outcome))
    }
    if immediate && controller == nil { verify() } else { access.settle(verify) }
  }

  private func isPreeditImmediateActive() -> Bool {
    guard preeditAutomaticValidity != nil, immediate,
          let controller, let client,
          controller.isHandlingKeyEvent,
          let live = controller.client, (live as AnyObject) === (client as AnyObject),
          generation == controller.templateHostGeneration else { return false }
    return true
  }

  private func canUseNativeIMKDelivery(forBundleID bundleID: String?) -> Bool {
    guard let controller, let client,
          let live = controller.client, (live as AnyObject) === (client as AnyObject),
          let clientBundle = client.bundleIdentifier(),
          bundleID == nil || clientBundle == bundleID else { return false }
    return policyAllowsRanges(forBundleID: clientBundle)
  }

  private func shouldUseIMKDelivery() -> Bool {
    if strictVerifiedDelivery || isPreeditImmediateActive() || source != nil { return true }
    if immediate, let controller, let client,
       let live = controller.client, (live as AnyObject) === (client as AnyObject),
       generation == controller.templateHostGeneration {
      return true
    }
    return canUseNativeIMKDelivery(forBundleID: hostApp?.bundleIdentifier)
  }

  private func liveRejection(immediate: Bool) -> OwlTemplateDeliveryOutcome.Reason? {
    let privacy = privacyProvider()
    if !strictVerifiedDelivery && isPreeditImmediateActive() {
      guard preeditAutomaticValidity?() != false, !invalid else { return .targetChanged }
      return (privacy.isSecureInputEnabled || privacy.isPasswordLike) ? .secureInput : nil
    }
    guard let hostApp, !hostApp.isTerminated() else { return .missingHost }
    if !immediate { rebindToActivatedClient(bundleID: hostApp.bundleIdentifier) }
    let current = readFocusedField()
    if source == nil, let field, let current, !CFEqual(field.element, current.element) { invalidate() }
    if privacy.isSecureInputEnabled || privacy.isPasswordLike || field?.isSecure == true || current?.isSecure == true {
      return .secureInput
    }
    if preeditAutomaticValidity?() == false || !hostApp.isActive() || invalid { return .targetChanged }
    if strictVerifiedDelivery || source != nil {
      return legacyAutomaticSourceRejection(immediate: immediate, hostBundleID: hostApp.bundleIdentifier, current: current)
    }
    return nil
  }

  private var canReadFocusedField: Bool { preeditAutomaticValidity == nil || !immediate || policyAllowsRanges() }

  private func finishFieldCapture(_ completion: @escaping () -> Void) {
    if controller?.isHandlingKeyEvent == true { DispatchQueue.main.async(execute: completion) } else { completion() }
  }

  private func captureInitialField(completion: (() -> Void)? = nil) {
    guard let application, let controller, field == nil, !invalid, canReadFocusedField else {
      if let completion { finishFieldCapture(completion) }
      return
    }
    let captureBinding = OwlAutomaticExpansionInvocationValidity(binding: ["event": String(controller.hostEventGeneration),
      "host": String(controller.templateHostGeneration)], current: { [weak controller] in
        guard let controller else { return [:] }
        return ["event": String(controller.hostEventGeneration), "host": String(controller.templateHostGeneration)]
      })
    Self.captureOutsideKeyEvent({ [weak self, weak controller] () -> Field? in
      guard let self, let controller, field == nil, !invalid, !controller.isHandlingKeyEvent else { return nil }
      guard captureBinding.isValid() else { invalidate(); return nil }
      return focusedFieldReader(application)
    }, deferRead: controller.isHandlingKeyEvent, completion: completion, store: { [weak self] captured in
      guard let self, field == nil, !invalid,
            preeditAutomaticValidity != nil || !resultReserved else { return }
      guard captureBinding.isValid() else { invalidate(); return }
      field = captured
    })
  }

  private func readFocusedField() -> Field? {
    guard controller?.isHandlingKeyEvent != true, canReadFocusedField else { return nil }
    return application.flatMap(focusedFieldReader)
  }

  private func legacyAutomaticSourceRejection(immediate: Bool, hostBundleID: String?, current: Field?) -> OwlTemplateDeliveryOutcome.Reason? {
    guard let controller, let client else { return .missingHost }
    guard let bundle = client.bundleIdentifier(), bundle == hostBundleID else { return .targetChanged }
    let sameActiveClient = controller.client.map { ($0 as AnyObject) === (client as AnyObject) } ?? false
    if immediate && controller.isHandlingKeyEvent && sameActiveClient && generation == controller.templateHostGeneration {
      return nil
    }
    guard let field else { Self.trace("no host field captured at invocation"); return .unverifiableTarget }
    guard let current else { Self.trace("host field unreadable now"); return .unverifiableTarget }
    return (CFEqual(field.element, current.element) && sameActiveClient) ? nil : .targetChanged
  }

  /// A window over the host deactivates its input session. When the field regains focus IMK may
  /// serve it through a new controller or client proxy, so the captured pair no longer matches.
  private func rebindToActivatedClient(bundleID: String?) {
    guard let activated = Self.rebindTarget(controller: controller, client: client,
      activated: NSApp.owlAppDelegate.runtime.activatedInputController, bundleID: bundleID) else { return }
    Self.trace("rebind to activated session")
    controller = activated
    client = activated.client
  }

  /// The activated controller to adopt, or nil while the captured pair is still live.
  static func rebindTarget(controller: OwlInputController?, client: IMKTextInput?,
                           activated: OwlInputController?, bundleID: String?) -> OwlInputController? {
    if let controller, let client, let live = controller.client, live === client { return nil }
    guard let activated, let live = activated.client, let bundleID,
          live.bundleIdentifier() == bundleID else { return nil }
    return activated
  }

  /// 25 ms polls for the host to answer accessibility again after an insert.
  static let settlePolls = 8

  private func awaitReadableHost(polls: Int, _ next: @escaping () -> Void) {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.025) { [weak self] in
      guard let self else { return }
      if polls > 0, self.application != nil, self.canReadFocusedField, self.readFocusedField() == nil {
        self.awaitReadableHost(polls: polls - 1, next)
      } else {
        next()
      }
    }
  }

  /// Candidate and automatic invocations start inside `handle()`, while the host waits on this
  /// process for the key event's answer and cannot serve accessibility. Read the focused field
  /// again once the key event has returned, before any window can move focus in the host.
  static func captureOutsideKeyEvent<Value>(_ read: @escaping () -> Value?,
                                            deferRead: Bool = false,
                                            schedule: (@escaping () -> Void) -> Void = { DispatchQueue.main.asyncAfter(deadline: .now() + 0.025, execute: $0) },
                                            completion: (() -> Void)? = nil,
                                            store: @escaping (Value) -> Void) {
    if !deferRead, let value = read() { store(value); completion?(); return }
    trace("host field unreadable during the key event; reading it after the event")
    schedule {
      defer { completion?() }
      guard let value = read() else { trace("host field still unreadable after the key event"); return }
      store(value)
    }
  }

  /// The existing opt-in sink receives only phase names, enum outcomes and tokens; never text.
  private func traceEffect(_ phase: String, _ effect: Effect) {
    Self.trace("id=\(ObjectIdentifier(self)) phase=\(phase) action=\(effect.action ?? "none") outcome=\(effect.outcome ?? "none") ignored=\(effect.ignored == true) token=\(effect.token ?? 0)")
  }

  static func trace(_ message: @autoclosure () -> String) {
    OwlLiveInputTrace.write({ "template delivery " + message() })
  }

  private func nativeRangesAllowed() -> Bool { liveRangesAllowed() }
  private func nativeSelection() -> NSRange? { policyAllowsRanges() ? client?.selectedRange() : nil }
  private func nativeMarked() -> NSRange? { policyAllowsRanges() ? client?.markedRange() : nil }
  private func nativeText(_ range: NSRange) -> String? { policyAllowsRanges() ? client?.attributedSubstring(from: range)?.string : nil }
  private func nativeReplacementAllowed() -> Bool { liveRangesAllowed(replacement: true) }

  private func liveRangesAllowed(replacement: Bool = false) -> Bool {
    liveRejection(immediate: immediate) == nil && policyAllowsRanges(replacement: replacement)
  }

  private func policyAllowsRanges(replacement: Bool = false) -> Bool {
    guard let client else { return false }
    return policyAllowsRanges(forBundleID: client.bundleIdentifier(), replacement: replacement)
  }

  private func policyAllowsRanges(forBundleID bundle: String?, replacement: Bool = false) -> Bool {
    let policy = NSApp.owlAppDelegate.clientCapabilityPolicy.evaluate(.init(
      host: .init(bundleID: bundle, linksElectronFramework: OwlElectronHostDetector.shared.linksElectron(bundleID: bundle)),
      privacy: privacyProvider(), workarounds: NSApp.owlAppDelegate.clientWorkarounds))
    return policy.selectedRange.allowed && policy.surroundingText.allowed && (!replacement || policy.replacementRange.allowed)
  }

  private func moveCursor(_ target: NSRange, inserted: NSRange, text: String) -> Bool {
    guard !invalid, nativeRangesAllowed(), let application, let field,
          let current = focusedFieldReader(application), CFEqual(field.element, current.element),
          client != nil else { Self.trace("cursor: host field or range policy unavailable"); return false }
    if let cursorMove { return cursorMove(field, target, inserted, text) }
    guard OwlTemplateCursorPlacement.selectionIsAtEnd(Self.axSelection(field.element), inserted: inserted),
          OwlTemplateCursorPlacement.selectionIsAtEnd(nativeSelection(), inserted: inserted) else {
      Self.trace("cursor: selection is not at the end of the insert"); return false
    }
    guard let axText = Self.axText(field.element, range: inserted), OwlTemplateCursorPlacement.equalText(axText, text) else {
      Self.trace("cursor: accessible text does not match the insert"); return false
    }
    // Check the actual local composed-character boundary, including host neighbors. No full document read.
    let length = client?.length() ?? NSNotFound
    guard length >= NSMaxRange(inserted), length != NSNotFound else { return false }
    let start = max(0, target.location - 32)
    let count = min(length - start, target.location - start + 32)
    guard let context = Self.axText(field.element, range: NSRange(location: start, length: count)),
          context.utf16.count == count,
          OwlTemplateCursorPlacement.isHostBoundary(target.location - start, in: context,
            startsAtDocumentStart: start == 0), liveRejection(immediate: false) == nil,
          OwlTemplateCursorPlacement.selectionIsAtEnd(Self.axSelection(field.element), inserted: inserted),
          OwlTemplateCursorPlacement.selectionIsAtEnd(nativeSelection(), inserted: inserted) else {
      Self.trace("cursor: target is not a character boundary in the host"); return false
    }
    // End markers need the same identity/context proof, but no selection mutation.
    if target == NSRange(location: NSMaxRange(inserted), length: 0) { return true }
    var settable = DarwinBoolean(false)
    guard AXUIElementIsAttributeSettable(field.element, kAXSelectedTextRangeAttribute as CFString, &settable) == .success,
          settable.boolValue, liveRejection(immediate: false) == nil else {
      Self.trace("cursor: host selection is not settable"); return false
    }
    var range = CFRange(location: target.location, length: 0)
    guard let value = AXValueCreate(.cfRange, &range) else { return false }
    guard !invalid, liveRejection(immediate: false) == nil,
          OwlTemplateCursorPlacement.selectionIsAtEnd(Self.axSelection(field.element), inserted: inserted),
          OwlTemplateCursorPlacement.selectionIsAtEnd(nativeSelection(), inserted: inserted),
          AXUIElementSetAttributeValue(field.element, kAXSelectedTextRangeAttribute as CFString, value) == .success else {
      Self.trace("cursor: setting the host selection failed"); return false
    }
    return Self.axSelection(field.element) == target
  }

  static func axSelection(_ field: AXUIElement) -> NSRange? {
    var reference: CFTypeRef?
    guard AXUIElementCopyAttributeValue(field, kAXSelectedTextRangeAttribute as CFString, &reference) == .success,
          let reference, CFGetTypeID(reference) == AXValueGetTypeID() else { return nil }
    var range = CFRange()
    guard AXValueGetValue(reference as! AXValue, .cfRange, &range) else { return nil }
    let result = NSRange(location: range.location, length: range.length)
    return OwlTemplateCursorPlacement.valid(result) ? result : nil
  }

  static func axText(_ field: AXUIElement, range: NSRange) -> String? {
    guard OwlTemplateCursorPlacement.valid(range), range.length <= readLimit else { return nil }
    var cfRange = CFRange(location: range.location, length: range.length)
    guard let value = AXValueCreate(.cfRange, &cfRange) else { return nil }
    var result: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(field, kAXStringForRangeParameterizedAttribute as CFString, value, &result) == .success,
          let text = result as? String, text.utf16.count == range.length else { return nil }
    return text
  }

  static func focusedField(_ application: NSRunningApplication) -> Field? {
    guard AXIsProcessTrusted(), !application.isTerminated else { return nil }
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.05)
    var reference: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXFocusedUIElementAttribute as CFString, &reference) == .success,
          let reference, CFGetTypeID(reference) == AXUIElementGetTypeID() else { return nil }
    let element = reference as! AXUIElement
    AXUIElementSetMessagingTimeout(element, 0.05)
    var role: CFTypeRef?
    var subrole: CFTypeRef?
    var description: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, kAXRoleAttribute as CFString, &role) == .success,
          let role = role as? String, [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role) else { return nil }
    _ = AXUIElementCopyAttributeValue(element, kAXSubroleAttribute as CFString, &subrole)
    _ = AXUIElementCopyAttributeValue(element, kAXDescriptionAttribute as CFString, &description)
    return Field(element: element, isSecure: isSecureField(role: role, subrole: subrole as? String, description: description as? String))
  }
}
