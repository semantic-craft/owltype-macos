import AppKit
import Combine

struct OwlPickerRow: Identifiable, Equatable, Codable {
  let id: String
  let display: String
  let searchText: String

  init(id: String, display: String, searchText: String? = nil) {
    self.id = id
    self.display = display
    self.searchText = searchText ?? display
  }
}

extension OwlPickerRow {
  static func template(_ entry: OwlTemplateEntry) -> OwlPickerRow {
    OwlPickerRow(id: entry.id.uuidString, display: entry.title,
                 searchText: OwlTemplateStore.searchText(entry))
  }
}

enum OwlPickerSegment: String, CaseIterable {
  case phrase
  case prompt
}

final class OwlPickerPanelModel: ObservableObject {
  private struct Projection: Decodable {
    let rows: [OwlPickerRow]?
    let tags: [String]?
    let visible: [Int]?
    let selection: Int
    let query: String
    let issue: String?
  }
  private let session: OwlAppSession
  let rows: [OwlPickerRow]
  let tags: [String]
  private(set) var visible: [OwlPickerRow]
  @Published private var projection: Projection
  var selection: Int { projection.selection }
  var query: String { projection.query }
  var issue: String? { projection.issue }
  var displayedRows: EnumeratedSequence<[OwlPickerRow]> { visible.enumerated() }
  var selectedRow: OwlPickerRow? { visible.indices.contains(selection) ? visible[selection] : nil }

  convenience init(rows: [OwlPickerRow], query: String = "") {
    self.init(["rows": rows, "query": query])
  }
  convenience init(entries: [OwlTemplateEntry], promptOnly: Bool) {
    self.init(["entries": entries, "promptOnly": promptOnly])
  }
  private init(_ args: OwlFields) {
    session = try! OwlAppSession("templatePicker", args: args)
    let initial: Projection = session.call("snapshot")
    let all = initial.rows ?? []
    rows = all
    tags = initial.tags ?? []
    visible = (initial.visible ?? []).map { all[$0] }
    projection = initial
  }
  func isSelected(_ index: Int) -> Bool { index == selection }
  private func update(_ event: String, _ args: OwlFields) {
    let next: Projection = session.call(event, args)
    if let indices = next.visible { visible = indices.map { rows[$0] } }
    projection = next
  }
  func moveSelection(by delta: Int) { update("move", ["delta": delta]) }
  func select(_ index: Int) { update("select", ["index": index]) }
  func row(forNumber number: Int) -> OwlPickerRow? {
    struct Match: Decodable { let index: Int? }
    let result: Match = session.call("number", ["number": number])
    return result.index.map { rows[$0] }
  }
  func setQuery(_ newQuery: String) { update("query", ["query": newQuery]) }
  func scope(tag: String?, promptOnly: Bool) {
    update("scope", ["tag": tag, "promptOnly": promptOnly])
  }
}

// Opts out of OwlFloatingPanel because the search field and arrow/number shortcuts require key focus.
// swiftlint:disable:next owl_floating_panel_subclass
final class OwlTemplatePickerPanel: NSPanel {
  var invocationHandler: ((OwlTemplateInvocation.Content, OwlPanelInsertionBroker, OwlTemplateInvocation.Intent) -> Void)?
  private var didPick = false
  private let broker = OwlPanelInsertionBroker()

  init() {
    super.init(
      contentRect: NSRect(x: 0, y: 0, width: 650, height: 450),
      styleMask: [.nonactivatingPanel, .titled, .closable, .fullSizeContentView],
      backing: .buffered,
      defer: false
    )

    isReleasedWhenClosed = false
    isFloatingPanel = true
    level = .floating
    hidesOnDeactivate = false
    becomesKeyOnlyIfNeeded = true
    titleVisibility = .hidden
    titlebarAppearsTransparent = true
    isMovableByWindowBackground = false
    hasShadow = true
    isOpaque = false
    backgroundColor = .clear
    standardWindowButton(.miniaturizeButton)?.isHidden = true
    standardWindowButton(.zoomButton)?.isHidden = true
    standardWindowButton(.closeButton)?.isHidden = true
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]

    installContentView()
  }

  func showPanel(initialSegment: OwlPickerSegment = .phrase) {
    didPick = false
    broker.capture()
    installContentView(initialSegment: initialSegment)
    positionPanel()
    makeKeyAndOrderFront(nil)
    (contentView as? OwlTemplatePickerView)?.focusSearch()
  }

  override func sendEvent(_ event: NSEvent) {
    if (contentView as? OwlTemplatePickerView)?.handle(event) == true { return }
    super.sendEvent(event)
  }

  func hidePanel() {
    broker.restoreFocus()
    orderOut(nil)
  }

  private func installContentView(initialSegment: OwlPickerSegment = .phrase) {
    let mode = OwlTemplateStore.mode()
    let entries = (try? OwlTemplateStore.load())?.entries ?? []
    let error: String?
    if case .unavailable(let message) = mode { error = message } else { error = nil }
    setContentSize(NSSize(width: 650, height: 450))
    contentView = OwlTemplatePickerView(
      entries: error == nil ? entries : [], promptOnly: initialSegment == .prompt, error: error,
      onPick: { [weak self] in self?.invoke(.template($0)) },
      onPreview: { [weak self] in self?.invoke(.template($0), intent: .resultPreview) },
      onClose: { [weak self] in self?.hidePanel() })
  }

  private func invoke(_ content: OwlTemplateInvocation.Content, intent: OwlTemplateInvocation.Intent = .insert) {
    guard !didPick else { return }
    didPick = true
    let captured = broker.transferCapture()
    orderOut(nil)
    if let invocationHandler {
      invocationHandler(content, captured, intent)
    } else {
      let invocation = OwlTemplateInvocation(content: content, broker: captured, deliver: nil, intent: intent)
      MainActor.assumeIsolated { OwlPromptFillSheet.shared.begin(invocation: invocation) }
    }
  }

  private func positionPanel() {
    let size = frame.size
    let anchor = NSApp.owlAppDelegate.currentHostCaretAnchor
    if anchor != .zero {
      setFrame(clampedFrame(anchor: anchor, size: size), display: false)
    } else {
      positionCenteredUnderMouse(size: size)
    }
  }

  private func clampedFrame(anchor: NSRect, size: NSSize) -> NSRect {
    OwlFloatingPanelPositioner.belowCaret(
      anchor: anchor, size: size,
      screens: NSScreen.screens.map { .init(frame: $0.frame, visibleFrame: $0.visibleFrame) },
      useVisibleFrame: false)
  }

  private func positionCenteredUnderMouse(size: NSSize) {
    guard let placed = OwlFloatingPanelPositioner.centeredUnder(
      point: NSEvent.mouseLocation, size: size,
      screens: NSScreen.screens.map { .init(frame: $0.frame, visibleFrame: $0.visibleFrame) }) else { return }
    setFrameOrigin(placed.origin)
  }
}

/// A single loaded value snapshot backs search, original-body preview and eventual invocation.
/// Previewing/highlighting performs no expansion, clipboard read or disk access.
private final class OwlScopeControl: NSSegmentedControl {
  override func accessibilityValue() -> Any? { selectedSegment == 1 ? "prompt" : "all" }
}

private final class OwlTagControl: NSPopUpButton {
  override func accessibilityValue() -> Any? { indexOfSelectedItem > 0 ? titleOfSelectedItem : "all" }
}

final class OwlTemplatePickerView: OwlPanelView, NSSearchFieldDelegate {
  private let entries: [String: OwlTemplateEntry]
  private let onPick: (OwlTemplateEntry) -> Void
  private let onPreview: (OwlTemplateEntry) -> Void
  private let onClose: () -> Void
  private let model: OwlPickerPanelModel
  private let tags = OwlTagControl()
  private let scope = OwlScopeControl()
  private let search = NSSearchField()
  private let results = OwlPanelView()
  private var list: NSScrollView?
  private var error: String?

  init(entries: [OwlTemplateEntry], promptOnly: Bool, error: String? = nil,
       onPick: @escaping (OwlTemplateEntry) -> Void,
       onPreview: @escaping (OwlTemplateEntry) -> Void, onClose: @escaping () -> Void) {
    self.entries = Dictionary(entries.map { ($0.id.uuidString, $0) }, uniquingKeysWith: { first, _ in first })
    self.error = error
    self.onPick = onPick
    self.onPreview = onPreview
    self.onClose = onClose
    model = OwlPickerPanelModel(entries: entries, promptOnly: promptOnly)
    super.init(frame: .zero)
    measure(650, 450)
    scope.segmentCount = 2
    scope.setLabel("全部片段", forSegment: 0)
    scope.setLabel("提示词", forSegment: 1)
    scope.selectedSegment = promptOnly ? 1 : 0
    scope.setAccessibilityIdentifier(OwlAccessibilityID.TemplatePicker.scopePicker)
    scope.setAccessibilityLabel("范围")
    scope.target = self
    scope.action = #selector(refilter)
    place(scope, 14, 12, 200, 28)
    tags.addItems(withTitles: ["全部标签"] + model.tags)
    tags.target = self
    tags.action = #selector(refilter)
    tags.setAccessibilityLabel("标签")
    tags.setAccessibilityIdentifier(OwlAccessibilityID.TemplatePicker.tagPicker)
    place(tags, 226, 12, 208, 28)
    button("关闭", NSRect(x: 575, y: 12, width: 60, height: 28), id: OwlAccessibilityID.TemplatePicker.close, action: onClose)
    search.placeholderString = "搜索标题、正文、标签或触发词"
    search.delegate = self
    search.setAccessibilityIdentifier(OwlAccessibilityID.TemplatePicker.search)
    place(search, 14, 48, 622, 26)
    place(results, 14, 82, 622, 354)
    refreshColors()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  func focusSearch() { window?.makeFirstResponder(search) }

  func controlTextDidChange(_ obj: Notification) {
    model.setQuery(search.stringValue)
    refreshColors()
  }

  @objc private func refilter() {
    model.scope(tag: tags.indexOfSelectedItem > 0 ? tags.titleOfSelectedItem : nil, promptOnly: scope.selectedSegment == 1)
    refreshColors()
    focusSearch()
  }

  func handle(_ event: NSEvent) -> Bool {
    guard event.type == .keyDown, event.modifierFlags.isDisjoint(with: [.control, .command, .option]),
          (search.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return false }
    switch event.keyCode {
    case 53: onClose()
    case 125, 126:
      model.moveSelection(by: event.keyCode == 125 ? 1 : -1)
      refreshColors()
    case 36, 76: insertSelected()
    default:
      guard model.query.isEmpty, let number = Int(event.characters ?? ""), (1...9).contains(number),
            let row = model.row(forNumber: number), let entry = entries[row.id], entry.executionIssue == nil else { return false }
      onPick(entry)
      onClose()
    }
    return true
  }

  private var selected: OwlTemplateEntry? {
    model.selectedRow.flatMap { entries[$0.id] }
  }

  private func insertSelected() {
    guard let selected, model.issue == nil else { return }
    onPick(selected)
    onClose()
  }

  override func refreshColors() {
    let colors = palette
    decorate(colors.card, radius: 12)
    let previous = list?.contentView.bounds.origin ?? .zero
    results.clearContent()
    let document = OwlPanelView()
    var y: CGFloat = 0
    var selection = NSRect.zero
    for (index, row) in model.displayedRows {
      let isSelected = model.isSelected(index)
      let entry = entries[row.id]
      var details: [String] = []
      if let entry {
        if entry.isPinned { details.append("置顶") }
        if let trigger = entry.trigger { details.append(trigger) }
        details += entry.tags
      }
      let title = (index < 9 ? "\(index + 1)  " : "") + row.display
      let rect = NSRect(x: 0, y: y, width: 239, height: details.isEmpty ? 64 : 80)
      let control = document.button("", rect, id: OwlAccessibilityID.TemplatePicker.row(row.id), value: isSelected ? "selected" : "unselected",
                                    help: ([title] + details + [entry?.body ?? ""]).joined(separator: " ")) { [weak self] in
        self?.model.select(index)
        self?.refreshColors()
      }
      control.alignment = .left
      let lines = NSMutableAttributedString(string: "  " + title, attributes: [.font: NSFont.systemFont(ofSize: 13, weight: .medium), .foregroundColor: colors.ink])
      let detail = details.isEmpty ? "" : "\n  " + details.joined(separator: " · ")
      lines.append(NSAttributedString(string: detail + "\n  " + (entry?.body.prefix(75) ?? "").replacingOccurrences(of: "\n", with: " "),
                                      attributes: [.font: NSFont.systemFont(ofSize: 11), .foregroundColor: colors.ink2]))
      control.cell?.wraps = true
      control.cell?.lineBreakMode = .byTruncatingTail
      control.attributedTitle = lines
      if isSelected {
        control.decorate(colors.accent.withAlphaComponent(0.16), radius: 7)
        selection = rect
      }
      y = rect.maxY + 4
    }
    document.measure(240, max(1, y))
    list = results.scroll(document, NSRect(x: 0, y: 0, width: 240, height: 312))
    document.scroll(previous)
    document.scrollToVisible(selection)
    results.label("原文预览", NSRect(x: 258, y: 0, width: 360, height: 18), color: colors.ink3)
    let heading = selected?.title ?? (entries.isEmpty ? "在快捷片段设置中创建条目" : "无匹配条目")
    results.label(heading, NSRect(x: 258, y: 22, width: 360, height: 22), font: .systemFont(ofSize: 14, weight: .semibold), color: colors.ink)
    let issue = error ?? model.issue
    if let issue {
      results.label(issue, NSRect(x: 258, y: 45, width: 360, height: 42), color: .systemRed).lineBreakMode = .byWordWrapping
    }
    if let selected {
      let top: CGFloat = issue == nil ? 48 : 90
      results.textPreview(selected.body, NSRect(x: 258, y: top, width: 360, height: 312 - top), id: OwlAccessibilityID.TemplatePicker.fullPreview)
    }
    results.label("↑↓ 选择 · 空搜索时 1–9 · ⏎ 插入 · Esc 取消", NSRect(x: 0, y: 332, width: 400, height: 20), color: colors.ink2)
    let preview = results.button("结果预览", NSRect(x: 435, y: 326, width: 90, height: 28), id: OwlAccessibilityID.TemplatePicker.openResultPreview) { [weak self] in
      guard let self, let selected = self.selected, self.model.issue == nil else { return }
      self.onPreview(selected)
      self.onClose()
    }
    let insert = results.button("插入", NSRect(x: 535, y: 326, width: 87, height: 28), id: OwlAccessibilityID.TemplatePicker.insert) { [weak self] in self?.insertSelected() }
    preview.style(colors)
    insert.style(colors, primary: true)
    preview.isEnabled = selected != nil && issue == nil
    insert.isEnabled = preview.isEnabled
  }
}
