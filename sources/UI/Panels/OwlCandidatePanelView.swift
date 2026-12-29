import AppKit

/// 序号槽的宽度量算（纯函数，可单测）。多行的前/后页行留出与主行序号同宽的空槽，
/// 各行候选文字才落在同一条左边界上——而槽里不画数字，因为数字键只选得中主行。
enum OwlCandidateLabelSlot {
  /// `labels` 里最宽的一个（向上取整到整点）。空数组 / 不显示序号 → 0。
  /// 字体与 `compactPill` 的序号一致：system(size:weight:.medium) + monospacedDigit。
  static func width(labels: [String], fontSize: CGFloat) -> CGFloat {
    guard !labels.isEmpty, fontSize > 0 else { return 0 }
    let font = NSFont.monospacedDigitSystemFont(ofSize: fontSize, weight: .medium)
    let widest = labels.reduce(CGFloat.zero) { widest, label in
      max(widest, (label as NSString).size(withAttributes: [.font: font]).width)
    }
    return widest.rounded(.up)
  }
}

final class OwlCandidatePanelView: OwlPanelView {
  private let state: CandidatePanelState
  private let onSelect: (Int) -> Void
  private let onPage: (Bool) -> Void
  private let onSelectAbsolute: ((Int) -> Void)?
  private let onSelectToken: ((OwlCandidateToken) -> Void)?
  private let onToggleExpand: (() -> Void)?
  private let canPin: ((String) -> Bool)?
  private let onPin: ((String) -> Void)?
  private let onRemove: ((OwlCandidateToken) -> Void)?
  private var vertical: Bool { state.isVertical || state.isExpanded }
  private var expandable: Bool { !state.isVertical && state.candidates.count > 1 }
  override var palette: OwlNativePalette { state.theme.palette(for: effectiveAppearance) }

  init(state: CandidatePanelState, onSelect: @escaping (Int) -> Void, onPage: @escaping (Bool) -> Void,
       onSelectAbsolute: ((Int) -> Void)? = nil, onSelectToken: ((OwlCandidateToken) -> Void)? = nil,
       onToggleExpand: (() -> Void)? = nil, canPin: ((String) -> Bool)? = nil,
       onPin: ((String) -> Void)? = nil, onRemove: ((OwlCandidateToken) -> Void)? = nil) {
    self.state = state
    self.onSelect = onSelect
    self.onPage = onPage
    self.onSelectAbsolute = onSelectAbsolute
    self.onSelectToken = onSelectToken
    self.onToggleExpand = onToggleExpand
    self.canPin = canPin
    self.onPin = onPin
    self.onRemove = onRemove
    super.init(frame: .zero)
    render()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func refreshColors() { render() }

  private func number(_ item: CandidateViewModel) -> String {
    item.label.isEmpty ? "\(item.id + 1)" : item.label
  }

  func render() {
    let previous = subviews.compactMap { $0 as? OwlPanelButton }.first { $0.semanticValue == "highlighted" }?.frame
    clearContent()
    let geometry = OwlCandidatePanelGeometry(
      candidateFontSize: state.fontSize, panelCornerRadius: state.theme.cornerRadius,
      labelSlotWidth: OwlCandidateLabelSlot.width(
        labels: state.candidateFormat.showsLabel ? state.candidates.map(number) : [], fontSize: state.fontSize * 0.72))
    let colors = palette
    decorate(colors.card, radius: geometry.panel.cornerRadius, border: colors.accentDeep.withAlphaComponent(0.16))
    let header = makeHeader(vertical ? geometry.verticalHeader : geometry.header, colors)
    if vertical {
      layoutList(geometry, header, colors)
    } else {
      layoutGrid(geometry, header, colors)
    }
    if let previous, previous.size != .zero, window?.isVisible == true,
       state.animationsAllowed(reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion),
       let selected = subviews.compactMap({ $0 as? OwlPanelButton }).first(where: { $0.semanticValue == "highlighted" }),
       previous != selected.frame {
      let fade = CABasicAnimation(keyPath: "backgroundColor")
      fade.fromValue = colors.accent.withAlphaComponent(0.6).cgColor
      fade.duration = 0.08
      selected.layer?.add(fade, forKey: "highlight")
    }
  }

  private func makeHeader(_ metrics: OwlCandidatePanelGeometry.Header, _ colors: OwlNativePalette) -> NSSize {
    guard state.showPreedit, !state.preedit.isEmpty else { return .zero }
    let font: NSFont = state.preedit.hasPrefix("\\")
      ? .monospacedSystemFont(ofSize: metrics.preeditFontSize, weight: .regular)
      : .systemFont(ofSize: metrics.preeditFontSize)
    let result = NSMutableAttributedString()
    let cursor = min(max(state.cursor, 0), state.preedit.utf16.count)
    var offset = 0
    var caretX: CGFloat = 0
    func appendCaret() {
      caretX = result.size().width + metrics.caretHorizontalPadding
      result.append(NSAttributedString(string: "\u{200A}", attributes: [.font: font]))
    }
    for char in state.preedit {
      if offset == cursor { appendCaret() }
      let selected = offset >= state.selStart && offset < state.selEnd
      let color = char == " " ? colors.ink3.withAlphaComponent(0.55) : (selected ? colors.accent : colors.ink2)
      result.append(NSAttributedString(string: char == " " ? "·" : String(char),
                                       attributes: [.font: font, .foregroundColor: color, .kern: metrics.kerning]))
      offset += String(char).utf16.count
    }
    if offset == cursor { appendCaret() }
    let width = ceil(result.size().width) + 5
    let height = ceil(result.size().height) + 2
    let field = label("", NSRect(x: metrics.leadingPadding, y: metrics.topPadding, width: width, height: height),
                      id: OwlAccessibilityID.CandidatePanel.preeditHeader, value: state.preedit)
    field.attributedStringValue = result
    field.setAccessibilityLabel("输入串 \(state.preedit)")
    let caret = NSView()
    caret.decorate(colors.accent, radius: metrics.caret.cornerRadius)
    place(caret, metrics.leadingPadding + 2 + caretX, metrics.topPadding + 2, metrics.caret.width, max(metrics.caret.minimumHeight, metrics.preeditFontSize))
    if state.animationsAllowed(reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion) {
      let blink = CABasicAnimation(keyPath: "opacity")
      blink.fromValue = 1
      blink.toValue = 0
      blink.duration = 0.6
      blink.autoreverses = true
      blink.repeatCount = .infinity
      caret.layer?.add(blink, forKey: "blink")
    }
    return NSSize(width: metrics.leadingPadding + width + metrics.trailingPadding, height: metrics.topPadding + height + metrics.bottomPadding)
  }

  private func layoutList(_ geometry: OwlCandidatePanelGeometry, _ header: NSSize, _ colors: OwlNativePalette) {
    let list = geometry.verticalList
    let rows = state.candidates.map { pill($0, preview: false, geometry, colors) }
    let clearance = expandable ? geometry.collapseClearance : 0
    let longest = rows.map { $0.frame.width }.max() ?? 0
    let width = max(header.width, list.minimumWidth, longest + list.inset * 2 + clearance)
    var y = header.height + list.inset
    if header.height > 0 {
      let divider = NSView()
      divider.decorate(colors.ink.withAlphaComponent(0.09))
      place(divider, 0, header.height, width, list.hairlineHeight)
    }
    for row in rows {
      place(row, list.inset, y, width - 2 * list.inset - clearance, row.frame.height)
      y += row.frame.height + list.spacing
    }
    if expandable {
      let size = geometry.expandChevron.hitWidth
      addChevron(x: width - clearance, y: header.height + list.collapseTopPadding, size: size, colors)
    }
    measure(width, y + list.inset)
  }

  private func layoutGrid(_ geometry: OwlCandidatePanelGeometry, _ header: NSSize, _ colors: OwlNativePalette) {
    var pages = [OwlScrollRow(id: state.page, candidates: state.candidates)]
    if state.isScroll { pages += state.visibleScrollRows }
    let multiline = pages.count > 1
    let inset = multiline ? geometry.scrollStack.inset : geometry.compactRow.inset
    var widths = [CGFloat](repeating: 0, count: pages.map(\.candidates.count).max() ?? 0)
    let rows = pages.sorted { $0.id < $1.id }.map { page in
      page.candidates.enumerated().map { index, item in
        let control = pill(item, preview: page.id != state.page, geometry, colors)
        widths[index] = max(widths[index], control.frame.width)
        return control
      }
    }
    var y = header.height + inset
    var center = y
    for (index, row) in rows.enumerated() {
      if index > 0 { y += geometry.scrollStack.spacing }
      let height = row.map { $0.frame.height }.max() ?? 0
      center = y + height / 2
      var x = inset
      for (column, control) in row.enumerated() {
        control.setFrameOrigin(NSPoint(x: x, y: center - control.frame.height / 2))
        x += widths[column] + geometry.scrollRow.spacing
      }
      y += height
    }
    let end = inset + widths.reduce(0, +)
    var width = max(header.width, geometry.minimumWidth, end + inset)
    let paging = state.showPaging && (state.hasPrevPage || state.hasNextPage)
    if paging || expandable {
      let dots = geometry.pageDots
      let count = 1 + (state.hasPrevPage ? 1 : 0) + (state.hasNextPage ? 1 : 0)
      let size = geometry.expandChevron.hitWidth
      let footer = (paging ? CGFloat(count) * dots.hitSize + dots.trailingPadding : 0)
        + (expandable ? size + geometry.mainRow.expandChevronLeadingPadding : 0)
      var x = end + geometry.mainRow.pagerSpacing
      if multiline {
        let height = max(size, dots.hitSize)
        y += geometry.scrollStack.spacing
        center = y + height / 2
        y += height
        width = max(width, footer + inset * 2)
        x = width - inset - footer
      } else if paging {
        let divider = NSView()
        divider.decorate(colors.ink.withAlphaComponent(0.09))
        place(divider, x, center - geometry.mainRow.dividerHeight / 2, 1, geometry.mainRow.dividerHeight)
        x += geometry.mainRow.pagerSpacing
      }
      width = max(width, x + footer + inset)
      if paging { x = addPages(x: x, center: center, dots, colors) }
      if expandable { addChevron(x: x + geometry.mainRow.expandChevronLeadingPadding, y: center - size / 2, size: size, colors) }
    }
    measure(width, y + inset)
  }

  private func pill(_ item: CandidateViewModel, preview: Bool, _ geometry: OwlCandidatePanelGeometry, _ colors: OwlNativePalette) -> OwlPanelButton {
    let row = geometry.listRow
    let compact = geometry.compactPill
    let selected = !preview && item.id == state.highlightedIndex
    let id = preview ? OwlAccessibilityID.CandidatePanel.scrollCandidate(item.id)
      : (vertical ? OwlAccessibilityID.CandidatePanel.verticalCandidate(item.id) : OwlAccessibilityID.CandidatePanel.currentCandidate(item.id))
    let value = preview ? "preview" : (selected ? "highlighted" : "normal")
    let control = button("", .zero, id: id, value: value) { [weak self] in
      self?.select(item, preview: preview)
    }
    var parts: [(text: NSAttributedString, x: CGFloat)] = []
    var width: CGFloat = 0
    var tag: (NSColor, CGFloat)?
    var spoken: [String] = []
    let gap = vertical ? row.itemSpacing : compact.contentSpacing
    func append(_ text: String, font: NSFont, color: NSColor, slot: CGFloat = 0) {
      let run = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color])
      if width > 0 { width += gap }
      width += max(0, slot - run.size().width)
      parts.append((run, width))
      width += ceil(run.size().width)
    }
    let ink = selected ? colors.onAccent : colors.ink
    if state.candidateFormat.showsLabel {
      let label = preview ? "" : number(item) + (vertical ? "." : "")
      spoken.append(label)
      append(label, font: .monospacedDigitSystemFont(ofSize: vertical ? row.labelFontSize : compact.secondaryFontSize, weight: .medium),
             color: selected ? ink.withAlphaComponent(0.85) : colors.ink2, slot: vertical ? 0 : geometry.labelSlotWidth)
    }
    if item.comment == "置顶" {
      spoken.append("已置顶")
      append("📌", font: .systemFont(ofSize: 10), color: ink)
    }
    spoken.append(item.text)
    append(item.text, font: state.candidateFont.nativeFont(size: vertical ? row.candidateFontSize : compact.candidateFontSize), color: ink)
    if vertical ? state.candidateFormat.showsComment : state.showsCompactComment(for: item),
       let note = item.comment, !note.isEmpty, note != "置顶" {
      spoken.append(note)
      append(note, font: .systemFont(ofSize: vertical ? row.commentFontSize : compact.secondaryFontSize),
             color: selected ? ink.withAlphaComponent(0.82) : colors.ink3)
    }
    if !preview, let source = item.provenance {
      spoken.append("来源 \(source.displayName)\(source.needsConfirmation ? "，需确认" : "")")
      tag = (selected ? ink.withAlphaComponent(0.2) : source.color.withAlphaComponent(0.16), compact.provenance.horizontalPadding)
      width += compact.provenance.horizontalPadding
      append(source.displayName, font: .systemFont(ofSize: compact.provenance.fontSize, weight: .semibold), color: selected ? ink : source.color)
    }
    control.setAccessibilityLabel(preview ? item.text : spoken.joined(separator: " "))
    let padding = vertical ? row.horizontalPadding : compact.horizontalPadding
    let height = vertical ? row.verticalPadding : compact.verticalPadding
    let contentHeight = ceil(parts.map { $0.text.size().height }.max() ?? 0)
    control.setFrameSize(NSSize(width: ceil(width + padding * 2 + (tag?.1 ?? 0)), height: contentHeight + height * 2))
    control.drawContent = { bounds in
      for (index, part) in parts.enumerated() {
        let size = part.text.size()
        let origin = NSPoint(x: padding + part.x, y: (bounds.height - size.height) / 2)
        if let tag, index == parts.count - 1 {
          let rect = NSRect(origin: origin, size: size).insetBy(dx: -tag.1, dy: -compact.provenance.verticalPadding)
          tag.0.setFill()
          NSBezierPath(roundedRect: rect, xRadius: compact.provenance.cornerRadius, yRadius: compact.provenance.cornerRadius).fill()
        }
        part.text.draw(at: origin)
      }
    }
    if selected { control.decorate(colors.accent, radius: geometry.selectionRadius) }
    if preview { control.alphaValue = 0.75 }
    control.contextMenu = { [weak self] in self?.menu(for: item) }
    return control
  }

  private func select(_ item: CandidateViewModel, preview: Bool) {
    if let onSelectToken {
      onSelectToken(item.token)
    } else if preview {
      onSelectAbsolute?(item.id)
    } else {
      onSelect(item.id)
    }
  }

  private func menu(for item: CandidateViewModel) -> NSMenu? {
    let menu = NSMenu()
    if canPin?(item.text) == true {
      menu.addItem(OwlPanelMenuItem(item.comment == "置顶" ? "取消置顶" : "置顶此候选") { [weak self] in self?.onPin?(item.text) })
    }
    if !item.token.isAbsolute && item.text.unicodeScalars.count > 1 {
      menu.addItem(OwlPanelMenuItem("删除候选") { [weak self] in self?.onRemove?(item.token) })
    }
    return menu.items.isEmpty ? nil : menu
  }

  private func addChevron(x: CGFloat, y: CGFloat, size: CGFloat, _ colors: OwlNativePalette) {
    let toggle = button("", NSRect(x: x, y: y, width: size, height: size), id: OwlAccessibilityID.CandidatePanel.expandToggle,
                        value: state.isExpanded ? "expanded" : "collapsed", help: state.isExpanded ? "收起候选" : "展开候选") { [weak self] in
      guard let self else { return }
      self.state.isExpanded.toggle()
      self.render()
      self.onToggleExpand?()
    }
    toggle.symbol(state.isExpanded ? "chevron.up" : "chevron.down")
    toggle.contentTintColor = colors.ink3
  }

  private func addPages(x: CGFloat, center: CGFloat, _ dots: OwlCandidatePanelGeometry.PageDots, _ colors: OwlNativePalette) -> CGFloat {
    var position = x
    let size = dots.hitSize
    func dot(_ id: String, _ name: String, up: Bool?) {
      let rect = NSRect(x: position, y: center - size / 2, width: size, height: size)
      if let up {
        let control = button("●", rect, id: id, help: name) { [weak self] in self?.onPage(up) }
        control.font = .systemFont(ofSize: dots.dotDiameter + 2)
        control.contentTintColor = colors.ink3
      } else {
        let field = label("●", rect, font: .systemFont(ofSize: dots.dotDiameter + 2), color: colors.accent, id: id, value: "\(state.page + 1)")
        field.alignment = .center
        field.setAccessibilityLabel(name)
        field.frame.origin.y += 4
      }
      position += size
    }
    if state.hasPrevPage { dot(OwlAccessibilityID.CandidatePanel.pagePrevious, "上一页", up: true) }
    dot(OwlAccessibilityID.CandidatePanel.pageCurrent, "当前页", up: nil)
    if state.hasNextPage { dot(OwlAccessibilityID.CandidatePanel.pageNext, "下一页", up: false) }
    return position + dots.trailingPadding
  }
}
