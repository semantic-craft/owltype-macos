import XCTest
@testable import Owltype

@MainActor
final class OwlProviderAuthGateTests: XCTestCase {
  private func profile() -> OwlProviderProfile {
    OwlProviderProfile(
      id: "unit",
      displayName: "unit",
      endpoint: URL(string: "https://api.openai.com/v1/chat/completions")!,
      model: "gpt-4o",
      secretName: "owltype.provider.unit.apiKey",
      isDefault: true
    )
  }

  struct BoomError: Error {}

  // MARK: - ready

  func testReadyWithActiveProfileAndKey() {
    let gate = OwlProviderAuthGate(
      profileProvider: { self.profile() },
      profileSecretProvider: { _ in "sk-profile-key" }
    )
    guard case let .ready(routing, apiKey) = gate.resolve() else {
      return XCTFail("a profile with a stored key must be .ready")
    }
    XCTAssertEqual(routing.model, "gpt-4o")
    XCTAssertEqual(apiKey, "sk-profile-key")
  }

  func testReadyTrimsWhitespaceKey() {
    let gate = OwlProviderAuthGate(
      profileProvider: { self.profile() },
      profileSecretProvider: { _ in "  sk-padded  " }
    )
    guard case let .ready(_, apiKey) = gate.resolve() else {
      return XCTFail("a padded but non-empty key must be .ready after trim")
    }
    XCTAssertEqual(apiKey, "sk-padded")
  }

  // MARK: - missingKey (profile present, no usable key)

  func testMissingKeyWhenProfileHasNoStoredSecret() {
    let gate = OwlProviderAuthGate(
      profileProvider: { self.profile() },
      profileSecretProvider: { _ in nil }
    )
    XCTAssertEqual(gate.resolve(), .missingKey)
  }

  func testMissingKeyWhenProfileSecretIsWhitespaceOnly() {
    let gate = OwlProviderAuthGate(
      profileProvider: { self.profile() },
      profileSecretProvider: { _ in "   " }
    )
    XCTAssertEqual(gate.resolve(), .missingKey)
  }

  func testKeychainThrowWithProfileSwallowedToMissingKey() {
    let gate = OwlProviderAuthGate(
      profileProvider: { self.profile() },
      profileSecretProvider: { _ in throw BoomError() }
    )
    XCTAssertEqual(gate.resolve(), .missingKey)
  }

  // MARK: - unconfigured (no profile)

  func testUnconfiguredWhenNoProfile() {
    let gate = OwlProviderAuthGate(
      profileProvider: { nil },
      profileSecretProvider: { _ in XCTFail("no profile → per-profile secret reader unused"); return nil }
    )
    XCTAssertEqual(gate.resolve(), .unconfigured)
  }
}
