import Foundation
import Darwin

struct OwlTemplateParameter: Codable, Equatable, Sendable {
  enum CodingKeys: String, CodingKey, CaseIterable { case key, name, isRequired, defaultValue, options }
  var key: String
  var name: String
  var isRequired = true
  var defaultValue: String?
  var options: [String] = []
}

struct OwlTemplateEntry: Identifiable, Codable, Equatable, Sendable {
  enum CodingKeys: String, CodingKey, CaseIterable {
    case id, title, body, bodyType, syntax, candidateAliases, trigger, tags, isPinned, category
    case parameters, invocationMode, expansionMode, importSource, reviewState, exposedToAgents
  }
  enum ReviewState: String, Codable, Sendable { case pending }
  enum BodyType: String, Codable, Sendable { case plainText, template }
  enum Syntax: String, Codable, Sendable { case standard, legacyDoubleBraces }
  enum Category: String, Codable, Sendable { case general, prompt }
  enum InvocationMode: String, Codable, Sendable { case searchOnly, candidate, automatic }
  enum ExpansionMode: String, Codable, Sendable { case immediate, delimiterKeep, delimiterDrop }

  let id: UUID
  var title: String
  var body: String
  var bodyType: BodyType = .plainText
  var syntax: Syntax = .standard
  var candidateAliases: [String] = []
  var trigger: String?
  var tags: [String] = []
  var isPinned = false
  var category: Category = .general
  var parameters: [OwlTemplateParameter] = []
  var invocationMode: InvocationMode = .searchOnly
  var expansionMode: ExpansionMode = .delimiterDrop
  var importSource: OwlTemplateImportSource?
  var reviewState: ReviewState?
  /// Offered to local agents through Agent access (#208). Absent means not exposed; a copy is
  /// never exposed until the user exposes it.
  var exposedToAgents: Bool?
  var isPendingReview: Bool { reviewState == .pending }
  var isExposedToAgents: Bool {
    get { exposedToAgents == true }
    set { exposedToAgents = newValue ? true : nil }
  }

  init(id: UUID = UUID(), title: String = "", body: String = "") {
    self.id = id
    self.title = title
    self.body = body
  }

  func duplicated() -> Self {
    OwlAppCore.required(.template, "library_duplicate", ["entry": self])
  }

  var executionIssue: String? {
    OwlTemplateEngine.parse(self).diagnostics.first(where: { $0.severity == .error })?.message
  }
}

struct OwlTemplateLibrary: Codable, Equatable, Sendable {
  enum CodingKeys: String, CodingKey, CaseIterable { case formatVersion, entries }
  var formatVersion = 1
  var entries: [OwlTemplateEntry] = []
}

enum OwlTemplateError: LocalizedError, Equatable {
  case invalid(String)
  case changedOnDisk

  var errorDescription: String? {
    switch self {
    case .invalid(let message): return message
    case .changedOnDisk: return "模板库已被其他窗口修改，请重新打开后再保存。"
    }
  }
}

/// DTO facade for the single Rust library owner. Native APIs retain their established seams.
enum OwlTemplateStore {
  static let fileName = "owl_templates.json"
  static let candidatePrefix = "🦉["
  enum Mode: Equatable { case empty, unified, unavailable(String) }
  static func message(_ error: Error) -> String {
    guard let failure = error as? OwlAppCore.Failure else { return error.localizedDescription }
    return mapFailure(failure.code).localizedDescription
  }
  static func mapFailure(_ code: String) -> Error {
    if code == "changed_on_disk" { return OwlTemplateError.changedOnDisk }
    return OwlAutomaticExpansionIndex.ValidationError(coreCode: code) ?? OwlTemplateError.invalid(code)
  }
  static func storage(dataDir: URL, checkpointItems: [String] = [],
                      checkpoint: @escaping (String) throws -> Void = { _ in }) -> OwlStorageHost {
    OwlStorageHost(dataDir: dataDir, checkpointItems: checkpointItems, checkpoint: checkpoint,
                   onCommit: notifyCommittedLibrary, mapError: mapFailure)
  }
  static func exclusively<T>(_ action: () throws -> T) rethrows -> T { try OwlStorageHost.exclusively(action) }
  static func mode(dataDir: URL = OwlApp.userDir) -> Mode {
    struct State: Decodable { let kind: String; let message: String? }
    guard let value: State = try? Self.storage(dataDir: dataDir).call("library_mode") else { return .unavailable("模板库无法读取。") }
    switch value.kind {
    case "empty": return .empty
    case "unified": return .unified
    default: return .unavailable(value.message ?? "模板库无法读取。")
    }
  }
  static func load(dataDir: URL = OwlApp.userDir) throws -> OwlTemplateLibrary {
    try exclusively { try Self.storage(dataDir: dataDir).call("library_load") }
  }
  static func sorted(_ entries: [OwlTemplateEntry]) -> [OwlTemplateEntry] { OwlAppCore.required(.template, "library_sorted", ["entries": entries]) }
  static func filtered(_ entries: [OwlTemplateEntry], query: String = "", tag: String? = nil, promptOnly: Bool = false) -> [OwlTemplateEntry] {
    OwlAppCore.required(.template, "library_filtered", ["entries": entries, "query": query, "tag": tag, "promptOnly": promptOnly])
  }
  static func searchText(_ entry: OwlTemplateEntry) -> String { OwlAppCore.required(.template, "library_search_text", ["entry": entry]) }
  static func tags(in entries: [OwlTemplateEntry]) -> [String] { OwlAppCore.required(.template, "library_tags", ["entries": entries]) }
  static func isValidAutomaticTrigger(_ text: String) -> Bool { OwlAppCore.required(.template, "library_automatic_valid", ["text": text]) }
  static func candidateID(_ text: String) -> UUID? {
    guard text.hasPrefix(candidatePrefix) else { return nil }
    struct Identifier: Decodable { let id: UUID? }
    let value: Identifier = OwlAppCore.required(.template, "library_candidate_id", ["text": text]); return value.id
  }
  static func candidateDisplay(_ text: String) -> String {
    guard candidateID(text) != nil, let end = text.firstIndex(of: "]") else { return text }
    return "📝" + text[text.index(after: end)...]
  }
  static func renderCandidateProjection(_ library: OwlTemplateLibrary) -> String { OwlAppCore.required(.template, "library_projection", ["library": library]) }
  static func resolveCandidate(code: String?, text: String, loadLibrary: () throws -> OwlTemplateLibrary) -> OwlTemplateEntry? {
    guard candidateID(text) != nil, let code, let library = try? loadLibrary() else { return nil }
    struct Resolution: Decodable { let entry: OwlTemplateEntry? }
    let result: Resolution = OwlAppCore.required(.template, "library_resolve", ["code": code, "text": text, "library": library])
    return result.entry
  }
  static func save(_ library: OwlTemplateLibrary, dataDir: URL = OwlApp.userDir, expectedLibrary: OwlTemplateLibrary? = nil, beforeWrite: (String) throws -> Void = { _ in }) throws {
    let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
    try withoutActuallyEscaping(beforeWrite) { checkpoint in
      let _: Bool = try Self.storage(dataDir: dataDir, checkpointItems: [fileName], checkpoint: checkpoint).call("library_save",
        ["library": library, "expected": expectedLibrary, "nowMs": nowMs])
    }
  }
  static func delete(id: UUID, expected: OwlTemplateLibrary, dataDir: URL = OwlApp.userDir, beforeWrite: (String) throws -> Void = { _ in }) throws -> OwlTemplateLibrary {
    let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
    let result: OwlTemplateLibrary = try withoutActuallyEscaping(beforeWrite) { checkpoint in
      try Self.storage(dataDir: dataDir, checkpointItems: [fileName], checkpoint: checkpoint).call("library_delete",
        ["id": id.uuidString, "expected": expected, "nowMs": nowMs])
    }
    return result
  }
  static let libraryDidCommit = Notification.Name("OwlTemplateLibraryDidCommit")
  static func notifyCommittedLibrary(dataDir: URL) { NotificationCenter.default.post(name: libraryDidCommit, object: dataDir.standardizedFileURL) }
  static func encoded(_ library: OwlTemplateLibrary) throws -> Data {
    let bytes: [UInt8] = try OwlAppCore.call(.template, "library_encode", ["library": library], mapError: mapFailure)
    return Data(bytes)
  }
}

struct OwlTemplateEditorPresentation: Decodable, Equatable {
  enum TriggerStatus: Decodable, Equatable { case automatic(String), candidate(String), searchOnly(suggestion: String?) }
  let triggerStatus: TriggerStatus
  let automaticValid: Bool
  let hasAdvancedSettings: Bool
  let showPreviewSection: Bool

  init(entry: OwlTemplateEntry, parsed: OwlTemplateEngine.Parsed) {
    self = OwlAppCore.required(.template, "editor_presentation", ["draft": entry, "diagnostics": !parsed.diagnostics.isEmpty])
  }
}

struct OwlEditorSnapshot: Decodable {
  let draft: OwlTemplateEntry
  let parsed: OwlTemplateEngine.Parsed
  let presentation: OwlTemplateEditorPresentation
  let issues: [OwlTemplateEngine.Diagnostic]
  let diagnosticOverrides: [String: String]
  let brackets: [String]
  var unsaved: Bool
  let caret: Int?
  let status: String?

  func render(_ session: OwlAppSession, values: [String: String]) -> OwlTemplateEngine.Evaluation {
    var context = OwlTemplateEngine.FrozenContext(clipboard: .text("【触发时读取剪贴板】"))
    if parsed.contextRequirements.contains(.temporal) {
      context.temporal = .init(date: Date(), timeZone: .current, locale: .current, calendar: .current)
    }
    var args = OwlTemplateEngine.contextFacts(parsed, context: context)
    args["values"] = values
    return (try? session.request("render", args)) ?? OwlTemplateEngine.render(parsed, values: values, context: context)
  }
}

/// Built only after a successful library/configuration change. No storage or context capture.
struct OwlAutomaticExpansionIndex {
  enum ValidationError: Error, Equatable, LocalizedError {
    case invalidTrigger, duplicateTrigger, immediatePrefixConflict
    case invalidTemplate(String)

    init?(coreCode: String) {
      switch coreCode {
      case "automatic_invalid": self = .invalidTrigger
      case "automatic_duplicate": self = .duplicateTrigger
      case "automatic_prefix": self = .immediatePrefixConflict
      default:
        guard coreCode.hasPrefix("automatic_template:") else { return nil }
        self = .invalidTemplate(String(coreCode.dropFirst("automatic_template:".count)))
      }
    }

    var errorDescription: String? {
      switch self {
      case .invalidTrigger: return "自动触发词须以 ;、/、\\ 或 : 开头（最多两个符号），后接字母、数字、下划线或连字符。"
      case .duplicateTrigger: return "生效的自动触发词重复，请修改后保存。"
      case .immediatePrefixConflict: return "立即展开词不能是另一自动触发词的前缀。"
      case .invalidTemplate(let message): return message
      }
    }
  }

  static let empty = Self(prefixes: [])
  let prefixes: Set<String>
  var isEmpty: Bool { prefixes.isEmpty }
  func hasPrefix(_ text: String) -> Bool { prefixes.contains(text) }
}
