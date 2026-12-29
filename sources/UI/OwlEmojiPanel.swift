import AppKit

final class OwlEmojiPanel: OwlFloatingPanel {
  /// Where a picked glyph goes. Set by the input controller to insert at the cursor
  /// (`commit(string:)`); left nil when shown from settings → falls back to the pasteboard.
  /// Re-assigned on every show so the panel can be a reused singleton across triggers.
  var pickHandler: ((String) -> Void)?

  init() {
    super.init(
      contentRect: NSRect(x: 0, y: 0, width: 372, height: 318),
      styleMask: [.titled, .closable, .fullSizeContentView],
      transparentChrome: true,
      collectionBehavior: [.canJoinAllSpaces, .fullScreenAuxiliary]
    )

    titleVisibility = .hidden
    titlebarAppearsTransparent = true
    // Background dragging would intercept the first click on a glyph.
    isMovableByWindowBackground = false
    standardWindowButton(.miniaturizeButton)?.isHidden = true
    standardWindowButton(.zoomButton)?.isHidden = true
    standardWindowButton(.closeButton)?.isHidden = true

    contentView = OwlEmojiPanelView(
        onPick: { [weak self] char in self?.handlePick(char) },
        onClose: { [weak self] in self?.hidePanel() }
    )
  }

  /// Center on the screen under the mouse and order front WITHOUT activating Owltype or
  /// becoming key, so the host document keeps focus and its IME `client` stays alive.
  func showPanel() {
    if let placed = OwlFloatingPanelPositioner.centeredUnder(
      point: NSEvent.mouseLocation, size: frame.size,
      screens: NSScreen.screens.map { .init(frame: $0.frame, visibleFrame: $0.visibleFrame) }) {
      setFrameOrigin(placed.origin)
    }
    orderFrontRegardless()
  }

  func hidePanel() {
    orderOut(nil)
  }

  /// Route a pick to the controller's inserter when set, else copy to the pasteboard.
  private func handlePick(_ char: String) {
    if let pickHandler {
      pickHandler(char)
    } else {
      copyToPasteboard(char)
    }
  }

  /// Fallback insert mechanism (settings trigger): copy to the general pasteboard.
  private func copyToPasteboard(_ char: String) {
    let pasteboard = NSPasteboard.general
    pasteboard.clearContents()
    pasteboard.setString(char, forType: .string)
  }
}
