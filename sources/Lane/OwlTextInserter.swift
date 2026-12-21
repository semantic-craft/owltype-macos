//
//  OwlTextInserter.swift
//  法墨输入法 (Owltype) — Native effects for Rust host delivery strategies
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
    let plan = Self.strategies(.selectionReplacement, session: core, bundleID: bundleID)
    let outcome = Self.execute(plan, text: text, axSet: axSet, paste: paste, copyOnly: copyOnly)
    if case let .inserted(strategy) = outcome {
      let _: Bool = core.call("selection_success", ["bundleID": bundleID ?? "", "strategy": strategy.rawValue])
    }
    return outcome
  }

  nonisolated static func strategies(
    _ mode: OwlHostDeliveryMode,
    session: OwlAppSession = try! OwlAppSession("textInserter"),
    bundleID: String? = nil,
    hasIMK: Bool = false,
    preferPaste: Bool = false
  ) -> [OwlInsertStrategy] {
    session.call("strategies", ["mode": mode.rawValue, "bundleID": bundleID ?? "",
      "hasIMK": hasIMK, "preferPaste": preferPaste])
  }

  fileprivate static func execute(
    _ plan: [OwlInsertStrategy],
    text: String,
    imkInsert: (String) -> Bool = { _ in false },
    axSet: () -> Bool = { false },
    paste: (String) -> Bool,
    copyOnly: (String) -> Bool
  ) -> OwlInsertOutcome {
    for strategy in plan {
      switch strategy {
      case .imkInsert: if imkInsert(text) { return .inserted(strategy) }
      case .axSelectedText: if axSet() { return .inserted(strategy) }
      case .paste: if paste(text) { return .inserted(strategy) }
      case .clipboardOnly: if copyOnly(text) { return .copiedToClipboard }
      }
    }
    return .failed("插入失败。")
  }
}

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
    canWrite: (OwlInsertStrategy) -> Bool = { _ in true },
    imkInsert: ((String) -> Bool)? = nil,
    paste: ((String) -> Bool)? = nil,
    copyOnly: (String) -> Bool = { OwlPasteInserter.copyOnly($0) }
  ) -> OwlInsertOutcome {
    let bundle = bundleID ?? frontmostApp?.bundleIdentifier ?? client?.bundleIdentifier()
    let privacy = OwlClientPrivacyState.current()
    let allowed = policyAllowsRanges(bundleID: bundle, privacy: privacy,
      linksElectron: bundle.map { electronHostLookup($0, frontmostApp) } ?? false)
    let plan = OwlTextInserter.strategies(.caretInsertion, hasIMK: client != nil || imkInsert != nil, preferPaste: !allowed)
    guard !privacy.isSecureInputEnabled, !privacy.isPasswordLike, let first = plan.first, canWrite(first) else {
      return copyOnly(text) ? .copiedToClipboard : .failed("插入失败。")
    }
    return OwlTextInserter.execute(plan, text: text, imkInsert: { value in
      if let imkInsert { return imkInsert(value) }
      guard let client else { return false }
      client.insertText(value, replacementRange: .empty)
      return true
    }, paste: { value in
      if let app = frontmostApp, !app.isActive { app.activate() }
      return paste?(value) ?? OwlPasteInserter.paste(value, targetPID: targetPID ?? frontmostApp?.processIdentifier)
    }, copyOnly: copyOnly)
  }
}
