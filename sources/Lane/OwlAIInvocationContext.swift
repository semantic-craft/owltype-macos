//
//  OwlAIInvocationContext.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M6 / Issue #394)
//

import AppKit
import Foundation
import InputMethodKit

/// The invocation context capturing host state when OwlAIWindow is opened.
/// Enables context-aware writeback actions ("上屏 (↩)" vs "替换选区 (↩)" vs "复制 (↩)").
enum OwlAIInvocationContext: Equatable, @unchecked Sendable {
  /// Invoked while composing or with an active text field cursor (via global hotkey or menu).
  case typing(
    client: IMKTextInput?,
    preedit: String,
    frontmostApp: NSRunningApplication? = nil,
    bundleID: String? = nil,
    capturedField: OwlFocusedField? = nil
  )

  /// Invoked on selected text in host application.
  case selection(snapshot: OwlSelectionMenuSnapshot)

  /// Invoked standalone without an active text field or selection (copy-only mode).
  case standalone

  static func == (lhs: OwlAIInvocationContext, rhs: OwlAIInvocationContext) -> Bool {
    switch (lhs, rhs) {
    case let (.typing(client1, preedit1, app1, bundle1, field1), .typing(client2, preedit2, app2, bundle2, field2)):
      guard client1 === client2, preedit1 == preedit2, app1 == app2, bundle1 == bundle2 else { return false }
      if let field1, let field2 {
        return field1.isSecure == field2.isSecure && CFEqual(field1.element, field2.element)
      }
      return field1 == nil && field2 == nil
    case let (.selection(snapshot1), .selection(snapshot2)):
      return snapshot1 == snapshot2
    case (.standalone, .standalone):
      return true
    default:
      return false
    }
  }

  /// Primary action title for the window action button.
  var primaryActionTitle: String {
    switch self {
    case .typing:
      return "上屏 (↩)"
    case let .selection(snapshot):
      return snapshot.replacementTarget != nil ? "替换选区 (↩)" : "复制 (↩)"
    case .standalone:
      return "复制 (↩)"
    }
  }
}

struct OwlFocusedField {
  let element: AXUIElement
  let isSecure: Bool
}

struct OwlSelectionMenuSnapshot: Equatable {
  let text: String
  let bounds: NSRect?
  let replacementTarget: OwlSelectionReplacementTarget?
  /// 目标 App 的 bundleID（回填插入的 Vulcan 缓存键），`readCurrentSelection` 从前台 App 捕获。
  var bundleID: String?
  var targetPID: pid_t?
  var capturedField: OwlFocusedField?

  static func == (lhs: OwlSelectionMenuSnapshot, rhs: OwlSelectionMenuSnapshot) -> Bool {
    lhs.text == rhs.text && lhs.bounds == rhs.bounds
  }
}

enum OwlSelectionReplacementResult: Equatable {
  case success
  case failed(String)
}

struct OwlSelectionReplacementTarget {
  let replace: @MainActor (String) -> OwlSelectionReplacementResult
}
