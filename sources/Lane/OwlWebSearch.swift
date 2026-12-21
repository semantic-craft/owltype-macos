import Foundation

/// 一条搜索结果（豆包与 DeepSeek 搜索共用）。`publishedAt` / `hostname` 可能为空——只用于标注来源，缺了不影响核验。
struct OwlWebSearchResult: Codable, Equatable, Sendable {
  let title: String
  let url: String
  let snippet: String
  let publishedAt: String?
  let hostname: String?
}

enum OwlDoubaoSearchError: Error, Equatable {
  case missingAPIKey
  case badHTTPStatus(Int)
  /// 豆包在 HTTP 200 里回的业务错误，`code` 是它的错误码。
  case serviceError(code: String, message: String)
  case malformedResponse
}

protocol OwlDoubaoSearching: Sendable {
  func search(query: String, apiKey: String, limit: Int) async throws -> [OwlWebSearchResult]
}

enum OwlDeepSeekSearchError: Error, Equatable {
  case badHTTPStatus(Int)
  case malformedResponse
}

protocol OwlDeepSeekSearching: Sendable {
  func search(
    query: String, endpoint: URL, apiKey: String, limit: Int
  ) async throws -> [OwlWebSearchResult]
}

/// Both search APIs send bearer keys. Use the gateway transport for its redirect policy.
struct OwlWebSearch: OwlDoubaoSearching, OwlDeepSeekSearching {
  let transport: OwlLLMTransport

  func search(query: String, apiKey: String, limit: Int) async throws -> [OwlWebSearchResult] {
    let request = try OwlDoubaoSearchWire.request(query: query, apiKey: apiKey, limit: limit)
    let data = try await send(request, statusError: OwlDoubaoSearchError.badHTTPStatus)
    return try OwlDoubaoSearchWire.parse(data)
  }

  func search(query: String, endpoint: URL, apiKey: String, limit: Int) async throws -> [OwlWebSearchResult] {
    let request = try OwlDeepSeekSearchWire.request(query: query, endpoint: endpoint, apiKey: apiKey, limit: limit)
    let data = try await send(request, statusError: OwlDeepSeekSearchError.badHTTPStatus)
    return try OwlDeepSeekSearchWire.parse(data)
  }

  private func send(_ request: URLRequest, statusError: (Int) -> Error) async throws -> Data {
    let (data, response) = try await transport.send(request)
    try Task.checkCancellation()
    if let http = response as? HTTPURLResponse, !OwlAppCore.httpAccepted(http.statusCode) {
      throw statusError(http.statusCode)
    }
    return data
  }

  fileprivate static func request(endpoint: URL, apiKey: String, body: [String: Any]) throws -> URLRequest {
    var request = URLRequest(url: endpoint, timeoutInterval: 10)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    OwlProviderAuthHeaderStyle.bearer.apply(to: &request, apiKey: apiKey)
    request.httpBody = try JSONSerialization.data(withJSONObject: body)
    return request
  }
}

// MARK: - DeepSeek

enum OwlDeepSeekSearchWire {
  static let path: String = OwlAppCore.required(.provider, "searchPath")

  /// 搜索接口挂在作答端点的同一主机下：`https://api.deepseek.com/chat/completions` →
  /// `https://api.deepseek.com/v1/tools/search`。代理没有这个接口时会回 404，交给顺位规则换下一家。
  static func endpoint(for chatEndpoint: URL) -> URL? {
    guard var components = URLComponents(url: chatEndpoint, resolvingAgainstBaseURL: false),
          components.host != nil else { return nil }
    components.path = path
    components.query = nil
    components.fragment = nil
    return components.url
  }

  static func body(query: String, limit: Int) -> [String: Any] {
    OwlAppCore.providerObject("searchBody", ["query": query, "limit": limit, "doubao": false])
  }

  static func request(query: String, endpoint: URL, apiKey: String, limit: Int) throws -> URLRequest {
    try OwlWebSearch.request(endpoint: endpoint, apiKey: apiKey, body: body(query: query, limit: limit))
  }

  /// `summary`（600~800 字的长摘要，文档说「适用于给模型阅读」）优先，缺了用 `snippet`。
  /// 网址去掉片段：接口会在网址后挂 `#1` 之类的序号，留着会让同一网页与豆包结果去不了重。
  static func parse(_ data: Data) throws -> [OwlWebSearchResult] {
    let reply: OwlSearchWireReply = OwlAppCore.required(.provider, "searchParse", ["bytes": Array(data), "doubao": false])
    guard let values = reply.values else { throw OwlDeepSeekSearchError.malformedResponse }
    return values.map { value in
      OwlWebSearchResult(title: value.title, url: value.url, snippet: value.snippet,
        publishedAt: value.publishedAt, hostname: value.hostname ?? URL(string: value.url)?.host)
    }
  }
}

// MARK: - Doubao

/// 「豆包搜索 Global 版」的请求/响应 wire format。
///
/// 文档：docs.volcengine.com/docs/87772/2548026。三件与直觉相反的事：
///   1. 端点不在方舟域名下，是 `open.feedcoopapi.com`；
///   2. **Key 不是方舟模型 Key**——要在「联网搜索控制台 → API Key 管理 → 按量后付费」单独建一把。
///      拿方舟 Key 打过去会得到 `700901 invalid_api_key`；订阅套餐的 Key 会得到 `10409`；
///   3. **出错时 HTTP 仍是 200**，错误藏在 `ResponseMetadata.Error` 或 `Result.ErrorCode` 里。
enum OwlDoubaoSearchWire {
  static let endpoint = URL(string: "https://open.feedcoopapi.com/search_api/global_search")!

  static func body(query: String, limit: Int) -> [String: Any] {
    OwlAppCore.providerObject("searchBody", ["query": query, "limit": limit, "doubao": true])
  }

  static func request(query: String, apiKey: String, limit: Int) throws -> URLRequest {
    guard !apiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw OwlDoubaoSearchError.missingAPIKey
    }
    return try OwlWebSearch.request(endpoint: endpoint, apiKey: apiKey, body: body(query: query, limit: limit))
  }

  /// 业务错误一律 throw，绝不静默变成空列表——「搜到 0 条」和「Key 无效」对用户是两件事。
  static func parse(_ data: Data) throws -> [OwlWebSearchResult] {
    let reply: OwlSearchWireReply = OwlAppCore.required(.provider, "searchParse", ["bytes": Array(data), "doubao": true])
    if reply.error == "service" { throw OwlDoubaoSearchError.serviceError(code: reply.code ?? "unknown", message: reply.message ?? "") }
    guard let values = reply.values else { throw OwlDoubaoSearchError.malformedResponse }
    return values
  }
}

// MARK: - Key

/// 豆包搜索 Key 的钥匙串位置。复用 `OwlProviderKeychain` 的 service，只换一个固定 account；
/// account 沿用旧版独立搜索层的名字，之前存过豆包搜索 Key 的用户不用重填。
enum OwlDoubaoSearchKeyStore {
  static let secretName = "owltype.websearch.doubao.apiKey"

  static func apiKey(secrets: OwlSecretStoring = OwlProviderKeychain()) -> String? {
    guard let key = try? secrets.secret(named: secretName) else { return nil }
    let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  static func isConfigured(secrets: OwlSecretStoring = OwlProviderKeychain()) -> Bool {
    apiKey(secrets: secrets) != nil
  }
}

private struct OwlSearchWireReply: Decodable {
  let values: [OwlWebSearchResult]?
  let error: String?
  let code: String?
  let message: String?
}

// MARK: - Grounding

/// 把检索结果交给作答模型的共用写法：编号正文、任意提问的提示词、来源脚注。来源核验与任意提问
/// 用同一套编号，`[序号]` 在两边都指向同一份结果。
enum OwlWebSearchGrounding {
  /// 任意提问每次取回的网页数。
  static let askResultCount = 8

  static func askSystemPrompt(_ results: [OwlWebSearchResult], today: Date = Date()) -> String {
    OwlAppCore.required(.provider, "groundingPrompt", ["results": results,
      "day": today.formatted(.iso8601.year().month().day())])
  }

  /// 检索结果放在最前面的 system 消息里，会话原样跟在后面。
  static func askMessages(
    _ messages: [OwlDeepSeekMessage], results: [OwlWebSearchResult], today: Date = Date()
  ) -> [OwlDeepSeekMessage] {
    [OwlDeepSeekMessage(role: "system", content: askSystemPrompt(results, today: today))] + messages
  }

  /// 答案末尾的来源列表，由检索结果生成，不让模型自己写网址。保留原编号，与正文 `[n]` 对得上；
  /// 一条都没引用时列出前三条检索结果。
  static func sourcesFooter(_ results: [OwlWebSearchResult], answer: String) -> String {
    OwlAppCore.required(.provider, "footer", ["results": results, "answer": answer])
  }
}
