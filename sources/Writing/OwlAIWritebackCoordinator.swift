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

  struct HostTarget {
    let processIdentifier: pid_t
    let isActive: () -> Bool
    let isTerminated: () -> Bool
    let activate: () -> Void
    let focusedField: () -> OwlTemplateHostDelivery.Field?

    var canReceiveWriteback: Bool { !isTerminated() && isActive() }
  }

  private let pasteAction: (String, pid_t?, @escaping () -> Bool) -> Bool
  private let copyOnlyAction: (String) -> Bool
  private let isSecureInputEnabled: () -> Bool
  private let focusedFieldReader: (NSRunningApplication) -> OwlTemplateHostDelivery.Field?
  private let activeClientProvider: (String?) -> IMKTextInput?
  private let pollIntervalNanoseconds: UInt64
  private let maxActivationPolls: Int
  private var pendingWritebackTask: Task<Void, Never>?
  private var writebackGeneration: UInt64 = 0

  init(
    paste: ((String, pid_t?, @escaping () -> Bool) -> Bool)? = nil,
    copyOnly: ((String) -> Bool)? = nil,
    isSecureInputEnabled: @escaping () -> Bool = { IsSecureEventInputEnabled() },
    focusedFieldReader: @escaping (NSRunningApplication) -> OwlTemplateHostDelivery.Field? = OwlTemplateHostDelivery.focusedField,
    activeClientProvider: ((String?) -> IMKTextInput?)? = nil,
    pollIntervalNanoseconds: UInt64 = 15_000_000,
    maxActivationPolls: Int = 10
  ) {
    self.pasteAction = paste ?? { text, targetPID, canPost in
      guard let targetPID else { return false }
      return OwlPasteInserter.paste(text, canPost: canPost, targetPID: targetPID)
    }
    self.copyOnlyAction = copyOnly ?? { OwlPasteInserter.copyOnly($0) }
    self.isSecureInputEnabled = isSecureInputEnabled
    self.focusedFieldReader = focusedFieldReader
    self.activeClientProvider = activeClientProvider ?? { bundleID in
      guard let bundleID, !bundleID.isEmpty,
            let live = NSApp.owlAppDelegate.runtime.activatedInputController?.client,
            live.bundleIdentifier() == bundleID else { return nil }
      return live
    }
    self.pollIntervalNanoseconds = pollIntervalNanoseconds
    self.maxActivationPolls = maxActivationPolls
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
    let generation = beginWriteback()

    // 1. Dismiss window first to return focus to host application cleanly without NSAlert.runModal()
    onDismissWindow?()

    // 2. Dispatch according to invocation mode
    return performWriteback(
      text: text, context: context, hostApp: resolvedHostApp(for: context, fallback: nil), generation: generation
    )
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
    writebackAfterDismiss(
      text: text, context: context, hostApp: resolvedHostApp(for: context, fallback: targetApp),
      onDismissWindow: onDismissWindow
    )
  }

  @discardableResult
  func writebackAfterDismiss(
    text: String,
    context: OwlAIInvocationContext,
    hostApp: HostTarget?,
    onDismissWindow: (() -> Void)? = nil
  ) -> Task<Void, Never>? {
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }

    let generation = beginWriteback()
    onDismissWindow?()
    guard generation == writebackGeneration else { return nil }

    guard let hostApp else {
      _ = performWriteback(text: text, context: context, hostApp: nil, generation: generation)
      return nil
    }
    guard !hostApp.isTerminated() else {
      _ = copyOutcome(text, generation: generation)
      return nil
    }
    if hostApp.isActive() {
      _ = performWriteback(text: text, context: context, hostApp: hostApp, generation: generation)
      return nil
    }

    let restoration = OwlFocusRestoration(pending: generation == writebackGeneration, maxPolls: maxActivationPolls)
    guard restoration.action == .restore else { return nil }
    hostApp.activate()
    guard generation == writebackGeneration else { return nil }
    let task = Task { @MainActor [weak self, pollIntervalNanoseconds] in
      let action = await restoration.waitForActivation(interval: pollIntervalNanoseconds,
        isPending: { self?.writebackGeneration == generation },
        isTerminated: hostApp.isTerminated, isRestored: hostApp.isActive)
      guard !Task.isCancelled, let self, generation == self.writebackGeneration else { return }
      guard action == .dispatch, hostApp.canReceiveWriteback else {
        _ = self.copyOutcome(text, generation: generation)
        return
      }
      _ = self.performWriteback(text: text, context: context, hostApp: hostApp, generation: generation)
    }
    pendingWritebackTask = task
    return task
  }

  private func beginWriteback() -> UInt64 {
    pendingWritebackTask?.cancel()
    pendingWritebackTask = nil
    writebackGeneration &+= 1
    return writebackGeneration
  }

  private func resolvedHostApp(
    for context: OwlAIInvocationContext,
    fallback targetApp: NSRunningApplication?
  ) -> HostTarget? {
    let app: NSRunningApplication?
    switch context {
    case let .typing(_, _, frontApp, _, _):
      app = frontApp ?? targetApp
    case let .selection(snapshot):
      guard snapshot.replacementTarget != nil else { return nil }
      if let targetPID = snapshot.targetPID, targetPID != targetApp?.processIdentifier {
        app = NSRunningApplication(processIdentifier: targetPID)
      } else {
        app = targetApp
      }
    case .standalone:
      return nil
    }
    return Self.hostTarget(app, focusedFieldReader: focusedFieldReader)
  }

  static func hostTarget(
    _ app: NSRunningApplication?,
    focusedFieldReader: @escaping (NSRunningApplication) -> OwlTemplateHostDelivery.Field? = OwlTemplateHostDelivery.focusedField
  ) -> HostTarget? {
    guard let app else { return nil }
    return HostTarget(
      processIdentifier: app.processIdentifier,
      isActive: { app.isActive },
      isTerminated: { app.isTerminated },
      activate: { app.activate() },
      focusedField: { [focusedFieldReader] in focusedFieldReader(app) }
    )
  }

  private func performWriteback(
    text: String, context: OwlAIInvocationContext, hostApp: HostTarget?, generation: UInt64
  ) -> Outcome {
    guard generation == writebackGeneration else { return .failed("写回已取消。") }
    switch context {
    case let .typing(client, _, frontApp, bundleID, capturedField):
      return executeTypingWriteback(
        text: text, client: client, frontApp: frontApp, bundleID: bundleID,
        capturedField: capturedField, hostApp: hostApp, generation: generation
      )

    case let .selection(snapshot):
      return executeSelectionWriteback(text: text, snapshot: snapshot, hostApp: hostApp, generation: generation)

    case .standalone:
      return copyOutcome(text, generation: generation)
    }
  }

  private enum WriteValidation {
    case denied
    case allowed(verifiedSameField: Bool)
  }

  private func validateWrite(
    to hostApp: HostTarget?,
    capturedField: OwlTemplateHostDelivery.Field?,
    generation: UInt64
  ) -> WriteValidation {
    guard !isSecureInputEnabled(), capturedField?.isSecure != true, generation == writebackGeneration else { return .denied }
    guard let hostApp else { return .allowed(verifiedSameField: false) }
    guard hostApp.canReceiveWriteback else { return .denied }

    let currentField = hostApp.focusedField()
    guard currentField?.isSecure != true else { return .denied }
    let verifiedSameField: Bool
    if let capturedField, let currentField {
      guard CFEqual(capturedField.element, currentField.element) else { return .denied }
      verifiedSameField = true
    } else {
      verifiedSameField = false
    }
    guard hostApp.canReceiveWriteback, !isSecureInputEnabled(), generation == writebackGeneration else { return .denied }
    return .allowed(verifiedSameField: verifiedSameField)
  }

  private func canWrite(to hostApp: HostTarget?, capturedField: OwlTemplateHostDelivery.Field?, generation: UInt64) -> Bool {
    if case .allowed = validateWrite(to: hostApp, capturedField: capturedField, generation: generation) { return true }
    return false
  }

  private func copy(_ text: String, generation: UInt64) -> Bool {
    generation == writebackGeneration && copyOnlyAction(text)
  }

  private func copyOutcome(_ text: String, generation: UInt64) -> Outcome {
    copy(text, generation: generation) ? .copiedToClipboard : .failed("复制失败。")
  }

  private func executeTypingWriteback(
    text: String,
    client: IMKTextInput?,
    frontApp: NSRunningApplication?,
    bundleID: String?,
    capturedField: OwlTemplateHostDelivery.Field?,
    hostApp: HostTarget?,
    generation: UInt64
  ) -> Outcome {
    let resolvedBundleID = bundleID ?? frontApp?.bundleIdentifier ?? client?.bundleIdentifier()
    let validation = validateWrite(to: hostApp, capturedField: capturedField, generation: generation)
    guard case let .allowed(verifiedSameField) = validation else { return copyOutcome(text, generation: generation) }
    let canPost = { self.canWrite(to: hostApp, capturedField: capturedField, generation: generation) }

    // Only swap to a rebound live IMK client when AX proved the same field is still focused.
    let deliveryClient = (verifiedSameField ? activeClientProvider(resolvedBundleID) : nil) ?? client
    let targetPID = hostApp?.processIdentifier
    switch OwlTemplateHostDelivery.insertCaretOrFallback(
      text,
      client: deliveryClient,
      frontmostApp: frontApp,
      bundleID: resolvedBundleID,
      targetPID: targetPID,
      privacy: OwlClientPrivacyState(isSecureInputEnabled: isSecureInputEnabled()),
      canWrite: { strategy in
        guard strategy == .imkInsert, deliveryClient !== client else { return canPost() }
        // Rebinding is valid only while AX still identifies the captured field.
        guard case .allowed(verifiedSameField: true) = self.validateWrite(
          to: hostApp, capturedField: capturedField, generation: generation
        ) else { return false }
        return true
      },
      paste: { self.pasteAction($0, targetPID, canPost) },
      copyOnly: { self.copy($0, generation: generation) }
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
    snapshot: OwlSelectionMenuSnapshot,
    hostApp: HostTarget?,
    generation: UInt64
  ) -> Outcome {
    guard let target = snapshot.replacementTarget else { return copyOutcome(text, generation: generation) }
    let targetPID = snapshot.targetPID ?? hostApp?.processIdentifier
    var rejectedTarget = false
    let verifyTarget = {
      guard !rejectedTarget else { return false }
      let allowed = targetPID == hostApp?.processIdentifier &&
        self.canWrite(to: hostApp, capturedField: snapshot.capturedField, generation: generation)
      rejectedTarget = !allowed
      return allowed
    }
    guard verifyTarget() else { return copyOutcome(text, generation: generation) }
    let verifiedTarget = OwlSelectionReplacementTarget { value in
      guard verifyTarget() else { return .failed("选区已变更。") }
      return target.replace(value)
    }

    let outcome = OwlSelectionReplacementFlow.write(
      text,
      target: verifiedTarget,
      bundleID: snapshot.bundleID,
      targetPID: targetPID, capturedField: snapshot.capturedField, host: { hostApp },
      isSecureInputEnabled: isSecureInputEnabled,
      paste: { !rejectedTarget && self.pasteAction($0, targetPID, verifyTarget) },
      copyOnly: { !rejectedTarget && self.copy($0, generation: generation) }
    )
    // A live rejection is specific to this write and must stay out of the strategy cache.
    if rejectedTarget { return copyOutcome(text, generation: generation) }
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

enum OwlSelectionReplacementFlow {
  /// AX 写回或向已验证的原进程粘贴。目标失效后，本次回填只能复制。
  @MainActor
  static func write(
    _ replacement: String,
    target: OwlSelectionReplacementTarget?,
    bundleID: String? = nil,
    targetPID: pid_t? = nil,
    capturedField: OwlTemplateHostDelivery.Field? = nil,
    host: @escaping @MainActor () -> OwlAIWritebackCoordinator.HostTarget? = {
      OwlAIWritebackCoordinator.hostTarget(NSWorkspace.shared.frontmostApplication)
    },
    isSecureInputEnabled: @escaping () -> Bool = { OwlClientPrivacyState.current().isSecureInputEnabled },
    targetedPaste: (String, pid_t, () -> Bool) -> Bool = { OwlPasteInserter.paste($0, canPost: $2, targetPID: $1) },
    paste: ((String) -> Bool)? = nil,
    copyOnly: (String) -> Bool = { OwlPasteInserter.copyOnly($0) }
  ) -> OwlInsertOutcome {
    let failure: String = OwlAppCore.required(.ai, "replacementAdmission", ["text": replacement, "hasTarget": target != nil])
    guard failure.isEmpty, let target else { return .failed(failure) }
    var rejected = false
    func verifyTarget() -> Bool {
      guard !rejected, let targetPID, targetPID > 0, let capturedField, !capturedField.isSecure,
            let app = host(), app.processIdentifier == targetPID, app.canReceiveWriteback,
            let field = app.focusedField(), !field.isSecure, CFEqual(field.element, capturedField.element),
            app.canReceiveWriteback, !isSecureInputEnabled() else {
        rejected = true
        return false
      }
      return true
    }
    return OwlTextInserter.shared.insert(
      replacement,
      bundleID: bundleID,
      axSet: {
        guard !rejected, (targetPID == nil && capturedField == nil) || verifyTarget(),
              case .success = target.replace(replacement) else { return false }
        return true
      },
      paste: { text in
        guard verifyTarget(), let targetPID else { return false }
        return paste?(text) ?? targetedPaste(text, targetPID, verifyTarget)
      },
      copyOnly: copyOnly
    )
  }
}
