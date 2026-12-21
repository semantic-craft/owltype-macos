import Foundation

enum OwlProviderAuthOutcome: Error, Equatable {
  case ready(routing: OwlCloudRouting, apiKey: String)
  case unconfigured
  case missingKey
}

/// Resolve the current profile on each request, before reading its Keychain entry.
struct OwlProviderAuthGate: Sendable {
  static let live = OwlProviderAuthGate(
    profileProvider: { OwlProviderProfileStore.shared.defaultProfile },
    profileSecretProvider: { try OwlProviderKeychain().secret(named: $0) })

  let profileProvider: @MainActor @Sendable () -> OwlProviderProfile?
  let profileSecretProvider: @MainActor @Sendable (String) throws -> String?

  @MainActor
  func resolve() -> OwlProviderAuthOutcome {
    let profile = profileProvider()
    let routing = OwlCloudRouting.resolve(profile: profile)
    struct Plan: Decodable { let source: String; let missing: String }
    let plan: Plan = OwlAppCore.required(.provider, "authPlan", ["hasProfile": profile != nil,
      "secretName": routing.secretName])
    let raw: String?
    if plan.source == "profile", let name = routing.secretName {
      raw = try? profileSecretProvider(name)
    } else {
      raw = nil
    }
    let key: String = OwlAppCore.required(.provider, "authKey", ["key": raw ?? ""])
    if key.isEmpty { return plan.missing == "missingKey" ? .missingKey : .unconfigured }
    return .ready(routing: routing, apiKey: key)
  }
}
