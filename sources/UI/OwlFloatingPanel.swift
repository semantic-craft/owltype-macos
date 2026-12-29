import AppKit
import Combine

class OwlFloatingPanel: NSPanel {
  final override var canBecomeKey: Bool { false }
  final override var canBecomeMain: Bool { false }

  init(
    contentRect: NSRect,
    styleMask: NSWindow.StyleMask = [.borderless],
    transparentChrome: Bool = true,
    collectionBehavior: NSWindow.CollectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
  ) {
    super.init(
      contentRect: contentRect,
      styleMask: styleMask.union([.nonactivatingPanel]),
      backing: .buffered,
      defer: false
    )
    isReleasedWhenClosed = false
    isFloatingPanel = true
    level = .floating
    hidesOnDeactivate = false
    self.collectionBehavior = collectionBehavior
    if transparentChrome {
      isOpaque = false
      backgroundColor = .clear
      hasShadow = true
    }
  }

  static func reachableFrame(_ frame: NSRect, screens: [NSRect]) -> NSRect {
    guard let screen = screens.first(where: { $0.intersects(frame) }) ?? screens.first else { return frame }
    var result = frame
    result.origin.x = min(max(frame.minX, screen.minX), max(screen.minX, screen.maxX - frame.width))
    result.origin.y = min(max(frame.minY, screen.minY), max(screen.minY, screen.maxY - frame.height))
    return result
  }

  static func belowCaretFrame(
    anchor: NSRect,
    size: NSSize,
    fallbackOrigin: (_ visibleFrame: NSRect) -> NSPoint
  ) -> NSRect {
    if anchor == .zero {
      let mouseLoc = NSEvent.mouseLocation
      let screen = NSScreen.screens.first { $0.frame.contains(mouseLoc) } ?? NSScreen.main
      let visible = screen?.visibleFrame ?? NSScreen.main?.visibleFrame ?? .zero
      return NSRect(origin: fallbackOrigin(visible), size: size)
    }
    return OwlFloatingPanelPositioner.belowCaret(
      anchor: anchor,
      size: size,
      screens: NSScreen.screens.map { .init(frame: $0.frame, visibleFrame: $0.visibleFrame) },
      useVisibleFrame: true
    )
  }

  /// Compare the committed backing sizes, including any adjustment made by the window server.
  func setPanelFrame(_ target: NSRect) {
    guard frame != target else { return }
    let old = Self.pixels(frame.size, scale: backingScaleFactor)
    setFrame(target, display: true)
    if hasShadow, old != Self.pixels(frame.size, scale: backingScaleFactor) {
      invalidateShadow()
    }
  }

  static func pixels(_ size: NSSize, scale: CGFloat) -> NSSize {
    NSSize(width: (size.width * scale).rounded(), height: (size.height * scale).rounded())
  }
}

/// Top-left coordinates for the explicit frames used throughout the panels.
class OwlPanelView: NSView {
  override var isFlipped: Bool { true }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  var measuredSize: NSSize = .zero
  override var fittingSize: NSSize { measuredSize }

  func measure(_ width: CGFloat, _ height: CGFloat) {
    measuredSize = NSSize(width: ceil(width), height: ceil(height))
    if superview == nil && window == nil { setFrameSize(measuredSize) }
  }

  func clearContent() {
    subviews.forEach { $0.removeFromSuperview() }
  }

  private var observation: AnyCancellable?
  private var refreshScheduled = false

  /// Published properties fire before assignment. Coalesce one model transaction into a single render.
  func observe(_ publisher: ObservableObjectPublisher, refresh: @escaping (OwlPanelView) -> Void) {
    observation = publisher.sink { [weak self] _ in
      guard let self, !self.refreshScheduled else { return }
      self.refreshScheduled = true
      DispatchQueue.main.async { [weak self] in
        guard let self else { return }
        self.refreshScheduled = false
        refresh(self)
      }
    }
  }

  var palette: OwlNativePalette {
    OwlCandidatePanelSettings.live.currentSkin().theme.palette(for: effectiveAppearance)
  }

  func refreshColors() {}

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    if !subviews.isEmpty { refreshColors() }
  }
}

extension NSView {
  func decorate(_ color: NSColor, radius: CGFloat = 0, border: NSColor? = nil) {
    wantsLayer = true
    layer?.backgroundColor = color.cgColor
    layer?.cornerRadius = radius
    layer?.cornerCurve = .continuous
    layer?.borderColor = border?.cgColor
    layer?.borderWidth = border == nil ? 0 : 1
    layer?.masksToBounds = radius > 0
  }

  func place(_ child: NSView, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) {
    child.frame = NSRect(x: x, y: y, width: max(0, width), height: max(0, height))
    if child.superview !== self { addSubview(child) }
  }

  @discardableResult
  func label(_ text: String, _ rect: NSRect, font: NSFont = .systemFont(ofSize: 12),
             color: NSColor = .labelColor, id: String? = nil, value: String? = nil) -> NSTextField {
    let field = OwlPanelLabel(labelWithString: text)
    field.font = font
    field.textColor = color
    field.lineBreakMode = .byTruncatingTail
    field.frame = rect
    field.setAccessibilityElement(true)
    field.setAccessibilityRole(.staticText)
    field.semanticValue = value
    if let id { field.setAccessibilityIdentifier(id) }
    addSubview(field)
    return field
  }

  @discardableResult
  func button(_ title: String, _ rect: NSRect, id: String? = nil, value: String? = nil,
              help: String? = nil, action: @escaping () -> Void) -> OwlPanelButton {
    let control = OwlPanelButton(title, id: id, value: value, help: help, action: action)
    control.frame = rect
    addSubview(control)
    return control
  }

  @discardableResult
  func scroll(_ document: NSView, _ rect: NSRect) -> NSScrollView {
    let scroll = NSScrollView(frame: rect)
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.scrollerStyle = .overlay
    scroll.autohidesScrollers = true
    scroll.documentView = document
    addSubview(scroll)
    return scroll
  }

  @discardableResult
  func textPreview(_ text: String, _ rect: NSRect, id: String? = nil,
                   font: NSFont = .monospacedSystemFont(ofSize: 12, weight: .regular)) -> NSTextView {
    let field = NSTextView(frame: NSRect(origin: .zero, size: rect.size))
    field.isEditable = false
    field.isSelectable = true
    field.isVerticallyResizable = true
    field.autoresizingMask = [.width]
    field.textContainer?.widthTracksTextView = true
    field.drawsBackground = false
    field.font = font
    field.string = text
    if let id { field.setAccessibilityIdentifier(id) }
    scroll(field, rect)
    return field
  }
}

final class OwlPanelLabel: NSTextField {
  var semanticValue: String?
  override func accessibilityValue() -> String? { semanticValue ?? super.accessibilityValue() }
}

final class OwlPanelButton: NSButton {
  private let handler: () -> Void
  var drawContent: ((NSRect) -> Void)?
  var contextMenu: (() -> NSMenu?)?

  override func menu(for event: NSEvent) -> NSMenu? {
    contextMenu?() ?? super.menu(for: event)
  }

  override func accessibilityFrame() -> NSRect {
    // Custom-drawn cells touch edge to edge. Exclude the system button bezel's outsets.
    guard drawContent != nil, let window else { return super.accessibilityFrame() }
    return window.convertToScreen(convert(bounds, to: nil))
  }

  override func draw(_ dirtyRect: NSRect) {
    if let drawContent {
      drawContent(bounds)
    } else {
      super.draw(dirtyRect)
    }
  }

  var semanticValue: String? {
    didSet { setAccessibilitySelected(semanticValue == "selected" || semanticValue == "highlighted") }
  }

  init(_ title: String, id: String? = nil, value: String? = nil, help: String? = nil, action: @escaping () -> Void) {
    handler = action
    super.init(frame: .zero)
    isBordered = false
    font = .systemFont(ofSize: 12, weight: .medium)
    self.title = title
    target = self
    self.action = #selector(invoke)
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
    semanticValue = value
    setAccessibilitySelected(value == "selected" || value == "highlighted")
    if let id { setAccessibilityIdentifier(id) }
    if let help {
      toolTip = help
      setAccessibilityLabel(help)
    }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  @objc private func invoke() { handler() }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func accessibilityValue() -> Any? { semanticValue ?? super.accessibilityValue() }

  override func accessibilityPerformPress() -> Bool {
    guard isEnabled else { return false }
    handler()
    return true
  }

  func style(_ palette: OwlNativePalette, primary: Bool = false) {
    contentTintColor = primary ? palette.onAccent : palette.ink
    decorate(primary ? palette.accent : palette.card2, radius: 6)
  }

  func symbol(_ name: String) {
    image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
    imagePosition = title.isEmpty ? .imageOnly : .imageLeading
    imageHugsTitle = true
  }
}

final class OwlPanelMenuItem: NSMenuItem {
  private let handler: () -> Void

  init(_ title: String, action: @escaping () -> Void) {
    handler = action
    super.init(title: title, action: #selector(invoke), keyEquivalent: "")
    target = self
  }

  @available(*, unavailable)
  required init(coder: NSCoder) { fatalError() }

  @objc private func invoke() { handler() }
}
