//
//  OwlTextInserter.swift
//  法墨输入法 (Owltype) — Unified host delivery selection replacement adapter
//

import AppKit
import InputMethodKit

@MainActor
final class OwlTextInserter {
  static let shared = OwlTextInserter()

  private let core = try! OwlAppSession("textInserter")

  func insert(
    _ text: String,
    bundleID: String?,
    axSet: () -> Bool,
    paste: (String) -> Bool,
    copyOnly: (String) -> Bool
  ) -> OwlInsertOutcome {
    OwlTemplateHostDelivery.replaceSelection(
      text,
      bundleID: bundleID,
      session: core,
      axSet: axSet,
      paste: paste,
      copyOnly: copyOnly
    )
  }
}

// MARK: - Unified Host Delivery Service (.caretInsertion & .selectionReplacement)

extension OwlTemplateHostDelivery {
  @MainActor
  static func insertCaretOrFallback(
    _ text: String,
    client: IMKTextInput? = nil,
    frontmostApp: NSRunningApplication? = nil,
    imkInsert: ((String) -> Bool)? = nil,
    paste: (String) -> Bool = { OwlPasteInserter.paste($0) },
    copyOnly: (String) -> Bool = { OwlPasteInserter.copyOnly($0) }
  ) -> OwlInsertOutcome {
    if let imkInsert {
      if imkInsert(text) { return .inserted(.imkInsert) }
    } else if let client {
      client.insertText(text, replacementRange: .empty)
      return .inserted(.imkInsert)
    }
    if let app = frontmostApp, !app.isActive { app.activate() }
    if paste(text) { return .inserted(.paste) }
    return copyOnly(text) ? .copiedToClipboard : .failed("插入失败。")
  }

  @MainActor
  static func replaceSelection(
    _ text: String,
    bundleID: String?,
    session: OwlAppSession,
    axSet: () -> Bool,
    paste: (String) -> Bool = { OwlPasteInserter.paste($0) },
    copyOnly: (String) -> Bool = { OwlPasteInserter.copyOnly($0) }
  ) -> OwlInsertOutcome {
    struct Step: Decodable { let strategy: OwlInsertStrategy?; let done: Bool }
    var step: Step = session.call("begin", [
      "bundleID": bundleID ?? "",
      "mode": OwlHostDeliveryMode.selectionReplacement.rawValue
    ])
    while let strategy = step.strategy {
      let success: Bool
      switch strategy {
      case .imkInsert: success = false
      case .axSelectedText: success = axSet()
      case .paste: success = paste(text)
      case .clipboardOnly: success = copyOnly(text)
      }
      step = session.call("result", ["success": success])
      if step.done { return strategy == .clipboardOnly ? .copiedToClipboard : .inserted(strategy) }
    }
    return .failed("插入失败。")
  }
}
