import AppKit
import Carbon
import InputMethodKit

extension OwlInputController {
  var usesNativePairedPunctuation: Bool {
    guard let session = engineSession,
          session.acceptsHostSmartPunctuation,
          !session.option(.asciiMode), !session.option(.asciiPunct),
          client?.bundleIdentifier()?.caseInsensitiveCompare("com.microsoft.Excel") != .orderedSame
    else { return false }
    return OwlKeyboardPreferences.autoPairBrackets
  }

  /// Pinned PairedPunctuationTracker owns at most sixteen closing marks. A host
  /// read must confirm the exact owned neighbor before a skip can replace it.
  func handleNativePairedClosing(_ event: NSEvent) -> Bool? {
    guard usesNativePairedPunctuation, event.type == .keyDown,
          let closing = event.characters,
          event.modifierFlags.isDisjoint(with: [.control, .option, .command]),
          punctuation.matchesClosing(closing), let client,
          engineSession?.input()?.isEmpty != false else { return nil }
    let policy = clientCapabilityDecisions(for: client)
    let replacementTrusted = policy.replacementRange.reason == .allowedAppKitClient
      || policy.replacementRange.reason == .userForcedAllow
    guard policy.selectedRange.allowed, policy.surroundingText.allowed,
          policy.replacementRange.allowed, replacementTrusted else {
      return punctuation.consumeClosing(closing, verified: false)
    }
    let selected = client.selectedRange()
    guard selected.location != NSNotFound, selected.length == 0,
          let following = client.attributedSubstring(from:
            NSRange(location: selected.location, length: closing.utf16.count))?.string,
          following == closing else { return punctuation.consumeClosing(closing, verified: false) }
    guard punctuation.consumeClosing(closing, verified: true) else { return false }
    apply(.insertTextInRange(closing,
      replacementRange: NSRange(location: selected.location, length: closing.utf16.count)), client: client)
    return true
  }

  func finishPairBeforeChangingClient(to incoming: IMKTextInput?) {
    guard let incoming, let previous = client, incoming !== previous else { return }
    if punctuation.hasPendingClosing {
      engineSession?.finishNativeComposition(onFocusLoss: false)
      engineUpdate()
      flushPendingPairedClosing()
    }
  }

  @discardableResult
  func flushPendingPairedClosing() -> String? {
    guard let client, let closing = punctuation.takeClosing() else { return nil }
    apply(.insertText(closing), client: client)
    preedit = ""
    return closing
  }

  func handleSmartPunctuation(_ key: UInt32, modifiers: UInt32, afterDollar: Bool = false) -> Bool {
    punctuation.trackNativePunctuationKey(key, modifiers: modifiers)
    return punctuation.handleSmartPunctuation(key, modifiers: modifiers, afterDollar: afterDollar,
      client: client, engineSession: engineSession, policyFor: clientCapabilityDecisions,
      apply: apply, commit: commit)
  }
}

extension OwlHostPunctuationCoordinator {
  static func postSmartPunctuationRewrite(client: IMKTextInput, replacement: String) -> Bool {
    guard CGPreflightPostEventAccess(), let scalar = replacement.utf16.first,
          let bundle = client.bundleIdentifier(), !bundle.isEmpty,
          let app = NSWorkspace.shared.frontmostApplication, app.bundleIdentifier == bundle,
          app.processIdentifier != ProcessInfo.processInfo.processIdentifier else { return false }
    let deadline = ProcessInfo.processInfo.systemUptime + 0.5
    var events: [CGEvent] = []
    for unicode in [false, true] {
      for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: unicode ? 0 : 51, keyDown: down) else { return false }
        event.flags = []
        event.setIntegerValueField(.eventSourceUserData, value: OwlHostPunctuationCoordinator.postedEventTag)
        if unicode { var unit = scalar; event.keyboardSetUnicodeString(stringLength: 1, unicodeString: &unit) }
        events.append(event)
      }
    }
    guard !app.isTerminated, NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
          ProcessInfo.processInfo.systemUptime <= deadline else { return false }
    for event in events { event.postToPid(app.processIdentifier) }
    return true
  }
}
