import Foundation
import Combine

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
  @discardableResult func edit(_ action: String, _ values: OwlFields = [:]) -> Bool {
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
  var savedDraft: OwlTemplateEntry? { library.entries.first { $0.id == draft.id } }

  func takePendingCaret() -> Int? {
    guard let pendingCaretLocation else { return nil }
    self.pendingCaretLocation = nil
    return pendingCaretLocation
  }

  func updateSelection(_ range: NSRange) {
    if bodySelection != range { bodySelection = range }
  }

  subscript(preview key: String) -> String? {
    get { previewValues[key] }
    set { previewValues[key] = newValue }
  }

  func exportBackup(to url: URL) {
    do {
      var bytes = try OwlTemplateStore.encoded(library)
      bytes.append(0x0A)
      try bytes.write(to: url, options: .atomic)
      status = "模板库 JSON 已导出。"
    } catch { status = error.localizedDescription }
  }

  func disableExpansion(for url: URL) {
    guard let id = Bundle(url: url)?.bundleIdentifier else {
      status = "无法读取该应用的 bundle ID。"
      return
    }
    _ = addDisabledBundleID(id)
  }

  func previewImport(from url: URL) -> OwlRaycastImport.Preview? {
    do {
      return try OwlRaycastImport(dataDir: dataDir).preview(data: Data(contentsOf: url))
    } catch {
      status = error.localizedDescription
      return nil
    }
  }

  func filePanelUnavailable() {
    status = "请先返回设置窗口，再打开文件选择。"
  }

  func importRaycast(_ preview: OwlRaycastImport.Preview) throws {
    library = try performingLocalWrite { try OwlRaycastImport(dataDir: dataDir).commit(preview) }
    let review = preview.assessment
    if let entry = preview.firstSelectedEntry { select(entry) }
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
