import AppKit
import os

/// Explicit invocation context only. No history, polling, normalization or persistence.
/// The caller freezes this value for all previews and the eventual insertion.
enum OwlTemplateContextCapture {
  static func capture(
    _ requirements: Set<OwlTemplateEngine.Requirement>,
    readClipboard: () -> String? = { OwlPasteInserter.userVisibleString(from: .general) },
    now: () -> Date = { Date() },
    timeZone: () -> TimeZone = { .current },
    locale: () -> Locale = { .current },
    calendar: () -> Calendar = { .current }
  ) -> OwlTemplateEngine.FrozenContext {
    var context = OwlTemplateEngine.FrozenContext()
    if requirements.contains(.clipboard) {
      if let text = readClipboard() {
        context.clipboard = text.isEmpty ? .empty : .text(text)
      } else {
        // Includes an empty pasteboard or one without an available plain-text representation.
        context.clipboard = .nonText
      }
    }
    if requirements.contains(.temporal) {
      context.temporal = .init(date: now(), timeZone: timeZone(), locale: locale(), calendar: calendar())
    }
    return context
  }
}

struct OwlPasteboardSnapshot {
  private let items: [[NSPasteboard.PasteboardType: Data]]

  init(from pasteboard: NSPasteboard) {
    items = (pasteboard.pasteboardItems ?? []).compactMap { item in
      let payload = item.types.reduce(into: [NSPasteboard.PasteboardType: Data]()) { result, type in
        if let data = item.data(forType: type) { result[type] = data }
      }
      return payload.isEmpty ? nil : payload
    }
  }

  var plainText: String? {
    items.lazy.compactMap { $0[.string] }.first.flatMap { String(data: $0, encoding: .utf8) }
  }

  func restore(to pasteboard: NSPasteboard, ifUnchangedSince changeCount: Int) {
    let restored: [NSPasteboardItem] = items.map { payload in
      let item = NSPasteboardItem()
      for (type, data) in payload { item.setData(data, forType: type) }
      return item
    }
    if !restored.isEmpty, pasteboard.changeCount == changeCount { pasteboard.writeObjects(restored) }
  }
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
