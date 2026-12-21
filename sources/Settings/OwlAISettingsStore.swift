import Foundation
import Observation

@Observable
final class OwlAISettingsStore: @unchecked Sendable {
  static let live = OwlAISettingsStore(defaults: OwlDefaults.standard)

  static let aiAssociationEnabledKey = "OwlAIAssociationEnabled"
  static let aiEnglishCandidateEnabledKey = "OwlAIEnglishCandidateEnabled"
  static let jevDiscriminativeRerankEnabledKey = "OwlJevDiscriminativeRerankEnabled"
  static let aiWritingPanelEnabledKey = "OwlAIWritingPanelEnabled"
  static let askWebSearchEnabledKey = "OwlAskWebSearchEnabled"
  static let cloudEnabledKey = "OwlCloudLaneEnabled"
  static let deepSeekModelKey = "OwlDeepSeekModel"
  static let deepSeekEndpointKey = "OwlDeepSeekEndpoint"
  static let selectionPolishPromptVariantKey = "OwlExperimentalSelectionPolishPromptVariant"

  static let defaultDeepSeekEndpoint = URL(string: "https://api.deepseek.com/chat/completions")!
  static let defaultDeepSeekModel = "deepseek-flash"

  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private var observer: OwlDefaultsObserver?

  init(defaults: UserDefaults = OwlDefaults.standard) {
    self.defaults = defaults
    observer = OwlDefaultsObserver(defaults) { [weak self] in
      self?.withMutation(keyPath: \.defaults) {}
    }
  }

  // MARK: - AI candidate & writing panel settings

  var aiAssociationEnabled: Bool {
    get { bool(Self.aiAssociationEnabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.aiAssociationEnabledKey) }
  }

  var aiEnglishCandidateEnabled: Bool {
    get { bool(Self.aiEnglishCandidateEnabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.aiEnglishCandidateEnabledKey) }
  }

  var jevDiscriminativeRerankEnabled: Bool {
    get { bool(Self.jevDiscriminativeRerankEnabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.jevDiscriminativeRerankEnabledKey) }
  }

  var aiWritingPanelEnabled: Bool {
    get { bool(Self.aiWritingPanelEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.aiWritingPanelEnabledKey) }
  }

  var askWebSearchEnabled: Bool {
    get { bool(Self.askWebSearchEnabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.askWebSearchEnabledKey) }
  }

  // MARK: - Cloud lane settings

  var cloudEnabled: Bool {
    get { bool(Self.cloudEnabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.cloudEnabledKey) }
  }

  var deepSeekModel: String {
    get {
      access(keyPath: \.defaults)
      let stored = defaults.string(forKey: Self.deepSeekModelKey)?
        .trimmingCharacters(in: .whitespacesAndNewlines)
      return Self.canonicalDeepSeekModel(stored)
    }
    set {
      let canonical = Self.canonicalDeepSeekModel(newValue)
      defaults.set(canonical, forKey: Self.deepSeekModelKey)
    }
  }

  var deepSeekEndpoint: URL {
    get {
      access(keyPath: \.defaults)
      guard let raw = defaults.string(forKey: Self.deepSeekEndpointKey),
            let url = URL(string: raw),
            url.scheme == "https" else {
        return Self.defaultDeepSeekEndpoint
      }
      return url
    }
    set {
      defaults.set(newValue.absoluteString, forKey: Self.deepSeekEndpointKey)
    }
  }

  var selectionPolishPromptVariant: String? {
    get {
      access(keyPath: \.defaults)
      return defaults.string(forKey: Self.selectionPolishPromptVariantKey)
    }
    set {
      defaults.set(newValue, forKey: Self.selectionPolishPromptVariantKey)
    }
  }

  // MARK: - Pure cloud helpers

  static func canonicalDeepSeekModel(_ raw: String?) -> String {
    OwlAppCore.required(.provider, "canonicalModel", ["model": raw ?? ""])
  }

  private func bool(_ key: String, default defaultValue: Bool) -> Bool {
    access(keyPath: \.defaults)
    return defaults.object(forKey: key) as? Bool ?? defaultValue
  }
}
