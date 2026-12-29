import AppKit

/// A single nonactivating surface follows the active IMK session, never a background controller.
@MainActor
final class OwlInputStatusPanel: OwlFloatingPanel {
  static let shared = OwlInputStatusPanel()
  static let enabledKey = "OwlInputStatusPanelEnabled"
  private weak var owner: OwlInputController?
  private var lastPresentation: Presentation?
  private var settings = OwlCandidatePanelSettings.live.snapshot()
  nonisolated(unsafe) private var screenObserver: NSObjectProtocol?

  struct Presentation: Equatable {
    let schema: String
    let ascii: Bool
    let punctuation: Bool
    let fullShape: Bool
    let traditional: Bool
    let settings: OwlCandidatePanelSettings.Snapshot
  }

  var isEnabled: Bool { OwlDefaults.standard.object(forKey: Self.enabledKey) as? Bool ?? true }

  private init() {
    super.init(contentRect: NSRect(x: 0, y: 0, width: 340, height: 48))
    if !OwlTestStorage.isEnabled {
      setFrameAutosaveName("OwlInputStatusPanel")
    }
    let restored = !OwlTestStorage.isEnabled && setFrameUsingName("OwlInputStatusPanel")
    if !restored, let screen = NSScreen.main {
      setFrameOrigin(NSPoint(x: screen.visibleFrame.maxX - frame.width - 24,
                             y: screen.visibleFrame.minY + 24))
    }
    screenObserver = NotificationCenter.default.addObserver(
      forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
    ) { [weak self] _ in MainActor.assumeIsolated { self?.keepOnScreen() } }
  }

  deinit {
    if let screenObserver {
      NotificationCenter.default.removeObserver(screenObserver)
    }
  }

  func activate(_ controller: OwlInputController) {
    owner = controller
    settings = OwlCandidatePanelSettings.live.snapshot()
    lastPresentation = nil
    refresh(controller)
  }

  func deactivate(_ controller: OwlInputController) {
    guard owner === controller else { return }
    owner = nil
    lastPresentation = nil
    orderOut(nil)
  }

  func toggleVisibility(_ controller: OwlInputController) {
    OwlDefaults.standard.set(!isEnabled, forKey: Self.enabledKey)
    if isEnabled { activate(controller) } else { orderOut(nil) }
  }

  @discardableResult
  func refreshPreferences() -> Bool {
    settings = OwlCandidatePanelSettings.live.snapshot()
    guard let owner else { return false }
    refresh(owner)
    return true
  }

  func refresh(_ controller: OwlInputController) {
    guard owner === controller, isEnabled else { return }
    let flags = controller.currentEngineStatusFlags()
    let schema = controller.schemaId.isEmpty ? OwlKeyboardPreferences.preferredSchemaID : controller.schemaId
    let value = Presentation(schema: schema, ascii: flags.asciiMode, punctuation: flags.asciiPunct,
                             fullShape: flags.fullShape, traditional: flags.traditional,
                             settings: settings)
    if value != lastPresentation {
      lastPresentation = value
      appearance = OwlCandidatePanelSettings.live.appKitAppearance(for: value.settings)
      let view = OwlInputStatusView(presentation: value, action: { [weak self, weak controller] action in
        guard let self, let controller, self.owner === controller else { return }
        self.handle(action, controller: controller)
      })
      contentView = view
      setPanelFrame(NSRect(origin: frame.origin, size: view.fittingSize))
    }
    keepOnScreen()
    if !isVisible { orderFrontRegardless() }
  }

  private func handle(_ action: OwlInputStatusView.Action, controller: OwlInputController) {
    switch action {
    case .language: controller.toggleASCIIModeFromMenu()
    case .punctuation: controller.toggleASCIIPunctuationFromMenu()
    case .width: controller.toggleFullShapeFromMenu()
    case .traditional: controller.toggleTraditionalInputFromMenu()
    case .settings: controller.showOwltypeSettings()
    case .schema: NSApp.owlAppDelegate.showSettings(selectedPage: .keyboard)
    case .hide: self.toggleVisibility(controller)
    }
  }

  private func keepOnScreen() {
    let reachable = Self.reachableFrame(frame, screens: NSScreen.screens.map(\.visibleFrame))
    if reachable != frame { setFrame(reachable, display: true) }
  }
}

final class OwlInputStatusView: OwlPanelView {
  enum Action { case language, punctuation, width, traditional, settings, schema, hide }
  let presentation: OwlInputStatusPanel.Presentation
  let action: (Action) -> Void
  override var palette: OwlNativePalette { presentation.settings.skin.theme.palette(for: effectiveAppearance) }

  init(presentation: OwlInputStatusPanel.Presentation, action: @escaping (Action) -> Void) {
    self.presentation = presentation
    self.action = action
    super.init(frame: .zero)
    let menu = NSMenu()
    menu.addItem(OwlPanelMenuItem("隐藏状态栏（可从输入法菜单恢复）") { action(.hide) })
    self.menu = menu
    refreshColors()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func refreshColors() {
    clearContent()
    let handle = Handle()
    handle.toolTip = "拖动状态栏"
    place(handle, 7, 7, 16, 32)
    decorate(palette.card, radius: presentation.settings.skin.theme.cornerRadius, border: palette.accentDeep.withAlphaComponent(0.18))
    var x: CGFloat = 26
    func item(_ text: String, label: String, action selected: Action, accent: Bool = false,
              accessibilityID: String, accessibilityValue: String) {
      let control = button(text, .zero, id: accessibilityID, value: accessibilityValue, help: label) { [action] in action(selected) }
      control.font = .systemFont(ofSize: 15, weight: .medium)
      control.contentTintColor = accent ? palette.accent : palette.ink
      control.menu = menu
      let width = max(32, control.intrinsicContentSize.width) + (text.count > 1 ? 8 : 0)
      place(control, x, 7, width, 32)
      x += width + 3
    }
    item(
        schemaLabel,
        label: "输入方案：\(OwlRustSchemaMap.displayName(for: presentation.schema))；打开键盘设置",
        action: .schema,
        accessibilityID: OwlAccessibilityID.StatusBar.schema,
        accessibilityValue: presentation.schema
      )
    let divider = NSView()
    divider.decorate(palette.ink.withAlphaComponent(0.12))
    place(divider, x + 4, 14, 1, 18)
    x += 12
    item(
        presentation.ascii ? "英" : "中",
        label: presentation.ascii ? "英文输入；切换中文" : "中文输入；切换英文",
        action: .language,
        accent: true,
        accessibilityID: OwlAccessibilityID.StatusBar.language,
        accessibilityValue: presentation.ascii ? "en" : "zh"
      )
    item(
        presentation.punctuation ? "." : "。",
        label: presentation.punctuation ? "英文标点；切换中文标点" : "中文标点；切换英文标点",
        action: .punctuation,
        accessibilityID: OwlAccessibilityID.StatusBar.punctuation,
        accessibilityValue: presentation.punctuation ? "en" : "zh"
      )
    item(
        presentation.fullShape ? "全" : "半",
        label: presentation.fullShape ? "全角；切换半角" : "半角；切换全角",
        action: .width,
        accessibilityID: OwlAccessibilityID.StatusBar.fullShape,
        accessibilityValue: presentation.fullShape ? "full" : "half"
      )
    item(
        presentation.traditional ? "繁" : "简",
        label: presentation.traditional ? "繁体输出；切换简体" : "简体输出；切换繁体",
        action: .traditional,
        accessibilityID: OwlAccessibilityID.StatusBar.traditional,
        accessibilityValue: presentation.traditional ? "traditional" : "simplified"
      )
    let gear = button("", NSRect(x: x, y: 7, width: 32, height: 32), id: OwlAccessibilityID.StatusBar.settings, help: "法墨设置") { [action] in action(.settings) }
    gear.symbol("gearshape")
    gear.contentTintColor = palette.ink
    gear.menu = menu
    measure(x + 39, 46)
  }

  private var schemaLabel: String {
    if presentation.schema.hasPrefix("wubi") { return presentation.schema.contains("pinyin") ? "五拼" : "五笔" }
    if presentation.schema.hasPrefix("double_pinyin") { return "双拼" }
    if presentation.schema == "melt_eng" { return "英文" }
    if ["rime_ice", "pinyin_simp"].contains(presentation.schema) { return "拼音" }
    return String(OwlRustSchemaMap.displayName(for: presentation.schema).prefix(4))
  }

  final class Handle: NSView {
    override var acceptsFirstResponder: Bool { false }
    override func mouseDown(with event: NSEvent) { window?.performDrag(with: event) }
    override func draw(_ dirtyRect: NSRect) {
      NSColor.tertiaryLabelColor.setFill()
      for x in [5.0, 10.0] {
        for y in [11.0, 16.0, 21.0] {
          NSBezierPath(ovalIn: NSRect(x: x, y: y, width: 2, height: 2)).fill()
        }
      }
    }
  }
}
