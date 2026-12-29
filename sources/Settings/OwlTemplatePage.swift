import AppKit
import Combine
import UniformTypeIdentifiers

private enum OwlTemplateLegacyInsertion {
  case parameter, clipboard, quickDate, cursor; case temporal(kind: OwlTemplateEngine.TemporalKind, format: String, offset: String)
}

/// The action bar is a sibling of both scroll views. Its button frames and hit tests
/// stay in window coordinates even on screens whose origins are negative.
final class OwlTemplatePage: NSView, NSTextViewDelegate {
  private let model: OwlTemplateEditorModel
  private let cloud: OwlTemplateCloudSyncSection
  private let onTemplatesChanged: (() -> Void)?
  private let library = OwlSettingsPageView()
  private let editor = OwlSettingsPageView()
  private let entries = OwlSettingsPageView()
  private let bodyScroll = NSTextView.scrollableTextView()
  private var body: NSTextView { bodyScroll.documentView as! NSTextView }
  private var documentID: UUID?
  private var tagInput = ""
  private let outsideFilter = OwlForm.note("正在编辑筛选外条目；草稿已保留。")
  private let dynamicFields = NSStackView()
  private let triggerDetails = NSStackView()
  private let advancedFields = NSStackView()
  private var status = OwlForm.note("", OwlAccessibilityID.Templates.status)
  private var actions = NSStackView()
  private var hasLoadedLibrary: Bool
  private var promptOnly = false
  private var search = ""
  private var selectedTag: String?
  private var advanced = false
  private var management = false
  private var disabledApps = false
  private var temporalFormat = ""
  private var temporalOffset = ""
  private var disabledBundleIDInput = ""
  private var subscriptions = Set<AnyCancellable>()
  private weak var importView: OwlRaycastImportView?
  private weak var activePanel: NSSavePanel?
  private var syncing = false

  override var fittingSize: NSSize { NSSize(width: 700, height: 660) }
  override var isFlipped: Bool { true }

  convenience init(dataDir: URL = OwlApp.userDir, defaults: UserDefaults = OwlDefaults.standard, onTemplatesChanged: (() -> Void)? = nil) {
    self.init(model: OwlTemplateEditorModel(dataDir: dataDir, defaults: defaults), hasLoadedLibrary: false, onTemplatesChanged: onTemplatesChanged)
  }

  init(model: OwlTemplateEditorModel, hasLoadedLibrary: Bool, cloudSync: OwlTemplateCloudSync = .shared, onTemplatesChanged: (() -> Void)? = nil) {
    self.model = model
    self.hasLoadedLibrary = hasLoadedLibrary
    self.onTemplatesChanged = onTemplatesChanged
    cloud = OwlTemplateCloudSyncSection(sync: cloudSync)
    super.init(frame: NSRect(x: 0, y: 0, width: 700, height: 660))
    addSubview(library)
    addSubview(editor)
    addSubview(status)
    status.maximumNumberOfLines = 2
    bodyScroll.heightAnchor.constraint(equalToConstant: 164).isActive = true
    bodyScroll.borderType = .bezelBorder
    body.isRichText = false
    body.allowsUndo = true
    body.smartInsertDeleteEnabled = false
    body.isAutomaticQuoteSubstitutionEnabled = false
    body.isAutomaticDashSubstitutionEnabled = false
    body.isAutomaticTextReplacementEnabled = false
    body.isAutomaticSpellingCorrectionEnabled = false
    body.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
    body.textContainerInset = NSSize(width: 6, height: 8)
    body.setAccessibilityIdentifier(OwlAccessibilityID.Templates.body)
    body.delegate = self
    for section in [dynamicFields, triggerDetails, advancedFields] {
      section.orientation = .vertical
      section.alignment = .leading
    }
    entries.heightAnchor.constraint(equalToConstant: 190).isActive = true
    model.$status.sink { [weak self] in self?.status.stringValue = $0 }.store(in: &subscriptions)
    model.$library.dropFirst().receive(on: DispatchQueue.main).sink { [weak self] latest in
      guard let self else { return }
      importView?.updateBaseline(latest)
      if !model.hasUnsavedChanges { reload() } else { reloadLibrary() }
    }.store(in: &subscriptions)
    reload()
    cloudSync.syncIfEnabled(minInterval: 5)
    if !hasLoadedLibrary {
      Task { [weak self] in
        await model.loadLibraryForEditing()
        self?.hasLoadedLibrary = true
        self?.reload()
      }
    }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func viewWillMove(toWindow newWindow: NSWindow?) {
    if newWindow == nil { activePanel?.cancel(nil) }
    super.viewWillMove(toWindow: newWindow)
  }

  override func layout() {
    super.layout()
    let compact = bounds.width < 620
    let split: CGFloat = compact ? 0 : 232
    let top: CGFloat = compact ? min(155, bounds.height * 0.32) : 0
    library.frame = NSRect(x: 0, y: 0, width: compact ? bounds.width : split, height: compact ? top : bounds.height)
    let width = max(0, bounds.width - split)
    editor.frame = NSRect(x: split, y: top, width: width, height: max(0, bounds.height - top - 78))
    status.frame = NSRect(x: split + 16, y: bounds.height - 75, width: max(0, width - 32), height: 32)
  }

  private var editable: Bool { hasLoadedLibrary && model.canEdit }

  private func reload() {
    reloadLibrary()
    reloadEditor()
    reloadActions()
  }

  private func reloadActions() {
    actions.removeFromSuperview()
    let save = OwlForm.button("保存", OwlAccessibilityID.Templates.save, enabled: editable) { [weak self] in
      guard let self, model.save() else { return }
      onTemplatesChanged?()
      reload()
    }
    save.bezelColor = .controlAccentColor
    save.keyEquivalent = "s"
    save.keyEquivalentModifierMask = .command
    let duplicate = OwlForm.button("复制为新条目", OwlAccessibilityID.Templates.duplicate, enabled: editable) { [weak self] in
      self?.withSavedDraft { self?.model.edit("duplicate") }
    }
    let saved = model.library.entries.first { $0.id == model.draft.id }
    let delete = OwlForm.button("删除…", OwlAccessibilityID.Templates.delete, enabled: editable && saved != nil) { [weak self] in
      guard let self, let saved else { return }
      let alert = NSAlert()
      alert.messageText = "删除这个模板？"
      alert.informativeText = "\(saved.title) · \(saved.id.uuidString.prefix(8))\n\(saved.trigger ?? "仅搜索") · \(saved.tags.joined(separator: "、"))\n\(saved.body.prefix(160))"
      alert.addButton(withTitle: "取消")
      alert.addButton(withTitle: "删除").hasDestructiveAction = true
      if alert.runModal() == .alertSecondButtonReturn, model.delete(saved) {
        onTemplatesChanged?()
        reload()
      }
    }
    actions = OwlForm.row([save, duplicate, delete], equal: true)
    actions.translatesAutoresizingMaskIntoConstraints = false
    addSubview(actions)
    NSLayoutConstraint.activate([
      actions.leadingAnchor.constraint(equalTo: editor.leadingAnchor, constant: 16),
      actions.trailingAnchor.constraint(equalTo: editor.trailingAnchor, constant: -16),
      actions.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -10),
      actions.heightAnchor.constraint(equalToConstant: 32)
    ])
    needsLayout = true
  }

  private func withSavedDraft(_ action: () -> Void) {
    if model.hasUnsavedChanges {
      let alert = NSAlert()
      alert.messageText = "当前草稿尚未保存"
      alert.addButton(withTitle: "保存并继续").isEnabled = editable
      alert.addButton(withTitle: "放弃草稿并继续").hasDestructiveAction = true
      alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
      switch alert.runModal() {
      case .alertFirstButtonReturn:
        guard model.save() else { return }
        onTemplatesChanged?()
      case .alertSecondButtonReturn:
        if let saved = model.library.entries.first(where: { $0.id == model.draft.id }) {
          model.select(saved)
        } else {
          model.newDraft(category: promptOnly ? .prompt : .general)
        }
      default: return
      }
    }
    action()
    reload()
  }

  private func reloadLibrary() {
    entries.removeFromSuperview()
    cloud.removeFromSuperview()
    if let selectedTag, !model.tags.contains(selectedTag) { self.selectedTag = nil }
    let hotkey = OwlHotKeySlot.quickSendPanel.current?.label ?? "未设置"
    var rows: [NSView] = [
      OwlForm.row([OwlForm.label("快捷片段"), OwlForm.button("新建", OwlAccessibilityID.Templates.newDraft) { [weak self] in
        guard let self else { return }
        withSavedDraft { self.model.newDraft(category: self.promptOnly ? .prompt : .general) }
      }]),
      OwlForm.note("面板快捷键 · \(hotkey)", OwlAccessibilityID.Templates.panelHotkey, value: hotkey),
      OwlForm.toggle("启用自动展开", model.automaticEnabled, OwlAccessibilityID.Templates.automaticEnabled) { [model] in model.setAutomaticEnabled($0) }
    ]
    if hasLoadedLibrary && model.migratableAutomaticCount > 0 {
      let enable = OwlForm.button("一键启用自动展开（\(model.migratableAutomaticCount) 条）", OwlAccessibilityID.Templates.enableAutomaticAll, enabled: editable) { [weak self] in
        guard let self, model.enableAutomaticAll() else { return }
        onTemplatesChanged?()
        reload()
      }
      enable.value = "\(model.migratableAutomaticCount)"
      rows.append(enable)
    }
    rows.append(OwlForm.segments(promptOnly, options: [("全部", false), ("提示词", true)], id: OwlAccessibilityID.Templates.categoryFilter,
                                 optionID: OwlAccessibilityID.Templates.categoryFilterOption) { [weak self] in
      self?.promptOnly = $0
      self?.filter()
    })
    rows.append(OwlForm.field("搜索标题、正文、标签或触发词", search, OwlAccessibilityID.Templates.searchField) { [weak self] in
      self?.search = $0
      self?.filter()
    })
    if !model.tags.isEmpty {
      let tags = OwlForm.popup("标签筛选", selectedTag, [("全部标签", nil)] + model.tags.map { ($0, Optional($0)) },
                               OwlAccessibilityID.Templates.tagFilter) { [weak self] in
        self?.selectedTag = $0
        self?.reloadLibrary()
      }
      tags.semanticValue = selectedTag ?? "all"
      rows.append(tags)
    }
    filter()
    rows += [entries, cloud, disclosure("库管理与导入导出", management, OwlAccessibilityID.Templates.libraryManagement) { [weak self] in
      self?.management.toggle()
      self?.reloadLibrary()
    }]
    if management { rows += managementRows() }
    library.displayCards(rows, inset: 12)
  }

  private func disclosure(_ title: String, _ expanded: Bool, _ id: String, action: @escaping () -> Void) -> NSView {
    let button = OwlForm.button((expanded ? "▾  " : "▸  ") + title, id, action: action)
    button.setAccessibilityLabel(title)
    button.value = expanded ? "1" : "0"
    button.setAccessibilityExpanded(expanded)
    return button
  }

  private func filter() {
    model.filter(search, tag: selectedTag, promptOnly: promptOnly)
    updateFilterBanner()
    var rows: [NSView] = []
    if !hasLoadedLibrary {
      rows.append(OwlForm.note("正在读取模板…"))
    } else if model.library.entries.isEmpty {
      rows.append(OwlForm.button("载入 3 条入门示例", OwlAccessibilityID.Templates.installStarters, enabled: editable) { [weak self] in
        guard let self else { return }
        withSavedDraft { if self.model.installStarterPack() { self.onTemplatesChanged?() } }
      })
    } else if model.entries.isEmpty {
      rows.append(OwlForm.note("无匹配条目"))
    }
    for entry in model.entries {
      let button = entryRow(entry) { [weak self] in
        self?.withSavedDraft { self?.model.select(entry) }
      }
      rows.append(button)
    }
    entries.displayCards(rows, inset: 2)
  }

  private func updateFilterBanner() {
    let id = model.draft.id
    outsideFilter.isHidden = !model.library.entries.contains { $0.id == id } || model.entries.contains { $0.id == id }
  }

  private func entryRow(_ entry: OwlTemplateEntry, action: @escaping () -> Void) -> OwlFormButton {
    let button = OwlForm.button("", OwlAccessibilityID.Templates.entryRow(entry.id.uuidString), action: action)
    let selected = model.draft.id == entry.id
    button.isBordered = false
    button.select(selected)
    button.toolTip = entry.body
    var metadata: [String] = []
    func icon(_ name: String) -> NSImageView {
      let symbol = NSImageView()
      symbol.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
      symbol.setAccessibilityElement(false)
      symbol.setContentCompressionResistancePriority(.required, for: .horizontal)
      button.accentIcons.append(symbol)
      return symbol
    }
    let title = OwlForm.label(entry.title)
    title.font = .systemFont(ofSize: 13, weight: selected ? .semibold : .medium)
    var header: [NSView] = [title]
    if entry.isPinned {
      header.insert(icon("pin.fill"), at: 0)
      metadata.append("置顶")
    }
    if entry.category == .prompt {
      header.append(icon("sparkles"))
      metadata.append("提示词")
    }
    var rows: [NSView] = [OwlForm.row(header)]
    var labels = [title]
    if entry.isPendingReview {
      let pending = OwlForm.note("待处理 · 不可执行")
      pending.textColor = .systemOrange
      labels.append(pending)
    }
    if let trigger = entry.trigger {
      let chip = OwlForm.note(trigger)
      chip.font = .monospacedSystemFont(ofSize: 11, weight: .medium)
      chip.drawsBackground = true
      chip.backgroundColor = .quaternaryLabelColor
      labels.append(chip)
    }
    if !entry.tags.isEmpty { labels.append(OwlForm.note(entry.tags.joined(separator: " · "))) }
    for label in labels {
      label.setAccessibilityElement(false)
      label.maximumNumberOfLines = 1
      label.lineBreakMode = .byTruncatingTail
    }
    for label in labels.dropFirst() {
      metadata.append(label.stringValue)
      rows.append(OwlForm.row([label, NSView()]))
    }
    button.setAccessibilityTitle(entry.title)
    button.setAccessibilityLabel(entry.title)
    if !metadata.isEmpty { button.setAccessibilityHelp(metadata.joined(separator: "，")) }
    button.setAccessibilityChildren([])
    let stack = OwlForm.column(rows, spacing: 3, inset: 8)
    button.addSubview(stack)
    stack.translatesAutoresizingMaskIntoConstraints = false
    NSLayoutConstraint.activate([
      stack.leadingAnchor.constraint(equalTo: button.leadingAnchor),
      stack.trailingAnchor.constraint(equalTo: button.trailingAnchor),
      stack.topAnchor.constraint(equalTo: button.topAnchor),
      stack.bottomAnchor.constraint(equalTo: button.bottomAnchor)
    ])
    return button
  }

  private func managementRows() -> [NSView] {
    var rows: [NSView] = [
      OwlForm.button("导入 Raycast JSON…", OwlAccessibilityID.Templates.importRaycast, enabled: editable) { [weak self] in
        self?.withSavedDraft { self?.chooseRaycastImport() }
      },
      OwlForm.button("导出模板库 JSON…", OwlAccessibilityID.Templates.exportBackup, enabled: editable) { [weak self] in self?.exportBackup() },
      disclosure("禁用自动展开的应用", disabledApps, OwlAccessibilityID.Templates.disabledAppsDisclosure) { [weak self] in
        self?.disabledApps.toggle()
        self?.reloadLibrary()
      }
    ]
    if disabledApps {
      for bundle in model.disabledBundleIDs {
        rows.append(OwlForm.row([OwlForm.note(bundle), OwlForm.button("移除") { [weak self] in
          self?.model.removeDisabledBundleID(bundle)
          self?.reloadLibrary()
        }]))
      }
      let add = OwlForm.button("添加 ID", OwlAccessibilityID.Templates.addDisabledApp, enabled: !disabledBundleIDInput.isEmpty) { [weak self] in
        guard let self else { return }
        if model.addDisabledBundleID(disabledBundleIDInput) { disabledBundleIDInput = "" }
        reloadLibrary()
      }
      rows.append(OwlForm.field("手动输入 bundle ID", disabledBundleIDInput, OwlAccessibilityID.Templates.automaticDisabledApp) { [weak self] in
        self?.disabledBundleIDInput = $0
        add.isEnabled = !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      })
      rows.append(OwlForm.row([OwlForm.button("选择应用…", OwlAccessibilityID.Templates.pickDisabledApp) { [weak self] in self?.chooseDisabledApp() }, add]))
    }
    return rows
  }
}

private extension OwlTemplatePage {
  func replace(_ section: NSStackView, with views: [NSView]) {
    section.arrangedSubviews.forEach { $0.removeFromSuperview() }
    for view in views {
      section.addArrangedSubview(view)
      view.widthAnchor.constraint(equalTo: section.widthAnchor).isActive = true
    }
  }

  func reloadEditor() {
    syncing = true
    defer { syncing = false }
    let draft = model.draft
    for view in [outsideFilter, bodyScroll, dynamicFields, triggerDetails, advancedFields] as [NSView] { view.removeFromSuperview() }
    if documentID != draft.id {
      advanced = model.presentation.hasAdvancedSettings
      tagInput = ""
      documentID = draft.id
      body.undoManager?.removeAllActions()
      body.string = draft.body
    } else if !body.string.utf8.elementsEqual(draft.body.utf8) {
      let range = NSRange(location: 0, length: body.string.utf16.count)
      if body.shouldChangeText(in: range, replacementString: draft.body) {
        body.textStorage?.replaceCharacters(in: range, with: draft.body)
        body.didChangeText()
      } else {
        body.string = draft.body
      }
    }
    if NSMaxRange(model.bodySelection) <= draft.body.utf16.count { body.setSelectedRange(model.bodySelection) }
    updateFilterBanner()
    var cards: [NSView] = [outsideFilter]
    if draft.isPendingReview {
      cards.append(OwlForm.card("待处理核对", [
        OwlForm.note("可保存修改，但不能调用。修正后验证启用，或明确转为普通文本。"),
        OwlForm.button("验证并启用", OwlAccessibilityID.Templates.reviewEnable) { [weak self] in self?.model.enableReviewedDraft(); self?.reloadEditor() },
        OwlForm.button("按字面保留：转为普通文本", OwlAccessibilityID.Templates.reviewPlain) { [weak self] in self?.model.convertReviewedDraftToPlainText(); self?.reloadEditor() }
      ] + model.issues.map { OwlForm.note($0.location(in: draft.body) + "：" + $0.message) }))
    }
    if let source = draft.importSource {
      let original = OwlForm.note(source.originalBody)
      original.isSelectable = true
      cards.append(OwlForm.card("Raycast · \(source.originalName)", [OwlForm.note(source.originalKeyword ?? "未设置 keyword"), original]))
    }
    let title = OwlForm.field("标题（必填）", draft.title, OwlAccessibilityID.Templates.title) { [model] in model.edit("title", ["text": $0]) }
    let pin = OwlForm.toggle("置顶", draft.isPinned, OwlAccessibilityID.Templates.pinToggle) { [model] _ in model.edit("pin") }
    pin.widthAnchor.constraint(equalToConstant: 90).isActive = true
    let trigger = OwlForm.field("触发词（选填，例如 ;think）", draft.trigger ?? "", OwlAccessibilityID.Templates.trigger) { [weak self] in
      self?.model.setTrigger($0)
      self?.updateTrigger()
      self?.updateAdvanced()
    }
    updateTrigger()
    updateAdvanced()
    updateDynamicFields()
    cards.append(OwlForm.card("基本与触发", [
      OwlForm.row([title, pin]),
      OwlForm.toggle("归类为提示词", draft.category == .prompt, OwlAccessibilityID.Templates.categoryPrompt) { [model] in model.setCategory($0 ? .prompt : .general) },
      trigger, triggerDetails
    ]))
    cards.append(OwlForm.card("正文与动态变量", [
      OwlForm.row([
        insertButton("+ 参数", OwlAccessibilityID.Templates.insertParameter, .parameter),
        insertButton("+ 剪贴板", OwlAccessibilityID.Templates.insertClipboard, .clipboard),
        insertButton("+ 今日日期", OwlAccessibilityID.Templates.insertDateQuick, .quickDate),
        insertButton("+ 光标", OwlAccessibilityID.Templates.insertCursor, .cursor)
      ]),
      bodyScroll, dynamicFields
    ]))
    cards.append(advancedFields)
    editor.displayCards(cards)
    if let caret = model.pendingCaretLocation {
      model.pendingCaretLocation = nil
      focus(NSRange(location: min(max(0, caret), body.string.utf16.count), length: 0))
    }
  }

  func updateTrigger() {
    let badge: String
    switch model.presentation.triggerStatus {
    case .automatic:
      badge = !model.presentation.automaticValid ? "需 ; 或 / 前缀" : (model.draft.expansionMode == .immediate ? "自动立即展开" : "分隔符后自动展开")
    case .candidate: badge = "大写 K 候选"
    case .searchOnly: badge = "仅 ⌃⇧S 面板搜索"
    }
    var views: [NSView] = [OwlForm.note(badge, OwlAccessibilityID.Templates.triggerBadge)]
    if let suggestion = model.automaticTriggerSuggestion {
      views.append(OwlForm.button("加上 ; 自动展开（\(suggestion)）", OwlAccessibilityID.Templates.fixTriggerPrefix) { [weak self] in
        self?.model.setTrigger(suggestion)
        self?.reloadEditor()
      })
    }
    replace(triggerDetails, with: views)
  }

  func updateDynamicFields() {
    var rows: [NSView] = []
    if !model.detectedBrackets.isEmpty {
      rows.append(OwlForm.button("一键转为可填参数", OwlAccessibilityID.Templates.convertBrackets) { [weak self] in
        self?.model.convertBracketsToParameters()
        self?.reloadEditor()
      })
    }
    for issue in model.preview.diagnostics {
      let message = issue.location(in: model.draft.body) + "：" + model.diagnosticMessage(issue)
      rows.append(OwlForm.button(message + " · 查看位置") { [weak self] in self?.focus(issue.range) })
    }
    if model.presentation.showPreviewSection {
      let preview = OwlForm.label("", OwlAccessibilityID.Templates.preview)
      preview.isSelectable = true
      let cursor = OwlForm.note("", OwlAccessibilityID.Templates.editorCursorPreview)
      let source = model
      func render() {
        let result = source.preview
        preview.stringValue = result.previewText
        cursor.stringValue = result.cursorOffset.map { OwlTemplateCursorPlacement.positionDescription(text: result.previewText, offset: $0) } ?? ""
      }
      render()
      for parameter in model.parsed.parameters {
        let key = parameter.key
        let value = model.previewValues[key]
        let change: (String?) -> Void = { [weak self] in
          self?.model.previewValues[key] = $0
          render()
        }
        let control: NSView
        if parameter.options.isEmpty {
          control = OwlForm.field("试填以查看结果", value ?? "", edit: change)
        } else {
          var choices: [(String, String?)] = [("请选择", nil)] + parameter.options.map { ($0, Optional($0)) }
          if !parameter.isRequired { choices.append(("本次留空", "")) }
          control = OwlForm.popup("试填", value, choices, action: change)
        }
        var fields = [OwlForm.note(parameter.name + (parameter.isRequired ? " · 必填" : " · 可选")), control,
                      OwlForm.button("设置") { [weak self] in self?.parameterSheet(parameter) }]
        if !parameter.isRequired {
          fields.append(OwlForm.button("本次留空") { [weak self] in
            self?.model.previewValues[key] = ""
            self?.updateDynamicFields()
          })
        }
        rows.append(OwlForm.row(fields))
      }
      rows += [OwlForm.note("展开结果预览（试填值不保存）"), cursor, preview]
    }
    replace(dynamicFields, with: rows)
  }

  func updateAdvanced() {
    let draft = model.draft
    var rows: [NSView] = [disclosure("高级设置", advanced, OwlAccessibilityID.Templates.advancedDisclosure) { [weak self] in
      self?.advanced.toggle()
      self?.updateAdvanced()
    }]
    guard advanced else { replace(advancedFields, with: rows); return }
    let invocation = OwlForm.popup("调用方式", draft.invocationMode, [("仅搜索", .searchOnly), ("候选确认（大写 K）", .candidate), ("自动展开", .automatic)],
                                   OwlAccessibilityID.Templates.invocationMode) { [weak self] in
      self?.model.setInvocationMode($0)
      self?.reloadEditor()
    }
    invocation.semanticValue = draft.invocationMode.rawValue
    rows.append(invocation)
    if draft.invocationMode == .automatic {
      let expansion = OwlForm.popup("展开时机", draft.expansionMode, [("立即展开", .immediate), ("分隔符后保留", .delimiterKeep), ("分隔符后丢弃", .delimiterDrop)],
                                    OwlAccessibilityID.Templates.expansionMode) { [weak self] in
        self?.model.edit("expansion", ["mode": $0.rawValue])
        self?.reloadEditor()
      }
      expansion.semanticValue = draft.expansionMode.rawValue
      rows += [expansion, OwlForm.note("自动触发词须为 ;、;;、/、\\、: 后接字母、数字、下划线或连字符，区分大小写。")]
    }
    for (index, tag) in draft.tags.enumerated() {
      rows.append(OwlForm.row([OwlForm.label(tag), OwlForm.button("移除") { [weak self] in
        self?.model.edit("remove_tag", ["index": index])
        self?.updateAdvanced()
      }]))
    }
    let submit: () -> Void = { [weak self] in
      guard let self else { return }
      model.addTag(tagInput)
      tagInput = ""
      updateAdvanced()
    }
    let tag = OwlForm.field("添加一个标签", tagInput, onSubmit: submit) { [weak self] in self?.tagInput = $0 }
    rows.append(OwlForm.row([tag, OwlForm.button("添加", action: submit)]))
    let type = OwlForm.popup("正文类型", draft.bodyType, [("普通文本", .plainText), ("模板", .template)], OwlAccessibilityID.Templates.bodyType) { [weak self] in
      self?.model.edit("type", ["type": $0.rawValue])
      self?.reloadEditor()
    }
    type.semanticValue = draft.bodyType.rawValue
    rows.append(type)
    if draft.bodyType == .template && draft.syntax == .legacyDoubleBraces {
      rows.append(OwlForm.button("启用动态字段语法…") { [weak self] in
        if self?.upgrade() == true { self?.reloadEditor() }
      })
    }
    rows.append(OwlForm.field("格式（留空使用系统默认）", temporalFormat, OwlAccessibilityID.Templates.temporalFormat) { [weak self] in self?.temporalFormat = $0 })
    rows.append(OwlForm.field("偏移（例如 +1M -2d 或 +30m）", temporalOffset, OwlAccessibilityID.Templates.temporalOffset) { [weak self] in self?.temporalOffset = $0 })
    rows.append(OwlForm.note("例如 yyyy-MM-dd、HH:mm:ss。m 是分钟，M 是月。多个偏移从左到右依次计算。"))
    rows.append(OwlForm.button("Unicode 日期格式说明") {
      NSWorkspace.shared.open(URL(string: "https://unicode.org/reports/tr35/tr35-dates.html#Date_Field_Symbol_Table")!)
    })
    func temporal(_ title: String, _ id: String, _ kind: OwlTemplateEngine.TemporalKind) -> NSView {
      OwlForm.button(title, id) { [weak self] in
        guard let self else { return }
        insert(.temporal(kind: kind, format: temporalFormat, offset: temporalOffset))
      }
    }
    rows.append(OwlForm.row([
      temporal("插入日期", OwlAccessibilityID.Templates.insertDate, .date), temporal("插入时间", OwlAccessibilityID.Templates.insertTime, .time),
      temporal("插入日期时间", OwlAccessibilityID.Templates.insertDatetime, .datetime)
    ]))
    rows.append(OwlForm.toggle("开放给 Agent", draft.isExposedToAgents, OwlAccessibilityID.Templates.exposedToAgents) { [model] in
      model.draft.isExposedToAgents = $0
    })
    replace(advancedFields, with: rows)
  }

  func upgrade() -> Bool {
    let alert = NSAlert()
    alert.messageText = "启用动态字段语法？"
    alert.informativeText = "正文保持不变。原来的单花括号可能开始解释为参数、剪贴板或日期。请检查诊断与预览后再保存。"
    alert.addButton(withTitle: "取消")
    alert.addButton(withTitle: "启用并检查预览")
    return alert.runModal() == .alertSecondButtonReturn && model.edit("standard")
  }

  func insertButton(_ title: String, _ id: String, _ insertion: OwlTemplateLegacyInsertion) -> NSView {
    OwlForm.button(title, id) { [weak self] in self?.insert(insertion) }
  }

  func insert(_ insertion: OwlTemplateLegacyInsertion) {
    if model.draft.syntax == .legacyDoubleBraces && !upgrade() { return }
    let range = model.bodySelection
    switch insertion {
    case .parameter: parameterSheet(nil); return
    case .clipboard: model.insertClipboardField(at: range)
    case .quickDate: model.insertTemporalField(kind: .date, format: "yyyy-MM-dd", offset: "", at: range)
    case .cursor: model.insertCursorField(at: range)
    case .temporal(let kind, let format, let offset): model.insertTemporalField(kind: kind, format: format, offset: offset, at: range)
    }
    reloadEditor()
  }

  func focus(_ range: NSRange) {
    guard NSMaxRange(range) <= body.string.utf16.count else { return }
    window?.makeFirstResponder(body)
    body.setSelectedRange(range)
    body.scrollRangeToVisible(range)
  }
}

extension OwlTemplatePage {
  func textDidChange(_ notification: Notification) {
    guard !syncing else { return }
    let before = (model.draft.syntax, model.draft.bodyType, model.presentation.hasAdvancedSettings)
    model.setBody(body.string)
    model.bodySelection = body.selectedRange()
    updateDynamicFields()
    if before != (model.draft.syntax, model.draft.bodyType, model.presentation.hasAdvancedSettings) {
      updateAdvanced()
    }
  }

  func textViewDidChangeSelection(_ notification: Notification) {
    if !syncing { model.bodySelection = body.selectedRange() }
  }
}

private extension OwlTemplatePage {
  func exportBackup() {
    let panel = NSSavePanel(); panel.allowedContentTypes = [.json]; panel.nameFieldStringValue = "owltype-templates.json"
    panel.message = "导出整个已保存库（包含所有标签和参数）；未保存草稿不包含在内。"
    presentFilePanel(panel) { [weak model] url in
      guard let model else { return }
      do {
        var bytes = try OwlTemplateStore.encoded(model.library); bytes.append(0x0A)
        try bytes.write(to: url, options: .atomic); model.status = "模板库 JSON 已导出。"
      } catch { model.status = error.localizedDescription }
    }
  }
  func chooseDisabledApp() {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [.application]; panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true); panel.message = "选择要禁用自动展开的应用。"
    presentFilePanel(panel) { [weak model] url in
      guard let model else { return }
      guard let id = Bundle(url: url)?.bundleIdentifier else { model.status = "无法读取该应用的 bundle ID。"; return }
      _ = model.addDisabledBundleID(id)
    }
  }

  func chooseRaycastImport() {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [.json]
    panel.message = "选择 Raycast 基础 JSON，下一步预览并选择要导入的条目。"
    presentFilePanel(panel) { [weak self] url in
      guard let self else { return }
      do {
        let preview = try OwlRaycastImport(dataDir: model.dataDir).preview(data: Data(contentsOf: url))
        let sheet = OwlRaycastImportView(preview: preview) { [weak self] in
          try self?.model.importRaycast($0)
          self?.onTemplatesChanged?()
          self?.reload()
        }
        importView = sheet
        OwlForm.sheet(sheet, in: window, size: NSSize(width: 700, height: 580))
      } catch { model.status = error.localizedDescription }
    }
  }

  func presentFilePanel(_ panel: NSSavePanel, selection: @escaping (URL) -> Void) {
    guard let window, window.isVisible, window.attachedSheet == nil, activePanel == nil else {
      model.status = "请先返回设置窗口，再打开文件选择。"
      return
    }
    activePanel = panel
    panel.beginSheetModal(for: window) { [weak self, weak window, weak panel] response in
      self?.activePanel = nil
      guard response == .OK, let url = panel?.url else { return }
      DispatchQueue.main.async {
        guard let self, let window, window.isVisible, self.window === window else { return }
        selection(url)
        self.reloadLibrary()
      }
    }
  }

  func parameterSheet(_ parameter: OwlTemplateEngine.Parameter?) {
    let sheet = OwlSettingsPageView()
    let name = OwlForm.field("名称（留空为独立匿名参数）", parameter?.name ?? "") { _ in }
    name.isEnabled = parameter == nil
    let required = OwlForm.toggle("必填", parameter?.isRequired ?? true) { _ in }
    let field = OwlForm.field("默认值（可以为空）", parameter?.defaultValue ?? "") { _ in }
    field.isEnabled = parameter?.defaultValue != nil
    let toggle = OwlForm.toggle("使用默认值", field.isEnabled) { field.isEnabled = $0 }
    let options = OwlForm.field("预设选项（用英文逗号分隔，可留空）", parameter?.options.joined(separator: ", ") ?? "") { _ in }
    let message = OwlForm.note("未设置默认值时不自动选中第一项，可选参数允许本次明确留空。")
    let confirm = OwlForm.button("确定") { [weak self, weak sheet] in
      guard let self else { return }
      let value = field.isEnabled ? field.stringValue : nil
      let needed = required.value == "on"
      let success: Bool
      if let parameter {
        success = model.updateParameter(parameter, required: needed, defaultValue: value, options: options.stringValue)
      } else {
        success = model.insertParameter(name: name.stringValue, required: needed, defaultValue: value, options: options.stringValue, at: model.bodySelection)
      }
      guard success else { message.stringValue = "参数设置无效或与正文声明冲突，请检查默认值和选项。"; return }
      sheet?.dismissSheet()
      reloadEditor()
    }
    let cancel = OwlForm.button("取消") { [weak sheet] in sheet?.dismissSheet() }
    sheet.displayCards([OwlForm.card(parameter == nil ? "插入参数" : "参数设置", [
      name, required, toggle, field, options, message, OwlForm.sheetActions(cancel: cancel, confirm: confirm)
    ])])
    OwlForm.sheet(sheet, in: window)
  }
}
