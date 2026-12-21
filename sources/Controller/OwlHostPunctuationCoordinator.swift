import AppKit
import Carbon
import InputMethodKit

/// Document ownership stays in the native host; policy stays in pinned client-core.
private final class OwlSmartPunctuation {
  var repeatSnapshot: Any?
  var spaceSnapshot: Any?
  var revert: (ascii: UInt8, chinese: String, timestamp: UInt64)?
  var shadow: String?
  var generation: UInt64 = 0
  var expectedCaret: Int?
  weak var owner: AnyObject?
  var source: UInt8?

  func reset() {
    repeatSnapshot = nil; spaceSnapshot = nil; revert = nil; shadow = nil
    source = nil; expectedCaret = nil; owner = nil; generation &+= 1
  }

  func policy(_ request: [String: Any]) -> [String: Any] {
    guard let data = try? JSONSerialization.data(withJSONObject: request),
          let json = String(data: data, encoding: .utf8),
          let result = json.withCString({ owl_msime_smart_punctuation_json($0) }) else { return [:] }
    defer { owl_msime_string_free(result) }
    return (try? JSONSerialization.jsonObject(with: Data(String(cString: result).utf8))) as? [String: Any] ?? [:]
  }

  var timestamp: UInt64 { UInt64(ProcessInfo.processInfo.systemUptime * 1000) }
}

// Native host contract from pinned MSIME InputController.mm:8031-8135 and
// shared/apple/TextClient.mm:136ff. The engine supplies the opening mark;
// the host keeps the closing mark as a visible marked tail until commit.
final class OwlHostPunctuationCoordinator {
  static let postedEventTag: Int64 = 0x4F574C50554E4354

  private let smartPunctuation = OwlSmartPunctuation()
  private var pendingPairedClosing: String?
  private var pairedClosings: [String] = []
  private var punctuationKeyInFlight: UInt32?
  private(set) var lastCommittedCharacter: Character?
  var postRewrite: (IMKTextInput, String) -> Bool = OwlHostPunctuationCoordinator.postSmartPunctuationRewrite

  var hasPendingClosing: Bool { pendingPairedClosing != nil }

  func markedText(_ preedit: String) -> String { preedit + (pendingPairedClosing ?? "") }

  func deletesInsidePair(_ key: UInt32, inFragment: @autoclosure () -> Bool) -> Bool {
    key == UInt32(XK_BackSpace) && hasPendingClosing && inFragment()
  }

  func resetSmart() { smartPunctuation.reset() }
  func endKey() { punctuationKeyInFlight = nil }
  func resetSpacing() { lastCommittedCharacter = nil }
  func didInsert(_ text: String) { lastCommittedCharacter = text.last }

  func onFocusLost() {
    resetSmart()
    endKey()
    resetSpacing()
    pairedClosings.removeAll()
    pendingPairedClosing = nil
  }

  func notePassthrough(_ key: UInt32, modifiers: UInt32) {
    guard (32..<127).contains(key),
          (modifiers & (kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue | kReleaseMask.rawValue)) == 0 else { return }
    smartPunctuation.shadow = UnicodeScalar(key).map(String.init)
    smartPunctuation.expectedCaret = nil
  }

  func literalInsidePair(_ key: UInt32) -> String? {
    pairedClosings.removeAll()
    resetSpacing()
    guard hasPendingClosing, key != UInt32(XK_BackSpace) else { return nil }
    let character: Character? = switch key {
    case UInt32(XK_space): " "
    case UInt32(XK_KP_Decimal): "."
    case UInt32(XK_KP_0)...UInt32(XK_KP_9): Character(String(key - UInt32(XK_KP_0)))
    default: (33...126).contains(key) ? UnicodeScalar(key).map { Character(String($0)) } : nil
    }
    return character.map(String.init)
  }

  func trackNativePunctuationKey(_ key: UInt32, modifiers: UInt32) {
    punctuationKeyInFlight = nil
    guard (modifiers & (kControlMask.rawValue | kAltMask.rawValue
      | kSuperMask.rawValue | kReleaseMask.rawValue)) == 0,
      (32..<127).contains(key), let scalar = UnicodeScalar(key),
      let character = String(scalar).first,
      character.isPunctuation || character.isSymbol else { return }
    punctuationKeyInFlight = key
  }

  func prepareCommit(_ text: String, pairing: Bool, balance: () -> Void = {}) -> String {
    guard pairing else {
      // A settings change must still close a pair already owned by this host.
      defer { pendingPairedClosing = nil }
      return text + (pendingPairedClosing ?? "")
    }
    var committed = text
    // Only punctuation-key commits may open a pair from a longer commit's tail.
    // A selected candidate merely ending in a bracket is kept verbatim.
    var mark = punctuationKeyInFlight == nil ? text : text.last.map(String.init) ?? ""
    let pending = pendingPairedClosing
    var opened: String?
    if pending == nil {
      let quoteKey = text.count == 1 || [34, 39, 123, 125].contains(punctuationKeyInFlight ?? 0)
      if quoteKey, let opening = OwlAutoPair.reopenings[mark] {
        committed = String(text.dropLast(mark.count)) + opening
        mark = opening
      }
      opened = OwlAutoPair.chinesePairs[mark]
      if opened != nil, mark == "《" || mark == "〈" {
        balance()
      }
    }
    pendingPairedClosing = opened
    if let pending { rememberPairedClosing(pending) }
    let typedClosing = punctuationKeyInFlight != nil && committed == pending
    return typedClosing ? committed : committed + (pending ?? "")
  }

  func matchesClosing(_ text: String) -> Bool { pairedClosings.last == text }

  func consumeClosing(_ closing: String, verified: Bool) -> Bool {
    guard verified, matchesClosing(closing) else {
      pairedClosings.removeAll()
      return false
    }
    pairedClosings.removeLast()
    return true
  }

  private func rememberPairedClosing(_ closing: String) {
    if pairedClosings.count == 16 { pairedClosings.removeFirst() }
    pairedClosings.append(closing)
  }

  func takeClosing() -> String? {
    guard let closing = pendingPairedClosing else { return nil }
    pendingPairedClosing = nil
    rememberPairedClosing(closing)
    return closing
  }

  private static func isASCIIPunctuationOrSymbol(_ character: UInt8) -> Bool {
    !((character >= 97 && character <= 122)
      || (character >= 65 && character <= 90)
      || (character >= 48 && character <= 57)
      || character == 32)
  }

  private func skipSmartPunctuationClientRead(
    character: UInt8,
    state: OwlSmartPunctuation,
    client: IMKTextInput,
    session: OwlRustSession,
    policyFor: (IMKTextInput) -> OwlClientCapabilities
  ) -> Bool {
    let isRouteTrigger = character == 44 || character == 46 || character == 58
    let canTriggerArmed = state.revert?.ascii == character
      || (state.spaceSnapshot != nil && character == 32)
      || (state.repeatSnapshot != nil && isRouteTrigger)
    guard !isRouteTrigger && !canTriggerArmed else { return false }
    let isPunctuationOrSymbol = Self.isASCIIPunctuationOrSymbol(character)
    if isPunctuationOrSymbol {
      let policy = policyFor(client)
      guard policy.selectedRange.allowed, policy.surroundingText.allowed else {
        state.reset()
        return true
      }
    }
    if state.owner !== client {
      state.reset()
    }
    state.owner = client
    state.revert = nil
    state.spaceSnapshot = nil
    state.repeatSnapshot = nil
    state.source = isPunctuationOrSymbol ? character : nil
    if state.shadow != nil, session.input()?.isEmpty ?? true {
      state.shadow = nil
    }
    return true
  }

  /// Runs before engine punctuation so document context never changes candidate identities.
  func handleSmartPunctuation(_ key: UInt32, modifiers: UInt32, afterDollar: Bool,
                              client: IMKTextInput?, engineSession: OwlRustSession?,
                              policyFor: (IMKTextInput) -> OwlClientCapabilities,
                              apply: (OwlClientAction, IMKTextInput) -> Void,
                              commit: (String) -> Void) -> Bool {
    guard (modifiers & kReleaseMask.rawValue) == 0 else { return false }
    let state = smartPunctuation
    state.source = nil
    guard let client, let session = engineSession,
          !session.option(.asciiMode), session.acceptsHostSmartPunctuation, pendingPairedClosing == nil,
          (modifiers & (kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue)) == 0,
          key >= 32, key < 127 else { state.reset(); return false }
    let character = UInt8(key)
    if skipSmartPunctuationClientRead(character: character, state: state, client: client, session: session, policyFor: policyFor) {
      return false
    }
    let policy = policyFor(client)
    guard policy.selectedRange.allowed, policy.surroundingText.allowed else {
      state.reset(); return false
    }
    if afterDollar {
      state.source = character
      return false
    }
    let selected = client.selectedRange()
    if state.owner !== client || (state.expectedCaret != nil && state.expectedCaret != selected.location) {
      state.reset()
    }
    state.owner = client
    let composing = !(session.input()?.isEmpty ?? true)
    let candidates = session.composition()?.candidates.count ?? 0
    let text = String(UnicodeScalar(key)!)
    let documentPreceding = characterBeforeCaret(selected, client: client)
    let preceding = documentPreceding?.isEmpty == false ? documentPreceding : state.shadow
    let context: [String: Any] = [
      "character": character, "preceding": preceding ?? "", "has_composition": composing,
      "candidate_count": candidates, "timestamp_ms": state.timestamp, "editor_generation": state.generation,
      "smart": OwlKeyboardPreferences.smartPunctuation,
      "repeat_enabled": OwlKeyboardPreferences.smartPunctuationRepeat,
      "chinese": !session.option(.asciiPunct)
    ]
    func replace(_ expected: String, _ replacement: String) -> Bool {
      guard !composing, selected.length == 0 else { return false }
      return replacePrevious(expected, with: replacement, client: client, selected: selected,
                             documentPreceding: documentPreceding, policy: policy, apply: apply)
    }
    if correctPreviousMark(character: character, preceding: preceding, composing: composing, candidates: candidates,
                           session: session, modifiers: modifiers, context: context, replace: replace) { return true }
    state.repeatSnapshot = nil
    state.source = text.first?.isPunctuation == true || text.first?.isSymbol == true ? character : nil
    guard character == 44 || character == 46 || character == 58 else {
      state.spaceSnapshot = nil
      if !composing { state.shadow = nil }
      return false
    }
    return routeASCII(key, composing: composing, preceding: preceding, session: session, context: context, commit: commit)
  }

  private func characterBeforeCaret(_ selected: NSRange, client: IMKTextInput) -> String? {
    guard selected.location != NSNotFound, selected.length == 0, selected.location > 0 else { return nil }
    return client.attributedSubstring(from: NSRange(location: selected.location - 1, length: 1))?.string
  }

  private func replacePrevious(_ expected: String, with replacement: String, client: IMKTextInput,
                               selected: NSRange, documentPreceding: String?, policy: OwlClientCapabilities,
                               apply: (OwlClientAction, IMKTextInput) -> Void) -> Bool {
    let state = smartPunctuation
    if documentPreceding == expected, selected.location != NSNotFound, selected.location > 0,
       policy.replacementRange.allowed {
      let range = NSRange(location: selected.location - 1, length: 1)
      apply(.insertTextInRange(replacement, replacementRange: range), client)
    } else {
      // An unreadable document can use only an exact owned shadow at an empty or unknown caret.
      guard documentPreceding?.isEmpty != false, state.shadow == expected,
            selected.location == NSNotFound || selected.location == 0 else { return false }
      if selected.location == 0, (client.attributedSubstring(from: NSRange(location: 0, length: 1))?.length ?? 0) > 0 {
        return false
      }
      guard postRewrite(client, replacement) else { return false }
    }
    state.shadow = replacement
    state.expectedCaret = selected.location == NSNotFound ? nil : selected.location
    lastCommittedCharacter = replacement.last
    return true
  }

  private func correctPreviousMark(character: UInt8, preceding: String?, composing: Bool, candidates: Int,
                                   session: OwlRustSession, modifiers: UInt32, context: [String: Any],
                                   replace: (String, String) -> Bool) -> Bool {
    let state = smartPunctuation
    let text = String(UnicodeScalar(character))
    var context = context
    let revert = state.revert
    state.revert = nil
    if let revert, revert.ascii == character, OwlKeyboardPreferences.smartPunctuation,
       OwlKeyboardPreferences.smartPunctuationRepeat, !session.option(.fullShape), !composing, candidates == 0,
       state.timestamp >= revert.timestamp, state.timestamp - revert.timestamp <= 2000,
       preceding == text, replace(text, revert.chinese) { return true }
    if let snapshot = state.spaceSnapshot {
      state.spaceSnapshot = nil
      if OwlKeyboardPreferences.smartPunctuation, OwlKeyboardPreferences.smartPunctuationSpace,
         !session.option(.fullShape), (modifiers & kShiftMask.rawValue) == 0 {
        context["op"] = "space"; context["snapshot"] = snapshot
        if let replacement = state.policy(context)["replacement"] as? String,
           let preceding, replace(preceding, replacement) {
          state.revert = (replacement.utf8.first!, preceding, state.timestamp)
          return true
        }
      }
    }
    if let snapshot = state.repeatSnapshot {
      context["op"] = "repeat"; context["snapshot"] = snapshot
      if let replacement = state.policy(context)["replacement"] as? String,
         let preceding, replace(preceding, replacement) {
        state.repeatSnapshot = nil
        return true
      }
    }
    return false
  }

  private func routeASCII(_ key: UInt32, composing: Bool, preceding: String?, session: OwlRustSession,
                          context: [String: Any], commit: (String) -> Void) -> Bool {
    let text = String(UnicodeScalar(key)!)
    var context = context
    // The macOS oracle also considers an English/numeric highlighted candidate's tail.
    if composing, let composition = session.composition(),
       composition.candidates.indices.contains(composition.highlightedIndex),
       let tail = composition.candidates[composition.highlightedIndex].text.last,
       tail.isASCII, tail.isLetter || tail.isNumber {
      context["preceding"] = String(tail)
      context["has_composition"] = false
    }
    context["op"] = "route"
    context["available"] = preceding?.isEmpty == false || composing
    guard smartPunctuation.policy(context)["ascii"] as? Bool == true else { return false }
    if composing {
      let handled = session.processHostASCIIPunctuation(text)
      if handled, session.option(.fullShape), let committed = session.takeCommit() {
        let output = committed.hasSuffix(text)
          ? String(committed.dropLast()) + String(UnicodeScalar(key + 0xFEE0)!) : committed
        commit(output)
      }
      return handled
    }
    let literal = session.option(.fullShape) ? String(UnicodeScalar(key + 0xFEE0)!) : text
    commit(literal)
    return true
  }

  func noteSmartPunctuationCommit(_ committed: String, client: IMKTextInput?, engineSession: OwlRustSession?,
                                  policyFor: (IMKTextInput) -> OwlClientCapabilities) {
    let state = smartPunctuation
    state.shadow = committed.last.map(String.init)
    guard let client else { state.reset(); return }
    state.owner = client
    let policy = policyFor(client)
    let selected = policy.selectedRange.allowed ? client.selectedRange() : NSRange(location: NSNotFound, length: 0)
    state.expectedCaret = selected.location == NSNotFound ? nil : selected.location
    guard let source = state.source else {
      state.repeatSnapshot = nil; state.spaceSnapshot = nil; return
    }
    let armed = state.policy([
      "op": "arm", "character": source, "commit": committed,
      "timestamp_ms": state.timestamp, "editor_generation": state.generation,
      "smart": OwlKeyboardPreferences.smartPunctuation,
      "repeat_enabled": OwlKeyboardPreferences.smartPunctuationRepeat,
      "space_enabled": OwlKeyboardPreferences.smartPunctuationSpace,
      "chinese": !(engineSession?.option(.asciiPunct) ?? false),
      "auto_closed_pair": OwlKeyboardPreferences.autoPairBrackets && committed.count == 1 && committed.first.map { OwlAutoPair.pairs[$0] != nil } == true
    ])
    state.repeatSnapshot = armed["repeat"] is NSNull ? nil : armed["repeat"]
    state.spaceSnapshot = armed["space"] is NSNull ? nil : armed["space"]
  }
}
