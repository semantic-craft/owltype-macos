import Foundation

// MARK: - Verification anchors

/// 待核锚点的坐标类型（#134 的抽取器产出同一枚举；此处先定义供路由默认源使用）。
enum OwlVerificationKind: String, Codable, Sendable, CaseIterable {
  case law
  case caseLaw
  case administrativeRule
  case standard
  case scholarlyArticle
  case date
  case money
  case officialDocument
  case other
}

extension OwlVerificationKind {
  /// 锚点行的 kind 徽标文案（对齐 Responsay 待核清单）。
  var badgeLabel: String {
    switch self {
    case .law: return "法条"
    case .caseLaw: return "案例"
    case .administrativeRule: return "法规"
    case .standard: return "标准"
    case .scholarlyArticle: return "文献"
    case .officialDocument: return "文件"
    case .date: return "日期"
    case .money: return "金额"
    case .other: return "其他"
    }
  }
}

/// 已确认来源，仅在状态离开 `.pending` 后出现。
struct OwlVerifiedAnchorSource: Codable, Sendable, Equatable {
  let url: String
  let provider: String
  let snippet: String?
}

struct OwlVerificationAnchor: Codable, Sendable, Identifiable, Equatable {
  let id: String
  let label: String          // 如 "《民法典》第五百七十七条" / "GB/T 39335"
  let kind: OwlVerificationKind
  let query: String
}

// MARK: - Source routes and menu

/// 跳库来源。rawValue 与 Responsay `VerificationSourcePreference` 一致，便于两边文档互查。
enum OwlVerificationSource: String, Codable, Sendable, CaseIterable {
  case govLaw          // 国家法规库 flk.npc.gov.cn
  case pkulaw          // 北大法宝（付费 → Bing site:）
  case cnki            // 知网
  case vip             // 维普
  case wanfang         // 万方
  case baiduScholar    // 百度学术
  case itslaw          // 无讼
  case wenshu          // 裁判文书网（验证码 → Bing site:）
  case rmfyalk         // 人民法院案例库（JS 前端 → Bing site:）
  case bing            // 必应（直达 + site: 兜底承载引擎）
  case webSearch       // 百度网页兜底
  case qwenSearch      // 模型内置联网搜索（不走 URL）
  case manual          // 复制检索词
}

enum OwlVerificationRouteKind: String, Codable, Sendable, Equatable {
  case deepLink      // 打开检索结果页（该站自己的，或必应 site:）
  case modelSearch   // 模型内置搜索 — 只带 query 不带 URL
  case copyOnly      // 手动 — 复制检索词，用户自己搜
}

struct OwlVerificationRoute: Codable, Sendable, Equatable {
  let kind: OwlVerificationRouteKind
  let source: OwlVerificationSource
  let query: String
  let url: URL?      // 仅 `.deepLink` 存在
}

/// 检索词 → 跳库 URL 的路由器。纯值逻辑，无网络、无副作用。
enum OwlVerificationQueryRouter {

  /// 整段选区 → 兜底检索词：合并空白后截断到上限。
  static func normalizeSelection(_ text: String) -> String {
    OwlAIBusinessCore.call("normalizeQuery", ["text": text])
  }

  /// kind 的默认跳库来源（未显式选源时）。
  static func defaultSource(for kind: OwlVerificationKind) -> OwlVerificationSource {
    OwlAIBusinessCore.call("defaultSource", ["kind": kind.rawValue])
  }

  /// 把检索词路由到指定来源。
  static func route(query: String, source: OwlVerificationSource) -> OwlVerificationRoute {
    OwlAIBusinessCore.call("route", ["query": query, "source": source.rawValue])
  }
}

/// 剪贴板纪律：只有当打开的深链 URL 不带 query 参数（无参检索页，用户必须手动粘贴，
/// 如知网专业检索 AdvSearch）时才返回待粘贴的检索词；每个已开 URL 都自带词时返回 nil，
/// **不动用户剪贴板**。先 open 后复制的时序由调用方保证。
enum OwlSelectionVerifyClipboard {
  static func pasteQuery(openedRoutes: [OwlVerificationRoute]) -> String? {
    struct Reply: Decodable { let query: String? }
    let reply: Reply = OwlAIBusinessCore.call("pasteQuery", ["routes": OwlAIBusinessCore.json(openedRoutes)])
    return reply.query
  }
}

/// 链接安全闸：LLM 联网核验返回的 URL 字符串可被注入内容影响（`javascript:`、`file:`、
/// `data:`、自定义 scheme、`https://trusted@evil.com`），只有普通 http/https + 非空 host
/// + 无 userinfo 才允许成为可点链接；否则渲染为不可点纯文本。
enum OwlExternalLinkPolicy {
  static func safeWebURL(_ raw: String) -> URL? {
    struct Reply: Decodable { let url: String? }
    let reply: Reply = OwlAIBusinessCore.call("safeURL", ["text": raw])
    return reply.url.flatMap(URL.init(string:))
  }
}

struct OwlVerifyMenuItem: Codable, Sendable, Equatable {
  let title: String                    // 显示名（北大法宝 / 知网·关键词 / 必应 …）
  let route: OwlVerificationRoute     // 已备好的可打开 route
}

struct OwlVerifyMenuGroup: Codable, Sendable, Equatable {
  let title: String                    // 法规 / 案例 / 文献 / 兜底
  let items: [OwlVerifyMenuItem]
}

enum OwlSelectionVerifyMenu {
  static func build(selectedText: String, anchors: [OwlVerificationAnchor] = []) -> [OwlVerifyMenuGroup] {
    OwlAIBusinessCore.call("verifyMenu", ["text": selectedText, "anchors": OwlAIBusinessCore.json(anchors)])
  }
}

// MARK: - Selection skill: source verification

enum OwlSourceVerificationError: Error, Equatable {
  case disabled
  case emptySelection
  /// 来源核验靠联网搜索取来源；豆包搜索 Key 与能联网的 DeepSeek 档案都没配，就无从核验。
  case missingSearchKey
  case search(OwlDoubaoSearchError)
  case badHTTPStatus(Int)
  case emptyResponse
}

struct OwlVerifiedSource: Codable, Equatable, Sendable {
  let title: String
  let url: String
}

/// 结构化核验结果：判断正文 + 来源列表。回执卡（#135）按锚点渲染进绿/橙卡。
struct OwlSourceVerificationOutcome: Equatable, Sendable {
  let content: String
  let sources: [OwlVerifiedSource]
}

/// 来源核验：豆包搜索与 DeepSeek 搜索，配了哪个用哪个，都配了就并行一起搜。
///
///   - 检索：豆包搜索（单独的 Key）与 DeepSeek Search 接口（DeepSeek 档案的 Key，与任意提问联网
///     同一套解析）各取一份，按网址去重合并、统一编号。
///   - 判断：有 DeepSeek 档案时由 `deepseek-flash` 对照编号结果判断；它被拒（Key 失效 / 欠费）或
///     没有 DeepSeek 档案时交给默认供应商；都没有时只回来源列表，由用户复核。
///
/// 来源只来自搜索结果本身（标题 + URL），不让模型凭空补来源。
@MainActor
final class OwlSourceVerificationService {
  static let shared = OwlSourceVerificationService()

  /// 每一路检索取回的网页数。两路合并去重后最多 `2 × resultCount` 条。
  static let resultCount: Int = OwlAIBusinessCore.call("limit", ["id": "verificationResults"])

  private let searchClient: OwlDoubaoSearching
  private let searchKeyProvider: () -> String?
  private let deepSeekSearchClient: OwlDeepSeekSearching
  private let deepSeekRoutesProvider: @MainActor () -> [OwlAskSearchRoute]
  private let gate: OwlProviderAuthGate
  private let gateway: OwlLLMGateway

  /// 能用 DeepSeek 搜索核验的档案，顺序同任意提问联网。不看任意提问的联网开关：
  /// 来源核验本身就是「要联网」的动作。
  static func deepSeekSearchRoutes() -> [OwlAskSearchRoute] {
    OwlAskSearchResolver(isEnabled: { true }).resolveAll()
  }

  /// 卡片据此决定要不要给「联网核验」按钮。
  static func isOnlineVerifyAvailable() -> Bool {
    OwlCloudPreferences.isEnabled
      && (OwlDoubaoSearchKeyStore.isConfigured() || !deepSeekSearchRoutes().isEmpty)
  }

  init(
    searchClient: OwlDoubaoSearching? = nil,
    searchKeyProvider: @escaping () -> String? = { OwlDoubaoSearchKeyStore.apiKey() },
    deepSeekSearchClient: OwlDeepSeekSearching? = nil,
    deepSeekRoutesProvider: @escaping @MainActor () -> [OwlAskSearchRoute] = {
      @MainActor in OwlSourceVerificationService.deepSeekSearchRoutes()
    },
    profileProvider: @escaping () -> OwlProviderProfile? = { OwlProviderProfileStore.shared.defaultProfile },
    profileSecretProvider: @escaping (String) throws -> String? = { try OwlProviderKeychain().secret(named: $0) },
    legacyKeyProvider: @escaping () throws -> String? = { nil },
    gateway: OwlLLMGateway = OwlLLMGateway()
  ) {
    let search = OwlWebSearch(transport: gateway.transport)
    self.searchClient = searchClient ?? search
    self.searchKeyProvider = searchKeyProvider
    self.deepSeekSearchClient = deepSeekSearchClient ?? search
    self.deepSeekRoutesProvider = deepSeekRoutesProvider
    self.gate = OwlProviderAuthGate(
      profileProvider: profileProvider,
      profileSecretProvider: profileSecretProvider,
      legacyKeyProvider: legacyKeyProvider
    )
    self.gateway = gateway
  }

  func verifyStructured(_ selectedText: String) async throws -> OwlSourceVerificationOutcome {
    struct Step: Decodable {
      let action: String
      let error: String
      let messages: [OwlDeepSeekMessage]
      let content: String
      let sources: [OwlVerifiedSource]
    }
    let core = try! OwlAITextSession("verification", args: ["text": selectedText, "enabled": OwlCloudPreferences.isEnabled])
    var step: Step = core.call("next")
    var searchKey: String?
    var routes: [OwlAskSearchRoute] = []
    var doubaoOutcome = DoubaoOutcome()
    var deepSeekOutcome = DeepSeekOutcome()
    var authorization: OwlProviderAuthOutcome = .unconfigured
    var judgeError: Error = OwlSourceVerificationError.emptyResponse
    while true {
      try Task.checkCancellation()
      switch step.action {
      case "configuration":
        searchKey = searchKeyProvider()
        routes = deepSeekRoutesProvider()
        step = core.call("configuration", ["hasKey": searchKey != nil, "routeCount": routes.count])
      case "search":
        let key = searchKey
        let candidates = routes
        async let doubao = Self.doubaoSearch(selectedText, apiKey: key, client: searchClient)
        async let deepSeek = Self.deepSeekSearch(selectedText, routes: candidates, client: deepSeekSearchClient)
        (doubaoOutcome, deepSeekOutcome) = await (doubao, deepSeek)
        step = core.call("searched", ["deepResults": OwlAIBusinessCore.json(deepSeekOutcome.results),
          "doubaoResults": OwlAIBusinessCore.json(doubaoOutcome.results), "routeCount": routes.count,
          "doubaoFailed": doubaoOutcome.error != nil, "failedStatus": deepSeekOutcome.failedStatus as Any? ?? NSNull(),
          "hasRoute": deepSeekOutcome.route != nil])
      case "authorize":
        authorization = gate.resolve()
        if case .ready = authorization {
          step = core.call("authorized", ["ready": true])
        } else {
          step = core.call("authorized", ["ready": false])
        }
      case "judgeSearch", "judgeDefault":
        let routing: OwlCloudRouting
        let key: String
        if step.action == "judgeSearch", let route = deepSeekOutcome.route {
          routing = route.routing
          key = route.apiKey
        } else if case let .ready(value, secret) = authorization {
          routing = value
          key = secret
        } else {
          preconditionFailure("Rust requested an unauthorized judgment")
        }
        do {
          let content = try await judge(step.messages, routing: routing, apiKey: key)
          step = core.call("judged", ["content": content])
        } catch {
          judgeError = error
          var status: Int?
          if case OwlSourceVerificationError.badHTTPStatus(let value) = error { status = value }
          step = core.call("judgeFailed", ["status": status as Any? ?? NSNull()])
        }
      case "done": return OwlSourceVerificationOutcome(content: step.content, sources: step.sources)
      default:
        switch step.error {
        case "disabled": throw OwlSourceVerificationError.disabled
        case "emptySelection": throw OwlSourceVerificationError.emptySelection
        case "missingSearchKey": throw OwlSourceVerificationError.missingSearchKey
        case "doubao": throw OwlSourceVerificationError.search(doubaoOutcome.error!)
        case "http": throw OwlSourceVerificationError.badHTTPStatus(deepSeekOutcome.failedStatus!)
        case "judge": throw judgeError
        default: throw OwlSourceVerificationError.emptyResponse
        }
      }
    }
  }

  private func judge(_ messages: [OwlDeepSeekMessage], routing: OwlCloudRouting, apiKey: String) async throws -> String {
    var content = ""
    do {
      for try await delta in gateway.stream(messages: messages, routing: routing, apiKey: apiKey) {
        try Task.checkCancellation()
        content += delta
      }
    } catch let OwlStreamingError.badHTTPStatus(status, _) {
      throw OwlSourceVerificationError.badHTTPStatus(status)
    }
    return content
  }

  private struct DoubaoOutcome {
    var results: [OwlWebSearchResult] = []
    var error: OwlDoubaoSearchError?
  }

  nonisolated private static func doubaoSearch(
    _ text: String, apiKey: String?, client: OwlDoubaoSearching
  ) async -> DoubaoOutcome {
    guard let apiKey else { return DoubaoOutcome() }
    do {
      return DoubaoOutcome(results: try await client.search(
        query: text, apiKey: apiKey, limit: resultCount))
    } catch let error as OwlDoubaoSearchError {
      return DoubaoOutcome(error: error)
    } catch {
      return DoubaoOutcome(error: .malformedResponse)
    }
  }

  private struct DeepSeekOutcome {
    var results: [OwlWebSearchResult] = []
    /// 搜索请求成功的档案：它的 Key 已被 DeepSeek 认过，判断也交给它。
    var route: OwlAskSearchRoute?
    var failedStatus: Int?
  }

  /// 档案逐个试，只在配置拒绝（401/402/403/404）时换下一个——与任意提问联网同一判据。
  nonisolated private static func deepSeekSearch(
    _ text: String, routes: [OwlAskSearchRoute], client: OwlDeepSeekSearching
  ) async -> DeepSeekOutcome {
    struct Step: Decodable { let action: String; let index: Int }
    let core = try! OwlAppSession("askAttempts", args: ["providers": routes.map(\.providerID)])
    var step: Step = core.call("next")
    var outcome = DeepSeekOutcome()
    while step.action == "attempt" {
      if Task.isCancelled { let _: Step = core.call("cancel"); return outcome }
      let route = routes[step.index]
      guard let endpoint = OwlDeepSeekSearchWire.endpoint(for: route.routing.endpoint) else {
        step = core.call("failure", ["invalidEndpoint": true]); continue
      }
      do {
        outcome.results = try await client.search(query: text, endpoint: endpoint, apiKey: route.apiKey, limit: resultCount)
        outcome.route = route
        outcome.failedStatus = nil
        let _: Step = core.call("succeeded")
        return outcome
      } catch OwlDeepSeekSearchError.badHTTPStatus(let status) {
        outcome.failedStatus = status
        step = core.call("failure", ["status": status])
      } catch { step = core.call("failure") }
    }
    return outcome
  }

  nonisolated static func message(for error: Error) -> String {
    guard let error = error as? OwlSourceVerificationError else {
      return "来源核验失败"
    }
    switch error {
    case .disabled:
      return "云端 AI 未启用"
    case .emptySelection:
      return "未选中文本或选中文本过长"
    case .missingSearchKey, .search(.missingAPIKey):
      return OwlAIBusinessCore.call("prompt", ["id": "missingSourceSearchKeyMessage"])
    case let .search(.badHTTPStatus(status)):
      return "豆包搜索请求失败（\(status)）"
    case let .search(.serviceError(code, _)) where code == "700901" || code == "10409":
      return "豆包搜索 Key 无效：需在火山引擎联网搜索控制台创建「按量后付费」Key（\(code)）"
    case let .search(.serviceError(code, _)):
      return "豆包搜索返回错误（\(code)）"
    case .search(.malformedResponse):
      return "豆包搜索返回了无法解析的结果"
    case .badHTTPStatus(let status):
      return "来源核验请求失败（\(status)）"
    case .emptyResponse:
      return "未找到可核来源。注意：这不等于事实不存在。"
    }
  }
}
