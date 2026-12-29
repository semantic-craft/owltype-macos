import Foundation
import Combine

struct OwlTemplateImportSource: Codable, Equatable, Sendable {
  enum CodingKeys: String, CodingKey, CaseIterable { case version, originalName, originalBody, originalKeyword }
  var version = 1
  let originalName: String
  let originalBody: String
  let originalKeyword: String?
}

/// Review DTOs and UI bindings. Conversion, identity and conflict decisions live in Rust.
struct OwlRaycastImport {
  enum DuplicateKind: String, Codable { case identical, alreadyImported }
  struct ImportRow: Identifiable, Codable {
    let id: UUID
    let number: Int
    let originalTitle: String
    let originalBody: String?
    let fieldErrors: [String]
    let unsupportedKeys: [String]
    let entry: OwlTemplateEntry?
    let selected: Bool
    let syntaxIssues: [OwlTemplateEngine.Diagnostic]
  }
  fileprivate struct Plan: Codable {
    let baseline: OwlTemplateLibrary
    let additions: [OwlTemplateEntry]
  }
  struct Assessment: Decodable {
    let duplicates: [Int: DuplicateKind]
    let conflicts: [Int: [String]]
    let selectedIndices: [Int]
    let pendingCount: Int
    let status: String
  }
  private struct Projection: Decodable {
    let rows: [ImportRow]?
    let row: ImportRow?
    let enableAutomatic: Bool
    let assessment: Assessment
    let validationMessage: String?
  }
  final class Preview: Identifiable, ObservableObject {
    private let session: OwlAppSession
    @Published private var projection: Projection
    private(set) var rows: [ImportRow]
    var enableAutomatic: Bool { projection.enableAutomatic }
    var assessment: Assessment { projection.assessment }
    var selectedIndices: [Int] { assessment.selectedIndices }
    var invalidCount: Int { rows.filter { !$0.fieldErrors.isEmpty }.count }
    var indexedRows: EnumeratedSequence<[ImportRow]> { rows.enumerated() }
    var firstSelectedEntry: OwlTemplateEntry? { selectedIndices.first.flatMap { rows[$0].entry } }
    var selectedCount: Int { selectedIndices.count }
    var pendingCount: Int { assessment.pendingCount }
    var validationMessage: String? { projection.validationMessage }

    fileprivate init(_ session: OwlAppSession) throws {
      self.session = session
      let initial: Projection = try session.request("snapshot")
      rows = initial.rows ?? []
      projection = initial
    }
    private func change(_ action: String, at index: Int? = nil, _ values: OwlFields = [:]) {
      var args = values
      args["index"] = index
      let next: Projection = session.call(action, args)
      if let index, let row = next.row { rows[index] = row }
      if let all = next.rows { rows = all }
      projection = next
    }
    func select(_ selected: Bool, at index: Int) { change("select", at: index, ["selected": selected]) }
    func candidate(_ enabled: Bool, at index: Int) { change("candidate", at: index, ["enabled": enabled]) }
    func makeSearchOnly(at index: Int) { change("search", at: index) }
    func changeTrigger(at index: Int, to trigger: String) { change("trigger", at: index, ["trigger": trigger]) }
    func convertToPlainText(at index: Int) { change("plain", at: index) }
    func setAutomatic(_ enabled: Bool) { change("automatic", ["enabled": enabled]) }
    func updateBaseline(_ baseline: OwlTemplateLibrary) { change("baseline", ["baseline": baseline]) }

    fileprivate func plan() throws -> Plan {
      do { return try session.request("commit") } catch let failure as OwlAppCore.Failure {
        throw OwlTemplateStore.mapFailure(failure.code)
      }
    }
  }
  let dataDir: URL
  func preview(data: Data, enableAutomatic: Bool = true) throws -> Preview {
    let baseline = try OwlTemplateStore.load(dataDir: dataDir)
    do {
      return try Preview(OwlAppSession("raycastImport", args: ["bytes": Array(data), "baseline": baseline, "enableAutomatic": enableAutomatic]))
    } catch let failure as OwlAppCore.Failure { throw OwlTemplateStore.mapFailure(failure.code) }
  }
  func commit(_ preview: Preview, checkpoint: @escaping (String) throws -> Void = { _ in }) throws -> OwlTemplateLibrary {
    let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
    return try OwlTemplateStore.storage(dataDir: dataDir, checkpointItems: [OwlTemplateStore.fileName], checkpoint: checkpoint)
      .call("import_commit", ["plan": try preview.plan(), "nowMs": nowMs])
  }
  static func compatibilityIssues(_ entry: OwlTemplateEntry) -> [OwlTemplateEngine.Diagnostic] {
    OwlAppCore.required(.template, "import_compatibility", ["entry": entry])
  }
  @discardableResult static func enableAfterReview(_ entry: inout OwlTemplateEntry) -> Bool {
    struct Result: Decodable { let enabled: Bool; let entry: OwlTemplateEntry }
    let result: Result = OwlAppCore.required(.template, "import_enable", ["entry": entry])
    if result.enabled { entry = result.entry }
    return result.enabled
  }
  static func convertToPlainText(_ entry: inout OwlTemplateEntry) {
    entry = OwlAppCore.required(.template, "import_plain", ["entry": entry])
  }
}
