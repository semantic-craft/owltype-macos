import Foundation

final class OwlAIPolishService: Sendable {
  static let shared = OwlAIPolishService()

  private let gateway: OwlLLMGateway
  private let gate: OwlProviderAuthGate

  init(gateway: OwlLLMGateway = OwlLLMGateway(), gate: OwlProviderAuthGate = .live) {
    self.gateway = gateway
    self.gate = gate
  }

  func polishSelection(text: String, style: OwlPolishStyle) async throws -> [String] {
    let raw = try await complete(
      text: text, temperature: style.temperature,
      systemPrompt: OwlDualPolishPromptCatalog.buildSystemPrompt(style: style),
      userPrompt: OwlDualPolishPromptCatalog.buildUserPrompt(text: text))
    return OwlDualPolishParser.parse(raw: raw, originalText: text)
  }

  func generateReplies(contextText: String, template: OwlReplyTemplate) async throws -> [String] {
    do {
      let raw = try await complete(
        text: contextText, temperature: 0.3,
        systemPrompt: OwlReplyPromptCatalog.buildSystemPrompt(template: template),
        userPrompt: OwlReplyPromptCatalog.buildUserPrompt(contextText: contextText))
      return OwlDualPolishParser.parseReplies(raw: raw)
    } catch OwlSelectionPolishError.emptySelection {
      return OwlDualPolishParser.parseReplies(raw: "")
    }
  }

  private func complete(
    text: String, temperature: Double, systemPrompt: String, userPrompt: @autoclosure () -> String
  ) async throws -> String {
    let (routing, apiKey) = try await gate.authorize(text)
    return try await gateway.completeInteractive(
      systemPrompt: systemPrompt, userPrompt: userPrompt(), temperature: temperature, routing: routing, apiKey: apiKey)
  }
}
