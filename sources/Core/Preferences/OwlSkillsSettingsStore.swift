import Foundation
import Observation

@Observable
final class OwlSkillsSettingsStore: @unchecked Sendable {
  static let live = OwlSkillsSettingsStore(defaults: OwlDefaults.standard)

  static let enabledKey = "OwlSelectionMenuEnabled"
  static let askEnabledKey = "OwlSkillAskAnythingEnabled"
  static let polishEnabledKey = "OwlSkillPolishEnabled"
  static let sourceVerificationEnabledKey = "OwlSkillSourceVerificationEnabled"
  static let researchAssistEnabledKey = "OwlSkillResearchAssistEnabled"
  static let publishFormattingEnabledKey = "OwlSkillPublishFormattingEnabled"
  static let translationEnabledKey = "OwlSkillTranslationEnabled"
  static let promptOptimizeEnabledKey = "OwlSkillPromptOptimizeEnabled"
  static let goalBriefEnabledKey = "OwlSkillGoalBriefEnabled"

  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private var observer: OwlDefaultsObserver?

  init(defaults: UserDefaults = OwlDefaults.standard) {
    self.defaults = defaults
    observer = OwlDefaultsObserver(defaults) { [weak self] in
      self?.withMutation(keyPath: \.defaults) {}
    }
  }

  var isEnabled: Bool {
    get { bool(Self.enabledKey, default: false) }
    set { defaults.set(newValue, forKey: Self.enabledKey) }
  }

  var askEnabled: Bool {
    get { bool(Self.askEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.askEnabledKey) }
  }

  var polishEnabled: Bool {
    get { bool(Self.polishEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.polishEnabledKey) }
  }

  var sourceVerificationEnabled: Bool {
    get { bool(Self.sourceVerificationEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.sourceVerificationEnabledKey) }
  }

  var researchAssistEnabled: Bool {
    get { bool(Self.researchAssistEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.researchAssistEnabledKey) }
  }

  var publishFormattingEnabled: Bool {
    get { bool(Self.publishFormattingEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.publishFormattingEnabledKey) }
  }

  var translationEnabled: Bool {
    get { bool(Self.translationEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.translationEnabledKey) }
  }

  var promptOptimizeEnabled: Bool {
    get { bool(Self.promptOptimizeEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.promptOptimizeEnabledKey) }
  }

  var goalBriefEnabled: Bool {
    get { bool(Self.goalBriefEnabledKey, default: true) }
    set { defaults.set(newValue, forKey: Self.goalBriefEnabledKey) }
  }

  // MARK: - Private helpers

  private func bool(_ key: String, default defaultValue: Bool) -> Bool {
    access(keyPath: \.defaults)
    guard defaults.object(forKey: key) != nil else { return defaultValue }
    return defaults.bool(forKey: key)
  }
}

// Keep the selection watcher and agent on the shared live store.
// swiftlint:disable:next identifier_name
let OwlSelectionMenuPreferences = OwlSkillsSettingsStore.live
