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
  /// Classifies a focused AX element: `true` for explicit secure/password fields (checked before
  /// the writable-role whitelist so non-standard password roles are never dropped), `false` for
  /// ordinary writable text fields, and `nil` for non-text elements.
  static func classifyFocusedElement(role: String?, subrole: String?) -> Bool? {
    if subrole == kAXSecureTextFieldSubrole || role?.localizedCaseInsensitiveContains("password") == true {
      return true
    }
    guard let role, [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role) else { return nil }
    return false
  }

  @MainActor
  static var electronHostLookup: (String, NSRunningApplication?) -> Bool = { bundleID, frontmostApp in
    frontmostApp?.bundleURL.map {
      OwlElectronHostDetector.shared.linksElectron(bundleURL: $0, cacheKey: bundleID)
    } ?? OwlElectronHostDetector.shared.linksElectron(bundleID: bundleID)
  }

  @MainActor
  static func insertCaretOrFallback(
    _ text: String,
    client: IMKTextInput? = nil,
    frontmostApp: NSRunningApplication? = nil,
    bundleID: String? = nil,
    targetPID: pid_t? = nil,
    imkInsert: ((String) -> Bool)? = nil,
    paste: ((String) -> Bool)? = nil,
    copyOnly: (String) -> Bool = { OwlPasteInserter.copyOnly($0) }
  ) -> OwlInsertOutcome {
    let effectivePID = targetPID ?? frontmostApp?.processIdentifier
    let effectivePaste = paste ?? { OwlPasteInserter.paste($0, targetPID: effectivePID) }
    if let imkInsert {
      if imkInsert(text) { return .inserted(.imkInsert) }
    } else if let client, !Self.prefersPasteAfterPanelFocus(
      bundleID: bundleID,
      frontmostApp: frontmostApp
    ) {
      client.insertText(text, replacementRange: .empty)
      return .inserted(.imkInsert)
    }
    if let app = frontmostApp, !app.isActive { app.activate() }
    if effectivePaste(text) { return .inserted(.paste) }
    return copyOnly(text) ? .copiedToClipboard : .failed("插入失败。")
  }

  @MainActor
  private static func prefersPasteAfterPanelFocus(
    bundleID: String?,
    frontmostApp: NSRunningApplication?
  ) -> Bool {
    guard let bundleID, !bundleID.isEmpty else { return false }
    let isElectron = electronHostLookup(bundleID, frontmostApp)
    let capabilities = OwlClientCapabilityPolicy().evaluate(.init(
      host: .init(bundleID: bundleID, linksElectronFramework: isElectron)
    ))
    switch capabilities.selectedRange.reason {
    case .deniedChromiumClient, .deniedElectronClient, .deniedGoogleDocsClient:
      return true
    default:
      return false
    }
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
