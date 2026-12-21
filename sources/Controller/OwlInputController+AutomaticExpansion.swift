import InputMethodKit
import Carbon

/// Binds an in-flight preedit automatic trigger to the active IMK client and session.
final class OwlAutomaticExpansionTarget {
  weak var client: IMKTextInput?
  let asciiMode: Bool
  let replayKeycode: UInt32
  let replayModifiers: UInt32
  var markedText = ""

  init(client: IMKTextInput, asciiMode: Bool, replayKeycode: UInt32, replayModifiers: UInt32) {
    self.client = client
    self.asciiMode = asciiMode
    self.replayKeycode = replayKeycode
    self.replayModifiers = replayModifiers
  }
}

extension OwlInputController {
  /// Called before the existing hotkeys. Uses IMK marked text directly without IMK readback or AX.
  func handleAutomaticExpansion(_ event: NSEvent) -> Bool {
    guard event.type == .keyDown else { return false }
    let key = OwlKeyEvent(event: event, lastModifiers: [])
    let input = OwlAutomaticExpansionEventInput.classify(key)
    // #464: reject ordinary input before privacy, host, engine or session calls.
    guard automaticRecognizer.accepts(input) else { return false }
    let privacy = privacyStateProvider()
    guard !privacy.isSecureInputEnabled, !privacy.isPasswordLike, let client else {
      discardAutomaticExpansion()
      return false
    }
    guard let engineSession, engineSession.isValid else {
      finishAutomaticExpansion(replaySemicolon: false)
      return false
    }
    let epoch = automaticEpoch
    let bundleID = client.bundleIdentifier()
    guard self.client === client, epoch == automaticEpoch else { return false }
    if automaticRecognizer.isRecognizing {
      guard automaticTarget?.client === client else {
        discardAutomaticExpansion()
        return false
      }
    } else {
      guard preedit.isEmpty, case let .keyDown(code, modifiers) = OwlUserActionClassifier.classify(key) else { return false }
      automaticTarget = OwlAutomaticExpansionTarget(client: client, asciiMode: engineSession.option(.asciiMode),
        replayKeycode: code, replayModifiers: modifiers)
    }
    let step = automaticRecognizer.consume(input, bundleID: bundleID, engine: engineSession, schema: schemaId)
    return applyAutomaticExpansion(step)
  }

  /// Returns whether the ORIGINAL key was consumed. Terminal state is cleared before side effects.
  private func applyAutomaticExpansion(_ step: OwlAutomaticExpansionRecognizer.Step) -> Bool {
    guard let target = automaticTarget, let client = target.client else {
      discardAutomaticExpansion()
      return false
    }
    switch step {
    case .passThrough:
      automaticTarget = nil
      return false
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
      restoreAutomaticText(text, target: target, replaySemicolon: replayPrefix)
      return consumeKey
    case .invoke(let source):
      discardAutomaticExpansion()
      invokePreeditAutomaticTemplate(source: source, client: client) { [weak self] in
        guard let self else { return false }
        let live = self.client ?? self.engineRuntime.activatedInputController?.client
        return source.isValid(engine: self.engineSession, schema: self.schemaId, bundleID: live.map { $0.bundleIdentifier() ?? "" })
      }
      return true
    }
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
