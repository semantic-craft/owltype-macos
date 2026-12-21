import Foundation

enum OwlCloudPreferences {
  static let enabledKey = OwlAISettingsStore.cloudEnabledKey
  static let modelKey = OwlAISettingsStore.deepSeekModelKey
  static let endpointKey = OwlAISettingsStore.deepSeekEndpointKey
  static let defaultDeepSeekEndpoint = OwlAISettingsStore.defaultDeepSeekEndpoint
  static let defaultDeepSeekModel = OwlAISettingsStore.defaultDeepSeekModel

  static var isEnabled: Bool {
    get { OwlAISettingsStore.live.cloudEnabled }
    set { OwlAISettingsStore.live.cloudEnabled = newValue }
  }

  static var deepSeekModel: String {
    get { OwlAISettingsStore.live.deepSeekModel }
    set { OwlAISettingsStore.live.deepSeekModel = newValue }
  }

  static var deepSeekEndpoint: URL {
    get { OwlAISettingsStore.live.deepSeekEndpoint }
    set { OwlAISettingsStore.live.deepSeekEndpoint = newValue }
  }

  static func canonicalDeepSeekModel(_ raw: String?) -> String {
    OwlAISettingsStore.canonicalDeepSeekModel(raw)
  }

  static func message(for error: Error) -> String {
    let status: Int
    let detail: OwlServerErrorDetail?
    switch error {
    case let OwlCloudRequestError.badHTTPStatus(code, body), let OwlStreamingError.badHTTPStatus(code, body):
      (status, detail) = (code, body)
    default: (status, detail) = (0, nil)
    }
    return OwlProviderCore.call("errorMessage", ["status": status, "code": detail?.code ?? ""])
  }
}

struct OwlDeepSeekMessage: Codable, Equatable, Sendable {
  let role: String
  let content: String
}

struct OwlDeepSeekResponseFormat: Codable, Equatable, Sendable {
  let type: String
}

struct OwlDeepSeekThinking: Codable, Equatable, Sendable {
  let type: String
  static let disabled = OwlDeepSeekThinking(type: "disabled")
}

enum OwlThinkingControl {
  struct Fields: Codable {
    var thinking: OwlDeepSeekThinking?
    var enableThinking: Bool?
    var reasoningEffort: String?
    var reasoningSplit: Bool?
    enum CodingKeys: String, CodingKey {
      case thinking
      case enableThinking = "enable_thinking", reasoningEffort = "reasoning_effort", reasoningSplit = "reasoning_split"
    }
  }
  static func offFields(providerID: String, model: String) -> Fields {
    OwlProviderCore.call("thinking", ["providerID": providerID, "model": model])
  }
}

struct OwlDeepSeekChatRequest: Codable, Equatable, Sendable {
  let model: String
  let messages: [OwlDeepSeekMessage]
  let temperature: Double?
  let stream: Bool
  let responseFormat: OwlDeepSeekResponseFormat?
  let thinking: OwlDeepSeekThinking?
  let enableThinking: Bool?
  let reasoningEffort: String?
  let reasoningSplit: Bool?

  func encode(to encoder: Encoder) throws {
    let value: OwlJSONValue = OwlProviderCore.call("chatBody", [
      "model": model, "messages": OwlAppCore.payload(messages), "stream": stream,
      "temperature": temperature as Any? ?? NSNull(),
      "responseFormat": responseFormat.map(OwlAppCore.payload) ?? NSNull(),
      "thinking": thinking.map(OwlAppCore.payload) ?? NSNull(),
      "enableThinking": enableThinking as Any? ?? NSNull(),
      "reasoningEffort": reasoningEffort as Any? ?? NSNull(),
      "reasoningSplit": reasoningSplit as Any? ?? NSNull(),
    ])
    try value.encode(to: encoder)
  }

  enum CodingKeys: String, CodingKey {
    case model, messages, temperature, stream, thinking
    case responseFormat = "response_format"
    case enableThinking = "enable_thinking"
    case reasoningEffort = "reasoning_effort"
    case reasoningSplit = "reasoning_split"
  }
}

enum OwlCloudRequestError: Error, Equatable {
  case badHTTPStatus(Int, detail: OwlServerErrorDetail? = nil)
  case emptyResponse
}

struct OwlServerErrorDetail: Codable, Equatable, Sendable {
  let code: String?
  let message: String?

  static func parse(_ data: Data) -> OwlServerErrorDetail? {
    OwlProviderCore.call("errorDetail", ["bytes": Array(data)])
  }

  static func read(_ chunks: AsyncThrowingStream<Data, Error>, limit: Int = 16_384) async -> OwlServerErrorDetail? {
    var data = Data()
    do {
      for try await chunk in chunks {
        data.append(chunk.prefix(max(0, limit - data.count)))
        if data.count >= limit { break }
      }
    } catch {}
    return parse(data)
  }

  func sanitized(removing apiKey: String, maxLength: Int = 160) -> String {
    OwlProviderCore.call("sanitize", ["message": message ?? "", "key": apiKey, "limit": maxLength])
  }
}

enum OwlServerRefusal: String, Equatable {
  case invalidKey
  case modelUnavailable
  case insufficientBalance
  case quotaExhausted
  case rateLimited
  case contentBlocked

  init?(code: String?) {
    let raw: String? = OwlProviderCore.call("refusal", ["code": code ?? ""])
    guard let raw, let result = Self(rawValue: raw) else { return nil }
    self = result
  }
  var message: String { OwlProviderCore.call("refusalMessage", ["kind": rawValue]) }
}

struct OwlCloudRouting: Codable, Equatable, Sendable {
  let providerID: String
  let endpoint: URL
  let model: String
  let secretName: String?
  let authHeaderStyle: OwlProviderAuthHeaderStyle

  static func resolve(profile: OwlProviderProfile?) -> OwlCloudRouting {
    OwlProviderCore.call("routing", ["profile": profile.map(OwlAppCore.payload) ?? NSNull(),
      "legacyEndpoint": OwlCloudPreferences.deepSeekEndpoint.absoluteString,
      "legacyModel": OwlCloudPreferences.deepSeekModel])
  }
}

enum OwlNumberedRewriteParser {
  static func parse(_ content: String) -> [String] {
    OwlProviderCore.call("numberedRewrite", ["text": content])
  }
}

enum OwlCloudRetry {
  static var backoffNanoseconds: UInt64 { OwlProviderCore.call("retryDelay") }

  static func isRetryable(_ error: Error) -> Bool {
    var kind = "other"
    var status = 0
    switch error {
    case OwlCloudRequestError.emptyResponse: kind = "empty"
    case let OwlCloudRequestError.badHTTPStatus(value, _): kind = "http"; status = value
    case let value as URLError:
      switch value.code {
      case .timedOut: kind = "timeout"
      case .networkConnectionLost: kind = "connectionLost"
      default: break
      }
    default: break
    }
    return OwlProviderCore.call("retry", ["kind": kind, "status": status])
  }
}

/// What a provider profile's wire supports, resolved once from `(providerID, model, host)`.
/// Callers ask this value instead of re-deriving provider identity.
struct OwlProviderCapabilities {
  let dialect: OwlResponsesDialect?
  let searchChannel: OwlSearchControl.Channel
  let model: String

  init(providerID: String, model: String, endpoint: URL? = nil) {
    self.dialect = OwlResponsesWire.dialect(providerID: providerID, model: model, endpoint: endpoint)
    self.searchChannel = Self.searchChannel(providerID: providerID, host: endpoint?.host ?? "")
    self.model = model
  }

  init(routing: OwlCloudRouting) {
    self.init(providerID: routing.providerID, model: routing.model, endpoint: routing.endpoint)
  }

  var searchTransport: OwlSearchControl.Transport {
    switch searchChannel {
    case .deepSeek: return .deepSeekSearchAPI
    case .none: return .none
    }
  }

  var searchDisplayName: String? { Self.searchDisplayName(searchChannel) }

  static let askSearch = OwlProviderCapabilities(
    providerID: OwlSearchControl.searchProviderID, model: OwlSearchControl.searchModel)

  static func searchDisplayName(providerID: String) -> String? {
    searchDisplayName(searchChannel(providerID: providerID, host: ""))
  }

  static func searchChannel(providerID: String, host: String) -> OwlSearchControl.Channel {
    let raw: String = OwlProviderCore.call("searchChannel", ["providerID": providerID, "host": host])
    return raw == "deepSeek" ? .deepSeek : .none
  }

  private static func searchDisplayName(_ channel: OwlSearchControl.Channel) -> String? {
    switch channel {
    case .deepSeek: return "DeepSeek"
    case .none: return nil
    }
  }
}

enum OwlLLMCallPurpose: String {
  case interactiveRewrite
  case drafting
  case connectivityProbe

  var timeout: TimeInterval {
    struct Policy: Decodable { let timeout: Double }
    let policy: Policy = OwlProviderCore.call("purpose", ["purpose": rawValue])
    return policy.timeout
  }
}

typealias OwlStreamingReadiness = OwlProviderAuthOutcome

enum OwlStreamingError: Error, Equatable {
  case badHTTPStatus(Int, detail: OwlServerErrorDetail? = nil)
  case nonHTTPResponse
  case invalidEndpoint
  case emptyResponse
  case upstreamFailure(String)
}

struct OwlStreamingBytesSource {
  let response: HTTPURLResponse?
  let dataChunks: AsyncThrowingStream<Data, Error>
}

protocol OwlLLMTransport: Sendable {
  func send(_ request: URLRequest) async throws -> (Data, URLResponse)
  func openStream(_ request: URLRequest) async throws -> OwlStreamingBytesSource
}

extension OwlLLMTransport {
  func openStream(_ request: URLRequest) async throws -> OwlStreamingBytesSource {
    let (data, response) = try await send(request)
    let chunks = AsyncThrowingStream<Data, Error> { continuation in
      continuation.yield(data); continuation.finish()
    }
    return OwlStreamingBytesSource(response: response as? HTTPURLResponse, dataChunks: chunks)
  }
}

struct OwlURLSessionTransport: OwlLLMTransport {
  final class NoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(
      _ session: URLSession,
      task: URLSessionTask,
      willPerformHTTPRedirection response: HTTPURLResponse,
      newRequest request: URLRequest,
      completionHandler: @escaping (URLRequest?) -> Void
    ) {
      completionHandler(nil)
    }
  }

  static let noRedirectDelegate = NoRedirectDelegate()

  let session: URLSession

  init(session: URLSession = .shared) {
    self.session = session
  }

  func send(_ request: URLRequest) async throws -> (Data, URLResponse) {
    try await session.data(for: request, delegate: Self.noRedirectDelegate)
  }

  func openStream(_ request: URLRequest) async throws -> OwlStreamingBytesSource {
    let (bytes, response) = try await session.bytes(for: request, delegate: Self.noRedirectDelegate)
    let stream = AsyncThrowingStream<Data, Error> { continuation in
      let task = Task {
        do {
          var chunk = Data()
          for try await byte in bytes {
            try Task.checkCancellation()
            chunk.append(byte)
            if chunk.count >= 4096 || byte == 10 {
              continuation.yield(chunk)
              chunk.removeAll(keepingCapacity: true)
            }
          }
          if !chunk.isEmpty { continuation.yield(chunk) }
          continuation.finish()
        } catch { continuation.finish(throwing: error) }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
    return OwlStreamingBytesSource(response: response as? HTTPURLResponse, dataChunks: stream)
  }
}

struct OwlLLMGateway: Sendable {
  let transport: OwlLLMTransport

  init(transport: OwlLLMTransport = OwlURLSessionTransport()) {
    self.transport = transport
  }

  /// Resolve the active provider for plain generation. No search or failover.
  @MainActor
  func stream(
    messages: [OwlDeepSeekMessage], gate: OwlProviderAuthGate = .live
  ) -> Result<AsyncThrowingStream<String, Error>, OwlStreamingReadiness> {
    let authorization = gate.resolve()
    guard case let .ready(routing, apiKey) = authorization else { return .failure(authorization) }
    return .success(stream(messages: messages, routing: routing, apiKey: apiKey))
  }

  func stream(
    messages: [OwlDeepSeekMessage],
    routing: OwlCloudRouting,
    apiKey: String
  ) -> AsyncThrowingStream<String, Error> {
    let dialect = OwlProviderCapabilities(routing: routing).dialect
    return stream(responses: dialect != nil) {
      guard let dialect else {
        return try chatStreamRequest(messages: messages, routing: routing, apiKey: apiKey)
      }
      return try OwlResponsesWire.request(
        endpoint: routing.endpoint, model: routing.model, messages: messages, apiKey: apiKey,
        authHeaderStyle: routing.authHeaderStyle, dialect: dialect, stream: true,
        temperature: 0.2, timeout: 90)
    }
  }

  func stream(
    responses: Bool, request: @escaping @Sendable () throws -> URLRequest
  ) -> AsyncThrowingStream<String, Error> {
    AsyncThrowingStream { continuation in
      let task = Task {
        do {
          try Task.checkCancellation()
          let source = try await transport.openStream(request())
          if let http = source.response, !OwlProviderCore.httpAccepted(http.statusCode) {
            let detail = await OwlServerErrorDetail.read(source.dataChunks)
            throw OwlStreamingError.badHTTPStatus(http.statusCode, detail: detail)
          }
          let parser = OwlProviderStream(responses: responses)
          defer { parser.cancel() }
          for try await chunk in source.dataChunks {
            try Task.checkCancellation()
            for delta in parser.consume(chunk) { continuation.yield(delta) }
            if parser.isFinished { break }
          }
          try Task.checkCancellation()
          if !parser.isFinished {
            for delta in parser.finish() { continuation.yield(delta) }
          }
          if let failure = parser.failure { throw OwlStreamingError.upstreamFailure(failure) }
          continuation.finish()
        } catch {
          continuation.finish(throwing: error)
        }
      }
      continuation.onTermination = { _ in task.cancel() }
    }
  }

  private func chatStreamRequest(
    messages: [OwlDeepSeekMessage],
    routing: OwlCloudRouting,
    apiKey: String
  ) throws -> URLRequest {
    var request = URLRequest(url: routing.endpoint)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
    routing.authHeaderStyle.apply(to: &request, apiKey: apiKey)
    request.timeoutInterval = 30
    struct BodyPlan: Decodable { let body: OwlJSONValue; let foundationEncoding: Bool }
    let plan: BodyPlan = OwlProviderCore.call("chatStreamPlan", ["providerID": routing.providerID,
      "model": routing.model, "messages": OwlAppCore.payload(messages)])
    let encoded = try JSONEncoder().encode(plan.body)
    request.httpBody = plan.foundationEncoding
      ? try JSONSerialization.data(withJSONObject: JSONSerialization.jsonObject(with: encoded))
      : encoded
    return request
  }

  /// Plain-text, non-streaming completions for writing cards and candidate lanes.
  func completeInteractive(
    systemPrompt: String, userPrompt: String, temperature: Double, routing: OwlCloudRouting, apiKey: String
  ) async throws -> String {
    let thinkingFields = OwlThinkingControl.offFields(providerID: routing.providerID, model: routing.model)
    let payload = OwlDeepSeekChatRequest(
      model: routing.model,
      messages: [
        OwlDeepSeekMessage(role: "system", content: systemPrompt),
        OwlDeepSeekMessage(role: "user", content: userPrompt)
      ],
      temperature: temperature,
      stream: false,
      responseFormat: nil,
      thinking: thinkingFields.thinking,
      enableThinking: thinkingFields.enableThinking,
      reasoningEffort: thinkingFields.reasoningEffort,
      reasoningSplit: thinkingFields.reasoningSplit
    )

    return try await complete(payload, routing: routing, apiKey: apiKey, purpose: .interactiveRewrite)
  }

  func complete(
    _ payload: OwlDeepSeekChatRequest,
    routing: OwlCloudRouting,
    apiKey: String,
    purpose: OwlLLMCallPurpose
  ) async throws -> String {
    let call = try OwlAppSession("providerCall", args: ["purpose": purpose.rawValue])
    defer { let _: Bool = call.call("cancel") }
    var allowed: Bool = call.call("next")
    while allowed {
      try Task.checkCancellation()
      do {
        return try await completeOnce(payload, routing: routing, apiKey: apiKey, purpose: purpose)
      } catch {
        try Task.checkCancellation()
        allowed = call.call("retry", ["retryable": OwlCloudRetry.isRetryable(error)])
        guard allowed else { throw error }
        try await Task.sleep(nanoseconds: OwlCloudRetry.backoffNanoseconds)
      }
    }
    throw OwlCloudRequestError.emptyResponse
  }

  private func completeOnce(
    _ payload: OwlDeepSeekChatRequest,
    routing: OwlCloudRouting,
    apiKey: String,
    purpose: OwlLLMCallPurpose
  ) async throws -> String {
    let dialect = OwlProviderCapabilities(routing: routing).dialect
    let request: URLRequest
    if let dialect {
      request = try OwlResponsesWire.request(
        endpoint: routing.endpoint,
        model: routing.model,
        messages: payload.messages,
        apiKey: apiKey,
        authHeaderStyle: routing.authHeaderStyle,
        dialect: dialect,
        stream: false,
        jsonObject: payload.responseFormat?.type == "json_object",
        temperature: payload.temperature,
        timeout: purpose.timeout)
    } else {
      var chatRequest = URLRequest(url: routing.endpoint)
      chatRequest.httpMethod = "POST"
      chatRequest.setValue("application/json", forHTTPHeaderField: "Content-Type")
      routing.authHeaderStyle.apply(to: &chatRequest, apiKey: apiKey)
      chatRequest.timeoutInterval = purpose.timeout
      chatRequest.httpBody = try JSONEncoder().encode(payload)
      request = chatRequest
    }

    let (data, response) = try await transport.send(request)
    try Task.checkCancellation()
    struct Parsed: Decodable {
      let text: String?
      let error: String?
      let detail: OwlServerErrorDetail?
    }
    let status = (response as? HTTPURLResponse)?.statusCode
    let parsed: Parsed = OwlProviderCore.call("completionParse", ["bytes": Array(data),
      "responses": dialect != nil, "status": status as Any? ?? NSNull(), "model": routing.model])
    switch parsed.error {
    case "http": throw OwlCloudRequestError.badHTTPStatus(status!, detail: parsed.detail)
    case "empty": throw OwlCloudRequestError.emptyResponse
    case "malformed": throw OwlResponsesWireError.malformedResponse
    default: return parsed.text ?? ""
    }
  }
}

enum OwlProviderCore {
  static func httpAccepted(_ status: Int) -> Bool { call("httpAccepted", ["status": status]) }
  static func call<T: Decodable>(_ rule: String, _ args: [String: Any] = [:]) -> T {
    OwlAppCore.required(["operation": "provider_rule", "rule": rule, "args": args])
  }
  static func object(_ rule: String, _ args: [String: Any] = [:]) -> [String: Any] {
    let value: OwlJSONValue = call(rule, args)
    return (try? JSONSerialization.jsonObject(with: JSONEncoder().encode(value))) as? [String: Any] ?? [:]
  }
}

final class OwlProviderStream {
  private let session: OwlAppSession
  private struct Reply: Decodable { let deltas: [String]; let isFinished: Bool; let failure: String? }
  private var projection = Reply(deltas: [], isFinished: false, failure: nil)
  init(responses: Bool) { session = try! OwlAppSession("providerStream", args: ["responses": responses]) }
  var isFinished: Bool { projection.isFinished }
  var failure: String? { projection.failure }
  func consume(_ data: Data) -> [String] {
    var deltas: [String] = []
    var offset = data.startIndex
    while offset < data.endIndex {
      let end = data.index(offset, offsetBy: min(65_536, data.distance(from: offset, to: data.endIndex)))
      deltas += update("consume", ["bytes": Array(data[offset..<end])])
      offset = end
    }
    return deltas
  }
  func finish() -> [String] { update("finish") }
  func cancel() { _ = update("cancel") }
  private func update(_ event: String, _ args: [String: Any] = [:]) -> [String] {
    do { projection = try session.request(event, args) }
    catch { projection = Reply(deltas: [], isFinished: true, failure: "invalid stream payload") }
    return projection.deltas
  }
}
