import InputMethodKit
import Carbon

/// Binds an in-flight preedit automatic trigger to the active IMK client and session.
final class OwlAutomaticExpansionTarget {
  weak var client: IMKTextInput?
  let start: Int
  let sessionID: UInt64
  let asciiMode: Bool
  let replayKeycode: UInt32
  let replayModifiers: UInt32
  let startedAt: Date
  var markedText = ""
  private let binding: OwlAppSession

  init(client: IMKTextInput, start: Int = 0, sessionID: UInt64, asciiMode: Bool, revision: UInt64,
       replayKeycode: UInt32, replayModifiers: UInt32, startedAt: Date = Date()) {
    binding = try! OwlAppSession("binding", args: ["session": String(sessionID), "ascii": String(asciiMode),
      "revision": String(revision), "allowed": "true", "input": ""])
    self.client = client
    self.start = start
    self.sessionID = sessionID
    self.asciiMode = asciiMode
    self.replayKeycode = replayKeycode
    self.replayModifiers = replayModifiers
    self.startedAt = startedAt
  }
  func isCurrent(sessionID: UInt64?, asciiMode: Bool?, revision: UInt64, allowed: Bool, input: String?) -> Bool {
    binding.call("binding", ["session": sessionID.map(String.init) ?? "", "ascii": asciiMode.map(String.init) ?? "",
      "revision": String(revision), "allowed": String(allowed), "input": input ?? ""])
  }
}

extension OwlInputController {
  /// Called before the existing hotkeys. Uses IMK marked text directly without IMK readback or AX.
  func handleAutomaticExpansion(_ event: NSEvent) -> Bool {
    guard event.type == .keyDown else { return false }
    let privacy = privacyStateProvider()
    guard !privacy.isSecureInputEnabled, !privacy.isPasswordLike else {
      if automaticRecognizer.isRecognizing { discardAutomaticExpansion() }
      return false
    }
    let runtime = OwlAutomaticExpansionRuntime.shared
    let input = OwlAutomaticExpansionEventInput.classify(OwlKeyEvent(event: event, lastModifiers: []))

    if automaticRecognizer.isRecognizing {
      guard let target = automaticTarget, let targetClient = target.client,
            let client, targetClient === client,
            target.isCurrent(sessionID: engineSession?.sessionID, asciiMode: engineSession?.option(.asciiMode),
              revision: runtime.revision, allowed: runtime.allows(bundleID: client.bundleIdentifier()),
              input: engineSession?.input()) else {
        finishAutomaticExpansion(replaySemicolon: false)
        return false
      }
    } else {
      return OwlAutomaticExpansionControllerEntry.start(input: input, bundleID: client?.bundleIdentifier(),
        runtime: runtime, engineSession: engineSession) {
        guard let client, let engineSession, preedit.isEmpty else { return false }
        guard case let .keyDown(replayKeycode, replayModifiers) = OwlUserActionClassifier.classify(
          OwlKeyEvent(event: event, lastModifiers: [])) else { return false }
        let pending = aiCommandDetector.flushPendingText()
        if !pending.isEmpty {
          let epoch = automaticEpoch
          withAutomaticClientAction { apply(.insertText(pending), client: client) }
          guard automaticEpoch == epoch, self.client === client else { return false }
        }
        automaticTarget = OwlAutomaticExpansionTarget(client: client, start: 0,
          sessionID: engineSession.sessionID, asciiMode: engineSession.option(.asciiMode), revision: runtime.revision,
          replayKeycode: replayKeycode, replayModifiers: replayModifiers)
        return applyAutomaticExpansion(automaticRecognizer.consume(input, index: runtime.index, canStart: true), event: event)
      }
    }

    let step = automaticRecognizer.consume(input, index: runtime.index, canStart: true)
    return applyAutomaticExpansion(step, event: event)
  }

  /// Returns whether the ORIGINAL key was consumed. Terminal state is cleared before side effects.
  private func applyAutomaticExpansion(_ step: OwlAutomaticExpansionRecognizer.Step, event: NSEvent) -> Bool {
    guard let target = automaticTarget, let client = target.client else {
      discardAutomaticExpansion()
      return false
    }
    switch step {
    case .passThrough: return false
    case .mark(let text):
      target.markedText = text
      withAutomaticClientAction {
        show(preedit: text, selRange: NSRange(location: 0, length: text.utf16.count), caretPos: text.utf16.count)
      }
      return true
    case .clear:
      discardAutomaticExpansion()
      withAutomaticClientAction { apply(.insertText(""), client: client) }
      return true
    case .restore(let text, let replayPrefix, let consumeKey):
      discardAutomaticExpansion()
      if let handled = handoffAutomaticPrefixToAI(text, consumeKey: consumeKey, event: event, target: target, client: client) {
        return handled
      }
      let pending = aiCommandDetector.flushPendingText()
      if !pending.isEmpty {
        withAutomaticClientAction { apply(.insertText(pending), client: client) }
      }
      restoreAutomaticText(text, target: target, replaySemicolon: replayPrefix)
      return consumeKey
    case .invoke:
      guard let source = OwlAutomaticExpansionInvocationSource(step: step, start: 0, markedText: target.markedText) else {
        discardAutomaticExpansion()
        return false
      }
      let runtime = OwlAutomaticExpansionRuntime.shared
      let sessionID = target.sessionID
      let asciiMode = target.asciiMode
      let revision = runtime.policyRevision
      let sourceSchema = schemaId
      let bundleID = client.bundleIdentifier()
      let validity = OwlAutomaticExpansionInvocationValidity(binding: [
        "session": String(sessionID), "ascii": String(asciiMode), "schema": sourceSchema,
        "revision": String(revision), "allowed": "true", "live": "true"
      ].merging(runtime.binding(for: source.entry)) { _, new in new }, current: { [weak self] in
        guard let self, let engineSession = self.engineSession else { return [:] }
        return ["session": String(engineSession.sessionID), "ascii": String(engineSession.option(.asciiMode)),
          "schema": self.schemaId, "revision": String(runtime.policyRevision),
          "allowed": String(runtime.allows(bundleID: bundleID)), "live": String(engineSession.isValid)]
          .merging(runtime.binding(for: source.entry)) { _, new in new }
      })
      discardAutomaticExpansion()
      invokePreeditAutomaticTemplate(source: source, client: client, isValid: { validity.isValid() })
      return true
    }
  }

  /// Called after automatic recognition misses in a nonsecure field.
  private func handoffAutomaticPrefixToAI(_ text: String, consumeKey: Bool, event: NSEvent, target: OwlAutomaticExpansionTarget, client: IMKTextInput) -> Bool? {
    guard OwlAIWritingSettings.isEnabled,
          event.modifierFlags.isDisjoint(with: [.control, .option, .command]),
          Date().timeIntervalSince(target.startedAt) <= aiCommandDetector.timeout,
          let characters = event.characters else { return nil }
    if !consumeKey, text == "/", characters.caseInsensitiveCompare("a") == .orderedSame {
      let flush = aiCommandDetector.process(character: "/", at: target.startedAt).shouldFlush
      let pending = flush.slash ? (flush.a ? "/a" : "/") : ""
      withAutomaticClientAction { apply(.insertText(pending), client: client) }
      return false
    }
    // The recognizer includes the current key in a consumed multi-character miss.
    let expectedText = consumeKey ? "/ai" : "/a"
    if text.caseInsensitiveCompare(expectedText) == .orderedSame, characters.caseInsensitiveCompare("i") == .orderedSame {
      let pending = aiCommandDetector.flushPendingText()
      withAutomaticClientAction { apply(.insertText(pending), client: client) }
      invokeAIWritingFromTyping()
      return true
    }
    return nil
  }

  private func invokePreeditAutomaticTemplate(source: OwlAutomaticExpansionInvocationSource,
                                              client: IMKTextInput,
                                              isValid: @escaping () -> Bool) {
    let broker = OwlPanelInsertionBroker()
    let delivery = OwlTemplateHostDelivery(
      controller: self,
      client: client,
      environment: .init(preeditAutomaticValidity: isValid)
    )
    let clearAndPresent: (@escaping (OwlTemplatePresentationPreparation) -> Void) -> Void = { [weak self, weak client] completion in
      // Clear active marked trigger before the fill sheet takes focus so deactivateServer never commits it.
      if let self, let client, self.client === client {
        self.withAutomaticClientAction {
          self.apply(.insertText(""), client: client)
          self.preedit = ""
        }
      }
      broker.capture()
      delivery.endImmediateDelivery { completion(.ready) }
    }
    let invocation = OwlTemplateInvocation(
      content: .template(source.entry),
      broker: broker,
      delivery: delivery,
      trailingText: source.trailingText,
      preparePresentationAsync: clearAndPresent
    )
    withAutomaticClientAction {
      templateInvocationPresenter(invocation)
    }
    if invocation.state != .awaitingConfirmation {
      delivery.endImmediateDelivery(captureDelayedField: false)
    }
  }

  /// Lifecycle/configuration callers consume pending state first, so nested IMK finalization cannot
  /// restore twice. A lost/closed/secure host is never written to as a speculative recovery action.
  func finishAutomaticExpansion(replaySemicolon: Bool) {
    automaticEpoch &+= 1
    guard let text = automaticRecognizer.takePending(), let target = automaticTarget,
          let client = target.client, self.client === client else {
      discardAutomaticExpansion()
      return
    }
    let privacy = privacyStateProvider()
    discardAutomaticExpansion()
    guard !privacy.isSecureInputEnabled, !privacy.isPasswordLike else { return }
    restoreAutomaticText(text, target: target, replaySemicolon: replaySemicolon && text.count == 1)
  }

  func discardAutomaticExpansion() {
    let hadTarget = automaticTarget != nil
    _ = automaticRecognizer.takePending()
    automaticTarget = nil
    if hadTarget {
      preedit = ""
      lastCommittedCharacter = nil
    }
  }

  /// Modifiers still reach Rime; preserve marked-text keepalive unless they actually change mode.
  func refreshAutomaticExpansionAfterModifiers() -> Bool {
    guard let target = automaticTarget, let client = target.client, self.client === client else { return false }
    let privacy = privacyStateProvider()
    guard !privacy.isSecureInputEnabled, !privacy.isPasswordLike,
          target.asciiMode == engineSession?.option(.asciiMode), (engineSession?.input() ?? "").isEmpty else {
      finishAutomaticExpansion(replaySemicolon: false)
      return false
    }
    withAutomaticClientAction {
      show(preedit: target.markedText, selRange: NSRange(location: 0, length: target.markedText.utf16.count),
           caretPos: target.markedText.utf16.count)
    }
    return true
  }

  /// Existing Rime/menu rendering must not overwrite a prefix that it does not own.
  func finishAutomaticExpansionBeforeClientAction() {
    guard !automaticApplyingClientAction, automaticTarget != nil else { return }
    let rendered = (preedit, selRange, caretPos)
    finishAutomaticExpansion(replaySemicolon: false)
    (preedit, selRange, caretPos) = rendered
  }

  private func restoreAutomaticText(_ text: String, target: OwlAutomaticExpansionTarget, replaySemicolon: Bool) {
    guard let client = target.client else { return }
    if replaySemicolon {
      let epoch = automaticEpoch
      // Keep the old marked text until original Rime punctuation replaces/commits it. Clearing
      // first would lose the character on a synchronous focus/finalize callback.
      OwlAutomaticExpansionControllerEntry.replaySemicolon(keycode: target.replayKeycode, modifiers: target.replayModifiers,
        process: { code, modifiers in
          engineSession?.replayPreservingShiftTap { processKey(code, modifiers: modifiers) } ?? false
        }, update: { engineUpdate() },
        isCurrent: { epoch == automaticEpoch && self.client === client && engineSession?.isValid == true },
        insertLiteral: { withAutomaticClientAction { apply(.insertText(text), client: client) } })
    } else {
      withAutomaticClientAction { apply(.insertText(text), client: client) }
    }
  }

  private func withAutomaticClientAction(_ body: () -> Void) {
    let previous = automaticApplyingClientAction
    automaticApplyingClientAction = true
    defer { automaticApplyingClientAction = previous }
    body()
  }
}

/// The production key classifier is also driven by headless value tests. Shift punctuation is
/// literal text, while modified Return/Tab retain their existing navigation/host semantics.
enum OwlAutomaticExpansionEventInput {
  static func classify(_ event: OwlKeyEvent) -> OwlAutomaticExpansionRecognizer.Input {
    guard event.type == .keyDown,
          event.modifierFlags.isDisjoint(with: [.command, .control, .option]) else { return .interrupt }
    switch Int(event.keyCode) {
    case kVK_Delete: return .backspace
    case kVK_Escape: return .escape
    case kVK_Return, kVK_Tab:
      guard !event.modifierFlags.contains(.shift) else { return .interrupt }
      return .text(Int(event.keyCode) == kVK_Return ? "\n" : "\t")
    default:
      guard let text = event.characters, !text.isEmpty,
            !text.unicodeScalars.contains(where: { $0.value < 32 || (0xF700...0xF8FF).contains($0.value) }) else {
        return .interrupt
      }
      return .text(text)
    }
  }
}
