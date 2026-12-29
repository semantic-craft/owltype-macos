import AppKit

/// How a mode/schema toast renders its long vs. short label. Mirrors the Rime
/// `style/status_message_type` config (long / short / mix). Pure value type so the
/// selection logic is unit-testable without any window.
enum OwlStatusMessageType: String, Sendable {
  case long, short, mix

  /// The display string for a status change, given its long + short labels.
  /// Reproduces the legacy `OwlPanel.updateStatus(long:short:)` selection exactly:
  ///   .mix   → short if present, else long
  ///   .long  → long
  ///   .short → short if present, else the first character of long, else ""
  func message(long longMessage: String, short shortMessage: String) -> String {
    switch self {
    case .mix:
      return shortMessage.isEmpty ? longMessage : shortMessage
    case .long:
      return longMessage
    case .short:
      if !shortMessage.isEmpty {
        return shortMessage
      } else if let initial = longMessage.first {
        return String(initial)
      } else {
        return ""
      }
    }
  }
}

/// Status toast state, updated on the main thread by the delegate.
final class OwlStatusHUDState {
  var message: String = ""
  var theme: OwlCandidateTheme = .shenda
}

final class OwlStatusHUDView: OwlPanelView {
  private let state: OwlStatusHUDState

  init(state: OwlStatusHUDState) {
    self.state = state
    super.init(frame: .zero)
    refreshColors()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func refreshColors() {
    clearContent()
    let colors = state.theme.palette(for: effectiveAppearance)
    decorate(colors.card, radius: state.theme.cornerRadius, border: colors.accentDeep.withAlphaComponent(0.16))
    let field = label(state.message, .zero, font: .owlSerif(size: 17), color: colors.ink,
                      id: OwlAccessibilityID.StatusHUD.toast, value: state.message)
    field.setAccessibilityLabel("状态 \(state.message)")
    field.sizeToFit()
    field.setFrameOrigin(NSPoint(x: 18, y: 11))
    measure(field.frame.width + 36, field.frame.height + 22)
  }
}

final class OwlStatusHUD: OwlFloatingPanel {
  static let showDuration: Double = 1.2

  private let hudState = OwlStatusHUDState()
  private var dismissTimer: Timer?

  init() {
    super.init(
      contentRect: NSRect(x: 0, y: 0, width: 120, height: 44),
      collectionBehavior: [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
    )
    contentView = OwlStatusHUDView(state: hudState)
  }

  /// Show a mode/schema toast resolved from its long/short labels, anchored near the
  /// caret. `anchor` is the last caret rect from the candidate panel; `.zero` falls
  /// back to the active screen's top-trailing corner. Reproduces the legacy toast:
  /// pick the message per `messageType`, render, auto-dismiss after `showDuration`.
  func show(long longMessage: String, short shortMessage: String, messageType: OwlStatusMessageType, anchor: NSRect) {
    let message = messageType.message(long: longMessage, short: shortMessage)
    guard !message.isEmpty else { return }

    hudState.message = message
    // Honor the appearance snapshot (read live, same cadence as the candidate panel).
    let settings = OwlCandidatePanelSettings.live
    let appearanceSettings = settings.snapshot()
    hudState.theme = appearanceSettings.skin.theme
    appearance = settings.appKitAppearance(for: appearanceSettings)

    (contentView as? OwlStatusHUDView)?.refreshColors()
    let fittingSize = contentView?.fittingSize ?? NSSize(width: 120, height: 44)
    let newFrame = clampedFrame(anchor: anchor, size: fittingSize)
    setPanelFrame(newFrame)
    if !isVisible {
      orderFrontRegardless()
    }

    dismissTimer?.invalidate()
    dismissTimer = Timer.scheduledTimer(withTimeInterval: Self.showDuration, repeats: false) { [weak self] _ in
      self?.hidePanel()
    }
  }

  func hidePanel() {
    dismissTimer?.invalidate()
    dismissTimer = nil
    orderOut(nil)
  }

  /// When `anchor` is `.zero` (no composition has positioned a caret yet), fall back to the
  /// active screen's top-trailing corner so the toast still appears in a sensible place.
  private func clampedFrame(anchor: NSRect, size: NSSize) -> NSRect {
    Self.belowCaretFrame(anchor: anchor, size: size) { visible in
      NSPoint(x: visible.maxX - size.width - 24, y: visible.maxY - size.height - 24)
    }
  }
}
