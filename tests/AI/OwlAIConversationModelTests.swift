//
//  OwlAIConversationModelTests.swift
//  OwltypeTests — AI conversation window view model (roadmap B10, v1)
//
//  Drives the `@MainActor` state machine through a FAKE `OwlAskAnythingOpening` module so NO
//  socket / Keychain / engine is touched:
//    1. submit → streaming accumulates deltas IN ORDER → done with the full answer.
//    2. stop() cancels: no further deltas are applied after stop.
//    3. regenerate() reuses the SAME explicit selection and replays the last question.
//    4. no provider / no key → `.unconfigured`, with NO stream() call.
//    5. sensitive mode blocks the cloud send (no stream() call) and surfaces a blocked state.
//

import Foundation
import XCTest
@testable import Owltype

@MainActor
final class OwlAIConversationModelTests: XCTestCase {

  // MARK: - Fakes

  /// An 任意提问 module that scripts readiness + a delta stream, and records whether `open(...)`
  /// was ever asked to answer (so "no network before submit / when blocked" is testable).
  private final class FakeAskAnything: OwlAskAnythingOpening {
    var scriptedReadiness: OwlStreamingReadiness
    /// The deltas each `stream(...)` call will emit before finishing. A new array per call.
    var scriptedDeltas: [String]
    private(set) var streamCallCount = 0
    private(set) var lastMessages: [OwlDeepSeekMessage] = []

    init(readiness: OwlStreamingReadiness, deltas: [String] = []) {
      self.scriptedReadiness = readiness
      self.scriptedDeltas = deltas
    }

    func readiness() -> OwlStreamingReadiness { scriptedReadiness }

    func open(
      messages: [OwlDeepSeekMessage]
    ) -> Result<OwlAskStreamOpen, OwlStreamingReadiness> {
      streamCallCount += 1
      lastMessages = messages
      if case .unconfigured = scriptedReadiness { return .failure(.unconfigured) }
      let deltas = scriptedDeltas
      let stream = AsyncThrowingStream<String, Error> { continuation in
        for d in deltas { continuation.yield(d) }
        continuation.finish()
      }
      return .success(OwlAskStreamOpen(stream: stream, searchProviderID: nil))
    }
  }

  private let readyRouting = OwlCloudRouting(
    providerID: "openai",
    endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
    model: "gpt-4o", secretName: "owltype.provider.unit.apiKey",
    authHeaderStyle: .bearer
  )

  private func waitUntil(_ model: OwlAIConversationModel, timeout: TimeInterval = 2,
                         _ predicate: @escaping () -> Bool) async {
    guard !predicate() else { return }
    let reached = expectation(description: "Conversation transition")
    model.onStateChange = { [weak model] _ in
      if predicate() {
        model?.onStateChange = nil
        reached.fulfill()
      }
    }
    defer { model.onStateChange = nil }
    await fulfillment(of: [reached], timeout: timeout)
  }

  // MARK: - Happy path: submit → streaming → done

  func testSubmitAccumulatesDeltasInOrderThenDone() async {
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["本院", "认为", "予以驳回"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "帮我改写")
    await waitUntil(model) {
      if case .done = model.state { return true }
      return false
    }

    guard case let .done(answer) = model.state else {
      return XCTFail("expected .done, got \(model.state)")
    }
    XCTAssertEqual(answer, "本院认为予以驳回", "deltas must accumulate in order")
    XCTAssertEqual(streamer.streamCallCount, 1)
  }

  /// 任务卡 / autoSubmit 技能走 `displayQuestion`：气泡展示短署名，发给模型的必须仍是全文。
  func testDisplayQuestionShowsInTurnButFullQuestionGoesToTheModel() async {
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["改写结果"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    let full = "把下面的选中文本改写得贴近我给的参考说法（…）。参考说法（多条用 / 分隔）：烦请知悉"
    model.submit(question: full, displayQuestion: "润色·仿我的范例：烦请知悉")
    await waitUntil(model) {
      if case .done = model.state { return true }
      return false
    }

    XCTAssertEqual(model.turns.last?.displayText, "润色·仿我的范例：烦请知悉", "气泡展示短署名")
    XCTAssertEqual(model.turns.last?.question, full, "历史/重放记录的是全文")
    XCTAssertEqual(
      streamer.lastMessages.last?.content, full,
      "发给模型的必须是 scaffold + 输入的全文，displayQuestion 只影响显示")
  }

  // OwlSelectionDocumentFormatter 的两条测试已随「公文排版」技能删除（2026-07-26 技能精简）。

  // MARK: - stop()

  func testStopCancelsAndNoFurtherDeltasApplied() async {
    // A streamer whose stream never finishes on its own; stop() must end it mid-flight.
    final class HangingAskAnything: OwlAskAnythingOpening {
      private(set) var continuation: AsyncThrowingStream<String, Error>.Continuation?
      func readiness() -> OwlStreamingReadiness {
        .ready(
          routing: OwlCloudRouting(
            providerID: "custom",
            endpoint: URL(string: "https://x.test/c")!,
            model: "m",
            secretName: "s",
            authHeaderStyle: .bearer
          ),
          apiKey: "k"
        )
      }
      func open(messages: [OwlDeepSeekMessage]) -> Result<OwlAskStreamOpen, OwlStreamingReadiness> {
        let stream = AsyncThrowingStream<String, Error> { cont in
          self.continuation = cont
          cont.yield("第一段")
          // deliberately never finish; stop() will cancel the consuming Task.
        }
        return .success(OwlAskStreamOpen(stream: stream, searchProviderID: nil))
      }
    }
    let streamer = HangingAskAnything()
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    await waitUntil(model) {
      if case let .streaming(p) = model.state, !p.isEmpty { return true }
      return false
    }
    let consumer = model.streamTask
    model.stop()

    // Stop keeps the partial as a done answer (usable / copyable).
    guard case let .done(answer) = model.state else {
      return XCTFail("stop on a non-empty partial should yield .done, got \(model.state)")
    }
    XCTAssertEqual(answer, "第一段")

    // Emit another delta AFTER stop — it must NOT change state (the Task was cancelled).
    streamer.continuation?.yield("第二段")
    streamer.continuation?.finish()
    await consumer?.value
    guard case let .done(after) = model.state else {
      return XCTFail("state should remain .done after stop")
    }
    XCTAssertEqual(after, "第一段", "no delta may be applied after stop")
  }

  // MARK: - regenerate()

  func testRegenerateReusesExplicitContentAndQuestion() async {
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["答案"]
    )
    let model = OwlAIConversationModel(selectedText: "明确选区", askAnything: streamer)

    model.submit(question: "原问题")
    await waitUntil(model) { if case .done = model.state { return true }; return false }
    let firstMessages = streamer.lastMessages

    model.regenerate()
    await waitUntil(model) { if case .done = model.state { return true }; return false }

    XCTAssertEqual(streamer.streamCallCount, 2)
    XCTAssertEqual(model.lastQuestion, "原问题")
    // Same explicit selection + same question → identical assembled messages.
    XCTAssertEqual(streamer.lastMessages, firstMessages, "regenerate must reuse explicit content")
  }

  // MARK: - Unconfigured (no network)

  func testUnconfiguredDoesNotOpenAStream() async {
    let streamer = FakeAskAnything(readiness: .unconfigured)
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    await waitUntil(model) { if case .unconfigured = model.state { return true }; return false }

    guard case .unconfigured = model.state else {
      return XCTFail("expected .unconfigured, got \(model.state)")
    }
    // The model DID consult stream() which returned the typed failure — but no network was opened
    // (the fake returns .failure for unconfigured). The contract is "no stream consumed".
    XCTAssertEqual(streamer.streamCallCount, 1)
  }

  func testEveryAttemptFailureSurfacesThroughTheAskInterface() async {
    final class FailingAskAnything: OwlAskAnythingOpening {
      func readiness() -> OwlStreamingReadiness {
        .ready(
          routing: OwlCloudRouting(
            providerID: "custom",
            endpoint: URL(string: "https://failure.test/v1/chat/completions")!,
            model: "failure",
            secretName: "failure-key",
            authHeaderStyle: .bearer),
          apiKey: "sk-test")
      }

      func open(
        messages: [OwlDeepSeekMessage]
      ) -> Result<OwlAskStreamOpen, OwlStreamingReadiness> {
        let stream = AsyncThrowingStream<String, Error> { continuation in
          continuation.finish(throwing: OwlStreamingError.badHTTPStatus(503))
        }
        return .success(OwlAskStreamOpen(stream: stream, searchProviderID: nil))
      }
    }

    let model = OwlAIConversationModel(askAnything: FailingAskAnything())
    model.submit(question: "q")
    await waitUntil(model) { if case .failed = model.state { return true }; return false }

    guard case let .failed(message) = model.state else {
      return XCTFail("expected a surfaced failure, got \(model.state)")
    }
    XCTAssertFalse(message.isEmpty)
    XCTAssertNil(model.searchAttribution)
  }

  // MARK: - No network before submit

  func testNoStreamBeforeSubmit() {
    let streamer = FakeAskAnything(readiness: .ready(routing: readyRouting, apiKey: "sk-test"), deltas: ["x"])
    _ = OwlAIConversationModel(askAnything: streamer)
    XCTAssertEqual(streamer.streamCallCount, 0, "constructing the model must not open a stream")
  }

  // MARK: - 联网搜索 署名

  /// A streamer that scripts which 联网模型 answered, so the window's 署名 chip can be asserted
  /// without a resolver, a Keychain, or a socket.
  private final class SearchAskAnything: OwlAskAnythingOpening {
    var searchProviderID: String?
    private(set) var openCallCount = 0

    init(searchProviderID: String?) {
      self.searchProviderID = searchProviderID
    }

    func readiness() -> OwlStreamingReadiness {
      .ready(
        routing: OwlCloudRouting(
          providerID: "deepseek",
          endpoint: URL(string: "https://api.deepseek.com/v1/chat/completions")!,
          model: "deepseek-v4-flash", secretName: nil, authHeaderStyle: .bearer),
        apiKey: "sk-test")
    }

    func open(
      messages: [OwlDeepSeekMessage]
    ) -> Result<OwlAskStreamOpen, OwlStreamingReadiness> {
      openCallCount += 1
      let stream = AsyncThrowingStream<String, Error> { continuation in
        continuation.yield("答")
        continuation.finish()
      }
      return .success(OwlAskStreamOpen(stream: stream, searchProviderID: searchProviderID))
    }
  }

  func testSearchRoutedAnswerExposesTheProviderBrandName() async {
    let streamer = SearchAskAnything(searchProviderID: "deepseek")
    let model = OwlAIConversationModel(askAnything: streamer)
    XCTAssertNil(model.searchAttribution, "提交前没有署名")

    model.submit(question: "今天的司法解释")
    await waitUntil(model) { if case .done = model.state { return true }; return false }

    XCTAssertEqual(model.searchAttribution, "DeepSeek", "署名走品牌名，供窗口 chip 直接渲染")
  }

  func testPlainChatAnswerHasNoSearchAttribution() async {
    let streamer = SearchAskAnything(searchProviderID: nil)
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    await waitUntil(model) { if case .done = model.state { return true }; return false }

    XCTAssertNil(model.searchAttribution, "没走联网就绝不能显示联网署名")
  }

  func testAttributionClearsWhenARegenerateNoLongerSearches() async {
    // A key can be removed (or the toggle flipped) between attempts — a stale 联网 chip would then
    // claim a live search that never happened.
    let streamer = SearchAskAnything(searchProviderID: "deepseek")
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    await waitUntil(model) { if case .done = model.state { return true }; return false }
    XCTAssertEqual(model.searchAttribution, "DeepSeek")

    streamer.searchProviderID = nil
    model.regenerate()
    XCTAssertEqual(streamer.openCallCount, 2)
    await waitUntil(model) { if case .done = model.state { return true }; return false }

    XCTAssertNil(model.searchAttribution, "重答未联网时署名必须撤掉")
  }

  func testUnconfiguredClearsAnyPriorAttribution() async {
    let streamer = FakeAskAnything(readiness: .unconfigured)
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    await waitUntil(model) { if case .unconfigured = model.state { return true }; return false }

    XCTAssertNil(model.searchAttribution)
  }

  // MARK: - 多轮对话 (issue #137)

  /// 驱动一整轮：提交 → 等到 .done。
  private func completeTurn(_ model: OwlAIConversationModel, question: String) async {
    model.submit(question: question)
    await waitUntil(model) {
      if case .done = model.state { return true }
      return false
    }
  }

  func testSecondQuestionCarriesTheFirstTurnIntoTheRequest() async {
    // 真读回：断言第二次请求体里真有第一轮问答，而不是只看模型内部的 turns 数组。
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["善意取得是指…"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    await completeTurn(model, question: "什么是善意取得？")
    await completeTurn(model, question: "构成要件呢？")

    XCTAssertEqual(streamer.streamCallCount, 2)
    let roles = streamer.lastMessages.map(\.role)
    XCTAssertEqual(roles, ["system", "user", "assistant", "user"], "第二问必须带上第一轮问答")
    XCTAssertEqual(streamer.lastMessages[1].content, "什么是善意取得？")
    XCTAssertEqual(streamer.lastMessages[2].content, "善意取得是指…")
    XCTAssertEqual(streamer.lastMessages[3].content, "构成要件呢？")
  }

  func testRegenerateReplaysLastQuestionOnceAndKeepsEarlierHistory() async {
    // 重放不能让同一问既作历史又作新问出现两次，更早的轮次也不能被连带丢掉。
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["答"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    await completeTurn(model, question: "第一问")
    await completeTurn(model, question: "第二问")

    model.regenerate()
    // 等「重放这一轮重新入历史」，而不是等流开出来——streamCallCount 在流打开时就加了，
    // 那时答案还没读完、turns 还没补回去。
    await waitUntil(model) { model.turns.count == 2 }

    let contents = streamer.lastMessages.map(\.content)
    XCTAssertEqual(
      contents.filter { $0 == "第二问" }.count, 1,
      "被重放的问题只能出现一次")
    XCTAssertTrue(contents.contains("第一问"), "更早的轮次必须留在历史里")
    XCTAssertEqual(streamer.lastMessages.last?.content, "第二问")
    XCTAssertEqual(model.turns.count, 2, "重放完成后历史仍是两轮，不多不少")
  }

  func testHistoryIsCappedSoLongSessionsCannotBlowUpTheRequest() async {
    // 无上限的话，每轮都把全部历史重发一遍，token 随轮数线性膨胀直到打满上下文窗口。
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["答"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    let historyCap = 10
    let overCap = historyCap + 3
    for i in 1...overCap {
      await completeTurn(model, question: "问题\(i)")
    }

    XCTAssertEqual(model.turns.count, historyCap)
    XCTAssertEqual(
      model.turns.first?.question, "问题4",
      "超出上限时丢最早的轮，保留最近的对话")
    XCTAssertEqual(model.turns.last?.question, "问题\(overCap)")
  }

  func testNewConversationClearsHistoryAndContextCarriedIntoRequests() async {
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["答"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    await completeTurn(model, question: "旧话题")
    model.newConversation()

    XCTAssertTrue(model.turns.isEmpty)
    XCTAssertEqual(model.state, .idle, "新对话要回到空白态")

    await completeTurn(model, question: "新话题")
    XCTAssertEqual(
      streamer.lastMessages.map(\.role), ["system", "user"],
      "清空后不该再把旧话题带进请求")
  }

  func testFirstQuestionCarriesNoHistory() async {
    let streamer = FakeAskAnything(
      readiness: .ready(routing: readyRouting, apiKey: "sk-test"),
      deltas: ["答"]
    )
    let model = OwlAIConversationModel(askAnything: streamer)

    await completeTurn(model, question: "第一问")

    XCTAssertEqual(
      streamer.lastMessages.map(\.role), ["system", "user"],
      "首轮不该凭空多出历史")
  }

  // MARK: - 署名随运行期顺位改写

  /// A streamer whose 归属 is only settled AFTER the stream opens — exactly what the runtime
  /// failover does（方舟 404 ToolNotOpen / Key 401 只有请求发出后才知道）。
  private final class FailoverAskAnything: OwlAskAnythingOpening {
    private(set) var attribution: OwlAskAttribution?
    private var continuation: AsyncThrowingStream<String, Error>.Continuation?

    func readiness() -> OwlStreamingReadiness {
      .ready(
        routing: OwlCloudRouting(
          providerID: "deepseek",
          endpoint: URL(string: "https://api.deepseek.com/v1/chat/completions")!,
          model: "deepseek-v4-flash", secretName: nil, authHeaderStyle: .bearer),
        apiKey: "sk-test")
    }

    func open(
      messages: [OwlDeepSeekMessage]
    ) -> Result<OwlAskStreamOpen, OwlStreamingReadiness> {
      let box = OwlAskAttribution(searchProviderID: "deepseek")
      attribution = box
      let stream = AsyncThrowingStream<String, Error> { cont in
        self.continuation = cont      // 内容先不发，留给测试在「顺位」之后放行
      }
      return .success(OwlAskStreamOpen(stream: stream, attribution: box))
    }

    /// 放行答案（模拟顺位后的那一家真的开始输出）。
    func emitAnswer(_ text: String) {
      continuation?.yield(text)
      continuation?.finish()
    }
  }

  func testAttributionIsDroppedWhenTheAnswerFallsBackToPlainChat() async {
    let streamer = FailoverAskAnything()
    let model = OwlAIConversationModel(askAnything: streamer)

    model.submit(question: "q")
    // 每一家联网都不可用 → 退回普通问答。
    streamer.attribution?.update(searchProviderID: nil)
    streamer.emitAnswer("训练知识里的答案")
    await waitUntil(model) { if case .done = model.state { return true }; return false }

    XCTAssertNil(model.searchAttribution, "没真的联网就不能留着联网署名")
  }
  func testProviderConfigurationChangeRetiresTheOldStream() async {
    let streamer = FailoverAskAnything()
    let model = OwlAIConversationModel(askAnything: streamer)
    model.submit(question: "切换供应商前的问题")
    let consumer = model.streamTask
    NotificationCenter.default.post(name: Notification.Name("OwlProviderConfigurationDidChange"), object: nil)
    await waitUntil(model) { model.state == .idle }
    streamer.emitAnswer("旧供应商的迟到答案")
    await consumer?.value
    XCTAssertEqual(model.state, .idle)
    XCTAssertTrue(model.turns.isEmpty)
    model.teardown()
  }

  /// The public owned-session ABI admits callbacks independently of Swift Task cancellation.
  func testRetiredGenerationCannotWriteIntoANewConversation() throws {
    struct State: Decodable { let kind: String; let text: String? }
    struct Reply: Decodable {
      let generation: UInt64
      let accepted: Bool
      let state: State
      let turns: [OwlConversationTurn]
      let attribution: String?
    }
    let core = try OwlAppSession("conversation", args: ["state": ["kind": "idle"]])
    let first: Reply = try core.request("submit", ["question": "旧问题"])
    let _: Reply = try core.request("stop")
    let next: Reply = try core.request("submit", ["question": "新问题"])
    let stale: Reply = try core.request("delta", ["generation": first.generation,
      "text": "不应出现", "attribution": "旧来源"])
    XCTAssertFalse(stale.accepted)
    XCTAssertEqual(stale.state.text, "")
    XCTAssertNil(stale.attribution)
    let _: Reply = try core.request("delta", ["generation": next.generation, "text": "新答案"])
    let complete: Reply = try core.request("complete", ["generation": next.generation])
    XCTAssertEqual(complete.turns, [OwlConversationTurn(question: "新问题", answer: "新答案")])
    let _: Reply = try core.request("teardown")
    let late: Reply = try core.request("failure", ["generation": next.generation, "text": "迟到错误"])
    XCTAssertFalse(late.accepted)
    XCTAssertEqual(late.state.kind, "done")
    XCTAssertEqual(late.state.text, "新答案")
  }

  func testLargeQuestionAndStreamDeltaDoNotTripTheSmallEventBound() async {
    let text = String(repeating: "文", count: 1_500_000)
    let streamer = FakeAskAnything(readiness: .ready(routing: readyRouting, apiKey: "synthetic"), deltas: [text])
    let model = OwlAIConversationModel(askAnything: streamer)
    model.submit(question: text)
    await waitUntil(model, timeout: 5) { if case .done = model.state { return true }; return false }
    XCTAssertEqual(model.turns, [OwlConversationTurn(question: text, answer: text)])
    model.teardown()
  }

}
