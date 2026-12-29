import AppKit

/// A native button owns the entire row. The switch is a visual indicator only:
/// one hit target, one keyboard stop, one semantic AX value.
final class OwlFormButton: NSButton {
  var invoke: () -> Void = {}
  private var selected = false
  var value: String? {
    didSet {
      setAccessibilitySelected(isAccessibilitySelected())
      NSAccessibility.post(element: self, notification: .valueChanged)
    }
  }

  init(_ text: String, _ id: String?, action: @escaping () -> Void) {
    super.init(frame: .zero)
    title = text
    bezelStyle = .rounded
    target = self
    self.action = #selector(press)
    invoke = action
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
    setAccessibilityLabel(text)
    if let id { setAccessibilityIdentifier(id) }
    setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    cell?.lineBreakMode = .byTruncatingTail
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  @objc private func press() { invoke() }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func accessibilityValue() -> Any? { value ?? super.accessibilityValue() }
  override func isAccessibilitySelected() -> Bool { value == "on" || selected }
  override func accessibilityPerformPress() -> Bool {
    guard isEnabled else { return false }
    invoke()
    return true
  }

  override func hitTest(_ point: NSPoint) -> NSView? {
    super.hitTest(point) == nil ? nil : self
  }

  override func accessibilityFrame() -> NSRect {
    guard let window else { return super.accessibilityFrame() }
    return window.convertToScreen(convert(bounds, to: nil))
  }

  func select(_ selected: Bool) {
    self.selected = selected
    value = selected ? "selected" : "unselected"
    wantsLayer = true
    layer?.cornerRadius = 7
    layer?.borderWidth = selected ? 1.5 : 0
    layer?.borderColor = NSColor.controlAccentColor.cgColor
    layer?.backgroundColor = selected ? NSColor.controlAccentColor.withAlphaComponent(0.15).cgColor : nil
    font = .systemFont(ofSize: 13, weight: selected ? .semibold : .regular)
  }

  func showToggle(_ enabled: Bool) {
    value = enabled ? "on" : "off"
    (subviews.first { $0 is NSSwitch } as? NSSwitch)?.state = enabled ? .on : .off
  }
}

final class OwlFormPopup: NSPopUpButton {
  var changed: (Int) -> Void = { _ in }
  var semanticValue: String?
  override func accessibilityValue() -> Any? { semanticValue ?? titleOfSelectedItem }
  @objc func choose() { changed(indexOfSelectedItem) }
}

private final class OwlFieldObserver: NSObject, NSTextFieldDelegate {
  let edit: (String) -> Void
  init(_ edit: @escaping (String) -> Void) { self.edit = edit }

  func controlTextDidChange(_ notification: Notification) {
    if let field = notification.object as? NSTextField { edit(field.stringValue) }
  }
}

private final class OwlTextField: NSTextField { var observer: NSObject? }
private final class OwlSecretField: NSSecureTextField { var observer: NSObject? }

@MainActor
enum OwlForm {
  static func column(_ views: [NSView], spacing: CGFloat = 10, inset: CGFloat = 0) -> NSStackView {
    let stack = NSStackView()
    stack.orientation = .vertical
    stack.alignment = .leading
    stack.spacing = spacing
    stack.edgeInsets = NSEdgeInsets(top: inset, left: inset, bottom: inset, right: inset)
    stack.detachesHiddenViews = false
    for view in views {
      stack.addArrangedSubview(view)
      view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -2 * inset).isActive = true
    }
    return stack
  }

  static func row(_ views: [NSView], equal: Bool = false) -> NSStackView {
    let stack = NSStackView(views: views)
    stack.orientation = .horizontal
    stack.alignment = .centerY
    stack.spacing = 8
    if equal {
      stack.distribution = .fillEqually
      stack.setHuggingPriority(.defaultLow, for: .horizontal)
    }
    return stack
  }

  static func card(_ title: String, _ views: [NSView]) -> NSStackView {
    let header = label(title)
    header.font = .systemFont(ofSize: 15, weight: .semibold)
    let stack = column(title.isEmpty ? views : [header] + views, inset: 14)
    stack.wantsLayer = true
    stack.layer?.cornerRadius = 12
    stack.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
    return stack
  }

  static func label(_ text: String, _ id: String? = nil, value: String? = nil) -> OwlPanelLabel {
    let field = OwlPanelLabel(wrappingLabelWithString: text)
    field.font = .systemFont(ofSize: 13)
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    field.setContentCompressionResistancePriority(.required, for: .vertical)
    if let id { field.setAccessibilityIdentifier(id) }
    field.setAccessibilityElement(true)
    field.setAccessibilityRole(.staticText)
    field.semanticValue = value
    return field
  }

  static func note(_ text: String, _ id: String? = nil, value: String? = nil) -> OwlPanelLabel {
    let field = label(text, id, value: value)
    field.font = .systemFont(ofSize: 12)
    field.textColor = .secondaryLabelColor
    return field
  }

  static func button(_ title: String, _ id: String? = nil, enabled: Bool = true,
                     action: @escaping () -> Void) -> OwlFormButton {
    let button = OwlFormButton(title, id, action: action)
    button.isEnabled = enabled
    return button
  }

  static func toggle(_ title: String, _ isOn: Bool, _ id: String? = nil, enabled: Bool = true,
                     action: @escaping (Bool) -> Void) -> OwlFormButton {
    let button = self.button(title, id, enabled: enabled) {}
    button.alignment = .left
    button.isBordered = false
    button.font = .systemFont(ofSize: 13)
    let indicator = NSSwitch()
    indicator.controlSize = .small
    indicator.isEnabled = enabled
    indicator.setAccessibilityElement(false)
    indicator.refusesFirstResponder = true
    button.addSubview(indicator)
    indicator.translatesAutoresizingMaskIntoConstraints = false
    NSLayoutConstraint.activate([
      button.heightAnchor.constraint(equalToConstant: 29),
      indicator.trailingAnchor.constraint(equalTo: button.trailingAnchor, constant: -3),
      indicator.centerYAnchor.constraint(equalTo: button.centerYAnchor)
    ])
    button.showToggle(isOn)
    button.invoke = { [weak button] in
      let next = button?.value != "on"
      button?.showToggle(next)
      action(next)
    }
    return button
  }

  static func choice(_ title: String, _ selected: Bool, _ id: String?, action: @escaping () -> Void) -> OwlFormButton {
    let button = self.button(title, id) {}
    button.select(selected)
    button.invoke = { [weak button] in
      button?.select(true)
      action()
    }
    return button
  }

  static func segments<Value: Equatable>(_ selected: Value, options: [(String, Value)], id: String?,
                                         optionID: (Value) -> String?, action: @escaping (Value) -> Void) -> NSStackView {
    let group = row([], equal: true)
    group.spacing = 3
    if let id {
      group.setAccessibilityElement(true)
      group.setAccessibilityRole(.group)
      group.setAccessibilityIdentifier(id)
    }
    for (index, option) in options.enumerated() {
      let button = choice(option.0, selected == option.1, optionID(option.1)) { [weak group] in
        for (offset, view) in (group?.arrangedSubviews ?? []).enumerated() {
          (view as? OwlFormButton)?.select(offset == index)
        }
        action(option.1)
      }
      group.addArrangedSubview(button)
    }
    return group
  }

  static func popup<Value: Equatable>(_ title: String, _ value: Value, _ items: [(String, Value)],
                                      _ id: String? = nil, action: @escaping (Value) -> Void) -> OwlFormPopup {
    let popup = OwlFormPopup(frame: .zero, pullsDown: false)
    popup.setAccessibilityElement(true)
    popup.setAccessibilityRole(.popUpButton)
    popup.setAccessibilityLabel(title)
    if let id { popup.setAccessibilityIdentifier(id) }
    for item in items { popup.menu?.addItem(withTitle: item.0, action: nil, keyEquivalent: "") }
    popup.selectItem(at: items.firstIndex { $0.1 == value } ?? -1)
    popup.changed = { if items.indices.contains($0) { action(items[$0].1) } }
    popup.target = popup
    popup.action = #selector(OwlFormPopup.choose)
    popup.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    return popup
  }

  static func field(_ title: String, _ text: String, _ id: String? = nil, secure: Bool = false,
                    edit: @escaping (String) -> Void) -> NSTextField {
    let field: NSTextField = secure ? OwlSecretField() : OwlTextField()
    let observer = OwlFieldObserver(edit)
    (field as? OwlSecretField)?.observer = observer
    (field as? OwlTextField)?.observer = observer
    field.delegate = observer
    field.stringValue = text
    field.setAccessibilityElement(true)
    if !secure { field.setAccessibilityRole(.textField) }
    field.placeholderString = title
    field.setAccessibilityLabel(title)
    if let id { field.setAccessibilityIdentifier(id) }
    field.usesSingleLineMode = true
    field.lineBreakMode = .byTruncatingTail
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    return field
  }

  static func sheet(_ content: NSView, in parent: NSWindow?, size: NSSize = NSSize(width: 500, height: 460)) {
    guard let parent else { return }
    let sheet = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
    sheet.contentView = content
    sheet.isReleasedWhenClosed = false
    parent.beginSheet(sheet)
  }
}

private final class OwlFlippedView: NSView {
  override var isFlipped: Bool { true }
}

class OwlSettingsPageView: NSScrollView {
  private let canvas = OwlFlippedView()
  private var content: NSStackView?
  override var fittingSize: NSSize { NSSize(width: 560, height: 500) }

  init() {
    super.init(frame: NSRect(x: 0, y: 0, width: 640, height: 580))
    hasVerticalScroller = true
    autohidesScrollers = true
    drawsBackground = false
    canvas.translatesAutoresizingMaskIntoConstraints = false
    documentView = canvas
    NSLayoutConstraint.activate([
      canvas.topAnchor.constraint(equalTo: contentView.topAnchor),
      canvas.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
      canvas.widthAnchor.constraint(equalTo: contentView.widthAnchor)
    ])
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  func displayCards(_ cards: [NSView], inset: CGFloat = 16) {
    content?.removeFromSuperview()
    let stack = OwlForm.column(cards, spacing: 14, inset: inset)
    content = stack
    canvas.addSubview(stack)
    stack.translatesAutoresizingMaskIntoConstraints = false
    NSLayoutConstraint.activate([
      stack.topAnchor.constraint(equalTo: canvas.topAnchor),
      stack.bottomAnchor.constraint(equalTo: canvas.bottomAnchor),
      stack.leadingAnchor.constraint(equalTo: canvas.leadingAnchor),
      stack.trailingAnchor.constraint(equalTo: canvas.trailingAnchor)
    ])
  }

  func dismissSheet() {
    if let window { window.sheetParent?.endSheet(window) }
  }
}
