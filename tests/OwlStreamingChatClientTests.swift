// Chat SSE, authorization and Ask dispatch through the gateway.

import Foundation
import XCTest
@testable import Owltype

final class OwlStreamingChatClientTests: XCTestCase {

  // MARK: - Pure SSE parser

  func testParserSingleDeltaYieldsContent() {
    let parser = OwlProviderStream(responses: false)
    let deltas = parser.consume(Data((#"data: {"choices":[{"delta":{"content":"本"}}]}"# + "\n\n").utf8))
    XCTAssertEqual(deltas, ["本"])
    XCTAssertFalse(parser.isFinished)
  }

  func testParserMultipleEventsYieldInOrder() {
    let parser = OwlProviderStream(responses: false)
    let body = [
      #"data: {"choices":[{"delta":{"content":"本"}}]}"#,
      "",
      #"data: {"choices":[{"delta":{"content":"院"}}]}"#,
      "",
      #"data: {"choices":[{"delta":{"content":"认为"}}]}"#,
      "",
    ].joined(separator: "\n") + "\n"
    let deltas = parser.consume(Data(body.utf8))
    XCTAssertEqual(deltas, ["本", "院", "认为"])
  }

  func testParserDoneEndsTheStream() {
    let parser = OwlProviderStream(responses: false)
    _ = parser.consume(Data((#"data: {"choices":[{"delta":{"content":"甲"}}]}"# + "\n").utf8))
    let tail = parser.consume(Data("data: [DONE]\n\n".utf8))
    XCTAssertTrue(tail.isEmpty)
    XCTAssertTrue(parser.isFinished)
    // After [DONE] further input is ignored.
    let after = parser.consume(Data((#"data: {"choices":[{"delta":{"content":"乙"}}]}"# + "\n").utf8))
    XCTAssertTrue(after.isEmpty)
  }

  func testParserReassemblesDeltaSplitAcrossTwoChunks() {
    let parser = OwlProviderStream(responses: false)
    // First chunk cuts the data line mid-JSON; nothing is complete yet.
    let first = parser.consume(Data(#"data: {"choices":[{"delta":{"con"#.utf8))
    XCTAssertTrue(first.isEmpty, "an incomplete line must not emit or error")
    // Second chunk completes the line.
    let second = parser.consume(Data((#"tent":"裁定"}}]}"# + "\n\n").utf8))
    XCTAssertEqual(second, ["裁定"])
  }

  func testParserReassemblesEventSplitAtLineBoundary() {
    let parser = OwlProviderStream(responses: false)
    // Split exactly at the newline between the data line and its blank separator.
    let first = parser.consume(Data(#"data: {"choices":[{"delta":{"content":"管辖"}}]}"#.utf8))
    XCTAssertTrue(first.isEmpty, "no trailing newline yet → still buffered")
    let second = parser.consume(Data("\n\n".utf8))
    XCTAssertEqual(second, ["管辖"])
  }

  func testParserIgnoresCommentBlankAndRoleOnlyAndEmptyDeltaLines() {
    let parser = OwlProviderStream(responses: false)
    let body = [
      ": this is an SSE keepalive comment",
      "",
      #"data: {"choices":[{"delta":{"role":"assistant"}}]}"#,   // role-only first chunk
      "",
      #"data: {"choices":[{"delta":{"content":""}}]}"#,          // empty-delta chunk
      "",
      #"data: {"choices":[{"delta":{"content":"驳回"}}]}"#,      // the only real delta
      "",
      #"data: {"choices":[{"finish_reason":"stop","delta":{}}]}"#, // finish-only chunk
      "",
    ].joined(separator: "\n") + "\n"
    let deltas = parser.consume(Data(body.utf8))
    XCTAssertEqual(deltas, ["驳回"], "comments / blanks / role-only / empty / finish-only are ignored without error")
    XCTAssertFalse(parser.isFinished)
  }

  func testParserSkipsMalformedJSONLineWithoutCrashing() {
    let parser = OwlProviderStream(responses: false)
    let body = [
      #"data: {"choices":[{"delta":{"content":"上诉"#,   // truncated / malformed JSON (line complete)
      "",
      #"data: {"choices":[{"delta":{"content":"成立"}}]}"#,
      "",
    ].joined(separator: "\n") + "\n"
    let deltas = parser.consume(Data(body.utf8))
    XCTAssertEqual(deltas, ["成立"], "a malformed data line is skipped, the next valid one still emits")
  }

  func testParserHandlesCRLFFraming() {
    let parser = OwlProviderStream(responses: false)
    let body = #"data: {"choices":[{"delta":{"content":"诉讼"}}]}"# + "\r\n\r\n"
    XCTAssertEqual(parser.consume(Data(body.utf8)), ["诉讼"])
  }

  func testParserFinishFlushesTrailingLineWithoutNewline() {
    let parser = OwlProviderStream(responses: false)
    // Endpoint omits the final newline; consume buffers it, finish() flushes it.
    let mid = parser.consume(Data(#"data: {"choices":[{"delta":{"content":"终审"}}]}"#.utf8))
    XCTAssertTrue(mid.isEmpty)
    XCTAssertEqual(parser.finish(), ["终审"])
  }

  // MARK: - Streaming client (injected scripted byte source — no socket)

  /// Build a gateway whose byte source replays scripted text chunks + a chosen
  /// HTTP status, instead of opening a real `URLSession.bytes`.
  private func makeClient(status: Int, chunks: [String]) -> OwlLLMGateway {
    OwlLLMGateway(bytesProvider: { _ in
      let http = HTTPURLResponse(
        url: URL(string: "https://api.openai.com/v1/chat/completions")!,
        statusCode: status,
        httpVersion: "HTTP/1.1",
        headerFields: ["Content-Type": "text/event-stream"]
      )
      let stream = AsyncThrowingStream<Data, Error> { continuation in
        for chunk in chunks { continuation.yield(Data(chunk.utf8)) }
        continuation.finish()
      }
      return OwlStreamingBytesSource(response: http, dataChunks: stream)
    })
  }

  private func makeRouting() -> OwlCloudRouting {
    OwlCloudRouting(
      providerID: "openai",
      endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
      model: "gpt-4o",
      secretName: "owltype.provider.unit.apiKey",
      authHeaderStyle: .bearer
    )
  }

  private func collect(_ stream: AsyncThrowingStream<String, Error>) async throws -> [String] {
    var out: [String] = []
    for try await delta in stream { out.append(delta) }
    return out
  }

  func testClientEmitsOrderedDeltasAndFinishes() async throws {
    let client = makeClient(status: 200, chunks: [
      #"data: {"choices":[{"delta":{"role":"assistant"}}]}"# + "\n\n",
      #"data: {"choices":[{"delta":{"content":"本院"}}]}"# + "\n\n",
      #"data: {"choices":[{"delta":{"content":"认为"}}]}"# + "\n\n",
      "data: [DONE]\n\n",
    ])
    let deltas = try await collect(client.stream(messages: [], routing: makeRouting(), apiKey: "sk-test"))
    XCTAssertEqual(deltas, ["本院", "认为"])
  }

  func testClientReassemblesDeltaSplitAcrossNetworkChunks() async throws {
    // Same delta arrives in two transport chunks; the client must re-frame via the parser.
    let client = makeClient(status: 200, chunks: [
      #"data: {"choices":[{"delta":{"content":"裁"#,
      #"定书"}}]}"# + "\n\n",
      "data: [DONE]\n\n",
    ])
    let deltas = try await collect(client.stream(messages: [], routing: makeRouting(), apiKey: "sk-test"))
    XCTAssertEqual(deltas, ["裁定书"])
  }

  func testClientNon2xxFinishesWithBadHTTPStatus() async {
    let client = makeClient(status: 429, chunks: [])
    do {
      _ = try await collect(client.stream(messages: [], routing: makeRouting(), apiKey: "sk-test"))
      XCTFail("a non-2xx status must finish the stream with an error")
    } catch let error as OwlStreamingError {
      XCTAssertEqual(error, .badHTTPStatus(429))
    } catch {
      XCTFail("expected OwlStreamingError.badHTTPStatus, got \(error)")
    }
  }

  // MARK: - Request body (关思考 extras merged onto the wire)

  /// Capture the `URLRequest` the client builds, without opening a socket. The scripted source
  /// finishes immediately; we only care about what was about to be sent.
  private func captureRequestBody(
    routing: OwlCloudRouting
  ) async throws -> [String: Any] {
    let box = RequestBox()
    let client = OwlLLMGateway(bytesProvider: { request in
      await box.set(request)
      return OwlStreamingBytesSource(
        response: HTTPURLResponse(
          url: routing.endpoint, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil),
        dataChunks: AsyncThrowingStream { $0.finish() })
    })
    _ = try await collect(
      client.stream(messages: [], routing: routing, apiKey: "sk-test"))
    guard let body = await box.get()?.httpBody,
          let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any] else {
      XCTFail("expected a JSON request body")
      return [:]
    }
    return object
  }

  func testPlainChatBodyCarriesNoSearchFields() async throws {
    let object = try await captureRequestBody(routing: makeRouting())
    XCTAssertEqual(object["model"] as? String, "gpt-4o")
    XCTAssertEqual(object["stream"] as? Bool, true)
    XCTAssertEqual(object["temperature"] as? Double, 0.2)
    XCTAssertNil(object["enable_search"], "普通问答绝不带联网字段")
    XCTAssertNil(object["tools"])
  }

  func testGemini38StreamOmitsSamplingParameters() async throws {
    let routing = OwlCloudRouting(
      providerID: "gemini",
      endpoint: URL(string: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions")!,
      model: "gemini-3.8-flash", secretName: nil, authHeaderStyle: .bearer)
    let body = try await captureRequestBody(routing: routing)
    XCTAssertNil(body["temperature"])
    XCTAssertNil(body["top_p"])
    XCTAssertNil(body["top_k"])
    XCTAssertNil(body["thinking_level"])
    XCTAssertEqual(body["stream"] as? Bool, true)
    XCTAssertEqual(body["model"] as? String, routing.model)
    XCTAssertNotNil(body["messages"])
  }

  // MARK: - 强制关思考（`OwlThinkingControl`）

  /// 设置页写着「任意提问一律强制关闭深度思考」。这条断言那句话在**普通问答**上也成立 ——
  /// 之前只有划词链路和豆包的联网请求关了，任意提问的主链路一个字段都没带。
  func testPlainAskForcesThinkingOffForEveryKnownProvider() async throws {
    func routing(_ id: String, _ model: String, _ host: String) -> OwlCloudRouting {
      OwlCloudRouting(
        providerID: id,
        endpoint: URL(string: "https://\(host)/v1/chat/completions")!,
        model: model,
        secretName: "owltype.provider.\(id).apiKey",
        authHeaderStyle: .bearer
      )
    }

    for (id, model, host) in [
      ("deepseek", "deepseek-chat", "api.deepseek.com"),
      ("doubao", "doubao-seed-2-1-turbo-260628", "ark.cn-beijing.volces.com"),
    ] {
      let object = try await captureRequestBody(routing: routing(id, model, host))
      XCTAssertEqual((object["thinking"] as? [String: Any])?["type"] as? String, "disabled",
                     "\(id) 的普通问答也必须关思考")
    }

  }

  /// OpenAI 在 `/chat/completions` 上没有思考开关：请求体必须逐字节不变，不能凭空多字段。
  func testUnknownThinkingSwitchLeavesBodyUntouched() async throws {
    let object = try await captureRequestBody(routing: makeRouting())
    XCTAssertNil(object["thinking"])
    XCTAssertNil(object["enable_thinking"])
  }

  func testMiniMaxStreamUsesLowReasoningAndOnlyEmitsAnswer() async throws {
    let routing = OwlCloudRouting(
      providerID: "minimax", endpoint: URL(string: "https://api.minimax.cn/v1/chat/completions")!,
      model: "MiniMax-M3.1-Flash", secretName: nil, authHeaderStyle: .bearer)
    let body = try await captureRequestBody(routing: routing)
    XCTAssertEqual(body["reasoning_effort"] as? String, "low")
    XCTAssertEqual(body["reasoning_split"] as? Bool, true)
    XCTAssertNil(body["thinking"])
    let parser = OwlProviderStream(responses: false)
    let deltas = parser.consume(Data("""
      data: {"choices":[{"delta":{"reasoning_content":"private reasoning"}}]}
      data: {"choices":[{"delta":{"content":"最终答案"}}]}
      data: [DONE]

      """.utf8))
    XCTAssertEqual(deltas, ["最终答案"])
  }

  // MARK: - High-level service readiness (no network)

  @MainActor
  func testServiceReadyWithActiveProfileAndKey() {
    let profile = OwlProviderProfile(
      id: "unit",
      displayName: "unit",
      endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
      model: "gpt-4o",
      secretName: "owltype.provider.unit.apiKey",
      isDefault: true
    )
    let service = OwlProviderAuthGate(
      profileProvider: { profile },
      profileSecretProvider: { _ in "sk-profile-key" },
      legacyKeyProvider: { XCTFail("active profile must not read the legacy key"); return nil }
    )
    guard case let .ready(routing, apiKey) = service.resolve() else {
      return XCTFail("a profile with a stored key must be .ready")
    }
    XCTAssertEqual(routing.model, "gpt-4o")
    XCTAssertEqual(apiKey, "sk-profile-key")
  }

  @MainActor
  func testServiceUnconfiguredWhenNoProfileAndNoLegacyKey() {
    let service = OwlProviderAuthGate(
      profileProvider: { nil },
      profileSecretProvider: { _ in XCTFail("no profile → per-profile secret reader unused"); return nil },
      legacyKeyProvider: { nil }
    )
    XCTAssertEqual(service.resolve(), .unconfigured)
    // And stream(...) returns the typed failure rather than opening anything.
    if case .success = OwlLLMGateway().stream(messages: [], gate: service) {
      XCTFail("unconfigured must not produce a stream")
    }
  }

  @MainActor
  func testServiceMissingKeyWhenProfileHasNoStoredSecret() {
    let profile = OwlProviderProfile(
      id: "unit",
      displayName: "unit",
      endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
      model: "gpt-4o",
      secretName: "owltype.provider.unit.apiKey",
      isDefault: true
    )
    let service = OwlProviderAuthGate(
      profileProvider: { profile },
      profileSecretProvider: { _ in nil },   // profile active but no key stored yet
      legacyKeyProvider: { XCTFail("active profile must not read the legacy key"); return nil }
    )
    XCTAssertEqual(service.resolve(), .missingKey)
  }

  // MARK: - 任意提问 module transport dispatch (no network)

  @MainActor
  private func checkDispatch(
    _ id: String, _ model: String, _ host: String, searchEnabled: Bool = true,
    file: StaticString = #filePath, line: UInt = #line
  ) async throws {
    let profile = OwlProviderProfile(
      id: id, displayName: id, endpoint: URL(string: "https://\(host)/v1/chat/completions")!,
      model: model, providerID: id, secretName: "owltype.provider.\(id).apiKey", isDefault: true)
    let transport = OwlRecordingTransport { request in
      let reply: String
      switch request.url?.lastPathComponent {
      case "search": reply = #"{"results":[]}"#
      case "responses": reply = #"data: {"type":"response.output_text.delta","delta":"答"}"# + "\n\n"
      default: reply = #"data: {"choices":[{"delta":{"content":"答"}}]}"# + "\n\n"
      }
      return (Data(reply.utf8), HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!)
    }
    let module = OwlAskAnythingModule(
      gateway: OwlLLMGateway(transport: transport),
      profileProvider: { profile }, profileSecretProvider: { _ in "sk-key" },
      searchResolver: OwlAskSearchResolver(
        isEnabled: { searchEnabled }, profilesProvider: { [profile] },
        defaultProfileProvider: { profile }, secretProvider: { _ in "sk-key" }))
    let open = try module.open(messages: [.init(role: "user", content: "你好")]).get()
    let answer = try await collect(open.stream)
    XCTAssertEqual(answer, ["答"], file: file, line: line)
    let searched = id == "deepseek" && searchEnabled
    XCTAssertEqual(open.searchProviderID, searched ? "deepseek" : nil, file: file, line: line)
    let path = ["openai", "custom"].contains(id) ? "/v1/chat/completions" : "/v1/responses"
    XCTAssertEqual(transport.requests.compactMap { $0.url?.path },
      searched ? ["/v1/tools/search", path] : [path], file: file, line: line)
    let data = try XCTUnwrap(transport.requests.last?.httpBody)
    let body = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    XCTAssertNil(body["tools"], file: file, line: line)
    switch id {
    case "qwen", "deepseek":
      XCTAssertEqual(body["reasoning"] as? [String: String], ["effort": "none"], file: file, line: line)
    case "doubao":
      XCTAssertEqual(body["thinking"] as? [String: String], ["type": "disabled"], file: file, line: line)
    default:
      XCTAssertNotNil(body["messages"], file: file, line: line)
    }
  }

  func testQwenNeverSearchesEvenWhenAskSearchIsOn() async throws {
    try await checkDispatch("qwen", "qwen3.7-plus", "dashscope.aliyuncs.com")
  }

  func testPlainQwenGenerationAlsoUsesResponsesWithoutSearch() async throws {
    try await checkDispatch("qwen", "qwen3.7-plus", "dashscope.aliyuncs.com", searchEnabled: false)
  }

  func testPlainDoubaoGenerationAlsoUsesResponsesWithoutSearch() async throws {
    try await checkDispatch("doubao", "doubao-seed-2-1-pro-260628", "ark.cn-beijing.volces.com", searchEnabled: false)
  }

  func testDoubaoNeverSearchesEvenWhenAskSearchIsOn() async throws {
    try await checkDispatch("doubao", "doubao-seed-2-1-pro-260628", "ark.cn-beijing.volces.com")
  }

  func testOpenAIAnswersPlainWithoutSearch() async throws {
    try await checkDispatch("openai", "gpt-4o", "api.openai.com")
  }

  func testDeepSeekDispatchesToResponsesAndSignsItsSearch() async throws {
    try await checkDispatch("deepseek", "deepseek-v4-flash", "api.deepseek.com")
  }

  func testOpenAskWithoutASearchRouteFallsBackToPlainChat() async throws {
    try await checkDispatch("custom", "unit-chat-v1", "api.example.com")
  }
}

/// Carries the captured `URLRequest` out of the (concurrent) bytes provider closure.
private actor RequestBox {
  private var request: URLRequest?
  func set(_ request: URLRequest) { self.request = request }
  func get() -> URLRequest? { request }
}


struct ScriptedStreamTransport: OwlLLMTransport {
  let bytes: @Sendable (URLRequest) async throws -> OwlStreamingBytesSource

  func send(_ request: URLRequest) async throws -> (Data, URLResponse) {
    throw URLError(.unsupportedURL)
  }

  func openStream(_ request: URLRequest) async throws -> OwlStreamingBytesSource {
    try await bytes(request)
  }
}

extension OwlLLMGateway {
  init(bytesProvider: @escaping @Sendable (URLRequest) async throws -> OwlStreamingBytesSource) {
    self.init(transport: ScriptedStreamTransport(bytes: bytesProvider))
  }
}

// The selection menu tests use a scripted stream without a provider profile.
@MainActor
protocol OwlPlainStreaming {
  func stream(messages: [OwlDeepSeekMessage]) -> Result<AsyncThrowingStream<String, Error>, OwlStreamingReadiness>
}

extension OwlSelectionPublishFormatter {
  init(streamer: OwlPlainStreaming) {
    self.init(stream: streamer.stream)
  }
}
