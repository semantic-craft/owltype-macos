// Responses SSE and request contracts, including live evaluation tools.

import Foundation
import XCTest
@testable import Owltype

final class OwlResponsesStreamingClientTests: XCTestCase {

  func testRawByteBoundariesAndCancellationReachRustParser() {
    let bytes = Data((#"data: {"type":"response.output_text.delta","delta":"中😀é"}"# + "\r\n"
      + #"data: {"type":"response.failed","response":{"error":{"message":"synthetic"}}}"#).utf8)
    for split in 0...bytes.count {
      let parser = OwlProviderStream(responses: true)
      let text = parser.consume(Data(bytes.prefix(split))) + parser.consume(Data(bytes.dropFirst(split))) + parser.finish()
      XCTAssertEqual(text, ["中😀é"])
      XCTAssertEqual(parser.failure, "synthetic")
    }
    let cancelled = OwlProviderStream(responses: true)
    XCTAssertEqual(cancelled.consume(Data(bytes.prefix(17))), [])
    cancelled.cancel()
    XCTAssertEqual(cancelled.consume(Data(bytes.dropFirst(17))) + cancelled.finish(), [])
    XCTAssertTrue(cancelled.isFinished)
  }

  // MARK: - Pure `/responses` parser

  func testResponsesFramesActuallyProduceDeltas() {
    // The reason this whole file exists: a Responses `output_text.delta` must become content.
    let parser = OwlProviderStream(responses: true)
    let deltas = parser.consume(Data(
      (#"data: {"type":"response.output_text.delta","delta":"本院"}"# + "\n\n").utf8))
    XCTAssertEqual(deltas, ["本院"], "/responses 帧必须真的产出 delta，否则用户看到空白答案")
    XCTAssertFalse(parser.isFinished)
    XCTAssertNil(parser.failure)
  }

  func testChatCompletionsParserSilentlyProducesNothingForResponsesFrames() {
    // The trap, pinned from the other side: the chat parser does not throw on Responses frames —
    // it returns nothing at all. That is why `/responses` needs its own parser, not a tweak.
    let chatParser = OwlProviderStream(responses: false)
    let deltas = chatParser.consume(Data(
      (#"data: {"type":"response.output_text.delta","delta":"本院"}"# + "\n\n"
        + "data: [DONE]\n\n").utf8))
    XCTAssertEqual(deltas, [], "chat/completions 解析器读 /responses 帧＝静默零内容（不报错）")
    XCTAssertTrue(chatParser.isFinished, "……而且流还“正常”结束了 —— 正是这个组合最危险")
  }

  func testParserMultipleDeltasYieldInOrderAndCompletedEndsTheStream() {
    let parser = OwlProviderStream(responses: true)
    let body = [
      #"data: {"type":"response.created","response":{"id":"resp_1"}}"#,
      "",
      #"data: {"type":"response.output_text.delta","delta":"本院"}"#,
      "",
      #"data: {"type":"response.output_text.delta","delta":"认为"}"#,
      "",
      #"data: {"type":"response.completed"}"#,
      "",
    ].joined(separator: "\n") + "\n"
    XCTAssertEqual(parser.consume(Data(body.utf8)), ["本院", "认为"])
    XCTAssertTrue(parser.isFinished)
    // After the terminal frame further input is ignored.
    XCTAssertEqual(
      parser.consume(Data((#"data: {"type":"response.output_text.delta","delta":"乙"}"# + "\n").utf8)), [])
  }

  func testParserDoneAlsoEndsTheStream() {
    let parser = OwlProviderStream(responses: true)
    _ = parser.consume(Data((#"data: {"type":"response.output_text.delta","delta":"甲"}"# + "\n").utf8))
    XCTAssertEqual(parser.consume(Data("data: [DONE]\n\n".utf8)), [])
    XCTAssertTrue(parser.isFinished)
  }

  func testParserRecordsUpstreamFailureMessage() {
    let parser = OwlProviderStream(responses: true)
    let deltas = parser.consume(Data(
      (#"data: {"type":"response.failed","response":{"error":{"message":"search quota exhausted"}}}"#
        + "\n\n").utf8))
    XCTAssertEqual(deltas, [])
    XCTAssertTrue(parser.isFinished)
    XCTAssertEqual(parser.failure, "search quota exhausted", "失败帧必须被记住，否则退化成空答案")
  }

  func testParserRecordsBareErrorFrame() {
    let parser = OwlProviderStream(responses: true)
    _ = parser.consume(Data((#"data: {"type":"error","error":{"message":"bad request"}}"# + "\n\n").utf8))
    XCTAssertEqual(parser.failure, "bad request")
  }

  func testParserIgnoresScaffoldingCommentsAndEventLines() {
    // Reasoning / output-item / content-part events and SSE framing carry no answer text.
    let parser = OwlProviderStream(responses: true)
    let body = [
      ": keepalive",
      "event: response.output_item.added",
      #"data: {"type":"response.output_item.added","item":{"type":"reasoning"}}"#,
      "",
      #"data: {"type":"response.content_part.added"}"#,
      "",
      #"data: {"type":"response.output_text.delta","delta":""}"#,
      "",
      #"data: {"type":"response.output_text.delta"}"#,
      "",
      "data: {not json",
      "",
      #"data: {"type":"response.output_text.delta","delta":"管辖"}"#,
      "",
    ].joined(separator: "\n") + "\n"
    XCTAssertEqual(parser.consume(Data(body.utf8)), ["管辖"])
    XCTAssertNil(parser.failure)
    XCTAssertFalse(parser.isFinished)
  }

  func testParserReassemblesDeltaSplitAcrossChunks() {
    let parser = OwlProviderStream(responses: true)
    XCTAssertEqual(parser.consume(Data(#"data: {"type":"response.output_text.de"#.utf8)), [])
    XCTAssertEqual(parser.consume(Data((#"lta","delta":"裁定"}"# + "\n\n").utf8)), ["裁定"])
  }

  func testParserFinishFlushesATrailingLineWithoutNewline() {
    let parser = OwlProviderStream(responses: true)
    XCTAssertEqual(parser.consume(Data(#"data: {"type":"response.output_text.delta","delta":"末"}"#.utf8)), [])
    XCTAssertEqual(parser.finish(), ["末"])
  }

  // MARK: - Client (injected scripted byte source — no socket)

  private func makeClient(status: Int, chunks: [String]) -> OwlLLMGateway {
    OwlLLMGateway(bytesProvider: { _ in
      let http = HTTPURLResponse(
        url: URL(string: "https://ark.cn-beijing.volces.com/api/v3/responses")!,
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

  private func arkRouting() -> OwlCloudRouting {
    OwlCloudRouting(
      providerID: "doubao",
      endpoint: URL(string: "https://ark.cn-beijing.volces.com/api/v3/chat/completions")!,
      model: "doubao-seed-1.6",
      secretName: "owltype.provider.doubao.apiKey",
      authHeaderStyle: .bearer
    )
  }

  private func openAIRouting() -> OwlCloudRouting {
    OwlCloudRouting(
      providerID: "openai",
      endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
      model: "gpt-5.1",
      secretName: "owltype.provider.openai.apiKey",
      authHeaderStyle: .bearer
    )
  }

  private func qwenRouting() -> OwlCloudRouting {
    OwlCloudRouting(
      providerID: "qwen",
      endpoint: URL(string: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions")!,
      model: "qwen3.7-plus",
      secretName: "owltype.provider.qwen.apiKey",
      authHeaderStyle: .bearer
    )
  }

  private func collect(_ stream: AsyncThrowingStream<String, Error>) async throws -> [String] {
    var out: [String] = []
    for try await delta in stream { out.append(delta) }
    return out
  }

  func testClientStreamsResponsesDeltasEndToEnd() async throws {
    let client = makeClient(status: 200, chunks: [
      #"data: {"type":"response.created"}"# + "\n\n",
      #"data: {"type":"response.output_text.delta","delta":"根据"}"# + "\n\n",
      #"data: {"type":"response.output_text.delta","delta":"最新检索"}"# + "\n\n",
      #"data: {"type":"response.completed"}"# + "\n\n",
    ])
    let deltas = try await collect(
      client.stream(
        messages: [], routing: arkRouting(), apiKey: "sk-test"))
    XCTAssertEqual(deltas, ["根据", "最新检索"])
  }

  func testClientFinishesWithUpstreamFailureInsteadOfABlankAnswer() async {
    let client = makeClient(status: 200, chunks: [
      #"data: {"type":"response.output_text.delta","delta":"部分"}"# + "\n\n",
      #"data: {"type":"response.failed","response":{"error":{"message":"tool call failed"}}}"# + "\n\n",
    ])
    do {
      _ = try await collect(
        client.stream(
          messages: [], routing: arkRouting(), apiKey: "sk-test"))
      XCTFail("a response.failed frame must surface as an error, not a truncated success")
    } catch let error as OwlStreamingError {
      XCTAssertEqual(error, .upstreamFailure("tool call failed"))
    } catch {
      XCTFail("expected OwlStreamingError.upstreamFailure, got \(error)")
    }
  }

  func testClientNon2xxFinishesWithBadHTTPStatus() async {
    let client = makeClient(status: 401, chunks: [])
    do {
      _ = try await collect(
        client.stream(
          messages: [], routing: arkRouting(), apiKey: "sk-test"))
      XCTFail("a non-2xx status must finish the stream with an error")
    } catch let error as OwlStreamingError {
      XCTAssertEqual(error, .badHTTPStatus(401))
    } catch {
      XCTFail("expected OwlStreamingError.badHTTPStatus, got \(error)")
    }
  }

  // MARK: - Request on the wire

  /// Capture the `URLRequest` the client builds, without opening a socket.
  private func captureRequest(
    routing: OwlCloudRouting,
    dialect: OwlResponsesDialect,
    webSearch: Bool = true,
    messages: [OwlDeepSeekMessage] = []
  ) async throws -> (url: URL?, body: [String: Any]) {
    let box = ResponsesRequestBox()
    let client = OwlLLMGateway(bytesProvider: { request in
      await box.set(request)
      return OwlStreamingBytesSource(
        response: HTTPURLResponse(
          url: request.url!, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: nil),
        dataChunks: AsyncThrowingStream { $0.finish() })
    })
    if webSearch {
      _ = try await collect(OwlResponsesStreamingClient(gateway: client).stream(
        messages: messages, routing: routing, apiKey: "sk-test", dialect: dialect, webSearch: true))
    } else {
      _ = try await collect(client.stream(messages: messages, routing: routing, apiKey: "sk-test"))
    }
    guard let request = await box.get(),
          let data = request.httpBody,
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
      XCTFail("expected a JSON request body")
      return (nil, [:])
    }
    return (request.url, object)
  }

  func testArkRequestGoesToResponsesWithSearchToolAndStreaming() async throws {
    let captured = try await captureRequest(routing: arkRouting(), dialect: .ark)
    XCTAssertEqual(
      captured.url?.absoluteString,
      "https://ark.cn-beijing.volces.com/api/v3/responses",
      "/chat/completions 必须被改写到 /responses —— 联网搜索只在那条端点上")
    XCTAssertEqual(captured.body["model"] as? String, "doubao-seed-1.6")
    XCTAssertEqual(captured.body["stream"] as? Bool, true)
    guard let tools = captured.body["tools"] as? [[String: Any]], let tool = tools.first else {
      return XCTFail("方舟 must carry a web_search tool")
    }
    XCTAssertEqual(tool["type"] as? String, "web_search")
    XCTAssertEqual(tool["max_keyword"] as? Int, 2)
    XCTAssertEqual(tool["limit"] as? Int, 3)
    // 方舟 的联网与思考互斥，且并行工具调用要封顶。
    XCTAssertEqual((captured.body["thinking"] as? [String: Any])?["type"] as? String, "disabled")
    XCTAssertEqual(captured.body["max_tool_calls"] as? Int, 3)
    XCTAssertEqual(
      captured.body["store"] as? Bool, false,
      "方舟 Responses store 默认 true；Owltype 不检索历史响应，必须显式关闭")
  }

  func testArkPlainRequestStillDisablesThinkingAndStorage() async throws {
    // 2026-07-31 豆包全面走 Responses 后，关思考与 store=false 不再只属于搜索请求：
    // 方舟 Responses `store` 默认 true、思考默认开（官方示例一句寒暄烧 211 reasoning token），
    // 普通生成漏掉任一字段都是回归。
    let captured = try await captureRequest(
      routing: arkRouting(), dialect: .ark, webSearch: false,
      messages: [OwlDeepSeekMessage(role: "user", content: "你好")])
    XCTAssertEqual(
      captured.url?.absoluteString,
      "https://ark.cn-beijing.volces.com/api/v3/responses")
    XCTAssertEqual((captured.body["thinking"] as? [String: Any])?["type"] as? String, "disabled")
    XCTAssertEqual(captured.body["store"] as? Bool, false)
    XCTAssertNil(captured.body["tools"], "普通生成不带搜索工具")
    XCTAssertNil(captured.body["max_tool_calls"])
    XCTAssertNil(captured.body["reasoning"], "reasoning.effort 是 qwen 的字段，方舟不认")
  }

  func testOpenAIRequestOmitsVolcengineOnlyFields() async throws {
    // OpenAI 400s on 方舟's tool extras and has no `thinking` field.
    let captured = try await captureRequest(routing: openAIRouting(), dialect: .openAI)
    XCTAssertEqual(captured.url?.absoluteString, "https://api.openai.com/v1/responses")
    guard let tools = captured.body["tools"] as? [[String: Any]], let tool = tools.first else {
      return XCTFail("OpenAI must carry a web_search tool")
    }
    XCTAssertEqual(tool["type"] as? String, "web_search")
    XCTAssertEqual(tool.count, 1, "OpenAI 的 web_search 工具不吃 max_keyword/limit（会 400）")
    XCTAssertNil(captured.body["thinking"])
    XCTAssertNil(captured.body["max_tool_calls"])
  }

  func testEveryRoleIncludingAssistantIsSentAsInputText() async throws {
    // Tagging an assistant turn `output_text` makes 方舟 demand id+status+type → HTTP 400
    // `MissingParameter: input.status` on the 2nd turn. Owltype is single-turn today; this test is
    // what keeps 追问 from breaking the day it lands.
    let messages = [
      OwlDeepSeekMessage(role: "system", content: "你是法律助理"),
      OwlDeepSeekMessage(role: "user", content: "什么是正当防卫"),
      OwlDeepSeekMessage(role: "assistant", content: "指为了使……"),
      OwlDeepSeekMessage(role: "user", content: "那紧急避险呢"),
    ]
    let captured = try await captureRequest(
      routing: arkRouting(), dialect: .ark, messages: messages)
    guard let input = captured.body["input"] as? [[String: Any]] else {
      return XCTFail("expected an input array")
    }
    XCTAssertEqual(input.count, 4)
    XCTAssertEqual(input.map { $0["role"] as? String }, ["system", "user", "assistant", "user"])
    for item in input {
      guard let content = item["content"] as? [[String: Any]], let part = content.first else {
        return XCTFail("每个 input 项都要有 content 数组")
      }
      XCTAssertEqual(
        part["type"] as? String, "input_text",
        "所有角色（含 assistant 历史）都必须是 input_text，否则第二轮 400")
    }
    XCTAssertEqual(input.last?["content"] as? [[String: String]] ?? [], [["type": "input_text", "text": "那紧急避险呢"]])
  }

  func testQwenPlainRequestUsesResponsesWithoutSearchFields() async throws {
    let captured = try await captureRequest(
      routing: qwenRouting(), dialect: .qwen, webSearch: false,
      messages: [OwlDeepSeekMessage(role: "user", content: "你好")])
    XCTAssertEqual(
      captured.url?.absoluteString,
      "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")
    XCTAssertEqual(captured.body["model"] as? String, "qwen3.7-plus")
    XCTAssertEqual(captured.body["stream"] as? Bool, true)
    XCTAssertEqual(
      captured.body["store"] as? Bool, false,
      "Owltype 不使用响应检索/多轮 Response ID；必须关闭百炼默认开启的服务端存储")
    XCTAssertNil(captured.body["messages"])
    XCTAssertNil(captured.body["tools"])
    XCTAssertNil(captured.body["enable_thinking"])
    XCTAssertEqual(
      (captured.body["reasoning"] as? [String: Any])?["effort"] as? String,
      "none")
  }

  func testQwenSearchRequestUsesBuiltInWebSearchAndRequiresATool() async throws {
    let captured = try await captureRequest(routing: qwenRouting(), dialect: .qwen)
    let tools = try XCTUnwrap(captured.body["tools"] as? [[String: Any]])
    XCTAssertEqual(
      tools.map { $0["type"] as? String }, ["web_search"],
      "只挂 web_search 一个：required 模式只准一个工具，web_extractor 又进不了非思考模式（实测双 400）")
    XCTAssertEqual(tools.first?.count, 1)
    XCTAssertEqual(captured.body["tool_choice"] as? String, "required")
    XCTAssertEqual(captured.body["store"] as? Bool, false)
    XCTAssertNil(captured.body["enable_search"])
    XCTAssertNil(captured.body["search_options"])
  }

  func testQwenUsesTheDocumentedChatCompatibleMessageInput() async throws {
    let messages = [
      OwlDeepSeekMessage(role: "system", content: "你是法律助理"),
      OwlDeepSeekMessage(role: "user", content: "第一问"),
      OwlDeepSeekMessage(role: "assistant", content: "第一答"),
    ]
    let captured = try await captureRequest(
      routing: qwenRouting(), dialect: .qwen, webSearch: false, messages: messages)
    let input = try XCTUnwrap(captured.body["input"] as? [[String: Any]])
    XCTAssertEqual(input.compactMap { $0["role"] as? String }, ["system", "user", "assistant"])
    XCTAssertEqual(input.compactMap { $0["content"] as? String }, ["你是法律助理", "第一问", "第一答"])
  }

  func testQwenNonStreamingPayloadParsesOutputViaGateway() async throws {
    let data = Data(#"""
      {
        "model":"qwen3.7-plus",
        "output":[
          {"type":"web_search_call","action":{"sources":[
            {"type":"url","url":"https://example.com/a"},
            {"type":"url","url":"https://example.com/a"}
          ]}},
          {"type":"message","content":[{"type":"output_text","text":"结论"}]}
        ],
        "usage":{"input_tokens":12,"output_tokens":7,"total_tokens":19,
          "input_tokens_details":{"cached_tokens":3}}
      }
      """#.utf8)
    let text = try await OwlLLMGateway(transport: OwlRecordingTransport.replying(data, status: 200)).complete(
      try OwlSelectionPolish.chatRequest(for: "hi", model: "qwen3.7-plus", providerID: "qwen"),
      routing: OwlCloudRouting(
        providerID: "qwen",
        endpoint: URL(string: "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")!,
        model: "qwen3.7-plus",
        secretName: nil,
        authHeaderStyle: .bearer),
      apiKey: "sk-test",
      purpose: .drafting)
    XCTAssertEqual(text, "结论")
  }

  func testQwenStructuredSkillsUseResponsesWithoutUnsupportedChatFields() throws {
    let payloads = [
      try OwlSelectionPolish.chatRequest(
        for: "他撤销了合同", model: "qwen3.7-plus", providerID: "qwen"),
      OwlStructuredDrafting.chatRequest(
        systemPrompt: OwlPromptOptimizer.systemPrompt,
        draft: "帮我写个爬虫",
        model: "qwen3.7-plus",
        providerID: "qwen",
        temperature: OwlPromptOptimizer.structuredDraftingConfiguration.temperature),
      OwlStructuredDrafting.chatRequest(
        systemPrompt: OwlGoalBrief.systemPrompt,
        draft: "把词库下载做稳",
        model: "qwen3.7-plus",
        providerID: "qwen",
        temperature: OwlGoalBrief.structuredDraftingConfiguration.temperature),
    ]
    let legacyEndpoint = URL(
      string: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions")!

    for payload in payloads {
      let request = try OwlResponsesWire.request(
        endpoint: legacyEndpoint,
        model: payload.model,
        messages: payload.messages,
        apiKey: "sk-test",
        authHeaderStyle: .bearer,
        dialect: .qwen,
        stream: false,
        webSearch: false,
        temperature: payload.temperature,
        timeout: 60)
      XCTAssertEqual(
        request.url?.absoluteString,
        "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")
      let body = try XCTUnwrap(
        JSONSerialization.jsonObject(with: try XCTUnwrap(request.httpBody)) as? [String: Any])
      XCTAssertEqual((body["input"] as? [[String: Any]])?.count, payload.messages.count)
      XCTAssertNil(body["messages"])
      XCTAssertNil(body["response_format"], "Qwen Responses 文档未列出旧 json_object 字段")
      XCTAssertNil(body["enable_thinking"])
      XCTAssertEqual(body["store"] as? Bool, false)
      XCTAssertEqual((body["reasoning"] as? [String: Any])?["effort"] as? String, "none")
    }
  }

  // MARK: - URL rewriting (`OwlResponsesWire`)

  /// 百炼是**平台级** Responses 供应商：型号不参与判定。这条曾经是反的（非 qwen 型号回退
  /// `/chat/completions`），2026-07-31 产品决定旧模式不再兼容后语义反转——百炼上托管的
  /// `deepseek-*` 也必须走 `/responses`，不被服务时由上游 400 说话，而不是静默换一条旧链路。
  func testEveryDashScopeRoutingSpeaksResponsesRegardlessOfModel() {
    let endpoint = URL(string: "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")!
    XCTAssertEqual(OwlResponsesWire.dialect(providerID: "custom", model: "gpt-4o", endpoint: endpoint), .qwen)
    XCTAssertEqual(OwlResponsesWire.dialect(providerID: "qwen", model: "gpt-4o", endpoint: endpoint), .qwen)
    // providerID 认百炼时，端点是不是阿里域名都不改变结论。
    XCTAssertEqual(
      OwlResponsesWire.dialect(
        providerID: "qwen", model: "gpt-4o", endpoint: URL(string: "https://example.com/v1/responses")!),
      .qwen)
    for model in ["qwen3.7-plus", "deepseek-v3.2", "kimi-k2", "glm-4.6"] {
      XCTAssertEqual(
        OwlResponsesWire.dialect(providerID: "qwen", model: model, endpoint: endpoint),
        .qwen,
        "百炼档案配 \(model) 仍必须走 Responses——回退 chat/completions 正是本次要拆掉的旧模式")
    }
  }

  /// **本次改动唯一的失败模式**：判定点漏改一处，那条链路就悄悄退回 `/chat/completions` ——
  /// 用户看不见任何错误，只是在用一条已被判定为不兼容的旧协议。所以把百炼 + 非 qwen 型号在每个
  /// 判定点上扫一遍。

  func testDashScopeHostedNonQwenModelSpeaksResponsesAtEveryDecisionPoint() throws {
    let endpoint = URL(string: "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")!
    let model = "deepseek-v3"

    // 1. wire 方言判定
    XCTAssertEqual(
      OwlResponsesWire.dialect(providerID: "qwen", model: model, endpoint: endpoint), .qwen)

    // 2. 联网搜索的传输选择：任意提问联网只走 DeepSeek，百炼档案不参与
    XCTAssertEqual(
      OwlSearchControl.transport(providerID: "qwen", host: endpoint.host ?? ""),
      .none)

    // 3. 连通性验证的请求体：Responses 用 `input`，绝不能回退成 chat 的 `messages`
    let body = OwlProviderConnectivityCheck.body(
      providerID: "qwen", model: model, endpoint: endpoint)
    XCTAssertNotNil(body["input"], "连通性验证必须发 Responses 形状")
    XCTAssertNil(body["messages"], "回退到 chat 形状就是本次要拆掉的旧模式")
    XCTAssertNil(body["enable_thinking"], "关思考在 Responses 里由 reasoning.effort 负责")
    XCTAssertEqual((body["reasoning"] as? [String: Any])?["effort"] as? String, "none")
    XCTAssertEqual(body["store"] as? Bool, false, "百炼整面维持 store=false")

    // 4. 连通性验证打到的 URL
    let request = try OwlProviderConnectivityCheck.request(
      endpoint: endpoint, providerID: "qwen", model: model,
      apiKey: "sk-test", authStyle: .bearer)
    XCTAssertEqual(
      request.url?.absoluteString,
      "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")
  }

  /// 反向守卫：`isArk` 刻意**不**跟着放开。方舟托管的第三方模型各有各的 wire，只有百炼被判定为
  /// 平台级 Responses。这处不对称一旦被"顺手对齐"，豆包档案上的第三方模型就会被错发 Responses。
  func testArkStillRequiresTheModelPrefix() {
    let endpoint = URL(string: "https://ark.cn-beijing.volces.com/api/v3/responses")!
    XCTAssertEqual(
      OwlResponsesWire.dialect(
        providerID: "doubao", model: "doubao-seed-2-1-pro-260628", endpoint: endpoint),
      .ark)
    XCTAssertNil(
      OwlResponsesWire.dialect(
        providerID: "doubao", model: "deepseek-v3.2", endpoint: endpoint))
  }

  // MARK: - DeepSeek 方言（`/responses` 迁移）

  /// DeepSeek 自家 API 的整面迁移。每个判定点扫一遍，理由同百炼那条：漏改一处不会报错，
  /// 只会让那条链路悄悄留在 `/chat/completions`。
  ///
  /// 端点用档案里实际存的 `/v1/chat/completions`：2026-07-31 实测 `/v1/responses` 通，所以
  /// 靠 `OwlResponsesWire.url` 改写即可，不需要迁移用户数据。
  func testDeepSeekFlashSpeaksResponsesAtEveryDecisionPoint() throws {
    let endpoint = URL(string: "https://api.deepseek.com/v1/chat/completions")!
    let model = "deepseek-v4-flash"

    // 1. wire 方言判定
    XCTAssertEqual(
      OwlResponsesWire.dialect(providerID: "deepseek", model: model, endpoint: endpoint),
      .deepseek)

    // 2. 连通性验证的请求体：Responses 用 `input`，且关思考只能靠 reasoning.effort
    let body = OwlProviderConnectivityCheck.body(
      providerID: "deepseek", model: model, endpoint: endpoint)
    XCTAssertNotNil(body["input"], "DeepSeek 已迁 Responses，必须发 input 形状")
    XCTAssertNil(body["messages"], "回退 chat 形状 = 迁移漏了一处")
    XCTAssertEqual((body["reasoning"] as? [String: Any])?["effort"] as? String, "none")
    XCTAssertNil(
      body["thinking"],
      "Chat 那套 thinking:{type:disabled} 在 Responses 上属静默忽略参数，发了等于没关思考")
    XCTAssertNil(body["store"], "DeepSeek 官方标注 store 不支持，不发比发了拿不到强")
    XCTAssertNil(body["tools"], "连通性验证不联网")

    // 3. 连通性验证打到的 URL —— 存量档案存的是 /v1/chat/completions
    let request = try OwlProviderConnectivityCheck.request(
      endpoint: endpoint, providerID: "deepseek", model: model,
      apiKey: "sk-test", authStyle: .bearer)
    XCTAssertEqual(request.url?.absoluteString, "https://api.deepseek.com/v1/responses")
  }

  /// 型号闸：DeepSeek 的 Responses **目前只收 `deepseek-v4-flash`**，官方注明 `deepseek-v4-pro`
  /// 2026 年 8 月初才支持。深度改写走的正是 pro——放它上 `/responses` 只会换来 400，所以必须
  /// 继续留在 chat completions。官方放开后删掉这道闸，同时删掉本测试。
  func testDeepSeekProStaysOnChatCompletionsUntilUpstreamSupportsIt() {
    let endpoint = URL(string: "https://api.deepseek.com/v1/chat/completions")!
    XCTAssertNil(
      OwlResponsesWire.dialect(
        providerID: "deepseek", model: "deepseek-v4-pro",
        endpoint: endpoint),
      "deepseek-v4-pro 尚未被 Responses 支持，必须留在 chat")
    // 前缀匹配：DeepSeek 在同名下滚版本（flash 现已是 -0731 版），带后缀的写法不该被闸误伤。
    XCTAssertEqual(
      OwlResponsesWire.dialect(
        providerID: "deepseek", model: "deepseek-v4-flash-0731", endpoint: endpoint),
      .deepseek)
  }

  /// **判定次序的守卫**。百炼是平台级 Responses 供应商且不看 model，所以它托管的
  /// `deepseek-v4-flash` 归百炼的 wire；只有打到 `api.deepseek.com` 自家端点的才是 `.deepseek`。
  /// 把 `isDeepSeek` 提到 `isQwen` 前面就会用 DeepSeek 的方言去打百炼的端点——本测试钉住次序。
  func testDashScopeHostedDeepSeekFlashKeepsTheQwenDialect() {
    let dashScope = URL(string: "https://dashscope.aliyuncs.com/compatible-mode/v1/responses")!
    XCTAssertEqual(
      OwlResponsesWire.dialect(
        providerID: "qwen", model: "deepseek-v4-flash", endpoint: dashScope),
      .qwen,
      "百炼托管的 deepseek 归百炼——不是 DeepSeek 自家端点")
  }

  /// JSON 护栏：Chat 时代 DeepSeek 这三条技能发的是 `response_format:{"type":"json_object"}`，
  /// Responses 上对应 `text.format`（官方标注「完整支持」，2026-07-31 实测返回干净 JSON）。
  /// 方言之间**故意不齐**——Qwen/豆包 当初迁移时就没带这一项，这里断言它们的请求体不受影响。
  func testJSONObjectGuardLandsOnDeepSeekOnly() {
    let messages = [OwlDeepSeekMessage(role: "user", content: "hi")]
    let deepSeek = OwlResponsesWire.body(
      model: "deepseek-v4-flash", messages: messages, stream: false,
      dialect: .deepseek, webSearch: false, jsonObject: true)
    XCTAssertEqual(
      ((deepSeek["text"] as? [String: Any])?["format"] as? [String: Any])?["type"] as? String,
      "json_object")

    let deepSeekPlain = OwlResponsesWire.body(
      model: "deepseek-v4-flash", messages: messages, stream: false,
      dialect: .deepseek, webSearch: false)
    XCTAssertNil(deepSeekPlain["text"], "没要 JSON 就不该凭空加约束（任意提问走的是这条）")

    for dialect in [OwlResponsesDialect.qwen, .ark, .openAI] {
      let body = OwlResponsesWire.body(
        model: "m", messages: messages, stream: false,
        dialect: dialect, webSearch: false, jsonObject: true)
      XCTAssertNil(
        body["text"],
        "\(dialect) 的请求体必须逐字节不变——这次迁移不碰它们")
    }
  }

  /// 三条 JSON 技能（划词润色 / 提示词优化 / 任务书）走的是 `request(...)` 而不是裸 `body(...)`，
  /// 所以护栏必须**穿过** request 落进真实 httpBody —— 这一跳漏了，护栏就只存在于单测里。
  /// 顺带钉住这条链路真实打出去的 URL。
  func testRequestForwardsTheJSONObjectGuardIntoTheHTTPBody() throws {
    let request = try OwlResponsesWire.request(
      endpoint: URL(string: "https://api.deepseek.com/v1/chat/completions")!,
      model: "deepseek-v4-flash",
      messages: [OwlDeepSeekMessage(role: "user", content: "hi")],
      apiKey: "sk-test",
      authHeaderStyle: .bearer,
      dialect: .deepseek,
      stream: false,
      webSearch: false,
      jsonObject: true,
      temperature: 0.6,
      timeout: 8)

    XCTAssertEqual(request.url?.absoluteString, "https://api.deepseek.com/v1/responses")
    let body = try XCTUnwrap(
      JSONSerialization.jsonObject(with: try XCTUnwrap(request.httpBody)) as? [String: Any])
    XCTAssertEqual(
      ((body["text"] as? [String: Any])?["format"] as? [String: Any])?["type"] as? String,
      "json_object",
      "护栏没穿过 request —— 三条技能实际发出去的请求里没有它")
    XCTAssertEqual((body["reasoning"] as? [String: Any])?["effort"] as? String, "none")
  }

  /// **全项目唯一「故意开着思考」的请求**，而且是实测逼出来的，不是偏好。
  ///
  /// 2026-07-31 同五题实测 DeepSeek + `tool_choice: required`：
  ///   关思考 → **0/5 出正文**（搜 11~17 轮、output 里一个 message 都没有、输入 78k~105k token）
  ///   开思考 → **5/5 出正文**（搜索中位 3 次、时长中位 16.6s、输入 15.8k）
  /// 机制是 agentic 循环的盘算得有去处：关思考时它挤进可见 `output_text`（5/5 带过程旁白）
  /// 且循环收敛不了，开思考后走 `reasoning_text` 事件——`OwlProviderStream` 本来就忽略。
  ///
  /// 谁想「顺手对齐」给它补上 `reasoning.effort:none`，等于把这条链路改回 0/5 出正文。
  func testDeepSeekSearchDeliberatelyLeavesThinkingOn() {
    let body = OwlResponsesWire.body(
      model: "deepseek-v4-flash",
      messages: [OwlDeepSeekMessage(role: "user", content: "hi")],
      stream: true, dialect: .deepseek, webSearch: true)
    XCTAssertNil(
      body["reasoning"],
      "搜索这条必须让 DeepSeek 保持默认的思考开——补上 effort:none 就是 0/5 出正文")
    XCTAssertEqual((body["tools"] as? [[String: Any]])?.first?["type"] as? String, "web_search")
    XCTAssertEqual(
      body["tool_choice"] as? String, "required",
      "承诺了检索就不许拿训练数据糊弄——开思考后 required 才立得住")
  }

  /// 上一条的反面：**非**搜索链路照旧强制关思考。两条合起来钉住「同一方言里按 webSearch 分叉」
  /// 这件事本身——漏掉分叉的任一边都是真实回归（划词润色会先烧几百推理 token，或搜索出不了正文）。
  func testDeepSeekNonSearchStillForcesThinkingOff() {
    for jsonObject in [true, false] {
      let body = OwlResponsesWire.body(
        model: "deepseek-v4-flash",
        messages: [OwlDeepSeekMessage(role: "user", content: "hi")],
        stream: false, dialect: .deepseek, webSearch: false, jsonObject: jsonObject)
      XCTAssertEqual((body["reasoning"] as? [String: Any])?["effort"] as? String, "none")
      XCTAssertNil(body["tools"], "没要联网就不该挂检索工具")
    }
  }

  /// Qwen 那条**绝不能**跟着改成开思考：百炼在思考模式下拒绝 `tool_choice: required`，
  /// 2026-07-31 实测 5/5 报 400「The tool_choice parameter does not support being set to
  /// required or object in thinking mode」。两家的可用配置不重叠，所以没有统一的思考开关。
  /// 这条守的是 Qwen 的请求体在本次改动里逐字节不变。
  func testQwenSearchKeepsThinkingOffBecauseThinkingModeRejectsRequired() {
    let body = OwlResponsesWire.body(
      model: "qwen3.7-plus",
      messages: [OwlDeepSeekMessage(role: "user", content: "hi")],
      stream: true, dialect: .qwen, webSearch: true)
    XCTAssertEqual(
      (body["reasoning"] as? [String: Any])?["effort"] as? String, "none",
      "百炼开思考 + required = 400，这条不许跟着 DeepSeek 改")
    XCTAssertEqual(body["tool_choice"] as? String, "required")
    XCTAssertEqual(body["store"] as? Bool, false)
  }

  /// 任意提问联网只走 DeepSeek（搜索接口），不再经 `/responses` 内置搜索。
  func testDeepSeekIsTheOnlySearchProvider() {
    XCTAssertEqual(
      OwlSearchControl.transport(providerID: "deepseek", host: "api.deepseek.com"),
      .deepSeekSearchAPI)
    XCTAssertEqual(OwlProviderCapabilities.searchDisplayName(providerID: "deepseek"), "DeepSeek")
    XCTAssertEqual(OwlSearchControl.searchProviderID, "deepseek")
  }

  func testResponsesURLRewritesTheChatSuffix() {
    XCTAssertEqual(
      OwlResponsesWire.url(from: URL(string: "https://ark.cn-beijing.volces.com/api/v3/chat/completions")!)?
        .absoluteString,
      "https://ark.cn-beijing.volces.com/api/v3/responses")
  }

  func testResponsesURLLeavesAnAlreadyResponsesEndpointAlone() {
    XCTAssertEqual(
      OwlResponsesWire.url(from: URL(string: "https://api.openai.com/v1/responses")!)?.absoluteString,
      "https://api.openai.com/v1/responses")
  }

  func testResponsesURLAppendsToABareBaseURL() {
    XCTAssertEqual(
      OwlResponsesWire.url(from: URL(string: "https://api.openai.com/v1")!)?.absoluteString,
      "https://api.openai.com/v1/responses")
    XCTAssertEqual(
      OwlResponsesWire.url(from: URL(string: "https://api.openai.com/v1/")!)?.absoluteString,
      "https://api.openai.com/v1/responses")
  }

  func testResponsesURLDropsQueryAndFragment() {
    XCTAssertEqual(
      OwlResponsesWire.url(from: URL(string: "https://example.com/v1/chat/completions?x=1#f")!)?
        .absoluteString,
      "https://example.com/v1/responses")
  }
}

/// Carries the captured `URLRequest` out of the (concurrent) bytes provider closure.
private actor ResponsesRequestBox {
  private var request: URLRequest?
  func set(_ request: URLRequest) { self.request = request }
  func get() -> URLRequest? { request }
}

// Built-in tools are exercised only by the live evaluation suite and wire recordings.
// Production Ask performs a separate search and always streams a plain answer.
extension OwlResponsesWire {
  static func body(
    model: String, messages: [OwlDeepSeekMessage], stream: Bool, dialect: OwlResponsesDialect,
    webSearch: Bool, jsonObject: Bool = false, temperature: Double? = nil
  ) -> [String: Any] {
    guard webSearch else {
      return body(model: model, messages: messages, stream: stream, dialect: dialect,
        jsonObject: jsonObject, temperature: temperature)
    }
    return OwlProviderCore.object("responsesBody", ["model": model, "messages": OwlAppCore.payload(messages),
      "stream": stream, "dialect": dialect.rawValue, "webSearch": true,
      "jsonObject": jsonObject, "temperature": temperature as Any? ?? NSNull()])
  }

  static func request(
    endpoint: URL, model: String, messages: [OwlDeepSeekMessage], apiKey: String,
    authHeaderStyle: OwlProviderAuthHeaderStyle, dialect: OwlResponsesDialect,
    stream: Bool, webSearch: Bool, jsonObject: Bool = false, temperature: Double? = nil, timeout: TimeInterval
  ) throws -> URLRequest {
    var request = try request(endpoint: endpoint, model: model, messages: messages, apiKey: apiKey,
      authHeaderStyle: authHeaderStyle, dialect: dialect, stream: stream,
      jsonObject: jsonObject, temperature: temperature, timeout: timeout)
    if webSearch {
      request.httpBody = try JSONSerialization.data(withJSONObject: body(
        model: model, messages: messages, stream: stream, dialect: dialect,
        webSearch: true, jsonObject: jsonObject, temperature: temperature))
    }
    return request
  }
}

struct OwlResponsesStreamingClient {
  let gateway: OwlLLMGateway
  let timeout: TimeInterval

  init(gateway: OwlLLMGateway = OwlLLMGateway(), timeout: TimeInterval = 90) {
    self.gateway = gateway
    self.timeout = timeout
  }

  func stream(
    messages: [OwlDeepSeekMessage], routing: OwlCloudRouting, apiKey: String,
    dialect: OwlResponsesDialect, webSearch: Bool
  ) -> AsyncThrowingStream<String, Error> {
    gateway.stream(responses: true) {
      try OwlResponsesWire.request(
        endpoint: routing.endpoint, model: routing.model, messages: messages, apiKey: apiKey,
        authHeaderStyle: routing.authHeaderStyle, dialect: dialect, stream: true,
        webSearch: webSearch, temperature: 0.2, timeout: timeout)
    }
  }
}
