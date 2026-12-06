//
//  OwlAIWritebackCoordinator.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M6 / Issue #394)
//

import AppKit
import Carbon
import Foundation
import InputMethodKit

@MainActor
final class OwlAIWritebackCoordinator {
  static let shared = OwlAIWritebackCoordinator()

  enum Outcome: Equatable, Sendable {
    case insertedToClient
    case replacedSelection(OwlInsertStrategy)
    case pastedFallback
    case copiedToClipboard
    case abortedEmpty
    case failed(String)
  }

  private let pasteAction: ((String, pid_t?, @escaping () -> Bool) -> Bool)?
  private let copyOnlyAction: ((String) -> Bool)?
  private var pendingWritebackTask: Task<Void, Never>?

  init(
    paste: ((String, pid_t?, @escaping () -> Bool) -> Bool)? = nil,
    copyOnly: ((String) -> Bool)? = nil
  ) {
    self.pasteAction = paste
    self.copyOnlyAction = copyOnly
  }

  /// Executes context-aware writeback synchronously (used directly by unit tests and immediate paths).
  /// - Parameters:
  ///   - text: The generated text to be written back.
  ///   - context: The invocation context (.typing, .selection, or .standalone).
  ///   - onDismissWindow: Optional closure called to dismiss the AI window and restore host focus.
  /// - Returns: Outcome of the writeback attempt.
  @discardableResult
  func writeback(
    text: String,
    context: OwlAIInvocationContext,
    onDismissWindow: (() -> Void)? = nil
  ) -> Outcome {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return .abortedEmpty }

    // 1. Dismiss window first to return focus to host application cleanly without NSAlert.runModal()
    onDismissWindow?()

    // 2. Dispatch according to invocation mode
    return performWriteback(text: text, context: context)
  }

  /// Dismisses `OwlAIWindow`, reactivates the host application when needed (polling every 15 ms
  /// up to 150 ms on MainActor so Chromium/Electron/Tabbit hosts regain focus before paste),
  /// and executes context-aware writeback.
  func writebackAfterDismiss(
    text: String,
    context: OwlAIInvocationContext,
    targetApp: NSRunningApplication? = nil,
    onDismissWindow: (() -> Void)? = nil
  ) {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return }

    pendingWritebackTask?.cancel()
    pendingWritebackTask = nil

    let hostApp = resolvedHostApp(for: context, fallback: targetApp)

    onDismissWindow?()

    guard let hostApp else {
      _ = performWriteback(text: text, context: context)
      return
    }
    guard !hostApp.isTerminated else { return }
    if hostApp.isActive {
      _ = performWriteback(text: text, context: context)
      return
    }

    hostApp.activate()
    pendingWritebackTask = Task { @MainActor [weak self] in
      let pollIntervalNanoseconds: UInt64 = 15_000_000 // 15 ms
      let maxPolls = 10 // 150 ms total
      for _ in 0..<maxPolls where !Task.isCancelled && !hostApp.isTerminated && !hostApp.isActive {
        try? await Task.sleep(nanoseconds: pollIntervalNanoseconds)
      }
      guard !Task.isCancelled, !hostApp.isTerminated else { return }
      _ = self?.performWriteback(text: text, context: context)
    }
  }

  private func resolvedHostApp(
    for context: OwlAIInvocationContext,
    fallback targetApp: NSRunningApplication?
  ) -> NSRunningApplication? {
    switch context {
    case let .typing(_, _, frontApp, _):
      return frontApp ?? targetApp
    case .selection:
      return targetApp
    case .standalone:
      return nil
    }
  }

  private func performWriteback(text: String, context: OwlAIInvocationContext) -> Outcome {
    switch context {
    case let .typing(client, _, frontApp, bundleID):
      return executeTypingWriteback(text: text, client: client, frontApp: frontApp, bundleID: bundleID)

    case let .selection(snapshot):
      return executeSelectionWriteback(text: text, snapshot: snapshot)

    case .standalone:
      let copy = copyOnlyAction ?? { OwlPasteInserter.copyOnly($0) }
      return copy(text) ? .copiedToClipboard : .failed("复制失败。")
    }
  }

  private func executeTypingWriteback(
    text: String,
    client: IMKTextInput?,
    frontApp: NSRunningApplication?,
    bundleID: String?
  ) -> Outcome {
    let resolvedBundleID = bundleID ?? frontApp?.bundleIdentifier ?? client?.bundleIdentifier()
    let targetPID = frontApp?.processIdentifier
    let canPost: () -> Bool = {
      guard !IsSecureEventInputEnabled() else { return false }
      if let frontApp {
        return !frontApp.isTerminated && frontApp.isActive
      }
      return true
    }
    let paste: (String) -> Bool = { [pasteAction] value in
      if let pasteAction {
        return pasteAction(value, targetPID, canPost)
      }
      return OwlPasteInserter.paste(value, canPost: canPost, targetPID: targetPID)
    }
    let copyOnly: (String) -> Bool = { [copyOnlyAction] value in
      if let copyOnlyAction {
        return copyOnlyAction(value)
      }
      return OwlPasteInserter.copyOnly(value)
    }

    switch OwlTemplateHostDelivery.insertCaretOrFallback(
      text,
      client: client,
      frontmostApp: frontApp,
      bundleID: resolvedBundleID,
      targetPID: targetPID,
      paste: paste,
      copyOnly: copyOnly
    ) {
    case .inserted(.imkInsert):
      return .insertedToClient
    case .inserted(.paste):
      return .pastedFallback
    case .failed(let message):
      return .failed(message)
    default:
      return .copiedToClipboard
    }
  }

  private func executeSelectionWriteback(
    text: String,
    snapshot: OwlSelectionMenuSnapshot
  ) -> Outcome {
    let outcome = OwlSelectionReplacementFlow.write(
      text,
      target: snapshot.replacementTarget,
      bundleID: snapshot.bundleID
    )
    switch outcome {
    case let .inserted(strategy):
      return .replacedSelection(strategy)
    case .copiedToClipboard:
      return .copiedToClipboard
    case let .failed(message):
      return .failed(message)
    }
  }
}
