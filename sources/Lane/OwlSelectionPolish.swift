//
//  OwlSelectionPolish.swift
//  法墨输入法 (Owltype) — B4 选中润色 (selected-text polish → clipboard)
//
//  ⚠️ PRIVACY ⚠️
//  B4 deliberately sends the user's SELECTED DOCUMENT TEXT to the cloud provider. That is
//  justified *only* by an explicit user action (the 划词菜单「润色」action) and is gated by every
//  privacy guard below. It has nothing to do with typing candidates: there is no composition
//  snapshot, no candidate lane, no broker, no 逐键 path. The result is a rewrite replaced in
//  place (or dropped onto the clipboard to ⌘V).
//
//  Enforced here (OwlSelectionPolishService.polishSelection):
//    - require OwlAISettingsStore.live.cloudEnabled;
//    - cap the selection length (reject > maxSelectionLength chars — never ship huge uploads);
//    - reuse the Keychain key + json_object contract + bounded retry + OwlNumberedRewriteParser;
//

import Foundation

/// One resolved polish prompt variant: id + system prompt + sampling temperature. Pure value so
/// the request-construction layer (`OwlSelectionPolish.chatRequest`) stays unit-testable.
struct OwlPolishPromptVariant: Codable, Equatable, Sendable {
  let id: String
  let systemPrompt: String
  let temperature: Double
}

/// The variant registry. Resolution is total: any id (nil, unknown, future) maps to a variant,
/// falling back to `legacy` — a mis-set preference can never crash or blank the prompt.
enum OwlPolishPromptCatalog {
  /// Total lookup: known id → its variant; nil / unknown → v1-legacy (never throws, never blank).
  static func variant(id: String?) -> OwlPolishPromptVariant {
    OwlAIBusinessCore.call("polishVariant", ["id": id as Any? ?? NSNull()])
  }

  /// Resolve the active variant from the experimental preference — the ONE seam the request path
  /// reads, so a test that sets the preference and builds a request exercises true read-back.
  static func resolveActive() -> OwlPolishPromptVariant {
    variant(id: OwlAISettingsStore.live.selectionPolishPromptVariant)
  }
}

/// Errors specific to the B4 selection-polish op. They carry a user-facing message so the
/// controller can surface a precise reason without ever echoing the selected text.
enum OwlSelectionPolishError: Error, Equatable {
  case disabled
  case emptySelection
  case selectionTooLong(Int)
  case missingAPIKey

  var userMessage: String {
    switch self {
    case .disabled:
      return "云端 AI 未启用"
    case .emptySelection:
      return "未选中文本"
    case .selectionTooLong:
      return "选中文本过长，已取消润色"
    case .missingAPIKey:
      return "云端 AI 的 API Key 未配置"
    }
  }
}

/// Pure prompt + payload + length-policy for B4. Foundation-only so the contract is unit-testable
/// without the IME, the keychain, or the network. Uses the json_object {"candidates":[...]}
/// reply shape that `OwlNumberedRewriteParser` parses.
enum OwlSelectionPolish {
  /// Upper bound on selection size sent to the cloud. Selections beyond this are rejected rather
  /// than uploaded — a privacy + cost guard, not a model limit.
  static let maxSelectionLength: Int = OwlAIBusinessCore.call("limit", ["id": "selection"])

  /// Pure length / emptiness policy. Returns the error to surface, or `nil` if the selection is
  /// acceptable to send. Trimming mirrors the controller's emptiness check so a whitespace-only
  /// selection is treated as empty.
  static func rejectionReason(for selection: String) -> OwlSelectionPolishError? {
    let admission: OwlAIAdmission = OwlAIBusinessCore.call("admission", ["text": selection])
    switch admission.error {
    case "empty": return .emptySelection
    case "tooLong": return .selectionTooLong(admission.count)
    default: return nil
    }
  }

  /// Build the chat-shaped request payload for a selection (the Responses providers reuse its
  /// messages + temperature via `OwlResponsesWire`). Same json_object response format the parser
  /// expects. No snapshot involved — this is a standalone text op. The selected document text is
  /// sent verbatim (raw). System prompt + temperature come from the active A/B variant
  /// (issue #136); the default resolves `OwlAISettingsStore.live` per call so flipping the
  /// preference reaches the request body without restarts.
  static func chatRequest(
    for selection: String,
    model: String = OwlCloudPreferences.deepSeekModel,
    providerID: String = "",
    variant: OwlPolishPromptVariant = OwlPolishPromptCatalog.resolveActive()
  ) throws -> OwlDeepSeekChatRequest {
    OwlAIBusinessCore.call("skillRequest", ["kind": "polish", "text": selection,
      "systemPrompt": variant.systemPrompt, "temperature": variant.temperature,
      "model": model, "providerID": providerID])
  }
}

/// Shared admission for explicit writing and background candidates. Never read
/// credentials until the current cloud setting and outbound text have passed.
extension OwlProviderAuthGate {
  @MainActor
  func authorize(_ text: String) throws -> (OwlCloudRouting, String) {
    guard OwlAISettingsStore.live.cloudEnabled else { throw OwlSelectionPolishError.disabled }
    if let reason = OwlSelectionPolish.rejectionReason(for: text) { throw reason }
    guard case let .ready(routing, key) = resolve() else { throw OwlSelectionPolishError.missingAPIKey }
    return (routing, key)
  }
}

@MainActor
final class OwlSelectionPolishService {
  static let shared = OwlSelectionPolishService()

  private let gateway: OwlLLMGateway
  private let gate: OwlProviderAuthGate

  init(gateway: OwlLLMGateway = OwlLLMGateway(), gate: OwlProviderAuthGate = .live) {
    self.gateway = gateway
    self.gate = gate
  }

  func polishSelection(_ selection: String) async throws -> [String] {
    let (routing, apiKey) = try gate.authorize(selection)
    return try await fetchPolishedRewrites(for: selection, routing: routing, apiKey: apiKey)
  }

  func fetchPolishedRewrites(for selection: String, routing: OwlCloudRouting, apiKey: String) async throws -> [String] {
    let variant = OwlPolishPromptCatalog.resolveActive()
    // 请求侧观测（issue #136）：沿现有 trace 开关体系只落 variant id + model，绝不落选中文本。
    OwlLiveInputTrace.write { "selection-polish variant=\(variant.id) model=\(routing.model)" }
    let payload = try OwlSelectionPolish.chatRequest(
      for: selection, model: routing.model, providerID: routing.providerID, variant: variant)
    let text = try await gateway.complete(
      payload, routing: routing, apiKey: apiKey, purpose: .interactiveRewrite)
    return OwlNumberedRewriteParser.parse(text)
  }
}
