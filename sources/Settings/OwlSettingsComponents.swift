import AppKit
import Observation

/// Observation fires on the writer's thread before the write. Read again on
/// the main queue and discard pending callbacks from a previous attachment.
@MainActor
final class OwlSettingsObservation {
  private var generation = 0
  private var update: (() -> Void)?

  func start(_ update: @escaping () -> Void) {
    cancel()
    self.update = update
    track()
  }

  func cancel() {
    generation += 1
    update = nil
  }

  private func track() {
    withObservationTracking {
      update?()
    } onChange: { [weak self, generation] in
      DispatchQueue.main.async { [weak self] in
        guard let self, generation == self.generation else { return }
        self.track()
      }
    }
  }
}

@MainActor
protocol OwlFormStyleProviding {
  var formStyle: OwlFormStyle? { get }
}

@MainActor
struct OwlFormStyle: Equatable {
  let theme: OwlCandidateTheme
  let palette: OwlNativePalette
  let reduceTransparency: Bool

  static func current(in window: NSWindow?) -> Self? {
    let parent = window?.sheetParent ?? window
    return (parent?.contentView as? OwlFormStyleProviding)?.formStyle
  }

  func apply(to view: NSView) {
    switch view {
    case let recorder as OwlHotKeyRecorder:
      if recorder.colors != palette { recorder.colors = palette }
      return
    case let card as OwlFormCard: card.apply(self)
    case let label as OwlFormLabel: label.apply(palette)
    case let button as OwlFormButton: button.apply(palette)
    default: break
    }
    for child in view.subviews { apply(to: child) }
  }
}

private final class OwlFormCard: NSStackView {
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    refreshBackground()
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    refreshBackground()
  }

  private func refreshBackground() {
    if let style = OwlFormStyle.current(in: window) {
      apply(style)
    } else {
      effectiveAppearance.performAsCurrentDrawingAppearance {
        layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
      }
    }
  }

  func apply(_ style: OwlFormStyle) {
    layer?.cornerRadius = style.theme.cornerRadius
    layer?.backgroundColor = style.palette.card.withAlphaComponent(style.reduceTransparency ? 1 : 0.92).cgColor
    layer?.borderWidth = 1
    layer?.borderColor = style.palette.ink.withAlphaComponent(0.07).cgColor
  }
}

final class OwlFormLabel: OwlPanelLabel {
  var ink: KeyPath<OwlNativePalette, NSColor> = \.ink

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if let style = OwlFormStyle.current(in: window) { apply(style.palette) }
  }

  func apply(_ palette: OwlNativePalette) {
    guard textColor != .systemRed, textColor != .systemOrange else { return }
    textColor = palette[keyPath: ink]
    if drawsBackground { backgroundColor = palette.accent.withAlphaComponent(0.14) }
  }
}

/// A native button owns the entire row. The switch is a visual indicator only:
/// one hit target, one keyboard stop, one semantic AX value.
final class OwlFormButton: NSButton {
  private var invoke: () -> Void = {}
  private var accentIcons: [NSImageView] = []
  var sidebarItem = false
  private var selected = false
  private var observation: OwlSettingsObservation?
  private var syncToggle: (() -> Void)?

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if let style = OwlFormStyle.current(in: window) { apply(style.palette) }
    observation = nil
    if window != nil, let syncToggle {
      observation = OwlSettingsObservation()
      observation?.start(syncToggle)
    }
  }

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
    syncToggle?()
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
    font = .systemFont(ofSize: 13, weight: selected ? .semibold : .regular)
    apply(OwlFormStyle.current(in: window)?.palette)
  }

  func apply(_ palette: OwlNativePalette?) {
    let accent = palette?.accent ?? .controlAccentColor
    if !isBordered { contentTintColor = sidebarItem && selected ? palette?.onAccent : palette?.ink }
    guard value == "selected" || value == "unselected" else { return }
    layer?.borderColor = accent.cgColor
    layer?.backgroundColor = selected ? accent.withAlphaComponent(sidebarItem ? 1 : 0.15).cgColor : nil
    for icon in accentIcons { icon.contentTintColor = accent }
  }

  fileprivate func configureToggle(_ isOn: Bool, action: @escaping (Bool) -> Void) {
    showToggle(isOn)
    invoke = { [weak self] in
      let next = self?.value != "on"
      self?.showToggle(next)
      action(next)
    }
  }

  fileprivate func bindToggle(read: @escaping () -> Bool, enabled: @escaping () -> Bool, action: @escaping (Bool) -> Void) {
    showToggle(read())
    syncToggle = { [weak self] in
      self?.isEnabled = enabled()
      self?.showToggle(read())
    }
    invoke = { [weak self] in
      guard enabled() else { return }
      action(!read())
      self?.refreshToggle()
    }
  }

  fileprivate func configureChoice(_ selected: Bool, action: @escaping () -> Void) {
    select(selected)
    invoke = { [weak self] in
      self?.select(true)
      action()
    }
  }

  func refreshToggle() {
    guard let syncToggle else { return }
    syncToggle()
  }

  func configureDisclosure(_ title: String, expanded: Bool) {
    setAccessibilityLabel(title)
    value = expanded ? "1" : "0"
    setAccessibilityExpanded(expanded)
  }

  func accentIcon(_ name: String) -> NSImageView {
    let symbol = NSImageView()
    symbol.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
    symbol.setAccessibilityElement(false)
    symbol.setContentCompressionResistancePriority(.required, for: .horizontal)
    accentIcons.append(symbol)
    return symbol
  }

  func showToggle(_ enabled: Bool) {
    let next = enabled ? "on" : "off"
    if value != next { value = next }
    let indicator = subviews.first { $0 is NSSwitch } as? NSSwitch
    indicator?.state = enabled ? .on : .off
    indicator?.isEnabled = isEnabled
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
  let submit: (() -> Void)?

  init(_ edit: @escaping (String) -> Void, submit: (() -> Void)?) {
    self.edit = edit
    self.submit = submit
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
    guard commandSelector == #selector(NSResponder.insertNewline(_:)), let submit else { return false }
    submit()
    return true
  }

  func controlTextDidChange(_ notification: Notification) {
    if let field = notification.object as? NSTextField { edit(field.stringValue) }
  }
}

private final class OwlTextField: NSTextField { var observer: NSObject? }
private final class OwlSecretField: NSSecureTextField { var observer: NSObject? }

@MainActor
enum OwlForm {
  static func column(_ views: [NSView], spacing: CGFloat = 10, inset: CGFloat = 0) -> NSStackView {
    column(views, spacing: spacing, inset: inset, in: NSStackView())
  }

  private static func column(_ views: [NSView], spacing: CGFloat, inset: CGFloat, in stack: NSStackView) -> NSStackView {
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
    header.ink = \.ink2
    let stack = column(title.isEmpty ? views : [header] + views, spacing: 10, inset: 14, in: OwlFormCard())
    stack.wantsLayer = true
    stack.layer?.cornerRadius = OwlCandidateTheme.shenda.cornerRadius
    return stack
  }

  static func label(_ text: String, _ id: String? = nil, value: String? = nil) -> OwlFormLabel {
    let field = OwlFormLabel(wrappingLabelWithString: text)
    field.font = .systemFont(ofSize: 13)
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    field.setContentCompressionResistancePriority(.required, for: .vertical)
    if let id { field.setAccessibilityIdentifier(id) }
    field.setAccessibilityElement(true)
    field.setAccessibilityRole(.staticText)
    field.semanticValue = value
    return field
  }

  static func note(_ text: String, _ id: String? = nil, value: String? = nil) -> OwlFormLabel {
    let field = label(text, id, value: value)
    field.font = .systemFont(ofSize: 12)
    field.ink = \.ink3
    field.textColor = .secondaryLabelColor
    return field
  }

  static func button(_ title: String, _ id: String? = nil, enabled: Bool = true,
                     action: @escaping () -> Void) -> OwlFormButton {
    let button = OwlFormButton(title, id, action: action)
    button.isEnabled = enabled
    return button
  }

  private static func switchButton(_ title: String, _ id: String?, enabled: Bool) -> OwlFormButton {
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
    return button
  }

  static func toggle(_ title: String, _ isOn: Bool, _ id: String? = nil, enabled: Bool = true,
                     action: @escaping (Bool) -> Void) -> OwlFormButton {
    let button = switchButton(title, id, enabled: enabled)
    button.configureToggle(isOn, action: action)
    return button
  }

  /// Bound switches also read at press time, before a queued Observation refresh can run.
  static func toggle(_ title: String, read: @escaping () -> Bool, _ id: String,
                     enabled: @escaping () -> Bool = { true }, action: @escaping (Bool) -> Void) -> OwlFormButton {
    let button = switchButton(title, id, enabled: enabled())
    button.bindToggle(read: read, enabled: enabled, action: action)
    return button
  }

  static func toggle<Store: AnyObject>(_ title: String, _ store: Store, _ key: ReferenceWritableKeyPath<Store, Bool>,
                                       _ id: String, enabled: @escaping () -> Bool = { true }) -> OwlFormButton {
    toggle(title, read: { store[keyPath: key] }, id, enabled: enabled, action: { store[keyPath: key] = $0 })
  }

  static func choice(_ title: String, _ selected: Bool, _ id: String?, action: @escaping () -> Void) -> OwlFormButton {
    let button = self.button(title, id) {}
    button.configureChoice(selected, action: action)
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
                    onSubmit: (() -> Void)? = nil, edit: @escaping (String) -> Void) -> NSTextField {
    let field: NSTextField = secure ? OwlSecretField() : OwlTextField()
    let observer = OwlFieldObserver(edit, submit: onSubmit)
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

  static func sheetActions(cancel: OwlFormButton, confirm: OwlFormButton) -> NSStackView {
    cancel.keyEquivalent = "\u{1b}"
    confirm.keyEquivalent = "\r"
    confirm.bezelColor = .controlAccentColor
    return row([cancel, confirm])
  }

  static func sheet(_ content: NSView, in parent: NSWindow?, size: NSSize = NSSize(width: 500, height: 460)) {
    guard let parent else { return }
    let sheet = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
    sheet.contentView = content
    sheet.isReleasedWhenClosed = false
    parent.beginSheet(sheet)
    // AppKit can clear Return when attaching a sheet to a non-key settings window.
    sheet.defaultButtonCell?.keyEquivalent = "\r"
    OwlFormStyle.current(in: parent)?.apply(to: content)
  }
}

private final class OwlFlippedView: NSView {
  override var isFlipped: Bool { true }
}

class OwlSettingsPageView: NSScrollView {
  private let observation = OwlSettingsObservation()
  private var defaultsObserver: OwlDefaultsObserver?
  private var observedDefaults: UserDefaults?
  private var refreshSettings: (() -> Void)?

  func observeSettings(defaults: UserDefaults? = nil, refresh: @escaping () -> Void) {
    observedDefaults = defaults
    refreshSettings = refresh
    if window == nil { refresh() } else { attachSettingsObserver() }
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    attachSettingsObserver()
  }

  private func attachSettingsObserver() {
    observation.cancel()
    defaultsObserver = nil
    guard window != nil, let refreshSettings else { return }
    if let observedDefaults {
      defaultsObserver = OwlDefaultsObserver(observedDefaults) { [weak self] in
        DispatchQueue.main.async { [weak self] in
          guard let self, self.window != nil else { return }
          self.refreshSettings?()
        }
      }
      refreshSettings()
    } else {
      observation.start(refreshSettings)
    }
  }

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
