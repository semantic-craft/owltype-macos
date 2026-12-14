//
//  OwlVoiceCapsulePanel.swift
//  Owltype — Voice Input Subsystem
//

import AppKit
import SwiftUI

enum OwlVoiceCapsuleState: Equatable, Sendable {
  case idle
  case recording(level: Float, duration: TimeInterval, isHandsFreeLocked: Bool)
  case recognizing
  case polishing(rawTranscript: String)
  case completed(finalText: String)
  case failed(String)

  var accessibilityStateValue: String {
    switch self {
    case .idle: return "idle"
    case let .recording(_, _, isLocked): return isLocked ? "recording_locked" : "recording"
    case .recognizing: return "recognizing"
    case .polishing: return "polishing"
    case .completed: return "completed"
    case .failed: return "failed"
    }
  }
}

private struct OwlVoiceCapsuleAccessibleContainer: View {
  var viewModel: OwlVoiceCapsuleViewModel

  var body: some View {
    OwlVoiceCapsuleView(viewModel: viewModel)
      .accessibilityElement(children: .combine)
      .accessibilityIdentifier(OwlAccessibilityID.VoiceCapsule.panel)
      .accessibilityValue(viewModel.state.accessibilityStateValue)
  }
}

@MainActor
class OwlVoiceCapsulePanel: OwlFloatingPanel {
  static let shared = OwlVoiceCapsulePanel()

  let viewModel = OwlVoiceCapsuleViewModel()
  private var hostingView: NSHostingView<OwlVoiceCapsuleAccessibleContainer>?

  init() {
    super.init(contentRect: NSRect(x: 0, y: 0, width: 280, height: 44))

    ignoresMouseEvents = true
    let view = OwlVoiceCapsuleAccessibleContainer(viewModel: viewModel)
    let hosting = NSHostingView(rootView: view)
    self.hostingView = hosting
    self.contentView = hosting
  }

  private var lastAnchor: NSRect = .zero

  func present(state: OwlVoiceCapsuleState, anchor: NSRect) {
    if anchor != .zero {
      lastAnchor = anchor
    }
    viewModel.state = state
    updateFrame(anchor: anchor)
    if !isVisible {
      orderFrontRegardless()
    }
  }

  func updateState(_ state: OwlVoiceCapsuleState, anchor: NSRect? = nil) {
    let effective = (anchor != nil && anchor != .zero) ? anchor! : lastAnchor
    present(state: state, anchor: effective)
  }

  func dismiss() {
    orderOut(nil)
    viewModel.state = .idle
    lastAnchor = .zero
  }

  func updateFrame(anchor: NSRect, animated: Bool = true) {
    hostingView?.layoutSubtreeIfNeeded()
    let size = hostingView?.fittingSize ?? NSSize(width: 280, height: 44)
    let effectiveAnchor = (anchor != .zero) ? anchor : lastAnchor
    let targetFrame = Self.belowCaretFrame(anchor: effectiveAnchor, size: size) { visible in
      NSPoint(x: visible.midX - size.width / 2, y: visible.minY + 64)
    }

    if animated && isVisible && !OwlDefaults.isRunningUnitTests {
      NSAnimationContext.runAnimationGroup { context in
        context.duration = 0.15
        context.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        animator().setFrame(targetFrame, display: true)
      }
    } else {
      setFrame(targetFrame, display: true)
    }
    invalidateShadow()
  }
}
