import AppKit

final class OwlSettingsView: NSSplitView, OwlFormStyleProviding, NSOutlineViewDataSource, NSOutlineViewDelegate, NSSplitViewDelegate {
  private let session: OwlSettingsSession
  private let host: OwlSettingsHost
  private let outline = NSOutlineView()
  private let pages = OwlSettingsPage.visibleCases
  private let detail = NSView()
  private var current: OwlSettingsPage?
  private let observation = OwlSettingsObservation()
  private(set) var formStyle: OwlFormStyle?
  private var footer = OwlForm.note("")

  override var fittingSize: NSSize { NSSize(width: 900, height: 660) }

  init(session: OwlSettingsSession, host: OwlSettingsHost) {
    self.session = session
    self.host = host
    super.init(frame: NSRect(x: 0, y: 0, width: 900, height: 660))
    isVertical = true
    dividerStyle = .thin
    delegate = self
    setAccessibilityIdentifier(OwlAccessibilityID.Settings.window)
    let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("settings"))
    outline.addTableColumn(column)
    outline.outlineTableColumn = column
    outline.headerView = nil
    outline.style = .plain
    outline.indentationPerLevel = 0
    outline.rowHeight = 36
    outline.selectionHighlightStyle = .none
    outline.backgroundColor = .clear
    outline.delegate = self
    outline.dataSource = self
    let scroll = NSScrollView()
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.documentView = outline
    let title = OwlForm.label("法墨输入法")
    title.font = .boldSystemFont(ofSize: 17)
    footer = OwlForm.note(engineFooterText, OwlAccessibilityID.Settings.engineFooter)
    let sidebar = OwlForm.column([title, OwlForm.note("Owltype"), scroll, footer], inset: 12)
    sidebar.frame = NSRect(x: 0, y: 0, width: 200, height: 660)
    detail.frame = NSRect(x: 201, y: 0, width: 699, height: 660)
    addArrangedSubview(sidebar)
    addArrangedSubview(detail)
    setHoldingPriority(.defaultHigh, forSubviewAt: 0)
    adjustSubviews()
    refresh()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  func splitView(_ splitView: NSSplitView, constrainMinCoordinate proposedMinimumPosition: CGFloat, ofSubviewAt dividerIndex: Int) -> CGFloat { 184 }
  func splitView(_ splitView: NSSplitView, constrainMaxCoordinate proposedMaximumPosition: CGFloat, ofSubviewAt dividerIndex: Int) -> CGFloat { 230 }

  func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int { item == nil ? pages.count : 0 }
  func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool { false }
  func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any { pages[index].rawValue as NSString }
  func outlineView(_ outlineView: NSOutlineView, shouldSelectItem item: Any) -> Bool { false }

  func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
    guard let key = item as? String, let page = OwlSettingsPage(rawValue: key) else { return nil }
    let button = OwlForm.choice(page.title, page == session.selectedPage, OwlAccessibilityID.Settings.sidebar(key)) { [weak self] in
      self?.session.selectedPage = page
    }
    button.bezelStyle = .flexiblePush
    button.sidebarItem = true
    button.isBordered = false
    button.alignment = .left
    button.image = NSImage(systemSymbolName: page.symbol, accessibilityDescription: nil)
    button.imagePosition = .imageLeading
    button.imageHugsTitle = true
    button.font = .systemFont(ofSize: 14, weight: .medium)
    return button
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    let center = NSWorkspace.shared.notificationCenter
    let name = NSWorkspace.accessibilityDisplayOptionsDidChangeNotification
    center.removeObserver(self, name: name, object: nil)
    observation.cancel()
    guard window != nil else { return }
    center.addObserver(self, selector: #selector(refreshStyle), name: name, object: nil)
    observation.start { [weak self] in self?.refresh() }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    if window != nil { refreshStyle() }
  }

  @objc private func refreshStyle() {
    let theme = host.panel.skin.theme
    let style = OwlFormStyle(theme: theme, palette: theme.palette(for: effectiveAppearance),
                             reduceTransparency: NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency)
    guard formStyle != style || window?.backgroundColor != style.palette.card2 else { return }
    formStyle = style
    window?.backgroundColor = style.palette.card2
    for view in arrangedSubviews {
      view.wantsLayer = true
      view.layer?.backgroundColor = (view === detail ? style.palette.card2 : style.palette.card).cgColor
    }
    style.apply(to: self)
    if let sheet = window?.attachedSheet?.contentView { style.apply(to: sheet) }
  }

  private func refresh() {
    let appearance = host.panel.resolvedAppearance(host.panel.appearance)
    if window?.appearance?.name != appearance?.name { window?.appearance = appearance }
    refreshStyle()
    footer.stringValue = engineFooterText
    let page = session.selectedPage
    if current != page {
      current = page
      outline.reloadData()
      detail.subviews.forEach { $0.removeFromSuperview() }
      let view = makePage(page)
      view.frame = detail.bounds
      view.autoresizingMask = [.width, .height]
      detail.addSubview(view)
      formStyle?.apply(to: view)
    }
  }

  // Keep this switch exhaustive when adding a sidebar destination.
  private func makePage(_ page: OwlSettingsPage) -> NSView {
    switch page {
    case .keyboard, .shortcuts: return OwlKeyboardPage(host: host, variant: page == .keyboard ? .keyboard : .shortcuts)
    case .appearance: return OwlAppearancePage(host: host)
    case .quickSend: return OwlTemplatePage(defaults: host.defaults) { [host] in host.perform(.templatesChanged) }
    case .clipboard: return OwlClipboardPage(defaults: host.defaults)
    case .project, .ai: return page == .project ? OwlSkillsPage(host: host) : OwlAIPage(host: host)
    case .agent: return OwlAgentPage(defaults: host.defaults)
    case .skin: return OwlSkinPage(host: host)
    case .diagnostics: return OwlDiagnosticsPage()
    case .about: return OwlAboutPage(state: session, host: host)
    case .schemes: return schemesPage()
    }
  }

  private func schemesPage() -> NSView {
    let view = OwlSettingsPageView()
    view.observeSettings { [weak view, session, host] in
      var rows: [NSView] = session.schemas.map { schema in
        OwlForm.choice("\(schema.name) · \(schema.id)", session.currentSchemaId == schema.id,
                       OwlAccessibilityID.Settings.schemaRow(schema.id)) { [session, host] in
          OwlSettingsActions.selectSchemaRow(schema, currentSchemaID: session.currentSchemaId, onSelectSchema: host.selectSchema)
        }
      }
      if rows.isEmpty { rows.append(OwlForm.note("未找到已安装方案，请先应用配置改动。")) }
      view?.displayCards([OwlForm.card("方案切换", rows)])
    }
    return view
  }

  private var engineFooterText: String {
    let version = session.engineVersion.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !version.isEmpty else { return "Rust 引擎" }
    let prefix = "msime-rust-"
    if version.hasPrefix(prefix) {
      return "msime-rust · v\(version.dropFirst(prefix.count))"
    }
    return "Rust 引擎 · \(version)"
  }

  nonisolated static func candidatePageSizeApplyStatusMessage(deploySucceeded: Bool) -> String {
    if deploySucceeded { return "候选个数已生效。" }
    return "应用失败，候选个数未生效，请查看诊断日志。"
  }
}

private final class OwlAppearancePage: OwlSettingsPageView {
  let host: OwlSettingsHost
  private var isApplyingCandidatePageSize = false
  private var candidatePageSizeApplyStatus: String?

  init(host: OwlSettingsHost) {
    self.host = host
    super.init()
    observeSettings { [weak self] in self?.reload() }
  }

  private func reload() {
    let panel = host.panel
    var items: [NSView] = []
    items.append(OwlForm.label("排列方向"))
    items.append(OwlForm.segments(panel.orientation,
      options: [("自动", .auto), ("横排", .horizontal), ("竖排", .vertical), ("多行", .scroll)],
      id: OwlAccessibilityID.Appearance.orientation,
      optionID: { OwlAccessibilityID.Appearance.orientationOption($0.rawValue) }, action: { [weak self, host] in host.editPanel(.orientation($0)); self?.reload() }))
    if panel.orientation == .scroll {
      items.append(OwlForm.label("后续页数"))
      items.append(OwlForm.segments(panel.scrollRows,
        options: [("跟 1 页", 1), ("跟 2 页", 2), ("跟 3 页", 3), ("跟 4 页", 4)],
        id: OwlAccessibilityID.Appearance.scrollRows,
        optionID: { OwlAccessibilityID.Appearance.scrollRowsOption($0) }, action: { [host] in host.editPanel(.scrollRows($0)) }))
    }
    items.append(OwlForm.label("候选字体"))
    items.append(OwlForm.segments(panel.candidateFont.selection,
      options: [("默认", .default), ("衬线", .serif), ("圆体", .rounded), ("Noto Serif SC", .notoSerifSC), ("Maple Mono", .mapleMono)],
      id: OwlAccessibilityID.Appearance.font,
      optionID: { OwlAccessibilityID.Appearance.fontOption($0.rawValue) }, action: { [weak self, host] in host.editPanel(.font($0)); self?.reload() }))
    if let missing = panel.candidateFont.unavailableSelection {
      let maple = missing == .mapleMono
      items.append(OwlForm.note("字体未安装，暂用系统字体。下载后双击字体文件安装。"))
      items.append(OwlForm.button(maple ? "下载 Maple Mono CN 字体包" : "下载 Noto Serif SC 字体",
                                  maple ? OwlAccessibilityID.Appearance.downloadMapleMono : OwlAccessibilityID.Appearance.downloadNotoSerifSC) {
        NSWorkspace.shared.open(maple ? OwlCandidateFontSelection.mapleMonoDownloadURL : OwlCandidateFontSelection.notoSerifSCDownloadURL)
      })
    }
    items.append(OwlForm.label("候选窗尺寸"))
    items.append(OwlForm.segments(panel.size,
      options: [("小", .small), ("中", .medium), ("大", .large), ("特大", .extraLarge)],
      id: OwlAccessibilityID.Appearance.fontSize,
      optionID: { OwlAccessibilityID.Appearance.fontSizeOption($0.rawValue) }, action: { [host] in host.editPanel(.size($0)) }))
    items.append(OwlForm.label("候选个数"))
    let pageSizes = OwlForm.segments(host.keyboard.pageSize,
      options: [("3", 3), ("4", 4), ("5", 5), ("6", 6), ("7", 7), ("8", 8), ("9", 9)],
      id: OwlAccessibilityID.Appearance.pageSize,
      optionID: { OwlAccessibilityID.Appearance.pageSizeOption($0) }, action: { [weak self] in self?.persistAndApplyCandidatePageSize($0) })
    pageSizes.arrangedSubviews.forEach { ($0 as? NSControl)?.isEnabled = !isApplyingCandidatePageSize }
    items.append(pageSizes)
    items.append(OwlForm.note(candidatePageSizeApplyStatus ?? "改后立即生效。", OwlAccessibilityID.Appearance.pageSizeStatus,
                              value: candidatePageSizeApplyStatus ?? "ready"))
    items.append(OwlForm.label("候选格式"))
    items.append(OwlForm.segments(panel.candidateFormat,
      options: [("标准", .full), ("隐藏注释", .noComment), ("仅候选", .candidateOnly)],
      id: OwlAccessibilityID.Appearance.candidateFormat,
      optionID: { OwlAccessibilityID.Appearance.candidateFormatOption($0.rawValue) }, action: { [host] in host.editPanel(.candidateFormat($0)) }))
    items.append(OwlForm.label("切换提示通知"))
    items.append(OwlForm.segments(panel.showNotificationsWhen,
      options: [("始终", .always), ("智能", .appropriate), ("从不", .never)],
      id: OwlAccessibilityID.Appearance.notifications,
      optionID: { OwlAccessibilityID.Appearance.notificationsOption($0.rawValue) }, action: { [host] in host.editPanel(.showNotificationsWhen($0)) }))
    items.append(OwlForm.toggle("候选条动画", read: { panel.animationsEnabled }, OwlAccessibilityID.Appearance.animations, action: { [host] in host.editPanel(.animationsEnabled($0)) }))
    items.append(OwlForm.toggle("候选窗显示输入串", read: { panel.showPreedit }, OwlAccessibilityID.Appearance.showPreedit, action: { [host] in host.editPanel(.showPreedit($0)) }))
    items.append(OwlForm.toggle("候选条翻页箭头", read: { panel.showPaging }, OwlAccessibilityID.Appearance.showPaging, action: { [host] in host.editPanel(.showPaging($0)) }))
    items.append(OwlForm.toggle("内嵌候选预览", read: { panel.inlineCandidate }, OwlAccessibilityID.Appearance.inlineCandidate, action: { [host] in host.editPanel(.inlineCandidate($0)) }))
    displayCards([OwlForm.card("候选显示", items)])
  }

  private func persistAndApplyCandidatePageSize(_ value: Int) {
    guard !isApplyingCandidatePageSize else { return }
    host.keyboard.pageSize = value
    applyCandidatePageSize()
  }

  private func applyCandidatePageSize() {
    guard !isApplyingCandidatePageSize else { return }
    isApplyingCandidatePageSize = true
    candidatePageSizeApplyStatus = "正在应用候选个数…"

    reload()
    DispatchQueue.main.async { [self] in
      do {
        // Saving and activation belong to the shared settings application.
        let succeeded = try host.applyKeyboardSettings(.config)
        candidatePageSizeApplyStatus = OwlSettingsView.candidatePageSizeApplyStatusMessage(deploySucceeded: succeeded)
      } catch {
        candidatePageSizeApplyStatus = "应用失败，候选个数未生效，请查看诊断日志：\(error.localizedDescription)"
      }
      isApplyingCandidatePageSize = false
      reload()
    }
  }

}
