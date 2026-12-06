import AppKit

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
