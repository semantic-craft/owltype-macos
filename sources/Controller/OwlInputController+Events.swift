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
    }
  ) -> OwlAIInvocationContext {
    let privacy = privacyStateProvider()
    if privacy.isSecureInputEnabled || privacy.isPasswordLike {
      return .standalone
    }

    let isComposing = !preedit.isEmpty || (engineSession?.composition()?.commitTextPreview?.isEmpty == false)
    if isComposing {
      let originalPreedit = preedit
      clearHostComposition()
      engineSession?.clearComposition()
      hidePalettes()
      preedit = ""
      let rawBundleID = client?.bundleIdentifier() ?? currentApp
      let clientBundleID = rawBundleID.isEmpty ? nil : rawBundleID
      return .typing(
        client: client,
        preedit: originalPreedit,
        frontmostApp: frontmostAppProvider(),
        bundleID: clientBundleID
      )
    }

    if let snapshot = selectionReader(),
       !snapshot.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return .selection(snapshot: snapshot)
    }

    if let client {
      let rawBundleID = client.bundleIdentifier() ?? currentApp
      let clientBundleID = rawBundleID.isEmpty ? nil : rawBundleID
      return .typing(
        client: client,
        preedit: "",
        frontmostApp: frontmostAppProvider(),
        bundleID: clientBundleID
      )
    }

    return .standalone
  }

  /// Unified entry point for EventTap, IMK hotkey fallback, and the status menu.
  func summonAIWritingPanel() {
    _ = MainActor.assumeIsolated {
      let context = resolveAIWritingContext()
      OwlAIWindow.shared.show(context: context)
    }
  }

  /// Status menu item handler: "AI 写作助手".
  @objc func showOwltypeAIWritingAssistant() {
    OwlLatencyTrace.event("button.open.aiWritingAssistant")
    summonAIWritingPanel()
  }
}
