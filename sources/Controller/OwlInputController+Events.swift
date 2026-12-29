//
//  OwlInputController+Events.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M6 / Issue #394)
//
//  Handles unified AI writing panel summoning across EventTap, IMK hotkey fallback,
//  and the status menu ("AI 写作助手").
//

import AppKit
import Foundation
import InputMethodKit

extension OwlInputController {

  /// Resolves the AI writing invocation context for the current input session, clearing active
  /// composition when summoning from a composing state.
  ///
  /// Precedence:
  /// 1. Secure input or password-like field -> `.standalone` (never capture or write back).
  /// 2. Active composition (preedit or commit preview) -> clear composition, return `.typing`.
  /// 3. Non-empty host selection -> `.selection`.
  /// 4. Idle cursor in an active text field (`client != nil`) -> `.typing` with empty preedit.
  /// 5. Otherwise -> `.standalone`.
  @MainActor
  func resolveAIWritingContext(
    selectionReader: () -> OwlSelectionMenuSnapshot? = {
      NSApp.owlAppDelegate.selectionMenuCoordinator?.readCurrentSelection()
    },
    frontmostAppProvider: () -> NSRunningApplication? = {
      NSWorkspace.shared.frontmostApplication
    },
    focusedFieldReader: (NSRunningApplication) -> OwlTemplateHostDelivery.Field? = OwlTemplateHostDelivery.focusedField
  ) -> OwlAIInvocationContext {
    let generation = templateHostGeneration
    let eventGeneration = hostEventGeneration
    let invocationClient = client
    func canCapture() -> Bool {
      let privacy = privacyStateProvider()
      return templateHostGeneration == generation && hostEventGeneration == eventGeneration &&
        client === invocationClient && !privacy.isSecureInputEnabled && !privacy.isPasswordLike
    }
    guard canCapture() else { return .standalone }

    let isComposing = !preedit.isEmpty || (engineSession?.composition()?.commitTextPreview?.isEmpty == false)
    if isComposing {
      let frontmost = frontmostAppProvider()
      let capturedField = frontmost.flatMap(focusedFieldReader)
      guard capturedField?.isSecure != true, canCapture() else { return .standalone }
      let rawBundleID = invocationClient?.bundleIdentifier() ?? currentApp
      guard canCapture() else { return .standalone }
      let originalPreedit = preedit
      clearHostComposition()
      engineSession?.clearComposition()
      hidePalettes()
      preedit = ""
      let clientBundleID = rawBundleID.isEmpty ? nil : rawBundleID
      return .typing(
        client: invocationClient,
        preedit: originalPreedit,
        frontmostApp: frontmost,
        bundleID: clientBundleID,
        capturedField: capturedField
      )
    }

    if let snapshot = selectionReader(),
       !snapshot.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      guard snapshot.capturedField?.isSecure != true, canCapture() else { return .standalone }
      return .selection(snapshot: snapshot)
    }

    if let invocationClient, templateHostGeneration == generation, client === invocationClient {
      let frontmost = frontmostAppProvider()
      let capturedField = frontmost.flatMap(focusedFieldReader)
      let rawBundleID = invocationClient.bundleIdentifier() ?? currentApp
      guard capturedField?.isSecure != true, canCapture() else { return .standalone }
      let clientBundleID = rawBundleID.isEmpty ? nil : rawBundleID
      return .typing(
        client: invocationClient,
        preedit: "",
        frontmostApp: frontmost,
        bundleID: clientBundleID,
        capturedField: capturedField
      )
    }

    return .standalone
  }

  /// Unified entry point for EventTap, IMK hotkey fallback, and the status menu.
  func summonAIWritingPanel() {
    let generation = templateHostGeneration
    let eventGeneration = hostEventGeneration
    if isHandlingKeyEvent {
      DispatchQueue.main.async { [weak self] in
        guard let self, self.templateHostGeneration == generation,
              self.hostEventGeneration == eventGeneration else { return }
        self.summonAIWritingPanel()
      }
      return
    }
    MainActor.assumeIsolated {
      let context = resolveAIWritingContext()
      guard templateHostGeneration == generation, hostEventGeneration == eventGeneration else { return }
      NSApp.owlAppDelegate.presentWritingPanel(context)
    }
  }

  /// Status menu item handler: "AI 写作助手".
  @objc func showOwltypeAIWritingAssistant() {
    OwlLatencyTrace.event("button.open.aiWritingAssistant")
    summonAIWritingPanel()
  }
}
