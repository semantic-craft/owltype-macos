//
//  OwlAgentTemplatesTests.swift
//  OwltypeTests
//
//  Agents see only templates the user exposed: the field defaults off and survives old files,
//  list/get/render answer the contract shapes, and rendering never reads the pasteboard.
//

import XCTest
@testable import Owltype

final class OwlAgentTemplatesTests: XCTestCase {
  private typealias Wire = OwlAgentBridgeProtocol
  private var defaults: UserDefaults!

  override func setUp() {
    defaults = makeIsolatedDefaults(prefix: "OwlAgentTemplatesTests")
    OwlAgentAccessPreferences.setEnabled(true, defaults)
  }

  override func tearDown() { defaults = nil }

  private func entry(_ title: String, _ body: String, exposed: Bool = true) -> OwlTemplateEntry {
    var entry = OwlTemplateEntry(title: title, body: body)
    entry.bodyType = .template
    entry.isExposedToAgents = exposed
    return entry
  }

  private func access(_ entries: [OwlTemplateEntry]) -> OwlAgentAccess {
    let access = OwlAgentAccess(defaults: defaults)
    access.loadLibrary = { OwlTemplateLibrary(entries: entries) }
    return access
  }

  private func answer(_ access: OwlAgentAccess, _ call: Wire.Call) -> OwlAgentBridgeReply? {
    var result: OwlAgentBridgeReply?
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    access.handle(call, from: client, cancellation: OwlAgentBridgeCancellation()) { result = $0 }
    return result
  }

  func testExposureDefaultsOffAndOldFilesStayUnexposed() throws {
    let plain = OwlTemplateEntry(title: "a", body: "b")
    XCTAssertFalse(plain.isExposedToAgents)
    let encoded = try OwlTemplateStore.encoded(.init(entries: [plain]))
    XCTAssertFalse((String(bytes: encoded, encoding: .utf8) ?? "").contains("exposedToAgents"), "unexposed entries keep their stored shape")
    let library = try JSONDecoder().decode(OwlTemplateLibrary.self, from: encoded)
    XCTAssertFalse(library.entries[0].isExposedToAgents)

    var exposed = plain
    exposed.isExposedToAgents = true
    let reread = try JSONDecoder().decode(OwlTemplateLibrary.self, from: try OwlTemplateStore.encoded(.init(entries: [exposed])))
    XCTAssertTrue(reread.entries[0].isExposedToAgents)
    XCTAssertFalse(exposed.duplicated().isExposedToAgents, "a copy is not exposed until the user exposes it")
  }

  func testListShowsOnlyExposedReadyTemplates() throws {
    var pending = entry("待审", "x")
    pending.reviewState = .pending
    let broken = entry("坏的", "{argument name=}")
    let shared = entry("会议", "{date} 会议：{argument name=议题}")
    let access = access([shared, entry("私有", "y", exposed: false), pending, broken])
    guard case .success(let value) = answer(access, .templatesList) else { return XCTFail("expected a list") }
    let list = try Wire.decodeStrict(Wire.TemplateList.self, from: value)
    XCTAssertEqual(list.templates.map(\.title), ["会议"])
    XCTAssertEqual(list.templates[0].parameters.map(\.key), ["n:议题"])
    XCTAssertEqual(list.templates[0].requirements, [.date])
  }

  func testUnexposedAndMissingTemplatesAreBothNotFound() {
    let hidden = entry("私有", "y", exposed: false)
    let access = access([hidden])
    for id in [hidden.id.uuidString, UUID().uuidString, "not-a-uuid"] {
      guard case .failure(let error) = answer(access, .templateGet(.init(id: id))) else { return XCTFail(id) }
      XCTAssertEqual(error.code, .templateNotFound)
      guard case .failure(let render) = answer(access, .templateRender(.init(id: id, arguments: nil))) else { return XCTFail(id) }
      XCTAssertEqual(render.code, .templateNotFound)
    }
  }

  func testGetReturnsTheBody() throws {
    let shared = entry("签名", "此致\n{argument name=姓名}")
    guard case .success(let value) = answer(access([shared]), .templateGet(.init(id: shared.id.uuidString))) else { return XCTFail("unexpected reply") }
    let detail = try Wire.decodeStrict(Wire.TemplateDetail.self, from: value)
    XCTAssertEqual(detail.template.body, "此致\n{argument name=姓名}")
    XCTAssertEqual(detail.template.parameters.first?.name, "姓名")
  }

  func testRenderFillsArgumentsAndReportsMissingOnes() throws {
    let shared = entry("会议", "会议：{argument name=议题}，语气：{argument name=语气 default=正式}{cursor}")
    let access = access([shared])
    guard case .success(let value) = answer(access, .templateRender(.init(id: shared.id.uuidString, arguments: ["n:议题": "发版"]))) else {
      return XCTFail("unexpected reply")
    }
    let render = try Wire.decodeStrict(Wire.Render.self, from: value)
    XCTAssertEqual(render.previewText, "会议：发版，语气：正式")
    XCTAssertEqual(render.cursorOffset, "会议：发版，语气：正式".utf16.count)
    XCTAssertEqual(render.missingKeys, [])

    guard case .success(let missingValue) = answer(access, .templateRender(.init(id: shared.id.uuidString, arguments: nil))) else {
      return XCTFail("unexpected reply")
    }
    XCTAssertEqual(try Wire.decodeStrict(Wire.Render.self, from: missingValue).missingKeys, ["n:议题"])

    guard case .failure(let error) = answer(access, .templateRender(.init(id: shared.id.uuidString, arguments: ["n:主题": "x"]))) else {
      return XCTFail("unexpected reply")
    }
    XCTAssertEqual(error.code, .invalidParams)
    XCTAssertEqual(error.data?.field, "arguments")
  }

  func testClipboardFieldsPreviewEmptyWithAWarning() throws {
    let shared = entry("引用", "引用：{clipboard}")
    let access = access([shared])
    guard case .success(let value) = answer(access, .templateRender(.init(id: shared.id.uuidString, arguments: nil))),
          case .success(let list) = answer(access, .templatesList) else { return XCTFail("unexpected reply") }
    let render = try Wire.decodeStrict(Wire.Render.self, from: value)
    XCTAssertEqual(render.previewText, "引用：")
    XCTAssertTrue(render.diagnostics.contains { $0.severity == .warning && $0.message.contains("剪贴板") })
    XCTAssertEqual(try Wire.decodeStrict(Wire.TemplateList.self, from: list).templates.first?.requirements, [.clipboard])
  }

  func testQueryFiltersBeforeLimitingAndPreservesPlainText() throws {
    var literal = entry("Alpha", "{argument name=name}")
    literal.bodyType = .plainText
    let access = access([entry("alpha", "secret", exposed: false), entry("b", "other"), literal, entry("alpha2", "x")])
    guard case .success(let value) = answer(access, .owltypeQuery(.init(domain: .templates, limit: 1, query: "alpha"))),
          case .templates(let total, let truncated, let summaries) = try Wire.decodeStrict(Wire.QueryResult.self, from: value)
    else { return XCTFail("expected template results") }
    XCTAssertEqual(summaries.map(\.id), [literal.id.uuidString])
    XCTAssertTrue(summaries[0].parameters.isEmpty)
    XCTAssertEqual(total, 2)
    XCTAssertTrue(truncated)
  }

  func testOversizedLibraryPreservesExposureOrderAndQueryLimit() throws {
    let text = String(repeating: "x", count: 9 * 1024 * 1024)
    let entries = (0..<5).map { index in
      var item = OwlTemplateEntry(title: "Match \(index)", body: text)
      item.isExposedToAgents = index != 1
      return item
    }
    let service = access(entries)
    guard case .success(let list) = answer(service, .templatesList),
          case .success(let page) = answer(service, .owltypeQuery(.init(domain: .templates, limit: 2, query: "match"))),
          case .templates(let total, let truncated, let summaries) = try Wire.decodeStrict(Wire.QueryResult.self, from: page)
    else { return XCTFail("large libraries must remain accessible") }
    XCTAssertEqual(try Wire.decodeStrict(Wire.TemplateList.self, from: list).templates.map(\.title), ["Match 0", "Match 2", "Match 3", "Match 4"])
    XCTAssertEqual(total, 4)
    XCTAssertTrue(truncated)
    XCTAssertEqual(summaries.map(\.title), ["Match 0", "Match 2"])
  }

  func testDatePreviewUsesNativeContext() throws {
    let shared = entry("Date", "{date}")
    guard case .success(let value) = answer(access([shared]), .templateRender(.init(id: shared.id.uuidString, arguments: nil)))
    else { return XCTFail("expected date preview") }
    let render = try Wire.decodeStrict(Wire.Render.self, from: value)
    XCTAssertFalse(render.previewText.isEmpty)
    XCTAssertNotEqual(render.previewText, shared.body)
    XCTAssertTrue(render.diagnostics.isEmpty)
  }

  private func status(_ access: OwlAgentAccess) -> Wire.Status? {
    access.inputSnapshot = { OwlAgentInputSnapshot(schemaID: "rime_ice", asciiMode: false) }
    access.resourceGeneration = { "g" }
    let done = expectation(description: "status")
    var status: Wire.Status?
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    access.handle(.owltypeStatus, from: client, cancellation: OwlAgentBridgeCancellation()) {
      if case .success(let value) = $0 { status = try? Wire.decodeStrict(Wire.Status.self, from: value) }
      done.fulfill()
    }
    wait(for: [done], timeout: 2)
    return status
  }

  func testSingleOversizedEntryIsIsolatedFromHealthyTemplates() throws {
    var oversized = OwlTemplateEntry(title: "Too Large", body: String(repeating: "x", count: 33 * 1024 * 1024))
    oversized.isExposedToAgents = true
    let healthy = entry("Healthy", "你好 {argument name=name}")
    let mixed = access([oversized, healthy])
    guard case .success(let list) = answer(mixed, .templatesList),
          case .success(let page) = answer(mixed, .owltypeQuery(.init(domain: .templates, limit: 10, query: nil))),
          case .templates(let total, let truncated, let summaries) = try Wire.decodeStrict(Wire.QueryResult.self, from: page)
    else { return XCTFail("single oversized entry must not hide healthy templates") }
    XCTAssertEqual(try Wire.decodeStrict(Wire.TemplateList.self, from: list).templates.map(\.title), ["Healthy"])
    XCTAssertEqual(total, 1)
    XCTAssertFalse(truncated)
    XCTAssertEqual(summaries.map(\.title), ["Healthy"])
    XCTAssertEqual(status(mixed)?.exposedTemplateCount, 1)

    let alone = access([oversized])
    guard case .success(let emptyList) = answer(alone, .templatesList),
          case .success(let emptyPage) = answer(alone, .owltypeQuery(.init(domain: .templates, limit: 10, query: nil))),
          case .templates(let emptyTotal, let emptyTruncated, let emptySummaries) = try Wire.decodeStrict(Wire.QueryResult.self, from: emptyPage)
    else { return XCTFail("single oversized entry alone must degrade cleanly to empty") }
    XCTAssertTrue(try Wire.decodeStrict(Wire.TemplateList.self, from: emptyList).templates.isEmpty)
    XCTAssertEqual(emptyTotal, 0)
    XCTAssertFalse(emptyTruncated)
    XCTAssertTrue(emptySummaries.isEmpty)
    XCTAssertEqual(status(alone)?.exposedTemplateCount, 0)
  }

  func testOversizedSummariesQueryChunksWithoutRemergingOverFFILimit() throws {
    let largeDefault = String(repeating: "d", count: 9 * 1024 * 1024)
    let titles = ["Other 0", "Summary Pair 1", "Summary 2", "Summary Pair 3", "Summary 4"]
    let entries = titles.map { title in
      var item = entry(title, "{argument name=p}")
      item.parameters = [OwlTemplateParameter(key: "n:p", name: "p", isRequired: false, defaultValue: largeDefault)]
      return item
    }
    let service = access(entries)

    guard case .success(let onePage) = answer(service, .owltypeQuery(.init(domain: .templates, limit: 1, query: "summary"))),
          case .templates(let oneTotal, let oneTruncated, let oneItems) = try Wire.decodeStrict(Wire.QueryResult.self, from: onePage)
    else { return XCTFail("oversized summary collection must still answer limit=1 query") }
    XCTAssertEqual(oneTotal, 4)
    XCTAssertTrue(oneTruncated)
    XCTAssertEqual(oneItems.map(\.title), ["Summary Pair 1"])
    XCTAssertEqual(oneItems[0].parameters.first?.defaultValue?.count, largeDefault.count)

    guard case .success(let twoPage) = answer(service, .owltypeQuery(.init(domain: .templates, limit: 2, query: "summary"))),
          case .templates(let twoTotal, let twoTruncated, let twoItems) = try Wire.decodeStrict(Wire.QueryResult.self, from: twoPage)
    else { return XCTFail("chunked query must preserve library order across splits") }
    XCTAssertEqual(twoTotal, 4)
    XCTAssertTrue(twoTruncated)
    XCTAssertEqual(twoItems.map(\.title), ["Summary Pair 1", "Summary 2"])

    guard case .success(let exactPage) = answer(service, .owltypeQuery(.init(domain: .templates, limit: 2, query: "pair"))),
          case .templates(let exactTotal, let exactTruncated, let exactItems) = try Wire.decodeStrict(Wire.QueryResult.self, from: exactPage)
    else { return XCTFail("chunked query must compute truncated=false when totalCount == limit") }
    XCTAssertEqual(exactTotal, 2)
    XCTAssertFalse(exactTruncated)
    XCTAssertEqual(exactItems.map(\.title), ["Summary Pair 1", "Summary Pair 3"])

    guard case .success(let defaultPage) = answer(service, .owltypeQuery(.init(domain: .templates, limit: nil, query: "pair"))),
          case .templates(let defaultTotal, let defaultTruncated, let defaultItems) = try Wire.decodeStrict(Wire.QueryResult.self, from: defaultPage)
    else { return XCTFail("chunked query must resolve default limit when omitted") }
    XCTAssertEqual(defaultTotal, 2)
    XCTAssertFalse(defaultTruncated)
    XCTAssertEqual(defaultItems.map(\.title), ["Summary Pair 1", "Summary Pair 3"])
  }

  func testStatusCountsExposedTemplates() throws {
    let access = access([entry("a", "1"), entry("b", "2"), entry("c", "3", exposed: false)])
    XCTAssertEqual(status(access)?.exposedTemplateCount, 2)
  }
}
