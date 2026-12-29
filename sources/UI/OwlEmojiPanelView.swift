import AppKit

final class OwlEmojiPanelView: OwlPanelView {
  private let onPick: (String) -> Void
  private let onClose: () -> Void
  private var category: OwlEmojiCategory = .recent
  private var picked = ""
  private var recents = OwlEmojiRecents.current()
  private var grid: NSScrollView?
  private var toast: NSTextField?

  init(onPick: @escaping (String) -> Void, onClose: @escaping () -> Void) {
    self.onPick = onPick
    self.onClose = onClose
    super.init(frame: .zero)
    measure(372, 318)
    refreshColors()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func cancelOperation(_ sender: Any?) { onClose() }

  override func refreshColors() {
    let offset = grid?.contentView.bounds.origin ?? .zero
    clearContent()
    let colors = palette
    decorate(colors.card, radius: 14, border: colors.accentDeep.withAlphaComponent(0.16))
    label("表情符号", NSRect(x: 12, y: 14, width: 180, height: 22), font: .systemFont(ofSize: 13, weight: .semibold), color: colors.ink2)
    button("", NSRect(x: 334, y: 9, width: 26, height: 26), id: OwlAccessibilityID.EmojiPanel.close, help: "关闭", action: onClose).symbol("xmark")
    for (index, tab) in OwlEmojiCategory.allCases.enumerated() {
      let selected = category == tab
      let rect = NSRect(x: 8 + index * 71, y: 39, width: 71, height: 31)
      let control = button(tab.glyph + " " + tab.label, rect, id: OwlAccessibilityID.EmojiPanel.categoryTab(tab.id),
                           value: selected ? "selected" : "unselected", help: tab.label) { [weak self] in
        self?.category = tab
        self?.grid = nil
        self?.refreshColors()
      }
      control.contentTintColor = selected ? colors.accent : colors.ink2
      if selected {
        let bar = NSView()
        bar.decorate(colors.accent)
        place(bar, rect.minX, rect.maxY, rect.width, 2)
      }
    }
    let items = category == .recent ? OwlEmojiRecents.glyphs() : OwlEmojiData.items(for: category)
    let document = OwlPanelView()
    var y: CGFloat = 6
    if items.isEmpty {
      document.label("最近还没有用过的符号", NSRect(x: 0, y: 44, width: 352, height: 20), color: colors.ink3).alignment = .center
      y = 100
    }
    let narrow = items.filter { !$0.wide }
    for (index, glyph) in narrow.enumerated() {
      let rect = NSRect(x: CGFloat(index % 7 * 50), y: y + CGFloat(index / 7 * 43), width: 47, height: 40)
      addGlyph(glyph, to: document, rect: rect, colors: colors)
    }
    y += CGFloat((narrow.count + 6) / 7 * 43)
    for glyph in items where glyph.wide {
      addGlyph(glyph, to: document, rect: NSRect(x: 0, y: y, width: 340, height: 32), colors: colors)
      y += 35
    }
    document.measure(350, y + 6)
    grid = scroll(document, NSRect(x: 11, y: 75, width: 350, height: category == .recent ? 237 : 200))
    document.scroll(offset)
    if category != .recent {
      label("最近", NSRect(x: 10, y: 287, width: 32, height: 20), color: colors.ink3)
      let strip = OwlPanelView()
      var x: CGFloat = 0
      for char in recents.filter({ $0.count <= 3 }).prefix(12) {
        let cell = strip.button(char, NSRect(x: x, y: 0, width: 26, height: 26), id: OwlAccessibilityID.EmojiPanel.recentGlyph(char), help: char) { [weak self] in self?.pick(char) }
        cell.font = .systemFont(ofSize: 16)
        x += 28
      }
      strip.measure(x, 26)
      let recent = scroll(strip, NSRect(x: 46, y: 282, width: 314, height: 28))
      recent.hasVerticalScroller = false
      recent.hasHorizontalScroller = true
    }
  }

  private func addGlyph(_ glyph: OwlGlyph, to document: NSView, rect: NSRect, colors: OwlNativePalette) {
    let selected = picked == glyph.char
    let cell = document.button(glyph.char, rect, id: OwlAccessibilityID.EmojiPanel.glyph(glyph.char), value: selected ? "selected" : "unselected",
                               help: glyph.keywords.isEmpty ? glyph.char : glyph.keywords) { [weak self] in self?.pick(glyph.char) }
    cell.font = glyph.wide ? .monospacedSystemFont(ofSize: 13, weight: .regular) : .systemFont(ofSize: glyph.char.count > 1 ? 17 : 21)
    if glyph.wide { cell.alignment = .left }
    if selected { cell.decorate(colors.accent.withAlphaComponent(0.14), radius: 9, border: colors.accent) }
  }

  private func pick(_ char: String) {
    picked = char
    recents = OwlEmojiRecents.push(char)
    onPick(char)
    refreshColors()
    let field = label(" 已选择 \(char) ", .zero, color: palette.onAccent, id: OwlAccessibilityID.EmojiPanel.toast, value: char)
    field.alignment = .center
    let width = min(350, field.intrinsicContentSize.width + 18)
    place(field, (372 - width) / 2, 280, width, 24)
    field.decorate(palette.accent, radius: 12)
    toast = field
    DispatchQueue.main.asyncAfter(deadline: .now() + 1.1) { [weak self, weak field] in
      field?.removeFromSuperview()
      if self?.toast === field { self?.toast = nil }
    }
  }
}
