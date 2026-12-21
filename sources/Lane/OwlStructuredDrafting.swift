import Foundation

/// A structured-drafting result: either a non-empty final document or questions for the user.
enum OwlDraftingOutcome: Equatable {
  case ready(String)
  case needsClarification([String])
}

/// One clarification answer carried into a later structured-drafting request.
struct OwlPromptClarification: Codable, Equatable, Sendable {
  let question: String
  let answer: String
}

enum OwlDraftingMode: String, CaseIterable {
  case promptOptimize = "optimizer"
  case goalBrief

  var systemPrompt: String { OwlAIBusinessCore.call("prompt", ["id": rawValue]) }
  var temperature: Double { 0.2 }
  var traceName: String { self == .goalBrief ? "goal-brief" : "prompt-optimize" }
}

enum OwlDraftingError: Error, Equatable {
  case disabled(OwlDraftingMode)
  case emptyDraft(OwlDraftingMode)
  case draftTooLong(OwlDraftingMode, Int)
  case missingAPIKey

  var userMessage: String {
    switch self {
    case .disabled(.goalBrief): return "云端 AI 已关闭，无法整理任务书。"
    case .disabled(.promptOptimize): return "云端 AI 已关闭，无法优化提示词。"
    case .emptyDraft(.goalBrief): return "请先选中要整理的需求描述。"
    case .emptyDraft(.promptOptimize): return "请先选中要优化的提示词草稿。"
    case let .draftTooLong(mode, count):
      let subject = mode == .goalBrief ? "选中内容" : "草稿"
      return "\(subject)过长（\(count) 字），请选中不超过 \(OwlSelectionPolish.maxSelectionLength) 字的内容。"
    case .missingAPIKey: return "尚未配置可用 AI 供应商或 API Key。"
    }
  }
}

@MainActor
struct OwlStructuredDrafting {
  private let mode: OwlDraftingMode
  private let gateway: OwlLLMGateway
  private let cloudEnabled: () -> Bool
  private let authorization: @MainActor () -> OwlProviderAuthOutcome

  init(
    mode: OwlDraftingMode,
    gateway: OwlLLMGateway = OwlLLMGateway(),
    cloudEnabled: @escaping () -> Bool = { OwlAISettingsStore.live.cloudEnabled },
    authorization: @escaping @MainActor () -> OwlProviderAuthOutcome = { OwlProviderAuthGate.live.resolve() }
  ) {
    self.mode = mode
    self.gateway = gateway
    self.cloudEnabled = cloudEnabled
    self.authorization = authorization
  }

  func draft(
    _ draft: String,
    clarifications: [OwlPromptClarification] = []
  ) async throws -> OwlDraftingOutcome {
    let admission: OwlAIAdmission = OwlAIBusinessCore.call("admission", ["enabled": cloudEnabled(),
      "text": draft, "limit": OwlSelectionPolish.maxSelectionLength, "trimCount": true])
    switch admission.error {
    case "disabled": throw OwlDraftingError.disabled(mode)
    case "empty": throw OwlDraftingError.emptyDraft(mode)
    case "tooLong": throw OwlDraftingError.draftTooLong(mode, admission.count)
    default: break
    }

    guard case let .ready(routing, apiKey) = authorization() else {
      throw OwlDraftingError.missingAPIKey
    }

    let payload = Self.chatRequest(
      systemPrompt: mode.systemPrompt,
      draft: draft,
      clarifications: clarifications,
      model: routing.model,
      providerID: routing.providerID,
      temperature: mode.temperature
    )
    OwlLiveInputTrace.write {
      "\(mode.traceName) model=\(routing.model) clarifications=\(clarifications.count)"
    }
    let raw = try await gateway.complete(payload, routing: routing, apiKey: apiKey, purpose: .drafting)
    return Self.parse(raw)
  }

  /// Pure request assembly shared by the live module and request-shape tests/evaluations.
  nonisolated static func chatRequest(
    systemPrompt: String,
    draft: String,
    clarifications: [OwlPromptClarification] = [],
    model: String,
    providerID: String = "",
    temperature: Double
  ) -> OwlDeepSeekChatRequest {
    OwlAIBusinessCore.call("skillRequest", ["kind": "structured", "systemPrompt": systemPrompt,
      "draft": draft, "clarifications": OwlAIBusinessCore.json(clarifications),
      "model": model, "providerID": providerID, "temperature": temperature])
  }

  /// Model reply -> safe outcome. Degraded JSON never reaches the replacement path.
  nonisolated static func parse(_ raw: String) -> OwlDraftingOutcome {
    struct Outcome: Decodable { let prompt: String?; let questions: [String]? }
    let outcome: Outcome = OwlAIBusinessCore.call("structuredParse", ["text": raw])
    if let prompt = outcome.prompt { return .ready(prompt) }
    return .needsClarification(outcome.questions!)
  }
}

struct OwlAIAdmission: Decodable { let error: String; let count: Int }
