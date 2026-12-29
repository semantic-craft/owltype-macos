//
//  OwlVerificationReceiptCard.swift
//  法墨输入法 (Owltype) — 核验回执卡渲染 (issue #135, 方案三「朱印」HIG 定稿)
//
//  纯渲染层：NSPanel + AppKit 按原型 HIG 标注绘制（卡宽 460 / 圆角 12 / 内距 16 /
//  印章 56×56 · 2.5pt 描边 / 行高 24 / 图标钮 24×24 / 按钮高 22 / SF Mono 11 徽标）。
//  一切状态与动作在 OwlVerificationReceiptModel；跳库/剪贴板纪律也在模型层。
//  键盘走查：↑↓ 选锚点 / ⏎ 联网核验 / ⌘C 复制回执 / esc 关闭；焦点环；respect reduce motion。
//

import AppKit

// MARK: - 面板与控制器

// 回执卡浮窗：nonactivating（不激活 Owltype 也可成 key 接键盘）。esc/↑↓/⏎ 走 keyDown，
// ⌘C 走 performKeyEquivalent（命令键事件不会落进 keyDown）。
// Opts out of OwlFloatingPanel because keyboard navigation (↑↓/⏎/esc) and ⌘C require key focus.
// swiftlint:disable:next owl_floating_panel_subclass
final class OwlVerificationReceiptPanel: NSPanel {
  weak var receiptModel: OwlVerificationReceiptModel?

  override var canBecomeKey: Bool { true }
  override var canBecomeMain: Bool { false }

  override func keyDown(with event: NSEvent) {
    guard let model = receiptModel else { return super.keyDown(with: event) }
    switch event.keyCode {
    case 53: model.requestClose()          // esc
    case 125: model.moveFocus(1)           // ↓
    case 126: model.moveFocus(-1)          // ↑
    case 36, 76: model.verifyFocused()     // ⏎
    default: super.keyDown(with: event)
    }
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if event.modifierFlags.contains(.command),
       event.charactersIgnoringModifiers?.lowercased() == "c",
       let model = receiptModel {
      model.copyReceipt()
      return true
    }
    return super.performKeyEquivalent(with: event)
  }
}

/// 内容随状态流长高（子卡展开/收起）；顶左角钉住、向下生长，越界时贴屏收敛。
@MainActor
final class OwlVerificationReceiptController {
  static let shared = OwlVerificationReceiptController()

  private var panel: OwlVerificationReceiptPanel?
  private var model: OwlVerificationReceiptModel?
  private var topLeft: NSPoint = .zero

  /// 划词菜单「来源核验」入口：抽锚点（案号闸）→ 建模型 → 弹卡。
  func show(selectedText: String, anchorBounds: NSRect?) {
    close()
    let anchors = OwlVerificationReceiptModel.admittedAnchors(
      from: selectedText,
      currentYear: Calendar.current.component(.year, from: Date()))
    let model = OwlVerificationReceiptModel(
      selectedText: selectedText,
      anchors: anchors,
      onlineVerifyAvailable: OwlSourceVerificationService.isOnlineVerifyAvailable(),
      verifier: { try await OwlSourceVerificationService.shared.verifyStructured($0) },
      onClose: { [weak self] in self?.close() })
    self.model = model

    let panel = OwlVerificationReceiptPanel(
      contentRect: NSRect(x: 0, y: 0, width: 492, height: 200),
      styleMask: [.nonactivatingPanel, .fullSizeContentView],
      backing: .buffered,
      defer: false)
    panel.isReleasedWhenClosed = false
    panel.isFloatingPanel = true
    panel.level = .popUpMenu
    panel.titleVisibility = .hidden
    panel.titlebarAppearsTransparent = true
    panel.hasShadow = true
    panel.isOpaque = false
    panel.backgroundColor = .clear
    panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    panel.receiptModel = model

    let receipt = OwlVerificationReceiptView(model: model) { [weak self] size in self?.resize(to: size) }
    panel.contentView = receipt
    self.panel = panel

    let size = receipt.fittingSize
    topLeft = Self.preferredTopLeft(for: anchorBounds, size: size)
    panel.setContentSize(size)
    panel.setFrameTopLeftPoint(topLeft)
    panel.makeKeyAndOrderFront(nil)
  }

  func close() {
    model?.cancelAll()
    model = nil
    panel?.receiptModel = nil
    panel?.orderOut(nil)
    panel = nil
  }

  private func resize(to size: NSSize) {
    guard let panel else { return }
    let visible = panel.screen?.visibleFrame
      ?? NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
    var origin = topLeft
    // 向下长出屏 → 抬高顶边；仍不够就贴顶。
    if origin.y - size.height < visible.minY {
      origin.y = min(visible.minY + size.height + 8, visible.maxY - 8)
    }
    panel.setContentSize(size)
    panel.setFrameTopLeftPoint(origin)
  }

  /// 原型锚定：卡顶左角贴在选区尾部右下（sel.right+10, sel.bottom-6），出屏则贴边收敛。
  static func preferredTopLeft(for bounds: NSRect?, size: NSSize) -> NSPoint {
    let mouse = NSEvent.mouseLocation
    let anchor = bounds ?? NSRect(x: mouse.x, y: mouse.y, width: 0, height: 0)
    let screen = NSScreen.screens.first { $0.frame.intersects(anchor) || $0.frame.contains(mouse) } ?? NSScreen.main
    let visible = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)

    var x = anchor.maxX + 10
    var top = anchor.minY + 6
    if x + size.width > visible.maxX - 8 { x = visible.maxX - size.width - 8 }
    x = max(x, visible.minX + 8)
    if top - size.height < visible.minY + 8 { top = min(visible.minY + size.height + 8, visible.maxY - 8) }
    top = min(top, visible.maxY - 8)
    return NSPoint(x: x, y: top)
  }
}

// MARK: - 语义色（原型色板：已核绿 / 搜不到橙 / 疑似杜撰红）

private struct OwlReceiptSemantics {
  let successColor: NSColor
  let warn: NSColor
  let bad: NSColor

  init(appearance: NSAppearance) {
    if appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua {
      successColor = owlColor(hex: "5CB985")
      warn = owlColor(hex: "D98B4A")
      bad = owlColor(hex: "E06A72")
    } else {
      successColor = owlColor(hex: "2E7D4F")
      warn = owlColor(hex: "B45B12")
      bad = owlColor(hex: "B4232C")
    }
  }
}

// MARK: - 主视图

final class OwlVerificationReceiptView: OwlPanelView {
  private let model: OwlVerificationReceiptModel
  private let jumpMenu = OwlVerifyJumpMenuController()
  private var list: NSScrollView?
  private var lastFocus: Int?
  var onSizeChange: ((NSSize) -> Void)?

  init(model: OwlVerificationReceiptModel, onSizeChange: ((NSSize) -> Void)? = nil) {
    self.model = model
    super.init(frame: .zero)
    refreshColors()
    self.onSizeChange = onSizeChange
    observe(model.objectWillChange) { $0.refreshColors() }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func refreshColors() {
    let previous = fittingSize
    let offset = list?.contentView.bounds.origin ?? .zero
    clearContent()
    let colors = palette
    let card = OwlPanelView()
    let edge = colors.ink3.withAlphaComponent(0.35)
    card.decorate(colors.card, radius: 12, border: edge)
    let active = model.hasOutcome && !model.isBusy
    let stripe = NSView()
    stripe.decorate(colors.accent)
    card.place(stripe, 0, 0, 460, 3)
    let seal = card.button("法 墨\n核 讫", NSRect(x: 16, y: 16, width: 56, height: 56), id: OwlAccessibilityID.VerificationReceipt.seal, value: active ? "ready" : "pending",
                           help: active ? "复制核验回执" : "核验未完成") { [model] in if active { model.copyReceipt() } }
    seal.cell?.wraps = true
    seal.font = .owlSerif(size: 17, weight: .bold)
    seal.contentTintColor = active ? colors.accent : colors.ink3
    seal.decorate(.clear, radius: 7, border: active ? colors.accent : colors.ink3)
    seal.layer?.borderWidth = 2.5
    seal.frameCenterRotation = -8
    card.label("核 验 回 执", NSRect(x: 86, y: 14, width: 300, height: 23), font: .owlSerif(size: 15, weight: .bold), color: colors.ink)
    card.label(model.subtitle, NSRect(x: 86, y: 37, width: 334, height: 18), color: colors.ink2)
    card.label(model.sealHint, NSRect(x: 86, y: 56, width: 334, height: 18), color: colors.ink3)
    card.button("", NSRect(x: 420, y: 12, width: 24, height: 24), id: OwlAccessibilityID.VerificationReceipt.close, help: "关闭核验回执", action: model.requestClose).symbol("xmark")
    let quote = card.label("“\(OwlVerificationQueryRouter.normalizeSelection(model.selectedText))”", NSRect(x: 24, y: 84, width: 420, height: 36),
                           font: .owlSerif(size: 12.5, weight: .regular), color: colors.ink2)
    quote.maximumNumberOfLines = 2
    quote.lineBreakMode = .byWordWrapping
    let rule = NSView()
    rule.decorate(colors.accent.withAlphaComponent(0.25))
    card.place(rule, 16, 84, 3, 32)

    let document = OwlPanelView()
    var y: CGFloat = 0
    if model.isBusy {
      document.label("待核清单     正在联网核验…", NSRect(x: 6, y: 5, width: 325, height: 22), color: colors.ink)
      document.button("取消", NSRect(x: 342, y: 0, width: 64, height: 26), id: OwlAccessibilityID.VerificationReceipt.cancelAll, action: model.cancelAll).style(colors)
      y += 34
    }
    if model.anchors.isEmpty {
      document.label("未抽取到可核锚点；可用下方按钮对整段选区跳库核对。", NSRect(x: 5, y: y + 4, width: 410, height: 22), color: colors.ink2)
      y += 32
    }
    var focusRect = NSRect.zero
    for (index, anchor) in model.indexedAnchors {
      let focused = index == model.focusedIndex
      let row = makeRow(anchor, focused: focused, colors: colors)
      document.place(row, 0, y, 414, row.fittingSize.height)
      if focused { focusRect = row.frame }
      y += row.frame.height + 3
    }
    document.measure(414, y)
    let visible = window?.screen?.visibleFrame.height ?? NSScreen.main?.visibleFrame.height ?? 900
    let height = min(y, 430, max(72, visible - 286))
    list = card.scroll(document, NSRect(x: 16, y: 124, width: 428, height: height))
    document.scroll(offset)
    if lastFocus != model.focusedIndex { document.scrollToVisible(focusRect) }
    lastFocus = model.focusedIndex
    y = height + 132
    if active {
      let summary = "已核 \(model.verifiedCount) · 待核 \(model.pendingCount) · 疑似杜撰 \(model.suspectedCount)"
      let value = "verified:\(model.verifiedCount),pending:\(model.pendingCount),suspected:\(model.suspectedCount)"
      card.label(summary, NSRect(x: 16, y: y, width: 412, height: 22), color: colors.ink2, id: OwlAccessibilityID.VerificationReceipt.summaryCounts, value: value)
      y += 26
      card.button("复制核验摘要", NSRect(x: 16, y: y, width: 140, height: 26), id: OwlAccessibilityID.VerificationReceipt.copySummary, action: model.copyReceipt).style(colors, primary: true)
    } else if model.onlineVerifyAvailable {
      let verify = card.button("一键联网核验全部", NSRect(x: 16, y: y, width: 140, height: 26), id: OwlAccessibilityID.VerificationReceipt.verifyAll, action: model.verifyAll)
      verify.style(colors, primary: true)
      verify.isEnabled = !model.isBusy
    }
    card.button("一键打开核验（百度学术 + 北大法宝）", NSRect(x: 164, y: y, width: 280, height: 26),
                id: OwlAccessibilityID.VerificationReceipt.openAllManual, action: model.openAllForManualVerify).style(colors)
    y += 38
    card.label("↑ ↓  选锚点       ⏎  联网核验       ⌘C  复制回执       esc  关闭", NSRect(x: 16, y: y, width: 428, height: 20),
               font: .systemFont(ofSize: 11), color: colors.ink2)
    if let toast = model.toastText {
      let field = card.label(toast, NSRect(x: 48, y: y - 6, width: 364, height: 26), color: colors.onAccent)
      field.alignment = .center
      field.decorate(colors.accent, radius: 12)
    }
    place(card, 16, 16, 460, y + 32)
    measure(492, y + 64)
    if fittingSize != previous { onSizeChange?(fittingSize) }
  }

  private func makeRow(_ anchor: OwlVerificationAnchor, focused: Bool, colors: OwlNativePalette) -> OwlPanelView {
    let row = OwlPanelView()
    let state = model.state(for: anchor)
    let verified = state.isVerified
    let colorsByState = OwlReceiptSemantics(appearance: effectiveAppearance)
    row.decorate(focused ? colors.card2 : .clear, radius: 8, border: focused ? colors.accent.withAlphaComponent(0.55) : nil)
    let badge = row.button(verified ? "[已核]" : "[待核]", NSRect(x: 6, y: 5, width: 56, height: 23),
                           id: OwlAccessibilityID.VerificationReceipt.anchorStatus(anchor.id), value: verified ? "verified" : "pending",
                           help: verified ? "已核" : "待核，点击联网核验") { [model] in if !verified { model.verify(anchor) } }
    badge.decorate(verified ? colorsByState.successColor : colors.accent, radius: 5)
    badge.contentTintColor = .white
    let name = row.label(anchor.label, NSRect(x: 66, y: 8, width: 144, height: 20), font: .systemFont(ofSize: 13, weight: .semibold), color: colors.ink)
    name.toolTip = anchor.label
    row.label(anchor.kind.badgeLabel, NSRect(x: 210, y: 9, width: 59, height: 18), font: .systemFont(ofSize: 11), color: colors.ink2)
    if model.copiedAnchorID == anchor.id {
      row.label("已复制", NSRect(x: 268, y: 9, width: 48, height: 18), font: .systemFont(ofSize: 11), color: colors.accent)
    }
    func icon(_ x: CGFloat, _ symbol: String, _ help: String, _ id: String, _ action: @escaping () -> Void) {
      row.button("", NSRect(x: x, y: 4, width: 26, height: 25), id: id, help: help, action: action).symbol(symbol)
    }
    if state.isPending && state != .loading {
      if model.onlineVerifyAvailable {
        icon(320, "globe", "联网核验…", OwlAccessibilityID.VerificationReceipt.anchorVerify(anchor.id)) { [model] in model.verify(anchor) }
      }
      icon(350, "doc.on.doc", "复制检索词", OwlAccessibilityID.VerificationReceipt.anchorCopyQuery(anchor.id)) { [model] in model.copyQuery(anchor) }
    }
    icon(380, "arrow.up.forward.square", "跳库核对（法宝 / 知网 / 裁判文书网…）", OwlAccessibilityID.VerificationReceipt.anchorJump(anchor.id)) { [model, jumpMenu] in
      jumpMenu.present(groups: model.jumpGroups(for: anchor), at: NSEvent.mouseLocation) { item in model.open(item.route) }
    }
    let menu = NSMenu()
    for group in model.jumpGroups(for: anchor) {
      menu.addItem(.sectionHeader(title: group.title))
      for item in group.items { menu.addItem(OwlPanelMenuItem(item.title) { [model] in model.open(item.route) }) }
    }
    menu.addItem(.separator())
    menu.addItem(OwlPanelMenuItem("复制检索词") { [model] in model.copyQuery(anchor) })
    row.menu = menu
    var y: CGFloat = 34
    switch state {
    case .idle: break
    case .loading:
      row.label("正在联网核验…", NSRect(x: 16, y: y + 3, width: 230, height: 20), color: colors.ink2)
      row.button("取消", NSRect(x: 260, y: y, width: 64, height: 26), id: OwlAccessibilityID.VerificationReceipt.anchorCancel(anchor.id)) { [model] in model.cancel(anchor) }
      y += 30
    default:
      y = details(in: row, anchor: anchor, state: state, colors: colors, semantic: colorsByState)
    }
    row.measure(414, y)
    return row
  }

  private func details(in row: OwlPanelView, anchor: OwlVerificationAnchor, state: OwlAnchorVerifyState,
                       colors: OwlNativePalette, semantic: OwlReceiptSemantics) -> CGFloat {
    var y: CGFloat = 34
    if case .error = state {
      // Network failures always expose the manual routes.
    } else {
      let open = model.isExpanded(anchor)
      let title = state == .notFound ? "未能核实 · 手动查验建议" : "已核详情 · 来源信息"
      let toggle = row.button((open ? "▾ " : "▸ ") + title, NSRect(x: 10, y: y, width: 390, height: 24),
                              id: OwlAccessibilityID.VerificationReceipt.anchorDisclosure(anchor.id), value: open ? "expanded" : "collapsed") { [model] in
        model.toggleDetails(anchor)
      }
      toggle.alignment = .left
      toggle.contentTintColor = colors.accent
      y += 28
      if !open { return y }
    }
    func line(_ text: String, _ color: NSColor, lines: Int = 1) {
      let height = CGFloat(lines * 18)
      let field = row.label(text, NSRect(x: 14, y: y, width: 386, height: height), color: color)
      field.maximumNumberOfLines = lines
      field.lineBreakMode = lines > 1 ? .byWordWrapping : .byTruncatingTail
      field.toolTip = text
      y += height + 3
    }
    switch state {
    case .success(let source), .confirmed(let source):
      line("已找到可核来源", semantic.successColor)
      if let snippet = source.snippet, !snippet.isEmpty { line(snippet, colors.ink, lines: 4) }
      if let url = OwlExternalLinkPolicy.safeWebURL(source.url) {
        let link = row.button(source.url, NSRect(x: 14, y: y, width: 386, height: 22), help: source.url) { [model] in
          model.open(OwlVerificationRoute(kind: .deepLink, source: .manual, query: "", url: url))
        }
        link.alignment = .left
        link.contentTintColor = colors.accent
        y += 25
      } else {
        line(source.url, colors.ink2)
      }
      line("来源：\(source.provider) · 联网核验", colors.ink2)
      if case .success = state {
        let confirm = row.button("确认[已核]", NSRect(x: 14, y: y, width: 110, height: 24), id: OwlAccessibilityID.VerificationReceipt.anchorConfirm(anchor.id)) { [model] in model.confirm(anchor) }
        confirm.decorate(semantic.successColor, radius: 6)
        confirm.contentTintColor = .white
        row.button("不对，手动查", NSRect(x: 132, y: y, width: 112, height: 24),
                   id: OwlAccessibilityID.VerificationReceipt.anchorManualFallback(anchor.id)) { [model] in model.manualFallback(anchor) }.style(colors)
        y += 30
      }
      line("跳库复核：", colors.ink2)
    case .notFound:
      if anchor.kind == .law {
        line("疑似杜撰 · 待核", semantic.bad)
        line("法条权威齐全，联网搜不到该条号——高度可疑（常见于 AI 杜撰）。请用下列来源手动核对。", colors.ink, lines: 2)
      } else {
        line("未能通过联网核实", semantic.warn)
        line("搜不到 ≠ 不存在。建议使用下列来源手动查验（深链跳转，在你自己的浏览器中核对）：", colors.ink, lines: 2)
      }
    case .error(let message):
      line("联网核验暂不可用", semantic.bad)
      line(message, colors.ink2, lines: 2)
      line("手动查验：", colors.ink2)
    default: break
    }
    return addChips(to: row, at: y, anchor: anchor, colors: colors)
  }

  private func addChips(to row: NSView, at top: CGFloat, anchor: OwlVerificationAnchor, colors: OwlNativePalette) -> CGFloat {
    var y = top
    var x: CGFloat = 14
    for item in model.manualChipItems(for: anchor) {
      let chip = row.button(item.title + " ↗", .zero) { [model] in model.open(item.route) }
      let width = min(380, ceil(chip.intrinsicContentSize.width) + 16)
      if x + width > 402 { x = 14; y += 28 }
      row.place(chip, x, y, width, 24)
      chip.style(colors)
      x += width + 5
    }
    return y + 30
  }
}
