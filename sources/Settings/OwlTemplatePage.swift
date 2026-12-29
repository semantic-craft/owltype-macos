import SwiftUI
import UniformTypeIdentifiers

/// The draft is independent of the saved list. A failed write never publishes the plan.
final class OwlTemplateEditorModel: ObservableObject {
  private let session: OwlAppSession
  @Published private var snapshot: OwlEditorSnapshot
  @Published var library = OwlTemplateLibrary() { didSet { refreshLibrary() } }
  @Published private(set) var entries: [OwlTemplateEntry] = []
  private(set) var tags: [String] = []
  private var filterArgs: OwlFields = [:]; private var indexed: [UUID: OwlTemplateEntry] = [:]
  var draft: OwlTemplateEntry { get { snapshot.draft } set { apply(session.call("replace", ["draft": newValue])) } }
  var previewValues: [String: String] = [:] { didSet { render() } }
  @Published private(set) var preview = OwlTemplateEngine.Evaluation(previewText: "", diagnostics: [], missingKeys: [])
  @Published var status = ""; @Published var canEdit = true
  @Published var bodySelection = NSRange(location: 0, length: 0); @Published var pendingCaretLocation: Int?
  @Published private(set) var automaticEnabled: Bool; @Published private(set) var disabledBundleIDs: [String]
  @Published private(set) var migratableAutomaticCount = 0
  private let defaults: UserDefaults; private let automaticRuntime: OwlAutomaticExpansionRuntime
  let dataDir: URL; private let write: (OwlTemplateLibrary, OwlTemplateLibrary) throws -> Void
  private var commitObserver: NSObjectProtocol?; private var isPerformingLocalWrite = false; private var libraryCommitRevision: UInt64 = 0
  init(dataDir: URL = OwlApp.userDir, defaults: UserDefaults = OwlDefaults.standard,
       automaticRuntime: OwlAutomaticExpansionRuntime = .shared, category: OwlTemplateEntry.Category = .general,
       write: ((OwlTemplateLibrary, OwlTemplateLibrary) throws -> Void)? = nil) {
    self.dataDir = dataDir; self.defaults = defaults; self.automaticRuntime = automaticRuntime
    automaticEnabled = OwlAutomaticExpansionRuntime.isEnabled(in: defaults)
    disabledBundleIDs = defaults.stringArray(forKey: OwlAutomaticExpansionRuntime.disabledBundleIDsKey) ?? []
    self.write = write ?? { try OwlTemplateStore.save($0, dataDir: dataDir, expectedLibrary: $1) }
    let editor = try! OwlAppSession("templateEditor", args: ["category": category.rawValue])
    session = editor; snapshot = editor.call("snapshot")
    let watchedDir = dataDir.standardizedFileURL
    commitObserver = NotificationCenter.default.addObserver(forName: OwlTemplateStore.libraryDidCommit, object: nil, queue: nil) { [weak self] note in
      guard let self, let changed = note.object as? URL, changed.standardizedFileURL == watchedDir, !(Thread.isMainThread && self.isPerformingLocalWrite) else { return }
      DispatchQueue.main.async { [weak self] in self?.handleRemoteLibraryCommit() }
    }
  }
  deinit { if let commitObserver { NotificationCenter.default.removeObserver(commitObserver) } }
  private func performingLocalWrite<T>(_ action: () throws -> T) rethrows -> T { isPerformingLocalWrite = true; defer { isPerformingLocalWrite = false }; return try action() }
  private func handleRemoteLibraryCommit() {
    libraryCommitRevision &+= 1; guard let latest = try? OwlTemplateStore.load(dataDir: dataDir), latest != library else { return }
    let wasUnsaved = hasUnsavedChanges; let currentDraftID = draft.id
    let previousSaved = library.entries.first { $0.id == currentDraftID }; let remoteSaved = latest.entries.first { $0.id == currentDraftID }
    library = latest; canEdit = true
    if !wasUnsaved {
      if remoteSaved != previousSaved { if let remoteSaved { select(remoteSaved) } else { newDraft(category: draft.category) } }
    } else if remoteSaved != previousSaved {
      status = remoteSaved == nil ? "此条目已在其他设备删除；当前草稿已保留，点击「保存」可重新创建。" : "此条目已从 iCloud 更新；当前草稿已保留，点击「保存」将覆盖为你的修改。"
    }
  }
  @MainActor
  func loadLibraryForEditing(read: @escaping @Sendable (URL) throws -> OwlTemplateLibrary = { try OwlTemplateStore.load(dataDir: $0) }) async {
    let directory = dataDir
    while !Task.isCancelled {
      let revision = libraryCommitRevision
      let result = await Task.detached(priority: .userInitiated) { Result { try read(directory) } }.value
      guard !Task.isCancelled else { return }
      if libraryCommitRevision != revision { continue }
      switch result {
      case .success(let library): self.library = library; canEdit = true; status = ""
      case .failure(let error): canEdit = false; status = error.localizedDescription
      }
      return
    }
  }
  func select(_ entry: OwlTemplateEntry) {
    apply(session.call("select", ["id": entry.id.uuidString]))
    status = ""; bodySelection = NSRange(location: draft.body.utf16.count, length: 0); pendingCaretLocation = nil
  }
  func newDraft(category: OwlTemplateEntry.Category = .general) {
    edit("new", ["category": category.rawValue]); status = ""; bodySelection = NSRange(location: 0, length: 0); pendingCaretLocation = nil
  }
  func setInvocationMode(_ mode: OwlTemplateEntry.InvocationMode) { _ = edit("invocation", ["mode": mode.rawValue]) }
  func setTrigger(_ text: String) { _ = edit("trigger", ["text": text]) }
  func setCategory(_ category: OwlTemplateEntry.Category) { _ = edit("category", ["category": category.rawValue]) }
  func addTag(_ input: String) { _ = edit("tag", ["text": input]) }
  func setBody(_ body: String) { _ = edit("body", ["text": body]) }
  @discardableResult func convertBracketsToParameters() -> Bool { edit("convert_brackets") }
  private func refreshLibrary() {
    struct ListState: Decodable { let tags: [String]; let count: Int; let unsaved: Bool }
    let state: ListState = session.call("library", ["library": library])
    tags = state.tags; migratableAutomaticCount = state.count; snapshot.unsaved = state.unsaved
    indexed = Dictionary(library.entries.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    refreshEntries()
  }
  func filter(_ query: String, tag: String?, promptOnly: Bool) { filterArgs = ["query": query, "tag": tag, "promptOnly": promptOnly]; refreshEntries() }
  private func refreshEntries() { let ids: [UUID] = session.call("filter", filterArgs); entries = ids.compactMap { indexed[$0] } }
  @discardableResult func enableAutomaticAll() -> Bool {
    guard canEdit else { return false }
    struct Result: Decodable { let library: OwlTemplateLibrary; let enabledCount: Int; let status: String }
    do {
      let result: Result = try session.request("editor_enable_automatic_all")
      let syncDraft = !hasUnsavedChanges
      if result.enabledCount > 0 {
        try performingLocalWrite { try write(result.library, library) }; library = result.library
        if syncDraft, let updated = indexed[draft.id] { apply(session.call("select", ["id": updated.id.uuidString])) }
        reloadAutomaticConfiguration()
      }
      status = result.status; return true
    } catch { status = OwlTemplateStore.message(error); return false }
  }
  @discardableResult func installStarterPack() -> Bool {
    guard canEdit else { return false }
    struct Result: Decodable { let library: OwlTemplateLibrary; let addedCount: Int; let firstId: UUID?; let status: String }
    do {
      let result: Result = try session.request("editor_starter_pack", ["ids": [UUID().uuidString, UUID().uuidString, UUID().uuidString]])
      if result.addedCount > 0 {
        try performingLocalWrite { try write(result.library, library) }; library = result.library
        if let firstId = result.firstId, let entry = library.entries.first(where: { $0.id == firstId }) { select(entry) }
        reloadAutomaticConfiguration()
      }
      status = result.status; return result.addedCount > 0
    } catch { status = OwlTemplateStore.message(error); return false }
  }
  func reloadAutomaticConfiguration() { do { try automaticRuntime.reload(dataDir: dataDir, defaults: defaults) } catch { status = "自动展开暂不可用：" + error.localizedDescription } }
  func setAutomaticEnabled(_ enabled: Bool) { automaticEnabled = enabled; defaults.set(enabled, forKey: OwlAutomaticExpansionRuntime.enabledKey); reloadAutomaticConfiguration() }
  @discardableResult func addDisabledBundleID(_ text: String) -> Bool {
    do {
      disabledBundleIDs = try OwlAppCore.call(.template, "editor_disabled_apps", ["values": disabledBundleIDs, "text": text, "remove": false])
      defaults.set(disabledBundleIDs, forKey: OwlAutomaticExpansionRuntime.disabledBundleIDsKey); reloadAutomaticConfiguration(); return true
    } catch { status = OwlTemplateStore.message(error); return false }
  }
  func removeDisabledBundleID(_ value: String) {
    disabledBundleIDs = OwlAppCore.required(.template, "editor_disabled_apps", ["values": disabledBundleIDs, "text": value, "remove": true])
    defaults.set(disabledBundleIDs, forKey: OwlAutomaticExpansionRuntime.disabledBundleIDsKey); reloadAutomaticConfiguration()
  }
  var hasUnsavedChanges: Bool { snapshot.unsaved }
  var detectedBrackets: [String] { snapshot.brackets }
  var presentation: OwlTemplateEditorPresentation { snapshot.presentation }
  var parsed: OwlTemplateEngine.Parsed { snapshot.parsed }
  var issues: [OwlTemplateEngine.Diagnostic] { snapshot.issues }
  var automaticTriggerSuggestion: String? { if case .searchOnly(let suggestion) = presentation.triggerStatus { return suggestion }; return nil }
  @discardableResult fileprivate func edit(_ action: String, _ values: OwlFields = [:]) -> Bool {
    var args = values; args["action"] = action
    do {
      let result: OwlEditorSnapshot = try session.request("edit", args)
      apply(result)
      if let caret = result.caret { pendingCaretLocation = caret; bodySelection = NSRange(location: caret, length: 0) }
      if let message = result.status { status = message }
      return true
    } catch { status = OwlTemplateStore.message(error); return false }
  }
  private func apply(_ next: OwlEditorSnapshot) {
    let reset = draft.id != next.draft.id || parsed.initialValues != next.parsed.initialValues
    snapshot = next; if reset { previewValues = parsed.initialValues } else { render() }
  }
  private func render() { preview = snapshot.render(session, values: previewValues) }
  private func mergedRange(_ base: OwlFields, at range: NSRange?) -> OwlFields {
    guard let range, range.location != NSNotFound, range.length != NSNotFound else { return base }
    var args = base; args["range"] = [range.location, range.length]; return args
  }
  @discardableResult func insertClipboardField(at range: NSRange? = nil) -> Bool { edit("dynamic", mergedRange(["text": "{clipboard}"], at: range)) }
  @discardableResult func insertCursorField(at range: NSRange? = nil) -> Bool { edit("dynamic", mergedRange(["text": "{cursor}"], at: range)) }
  @discardableResult func insertTemporalField(kind: OwlTemplateEngine.TemporalKind, format: String, offset: String, at range: NSRange? = nil) -> Bool {
    edit("temporal", mergedRange(["kind": kind.rawValue, "format": format, "offset": offset], at: range))
  }
  @discardableResult func insertParameter(name: String, required: Bool, defaultValue: String?, options: String, at range: NSRange? = nil) -> Bool {
    edit("insert_parameter", mergedRange(["name": name, "required": required, "defaultValue": defaultValue, "options": options], at: range))
  }
  func updateParameter(_ parameter: OwlTemplateEngine.Parameter, required: Bool, defaultValue: String?, options: String) -> Bool {
    edit("update_parameter", ["parameter": parameter, "required": required, "defaultValue": defaultValue, "options": options])
  }
  func delete(_ entry: OwlTemplateEntry) -> Bool {
    do {
      library = try performingLocalWrite { try OwlTemplateStore.delete(id: entry.id, expected: library, dataDir: dataDir) }
      if draft.id == entry.id { newDraft(category: entry.category) }; status = "已删除。"; return true
    } catch { status = OwlTemplateStore.message(error); return false }
  }
  func importRaycast(_ preview: OwlRaycastImport.Preview) throws {
    library = try performingLocalWrite { try OwlRaycastImport(dataDir: dataDir).commit(preview) }
    let review = preview.assessment
    if let first = review.selectedIndices.first, let entry = preview.rows[first].entry { select(entry) }
    status = review.status
  }
  @discardableResult func enableReviewedDraft() -> Bool { edit("enable") }
  func convertReviewedDraftToPlainText() { edit("plain") }
  func diagnosticMessage(_ diagnostic: OwlTemplateEngine.Diagnostic) -> String { snapshot.diagnosticOverrides[diagnostic.message] ?? diagnostic.message }
  func save() -> Bool {
    guard canEdit else { return false }
    struct Result: Decodable { let draft: OwlTemplateEntry; let library: OwlTemplateLibrary; let status: String }
    do {
      let result: Result = try session.request("editor_save")
      try performingLocalWrite { try write(result.library, library) }; library = result.library; draft = result.draft; status = result.status; return true
    } catch { status = OwlTemplateStore.message(error); return false }
  }
}
private enum OwlTemplateLegacyInsertion {
  case parameter, clipboard, quickDate, cursor; case temporal(kind: OwlTemplateEngine.TemporalKind, format: String, offset: String)
}
struct OwlTemplatePage: View {
  let palette: OwlCandidatePalette; let theme: OwlCandidateTheme; let reduceTransparency: Bool
  @State private var promptOnly = false; var onTemplatesChanged: (() -> Void)?
  private let cloudSync: OwlTemplateCloudSync; @StateObject private var model: OwlTemplateEditorModel
  @State private var hasLoadedLibrary = false; @State private var search = ""; @State private var selectedTag: String?
  @State private var disabledBundleIDInput = ""; @State private var filePanelHost = OwlTemplateFilePanelHost()
  @State private var importPreview: OwlRaycastImport.Preview?; @State private var deletion: OwlTemplateEntry?
  @State private var showingDelete = false; @State private var pendingAction: (() -> Void)?; @State private var showingUnsaved = false
  @State private var pendingLegacyInsertion: OwlTemplateLegacyInsertion?; @State private var addingParameter = false
  @State private var editingParameter: OwlTemplateEngine.Parameter?; @State private var showSyntaxChange = false
  @State private var showAdvanced = false; @State private var diagnosticSelection: NSRange?
  init(palette: OwlCandidatePalette, theme: OwlCandidateTheme = OwlCandidatePanelSettings.live.currentSkin().theme,
       reduceTransparency: Bool = false, promptOnly: Bool = false, dataDir: URL = OwlApp.userDir,
       defaults: UserDefaults = OwlDefaults.standard, cloudSync: OwlTemplateCloudSync = .shared, onTemplatesChanged: (() -> Void)? = nil) {
    self.palette = palette; self.theme = theme; self.reduceTransparency = reduceTransparency; self.cloudSync = cloudSync
    _promptOnly = State(initialValue: promptOnly); self.onTemplatesChanged = onTemplatesChanged
    _model = StateObject(wrappedValue: OwlTemplateEditorModel(dataDir: dataDir, defaults: defaults, category: promptOnly ? .prompt : .general))
  }
  init(palette: OwlCandidatePalette, theme: OwlCandidateTheme = OwlCandidatePanelSettings.live.currentSkin().theme,
       reduceTransparency: Bool = false, promptOnly: Bool = false, model: OwlTemplateEditorModel,
       hasLoadedLibrary: Bool = true, cloudSync: OwlTemplateCloudSync = .shared, onTemplatesChanged: (() -> Void)? = nil) {
    self.palette = palette; self.theme = theme; self.reduceTransparency = reduceTransparency; self.cloudSync = cloudSync
    _promptOnly = State(initialValue: promptOnly); self.onTemplatesChanged = onTemplatesChanged
    _model = StateObject(wrappedValue: model); _hasLoadedLibrary = State(initialValue: hasLoadedLibrary)
    _showAdvanced = State(initialValue: model.presentation.hasAdvancedSettings)
  }
  private var entries: [OwlTemplateEntry] { model.entries }
  private func filter() { model.filter(search, tag: selectedTag, promptOnly: promptOnly) }
  var body: some View {
    GeometryReader { geometry in
      if geometry.size.width >= 620 {
        HStack(alignment: .top, spacing: 0) {
          VStack(alignment: .leading, spacing: 10) {
            libraryHeaderControls; libraryBodyContent(compact: false).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            OwlTemplateCloudSyncSection(sync: cloudSync, palette: palette, reduceTransparency: reduceTransparency)
            SettingsCardDivider(palette: palette); libraryManagementDisclosure
          }.padding(14).frame(width: 236).frame(maxHeight: .infinity)
          Rectangle().fill(palette.ink.opacity(0.08)).frame(width: 1).frame(maxHeight: .infinity)
          VStack(spacing: 0) { ScrollView { editorCards.padding(16) }; stickySaveBar }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView {
          VStack(alignment: .leading, spacing: 14) {
            libraryHeaderControls; libraryBodyContent(compact: true)
            OwlTemplateCloudSyncSection(sync: cloudSync, palette: palette, reduceTransparency: reduceTransparency)
            SettingsCardDivider(palette: palette); libraryManagementDisclosure
            SettingsCardDivider(palette: palette); editorCards
          }.padding(16)
        }.safeAreaInset(edge: .bottom, spacing: 0) { stickySaveBar }
      }
    }.background(OwlTemplateFilePanelWindow(host: filePanelHost).frame(width: 0, height: 0))
      .onAppear { cloudSync.syncIfEnabled(minInterval: 5) }.onDisappear { filePanelHost.activePanel?.cancel(nil) }
      .task { guard !hasLoadedLibrary else { return }; await model.loadLibraryForEditing(); guard !Task.isCancelled else { return }; hasLoadedLibrary = true }
      .onChange(of: model.library) { _, latest in importPreview?.updateBaseline(latest) }.onChange(of: model.tags) { _, tags in if let tag = selectedTag, !tags.contains(tag) { selectedTag = nil } }
      .onChange(of: search) { filter() }.onChange(of: selectedTag) { filter() }.onChange(of: promptOnly, initial: true) { filter() }
      .onChange(of: model.draft.id, initial: true) { _, _ in showAdvanced = model.presentation.hasAdvancedSettings }
      .sheet(isPresented: $addingParameter) { OwlTemplateParameterForm(parameter: nil) { model.insertParameter(name: $0, required: $1, defaultValue: $2, options: $3, at: model.bodySelection) } }
      .sheet(item: $editingParameter) { param in OwlTemplateParameterForm(parameter: param) { model.updateParameter(param, required: $1, defaultValue: $2, options: $3) } }
    .alert("启用动态字段语法？", isPresented: $showSyntaxChange) {
      Button("取消", role: .cancel) { pendingLegacyInsertion = nil }; Button("启用并检查预览") { model.edit("standard"); performLegacyInsertion() }
    } message: { Text("正文保持不变。原来的单花括号可能开始解释为参数、剪贴板或日期；请检查下方诊断与预览后再保存。") }
    .confirmationDialog("当前草稿尚未保存", isPresented: $showingUnsaved, titleVisibility: .visible) {
      Button("保存并继续") { if model.save() { onTemplatesChanged?(); performPending() } }.disabled(!hasLoadedLibrary || !model.canEdit)
      Button("放弃草稿并继续", role: .destructive) { performPending() }; Button("取消", role: .cancel) { pendingAction = nil }
    }
    .alert("删除这个模板？", isPresented: $showingDelete, presenting: deletion) { entry in
      Button("取消", role: .cancel) { deletion = nil }; Button("删除", role: .destructive) { if model.delete(entry) { onTemplatesChanged?() }; deletion = nil }
    } message: { Text($0.title + " · " + String($0.id.uuidString.prefix(8)) + "\n" + ($0.trigger ?? "仅搜索") + " · " + $0.tags.joined(separator: "、") + "\n" + String($0.body.prefix(160))) }
    .sheet(item: $importPreview) { OwlRaycastImportView(preview: $0) { try model.importRaycast($0); onTemplatesChanged?() } }
  }
  private var libraryHeaderControls: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(alignment: .center, spacing: 8) {
        Text("快捷片段").font(.system(size: 16, weight: .semibold)).foregroundStyle(palette.ink); Spacer(minLength: 4)
        Button { withSavedDraft { model.newDraft(category: promptOnly ? .prompt : .general) } } label: {
          HStack(spacing: 4) { Image(systemName: "plus").font(.system(size: 11, weight: .semibold)); Text("新建").font(.system(size: 12, weight: .medium)) }
            .foregroundStyle(palette.onAccent).padding(.horizontal, 10).padding(.vertical, 5).background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(palette.accent))
        }.buttonStyle(.owlPlain).accessibilityLabel("新建").accessibilityIdentifier(OwlAccessibilityID.Templates.newDraft)
      }
      let hotkeyLabel = OwlHotKeySlot.quickSendPanel.current?.label ?? "未设置"
      HStack(spacing: 6) { Text("呼出面板").font(.system(size: 11)).foregroundStyle(palette.ink3); KeyChip(hotkeyLabel, palette: palette) }
        .accessibilityElement(children: .combine).accessibilityLabel("面板快捷键：\(hotkeyLabel)")
        .accessibilityValue(hotkeyLabel).accessibilityIdentifier(OwlAccessibilityID.Templates.panelHotkey)
      Button { model.setAutomaticEnabled(!model.automaticEnabled) } label: {
        HStack(spacing: 8) { Text("启用自动展开").font(.system(size: 13)).foregroundStyle(palette.ink); Spacer(minLength: 4); OwlPillToggle(isOn: model.automaticEnabled, palette: palette) }
          .padding(.horizontal, 10).padding(.vertical, 7).owlTemplateSurface(reduceTransparency ? palette.card : palette.card.opacity(0.92), border: palette.ink.opacity(0.07))
      }.buttonStyle(.owlPlain).accessibilityElement(children: .combine).accessibilityAddTraits(model.automaticEnabled ? [.isButton, .isSelected] : .isButton)
        .accessibilityLabel("启用自动展开").accessibilityValue(model.automaticEnabled ? "on" : "off").accessibilityIdentifier(OwlAccessibilityID.Templates.automaticEnabled)
      if hasLoadedLibrary && model.migratableAutomaticCount > 0 {
        Button { if model.enableAutomaticAll() { onTemplatesChanged?() } } label: {
          Text("一键启用自动展开（\(model.migratableAutomaticCount) 条）").font(.system(size: 12, weight: .medium)).foregroundStyle(palette.accent)
            .frame(maxWidth: .infinity, alignment: .leading).padding(8).background(palette.accent.opacity(0.10), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        }.buttonStyle(.owlPlain).disabled(!model.canEdit).accessibilityValue("\(model.migratableAutomaticCount)").accessibilityIdentifier(OwlAccessibilityID.Templates.enableAutomaticAll)
      }
      OwlSegmentedControl(
        selection: $promptOnly, options: [("全部", false), ("提示词", true)], palette: palette,
        accessibilityID: OwlAccessibilityID.Templates.categoryFilter, segmentID: OwlAccessibilityID.Templates.categoryFilterOption
      ).accessibilityLabel("内容筛选")
      TextField("搜索标题、正文、标签或触发词", text: $search).textFieldStyle(.roundedBorder).accessibilityIdentifier(OwlAccessibilityID.Templates.searchField)
      let tags = model.tags
      if tags.count > 1 || (tags.count == 1 && !model.library.entries.allSatisfy { $0.tags.contains(tags[0]) }) {
        Picker("标签筛选", selection: $selectedTag) { Text("全部标签").tag(nil as String?); ForEach(tags, id: \.self) { Text($0).tag(Optional($0)) } }
          .accessibilityValue(selectedTag ?? "all").accessibilityIdentifier(OwlAccessibilityID.Templates.tagFilter)
      }
    }
  }
  @ViewBuilder
  private func libraryBodyContent(compact: Bool) -> some View {
    if !hasLoadedLibrary { ProgressView("正在读取模板…").controlSize(.small) } else if model.library.entries.isEmpty {
      OwlTemplateStarterCard(palette: palette, theme: theme, reduceTransparency: reduceTransparency, canEdit: model.canEdit) {
        withSavedDraft { if model.installStarterPack() { onTemplatesChanged?() } }
      }
    } else if entries.isEmpty { Text("无匹配条目").font(.caption).foregroundStyle(palette.ink3) } else {
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 6) {
          ForEach(entries) { entry in OwlTemplateEntryRow(entry: entry, selected: model.draft.id == entry.id, palette: palette) { withSavedDraft { model.select(entry) } } }
        }.padding(.vertical, 2)
      }.frame(maxHeight: compact ? 220 : .infinity)
    }
  }
  private var libraryManagementDisclosure: some View {
    DisclosureGroup {
      VStack(alignment: .leading, spacing: 8) {
        Button("导入 Raycast JSON…") { withSavedDraft { chooseRaycastImport() } }.disabled(!hasLoadedLibrary || !model.canEdit).accessibilityIdentifier(OwlAccessibilityID.Templates.importRaycast)
        Button("导出模板库 JSON…", action: exportBackup).disabled(!hasLoadedLibrary || !model.canEdit).accessibilityIdentifier(OwlAccessibilityID.Templates.exportBackup)
        DisclosureGroup {
          VStack(alignment: .leading, spacing: 8) {
            Text("仅在法墨激活时工作。多个工具使用同一触发词时，请自行选择由哪个工具处理。").font(.caption).foregroundStyle(palette.ink3)
            ForEach(model.disabledBundleIDs, id: \.self) { bundleID in
              let label = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID).map { "\($0.deletingPathExtension().lastPathComponent) · \(bundleID)" } ?? bundleID
              HStack { Text(label).font(.caption).lineLimit(1).textSelection(.enabled); Spacer(); Button("移除") { model.removeDisabledBundleID(bundleID) }.font(.caption) }
            }
            HStack(spacing: 6) {
              Button("选择应用…", action: chooseDisabledApp).accessibilityIdentifier(OwlAccessibilityID.Templates.pickDisabledApp)
              Button("添加 ID") { if model.addDisabledBundleID(disabledBundleIDInput) { disabledBundleIDInput = "" } }
                .disabled(disabledBundleIDInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty).accessibilityIdentifier(OwlAccessibilityID.Templates.addDisabledApp)
            }
            TextField("或手动输入 bundle ID（如 com.apple.TextEdit）", text: $disabledBundleIDInput).textFieldStyle(.roundedBorder).accessibilityIdentifier(OwlAccessibilityID.Templates.automaticDisabledApp)
          }.padding(.top, 6)
        } label: { Text("禁用自动展开的应用").accessibilityIdentifier(OwlAccessibilityID.Templates.disabledAppsDisclosure) }
      }.padding(.top, 8)
    } label: { Text("库管理与导入导出").accessibilityIdentifier(OwlAccessibilityID.Templates.libraryManagement) }
      .font(.system(size: 12.5, weight: .medium)).foregroundStyle(palette.ink2)
  }
  private var stickySaveBar: some View {
    VStack(spacing: 0) { SettingsCardDivider(palette: palette); saveBar.padding(.horizontal, 16).padding(.vertical, 12) }.background(palette.card2)
  }
  private var editorCards: some View {
    let parsed = model.parsed; let presentation = model.presentation
    return VStack(alignment: .leading, spacing: 14) {
      if model.draft.isPendingReview { reviewCard }
      if let source = model.draft.importSource {
        SettingsCard(title: "导入来源", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
          DisclosureGroup("Raycast 导入来源（原文保留）") {
            VStack(alignment: .leading, spacing: 4) {
              Text("来源标题：" + source.originalName).font(.caption); Text("来源 keyword：" + (source.originalKeyword ?? "（未设置）")).font(.caption)
              Text(verbatim: source.originalBody).font(.caption.monospaced()).textSelection(.enabled)
            }.padding(.top, 4)
          }
        }
      }
      if model.library.entries.contains(where: { $0.id == model.draft.id }) && !entries.contains(where: { $0.id == model.draft.id }) {
        Text("正在编辑筛选外条目；草稿已保留。").font(.caption).foregroundStyle(palette.ink2)
      }
      basicAndTriggerCard(presentation: presentation)
      bodyAndVariablesCard(parsed: parsed, presentation: presentation)
      OwlTemplateAdvancedCard(
        model: model, palette: palette, theme: theme, reduceTransparency: reduceTransparency, showAdvanced: $showAdvanced,
        onTemporalInsert: { triggerBodyInsertion(.temporal(kind: $0, format: $1, offset: $2)) },
        onUpgradeSyntax: { pendingLegacyInsertion = nil; showSyntaxChange = true }
      )
    }
  }
  private var reviewCard: some View {
    SettingsCard(title: "待处理核对", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 8) {
        Text("导入待处理：可保存修改，但不能调用。修正后验证启用，或明确转为普通文本。").font(.caption).foregroundStyle(.orange)
        HStack {
          Button("验证并启用") { model.enableReviewedDraft() }.accessibilityIdentifier(OwlAccessibilityID.Templates.reviewEnable)
          Button("按字面保留：转为普通文本") { model.convertReviewedDraftToPlainText() }.accessibilityIdentifier(OwlAccessibilityID.Templates.reviewPlain)
        }
        ForEach(Array(model.issues.enumerated()), id: \.offset) { _, issue in
          Text(issue.location(in: model.draft.body) + "：" + issue.message).font(.caption).foregroundStyle(.orange)
        }
      }
    }
  }
  private func basicAndTriggerCard(presentation: OwlTemplateEditorPresentation) -> some View {
    SettingsCard(title: "基本与触发", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 8) {
          TextField("标题（必填）", text: Binding(get: { model.draft.title }, set: { model.edit("title", ["text": $0]) }))
            .textFieldStyle(.roundedBorder).accessibilityIdentifier(OwlAccessibilityID.Templates.title)
          Button { model.edit("pin") } label: {
            HStack(spacing: 4) { Image(systemName: model.draft.isPinned ? "pin.fill" : "pin").font(.system(size: 11, weight: .medium)); Text("置顶").font(.system(size: 12, weight: .medium)) }
              .foregroundStyle(model.draft.isPinned ? palette.onAccent : palette.ink2).padding(.horizontal, 10).padding(.vertical, 5)
              .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(model.draft.isPinned ? palette.accent : palette.ink.opacity(0.06)))
          }.buttonStyle(.owlPlain).accessibilityAddTraits(model.draft.isPinned ? [.isButton, .isSelected] : .isButton).accessibilityLabel("置顶")
            .accessibilityValue(model.draft.isPinned ? "on" : "off").accessibilityIdentifier(OwlAccessibilityID.Templates.pinToggle)
        }
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(title: "归类为提示词", subtitle: "开启后可在 ⌃⇧S 的「提示词」分栏直接筛选", isOn: model.draft.category == .prompt, palette: palette,
          accessibilityID: OwlAccessibilityID.Templates.categoryPrompt) { model.setCategory(model.draft.category == .prompt ? .general : .prompt) }
        SettingsCardDivider(palette: palette)
        VStack(alignment: .leading, spacing: 8) {
          HStack(spacing: 8) { Text("触发词").font(.system(size: 13, weight: .medium)).foregroundStyle(palette.ink); Spacer(minLength: 8); triggerBadge(presentation.triggerStatus) }
          TextField("触发词（选填，例如 ;think）", text: Binding(get: { model.draft.trigger ?? "" }, set: { model.setTrigger($0) })).textFieldStyle(.roundedBorder)
            .accessibilityIdentifier(OwlAccessibilityID.Templates.trigger)
          if let suggestion = model.automaticTriggerSuggestion {
            Button { model.setTrigger(suggestion) } label: {
              HStack(spacing: 6) { Image(systemName: "wand.and.stars").font(.system(size: 11, weight: .semibold)); Text("加上 ; 自动展开（\(suggestion)）").font(.system(size: 12, weight: .medium)) }
                .foregroundStyle(palette.onAccent).padding(.horizontal, 10).padding(.vertical, 6).background(Capsule().fill(palette.accent))
            }.buttonStyle(.owlPlain).accessibilityIdentifier(OwlAccessibilityID.Templates.fixTriggerPrefix)
          }
        }
      }
    }
  }
  private func triggerBadge(_ status: OwlTemplateEditorPresentation.TriggerStatus) -> some View {
    let badge: (label: String, fg: Color, bg: Color) = {
      switch status {
      case .automatic:
        if !model.presentation.automaticValid { return ("需 ; 或 / 前缀", .orange, Color.orange.opacity(0.14)) }
        let label = model.draft.expansionMode == .immediate ? "自动立即展开" : "分隔符后自动展开"
        return (label, Color(nsColor: OwlProvenanceColor.verified), Color(nsColor: OwlProvenanceColor.verified).opacity(0.14))
      case .candidate: return ("大写 K 候选", Color(nsColor: OwlProvenanceColor.project), Color(nsColor: OwlProvenanceColor.project).opacity(0.14))
      case .searchOnly: return ("仅 ⌃⇧S 面板搜索", palette.ink2, palette.ink.opacity(0.08))
      }
    }()
    return Text(badge.label).font(.system(size: 11, weight: .medium)).foregroundStyle(badge.fg).padding(.horizontal, 8).padding(.vertical, 3).background(Capsule().fill(badge.bg))
      .accessibilityValue(badge.label).accessibilityIdentifier(OwlAccessibilityID.Templates.triggerBadge)
  }
  private func bodyAndVariablesCard(parsed: OwlTemplateEngine.Parsed, presentation: OwlTemplateEditorPresentation) -> some View {
    let preview = model.preview; let brackets = model.detectedBrackets
    return SettingsCard(title: "正文与动态变量", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 6) {
          toolbarChip("+ 参数", id: OwlAccessibilityID.Templates.insertParameter) { triggerBodyInsertion(.parameter) }
          toolbarChip("+ 剪贴板", id: OwlAccessibilityID.Templates.insertClipboard) { triggerBodyInsertion(.clipboard) }
          toolbarChip("+ 今日日期", id: OwlAccessibilityID.Templates.insertDateQuick) { triggerBodyInsertion(.quickDate) }
          toolbarChip("+ 光标", id: OwlAccessibilityID.Templates.insertCursor) { triggerBodyInsertion(.cursor) }
          Spacer(minLength: 0)
        }
        if !brackets.isEmpty { bracketBanner(brackets) }
        OwlTemplateBodyEditor(
          documentID: model.draft.id, text: Binding(get: { model.draft.body }, set: { model.setBody($0) }),
          selectedRange: $model.bodySelection, pendingCaretLocation: $model.pendingCaretLocation, diagnosticSelection: $diagnosticSelection, palette: palette
        ).frame(height: 172).owlTemplateSurface(palette.card2, border: palette.ink.opacity(0.14))
        if !preview.diagnostics.isEmpty { diagnosticsView(preview.diagnostics) }
        if presentation.showPreviewSection { SettingsCardDivider(palette: palette); previewSection(parsed: parsed, preview: preview) }
      }
    }
  }
  private func bracketBanner(_ brackets: [String]) -> some View {
    HStack(alignment: .center, spacing: 10) {
      VStack(alignment: .leading, spacing: 2) {
        Text("检测到占位符：" + brackets.map { "[\($0)]" }.joined(separator: "、")).font(.system(size: 12, weight: .medium)).foregroundStyle(palette.ink).lineLimit(2)
        Text("可一键转为可填参数，触发时弹窗填写。").font(.system(size: 11)).foregroundStyle(palette.ink2)
      }
      Spacer(minLength: 8)
      Button("一键转为可填参数") { model.convertBracketsToParameters() }
        .font(.system(size: 12, weight: .medium)).foregroundStyle(palette.onAccent).padding(.horizontal, 10).padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(palette.accent)).buttonStyle(.owlPlain).accessibilityIdentifier(OwlAccessibilityID.Templates.convertBrackets)
    }.padding(10).owlTemplateSurface(palette.accent.opacity(0.09), border: palette.accent.opacity(0.22))
  }
  private func toolbarChip(_ title: String, id: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(title).font(.system(size: 12, weight: .medium)).foregroundStyle(palette.ink).padding(.horizontal, 9).padding(.vertical, 5)
        .owlTemplateSurface(palette.ink.opacity(0.06), border: palette.ink.opacity(0.10), radius: 6)
    }.buttonStyle(.owlPlain).accessibilityIdentifier(id)
  }
  private func triggerBodyInsertion(_ insertion: OwlTemplateLegacyInsertion) {
    if model.draft.syntax == .legacyDoubleBraces { pendingLegacyInsertion = insertion; showSyntaxChange = true; return }; applyInsertion(insertion)
  }
  private func performLegacyInsertion() { guard let insertion = pendingLegacyInsertion else { return }; pendingLegacyInsertion = nil; applyInsertion(insertion) }
  private func applyInsertion(_ insertion: OwlTemplateLegacyInsertion) {
    let range = model.bodySelection
    switch insertion {
    case .parameter: addingParameter = true
    case .clipboard: _ = model.insertClipboardField(at: range)
    case .quickDate: _ = model.insertTemporalField(kind: .date, format: "yyyy-MM-dd", offset: "", at: range)
    case .cursor: _ = model.insertCursorField(at: range)
    case .temporal(let kind, let format, let offset): _ = model.insertTemporalField(kind: kind, format: format, offset: offset, at: range)
    }
  }
  private func previewSection(parsed: OwlTemplateEngine.Parsed, preview: OwlTemplateEngine.Evaluation) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      if !parsed.parameters.isEmpty {
        Text("参数与试填").font(.system(size: 13, weight: .semibold)).foregroundStyle(palette.ink)
        ForEach(parsed.parameters) { parameter in
          VStack(alignment: .leading, spacing: 4) {
            HStack {
              Text(parameter.name + (parameter.isRequired ? " · 必填" : " · 可选")).font(.system(size: 12, weight: .medium)).foregroundStyle(palette.ink)
              Spacer(); Button("设置") { editingParameter = parameter }.font(.caption)
            }
            if parameter.options.isEmpty {
              TextField("试填以查看结果", text: Binding(get: { model.previewValues[parameter.key] ?? "" }, set: { model.previewValues[parameter.key] = $0 }), axis: .vertical)
                .textFieldStyle(.roundedBorder).lineLimit(1...4)
            } else {
              Picker("试填", selection: Binding<String?>(get: { model.previewValues[parameter.key] }, set: { model.previewValues[parameter.key] = $0 })) {
                Text("请选择").tag(nil as String?); ForEach(parameter.options, id: \.self) { Text($0).tag(Optional($0)) }
              }
            }
            if !parameter.isRequired { Button("本次留空") { model.previewValues[parameter.key] = "" }.font(.caption) }
          }
        }
      }
      Text("展开结果预览（试填值不保存）").font(.caption).foregroundStyle(palette.ink2)
      if let offset = preview.cursorOffset {
        Text(OwlTemplateCursorPlacement.positionDescription(text: preview.previewText, offset: offset)).font(.caption).foregroundStyle(palette.ink2)
          .accessibilityIdentifier(OwlAccessibilityID.Templates.editorCursorPreview)
      }
      ScrollView(.vertical) {
        Text(verbatim: preview.previewText).font(.system(size: 12, design: .monospaced)).foregroundStyle(palette.ink)
          .textSelection(.enabled).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .topLeading)
      }.padding(10).frame(minHeight: 72, maxHeight: 132).owlTemplateSurface(palette.card2, border: palette.ink.opacity(0.08)).accessibilityIdentifier(OwlAccessibilityID.Templates.preview)
    }
  }
  private func diagnosticsView(_ diagnostics: [OwlTemplateEngine.Diagnostic]) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      ForEach(Array(diagnostics.enumerated()), id: \.offset) { _, diagnostic in
        Button { diagnosticSelection = diagnostic.range } label: {
          Text(diagnostic.location(in: model.draft.body) + "：" + model.diagnosticMessage(diagnostic) + " 查看位置")
            .font(.caption).foregroundStyle(diagnostic.severity == .error ? .red : .orange)
        }.buttonStyle(.owlPlain)
      }
    }
  }
  private var saveBar: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(spacing: 8) {
        Button("保存") { if model.save() { onTemplatesChanged?() } }.accessibilityIdentifier(OwlAccessibilityID.Templates.save)
          .disabled(!hasLoadedLibrary || !model.canEdit).buttonStyle(OwlFilledButtonStyle(palette: palette)).fixedSize()
        Button("复制为新条目") { withSavedDraft { model.edit("duplicate") } }.disabled(!hasLoadedLibrary || !model.canEdit)
          .buttonStyle(OwlTemplateSecondaryButtonStyle(palette: palette)).accessibilityIdentifier(OwlAccessibilityID.Templates.duplicate)
        Button("删除…", role: .destructive) { deletion = model.library.entries.first { $0.id == model.draft.id }; showingDelete = deletion != nil }
          .disabled(!model.canEdit || !model.library.entries.contains { $0.id == model.draft.id })
          .buttonStyle(OwlTemplateSecondaryButtonStyle(palette: palette)).accessibilityIdentifier(OwlAccessibilityID.Templates.delete)
        Spacer()
      }
      if !model.status.isEmpty {
        Text(model.status).font(.caption).foregroundStyle(palette.ink2).fixedSize(horizontal: false, vertical: true)
          .accessibilityValue(model.status).accessibilityIdentifier(OwlAccessibilityID.Templates.status)
      }
    }
  }
  private func withSavedDraft(_ action: @escaping () -> Void) { if model.hasUnsavedChanges { pendingAction = action; showingUnsaved = true } else { action() } }
  private func performPending() {
    let action = pendingAction; pendingAction = nil
    if let saved = model.library.entries.first(where: { $0.id == model.draft.id }) { model.select(saved) } else { model.newDraft(category: promptOnly ? .prompt : .general) }
    action?()
  }
  private func exportBackup() {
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
  private func chooseDisabledApp() {
    let panel = NSOpenPanel()
    panel.allowedContentTypes = [.application]; panel.directoryURL = URL(fileURLWithPath: "/Applications", isDirectory: true); panel.message = "选择要禁用自动展开的应用。"
    presentFilePanel(panel) { [weak model] url in
      guard let model else { return }
      guard let id = Bundle(url: url)?.bundleIdentifier else { model.status = "无法读取该应用的 bundle ID。"; return }
      _ = model.addDisabledBundleID(id)
    }
  }
  private func chooseRaycastImport() {
    let panel = NSOpenPanel(); panel.allowedContentTypes = [.json]; panel.message = "选择 Raycast 基础 JSON；下一步预览并选择要导入的条目。"
    presentFilePanel(panel) { [weak model] url in
      guard let model else { return }
      do { importPreview = try OwlRaycastImport(dataDir: model.dataDir).preview(data: Data(contentsOf: url)) } catch { model.status = error.localizedDescription }
    }
  }
  private func presentFilePanel(_ panel: NSSavePanel, selection: @escaping (URL) -> Void) {
    guard let window = filePanelHost.window, window.isVisible, !filePanelHost.isPresenting else { model.status = "请先返回设置窗口，再打开文件选择。"; return }
    filePanelHost.isPresenting = true; let host = filePanelHost
    DispatchQueue.main.async { [weak window, weak host] in
      guard let host, let window, window.isVisible, host.window === window, window.attachedSheet == nil else { host?.isPresenting = false; return }
      host.activePanel = panel
      panel.beginSheetModal(for: window) { [weak panel, weak window, weak host] response in
        host?.isPresenting = false; host?.activePanel = nil; guard response == .OK, let url = panel?.url else { return }
        DispatchQueue.main.async { [weak window, weak host] in guard let window, window.isVisible, host?.window === window else { return }; selection(url) }
      }
    }
  }
}
private struct OwlTemplateStarterCard: View {
  let palette: OwlCandidatePalette; let theme: OwlCandidateTheme; let reduceTransparency: Bool; let canEdit: Bool; let onInstall: () -> Void
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 6) {
        Image(systemName: "sparkles").font(.system(size: 13, weight: .semibold)).foregroundStyle(palette.accent)
        Text("快速上手").font(.system(size: 13, weight: .semibold)).foregroundStyle(palette.ink)
      }
      Text("还没有快捷片段。可直接在右侧新建，或载入 3 条示例体验：").font(.system(size: 12)).foregroundStyle(palette.ink2).fixedSize(horizontal: false, vertical: true)
      VStack(alignment: .leading, spacing: 4) {
        ForEach([(";today", "今日日期"), (";clip", "剪贴板整理"), (";brainstorm", "写作思辨")], id: \.0) { trigger, label in
          HStack(spacing: 6) { Text(trigger).owlTriggerChip(palette); Text(label).font(.system(size: 11.5)).foregroundStyle(palette.ink2) }
        }
      }
      Button("载入 3 条入门示例", action: onInstall).buttonStyle(OwlFilledButtonStyle(palette: palette)).disabled(!canEdit).accessibilityIdentifier(OwlAccessibilityID.Templates.installStarters)
    }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
      .owlTemplateSurface(reduceTransparency ? palette.card : palette.card.opacity(0.92), border: palette.accent.opacity(0.22), radius: theme.cornerRadius)
  }
}
private struct OwlTemplateEntryRow: View {
  let entry: OwlTemplateEntry; let selected: Bool; let palette: OwlCandidatePalette; let onSelect: () -> Void
  var body: some View {
    Button(action: onSelect) {
      VStack(alignment: .leading, spacing: 3) {
        HStack(spacing: 5) {
          if entry.isPinned { Image(systemName: "pin.fill").font(.system(size: 10)).foregroundStyle(palette.accent).accessibilityHidden(true) }
          Text(entry.title).font(.system(size: 13, weight: selected ? .semibold : .medium)).foregroundStyle(palette.ink).lineLimit(1); Spacer(minLength: 4)
          if entry.category == .prompt { Image(systemName: "sparkles").font(.system(size: 10)).foregroundStyle(palette.accent).accessibilityHidden(true) }
        }
        if entry.isPendingReview { Text("待处理 · 不可执行").font(.caption2).foregroundStyle(.orange) }
        if let trigger = entry.trigger { Text(trigger).owlTriggerChip(palette) }
        if !entry.tags.isEmpty { Text(entry.tags.joined(separator: " · ")).font(.caption2).foregroundStyle(palette.ink3).lineLimit(1) }
      }.frame(maxWidth: .infinity, alignment: .leading).padding(8)
        .owlTemplateSurface(selected ? palette.accent.opacity(0.12) : .clear, border: selected ? palette.accent.opacity(0.28) : .clear).contentShape(Rectangle())
    }.buttonStyle(.owlPlain).accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
      .accessibilityValue(selected ? "selected" : "unselected").accessibilityIdentifier(OwlAccessibilityID.Templates.entryRow(entry.id.uuidString))
  }
}
private struct OwlTemplateAdvancedCard: View {
  @ObservedObject var model: OwlTemplateEditorModel; let palette: OwlCandidatePalette; let theme: OwlCandidateTheme; let reduceTransparency: Bool
  @Binding var showAdvanced: Bool; let onTemporalInsert: (OwlTemplateEngine.TemporalKind, String, String) -> Void; let onUpgradeSyntax: () -> Void
  @State private var newTag = ""; @State private var temporalFormat = ""; @State private var temporalOffset = ""
  var body: some View {
    SettingsCard(title: "", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      DisclosureGroup(isExpanded: $showAdvanced) {
        VStack(alignment: .leading, spacing: 12) {
          Picker("调用方式", selection: Binding(get: { model.draft.invocationMode }, set: { model.setInvocationMode($0) })) {
            Text("仅搜索").tag(OwlTemplateEntry.InvocationMode.searchOnly); Text("候选确认（大写 K）").tag(OwlTemplateEntry.InvocationMode.candidate); Text("自动展开").tag(OwlTemplateEntry.InvocationMode.automatic)
          }.accessibilityValue(model.draft.invocationMode.rawValue).accessibilityIdentifier(OwlAccessibilityID.Templates.invocationMode)
          if model.draft.invocationMode == .candidate { Text("输入大写 K 后接触发词，选择候选调用；普通拼音不会混入模板。也可从模板面板搜索调用。").font(.caption).foregroundStyle(palette.ink2) }
          if model.draft.invocationMode == .automatic {
            Picker("展开时机", selection: Binding(get: { model.draft.expansionMode }, set: { model.edit("expansion", ["mode": $0.rawValue]) })) {
              Text("立即展开").tag(OwlTemplateEntry.ExpansionMode.immediate)
              Text("分隔符后保留").tag(OwlTemplateEntry.ExpansionMode.delimiterKeep)
              Text("分隔符后丢弃").tag(OwlTemplateEntry.ExpansionMode.delimiterDrop)
            }.accessibilityValue(model.draft.expansionMode.rawValue).accessibilityIdentifier(OwlAccessibilityID.Templates.expansionMode)
            Text("自动触发词须为 ;、;;、/、\\、: 后接字母、数字、下划线或连字符，区分大小写。分隔符：空格、Tab、Return，以及中英文标点。").font(.caption).foregroundStyle(palette.ink2)
          }
          SettingsCardDivider(palette: palette)
          VStack(alignment: .leading, spacing: 6) {
            Text("标签").font(.caption).foregroundStyle(palette.ink2)
            ForEach(Array(model.draft.tags.enumerated()), id: \.offset) { index, tag in
              HStack { Text(tag).font(.system(size: 12.5)); Spacer(); Button("移除") { model.edit("remove_tag", ["index": index]) }.font(.caption) }
            }
            HStack {
              TextField("添加一个标签", text: $newTag).textFieldStyle(.roundedBorder).onSubmit { model.addTag(newTag); newTag = "" }
              Button("添加") { model.addTag(newTag); newTag = "" }.disabled(newTag.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
          }
          SettingsCardDivider(palette: palette)
          Picker("正文类型", selection: Binding(get: { model.draft.bodyType }, set: { model.edit("type", ["type": $0.rawValue]) })) {
            Text("普通文本").tag(OwlTemplateEntry.BodyType.plainText); Text("模板").tag(OwlTemplateEntry.BodyType.template)
          }.accessibilityValue(model.draft.bodyType.rawValue).accessibilityIdentifier(OwlAccessibilityID.Templates.bodyType)
          if model.draft.bodyType == .template && model.draft.syntax == .legacyDoubleBraces {
            HStack {
              Text("旧式变量：只解释双花括号，单花括号原样保留。").font(.caption).foregroundStyle(palette.ink2); Spacer()
              Button("启用动态字段语法…", action: onUpgradeSyntax)
            }
          }
          SettingsCardDivider(palette: palette)
          DisclosureGroup("插入日期与时间字段") {
            VStack(alignment: .leading, spacing: 8) {
              TextField("格式（留空使用系统默认）", text: $temporalFormat).textFieldStyle(.roundedBorder).accessibilityIdentifier(OwlAccessibilityID.Templates.temporalFormat)
              Text("例如 yyyy-MM-dd、HH:mm:ss；yyyy 是日历年，YYYY 是周所属年；英文原文放在单引号内。").font(.caption).foregroundStyle(palette.ink3)
              Link("Unicode 日期格式说明", destination: URL(string: "https://unicode.org/reports/tr35/tr35-dates.html#Date_Field_Symbol_Table")!).font(.caption)
              TextField("偏移（例如 +1M -2d 或 +30m）", text: $temporalOffset).textFieldStyle(.roundedBorder).accessibilityIdentifier(OwlAccessibilityID.Templates.temporalOffset)
              Text("m 是分钟，M 是月；多个偏移从左到右依次计算。").font(.caption).foregroundStyle(palette.ink3)
              HStack {
                Button("插入日期") { onTemporalInsert(.date, temporalFormat, temporalOffset) }.accessibilityIdentifier(OwlAccessibilityID.Templates.insertDate)
                Button("插入时间") { onTemporalInsert(.time, temporalFormat, temporalOffset) }.accessibilityIdentifier(OwlAccessibilityID.Templates.insertTime)
                Button("插入日期时间") { onTemporalInsert(.datetime, temporalFormat, temporalOffset) }.accessibilityIdentifier(OwlAccessibilityID.Templates.insertDatetime)
              }
              Text("使用或明确预览时取一次时间；填空和插入沿用本次时间、时区、区域与日历。").font(.caption).foregroundStyle(palette.ink3)
            }.padding(.top, 6)
          }
          SettingsCardDivider(palette: palette)
          SettingsToggleRow(
            title: "开放给 Agent", subtitle: "开启后本机 Agent 可以读取并预览此条目；写入输入框仍需你在法墨的预览里确认。",
            isOn: model.draft.isExposedToAgents, palette: palette, accessibilityID: OwlAccessibilityID.Templates.exposedToAgents
          ) { model.edit("exposure") }
        }.padding(.top, 10)
      } label: { Text("高级设置").accessibilityIdentifier(OwlAccessibilityID.Templates.advancedDisclosure) }
        .font(.system(size: 13, weight: .medium)).foregroundStyle(palette.ink)
    }
  }
}
private extension View {
  func owlTriggerChip(_ palette: OwlCandidatePalette) -> some View {
    font(.system(size: 11, design: .monospaced)).foregroundStyle(palette.ink2)
      .padding(.horizontal, 6).padding(.vertical, 1.5).background(palette.ink.opacity(0.06), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
  }
}
private struct OwlTemplateSecondaryButtonStyle: ButtonStyle {
  let palette: OwlCandidatePalette; @Environment(\.isEnabled) private var isEnabled
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.font(.system(size: 14, weight: .medium)).foregroundStyle(palette.ink2).padding(.horizontal, 12).padding(.vertical, 9)
      .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(palette.ink.opacity(configuration.isPressed ? 0.10 : 0.04)))
      .opacity(isEnabled ? 1 : 0.4).contentShape(Rectangle())
  }
}
private struct OwlTemplateParameterForm: View {
  let parameter: OwlTemplateEngine.Parameter?; let onSave: (String, Bool, String?, String) -> Bool
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""; @State private var required = true; @State private var hasDefault = false
  @State private var defaultValue = ""; @State private var options = ""; @State private var error = ""
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text(parameter == nil ? "插入参数" : "参数设置").font(.headline)
      TextField("名称（留空为独立匿名参数）", text: $name).disabled(parameter != nil)
      Toggle("必填", isOn: $required); Toggle("使用默认值", isOn: $hasDefault)
      if hasDefault { TextField("默认值（可以为空）", text: $defaultValue) }
      TextField("预设选项（用英文逗号分隔，可留空）", text: $options)
      Text("未设置默认值时不自动选中第一项；可选参数允许本次明确留空。").font(.caption)
      if !error.isEmpty { Text(error).foregroundStyle(.red).font(.caption) }
      HStack {
        Button("取消") { dismiss() }.keyboardShortcut(.cancelAction); Spacer()
        Button("确定") { if onSave(name, required, hasDefault ? defaultValue : nil, options) { dismiss() } else { error = "参数设置无效或与正文声明冲突，请检查默认值和选项。" } }.keyboardShortcut(.defaultAction)
      }
    }.padding(22).frame(width: 420).onAppear {
      guard let parameter else { return }
      name = parameter.name; required = parameter.isRequired; hasDefault = parameter.defaultValue != nil
      defaultValue = parameter.defaultValue ?? ""; options = parameter.options.joined(separator: ", ")
    }
  }
}
private final class OwlTemplateFilePanelHost { weak var window: NSWindow?; weak var activePanel: NSSavePanel?; var isPresenting = false }
private struct OwlTemplateFilePanelWindow: NSViewRepresentable {
  let host: OwlTemplateFilePanelHost
  func makeNSView(context: Context) -> WindowView { WindowView(host: host) }
  func updateNSView(_ view: WindowView, context: Context) { host.window = view.window }
  final class WindowView: NSView {
    let host: OwlTemplateFilePanelHost; init(host: OwlTemplateFilePanelHost) { self.host = host; super.init(frame: .zero) }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); host.window = window }
  }
}
/// AppKit selection lets diagnostic highlights and Rust cursor insertions track UTF-16 ranges accurately.
private struct OwlTemplateBodyEditor: NSViewRepresentable {
  let documentID: UUID; @Binding var text: String; @Binding var selectedRange: NSRange
  @Binding var pendingCaretLocation: Int?; @Binding var diagnosticSelection: NSRange?; let palette: OwlCandidatePalette
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSTextView.scrollableTextView(); scroll.drawsBackground = true
    guard let editor = scroll.documentView as? NSTextView else { return scroll }
    context.coordinator.isSyncingFromModel = true; defer { context.coordinator.isSyncingFromModel = false }
    editor.delegate = context.coordinator; editor.isRichText = false; editor.isEditable = context.environment.isEnabled; editor.allowsUndo = true
    editor.smartInsertDeleteEnabled = false; editor.isAutomaticQuoteSubstitutionEnabled = false; editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticTextReplacementEnabled = false; editor.isAutomaticSpellingCorrectionEnabled = false
    editor.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
    editor.drawsBackground = true; editor.textContainerInset = NSSize(width: 6, height: 8); editor.setAccessibilityIdentifier(OwlAccessibilityID.Templates.body)
    applyColors(to: scroll, editor: editor); editor.string = text
    if NSMaxRange(selectedRange) <= (text as NSString).length { editor.setSelectedRange(selectedRange) }
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.parent = self
    guard let editor = scroll.documentView as? NSTextView else { return }
    context.coordinator.isSyncingFromModel = true; defer { context.coordinator.isSyncingFromModel = false }
    editor.isEditable = context.environment.isEnabled; applyColors(to: scroll, editor: editor)
    syncText(in: editor, coordinator: context.coordinator); applyPendingSelection(in: editor)
  }
  private func applyColors(to scroll: NSScrollView, editor: NSTextView) {
    scroll.backgroundColor = NSColor(palette.card2); editor.backgroundColor = NSColor(palette.card2)
    editor.textColor = NSColor(palette.ink); editor.insertionPointColor = NSColor(palette.ink)
  }
  private func syncText(in editor: NSTextView, coordinator: Coordinator) {
    if coordinator.documentID != documentID {
      editor.undoManager?.removeAllActions(); editor.string = text; coordinator.documentID = documentID
      if pendingCaretLocation == nil, diagnosticSelection == nil, NSMaxRange(selectedRange) <= (text as NSString).length { editor.setSelectedRange(selectedRange) }
      return
    }
    guard !editor.string.utf8.elementsEqual(text.utf8) else { return }
    let fullRange = NSRange(location: 0, length: (editor.string as NSString).length)
    if editor.shouldChangeText(in: fullRange, replacementString: text) { editor.textStorage?.replaceCharacters(in: fullRange, with: text); editor.didChangeText() } else { editor.string = text }
    if pendingCaretLocation == nil && diagnosticSelection == nil {
      DispatchQueue.main.async { let next = editor.selectedRange(); if self.selectedRange != next { self.selectedRange = next } }
    }
  }
  private func applyPendingSelection(in editor: NSTextView) {
    let textLength = (text as NSString).length
    if let caret = pendingCaretLocation {
      focus(NSRange(location: min(max(0, caret), textLength), length: 0), in: editor) { self.pendingCaretLocation = nil }
    } else if let selection = diagnosticSelection, NSMaxRange(selection) <= textLength {
      focus(selection, in: editor) { self.diagnosticSelection = nil }
    }
  }
  private func focus(_ range: NSRange, in editor: NSTextView, clearPending: @escaping () -> Void) {
    editor.setSelectedRange(range); editor.scrollRangeToVisible(range); editor.window?.makeFirstResponder(editor)
    DispatchQueue.main.async { clearPending(); if self.selectedRange != range { self.selectedRange = range } }
  }
  final class Coordinator: NSObject, NSTextViewDelegate {
    var parent: OwlTemplateBodyEditor; var documentID: UUID; var isSyncingFromModel = false
    init(_ parent: OwlTemplateBodyEditor) { self.parent = parent; self.documentID = parent.documentID }
    func textDidChange(_ notification: Notification) { guard !isSyncingFromModel, let editor = notification.object as? NSTextView else { return }; parent.text = editor.string; pushSelection(editor) }
    func textViewDidChangeSelection(_ notification: Notification) { guard !isSyncingFromModel, let editor = notification.object as? NSTextView else { return }; pushSelection(editor) }
    private func pushSelection(_ editor: NSTextView) { let range = editor.selectedRange(); if parent.selectedRange != range { parent.selectedRange = range } }
  }
}
