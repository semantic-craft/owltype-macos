import Foundation
@testable import Owltype

extension OwlAICandidatePreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: aiAssociationEnabledKey)
    OwlDefaults.standard.removeObject(forKey: aiEnglishCandidateEnabledKey)
    OwlDefaults.standard.removeObject(forKey: jevDiscriminativeRerankEnabledKey)
  }
}

extension OwlAIWritingSettings {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: enabledKey)
  }
}

extension OwlAskWebSearchSettings {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: key)
  }
}

extension OwlCloudPreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: enabledKey)
    OwlDefaults.standard.removeObject(forKey: modelKey)
    OwlDefaults.standard.removeObject(forKey: endpointKey)
  }
}

extension OwlProviderKeyVerification {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: key)
  }
}

extension OwlRerankRuntimeStatusRegistry {
  func reset() {
    lock.lock()
    statuses.removeAll()
    lock.unlock()
  }
}

extension OwlExperimentalPreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: OwlAISettingsStore.selectionPolishPromptVariantKey)
    OwlDefaults.standard.removeObject(forKey: OwlKeyboardSettings.keyboardRerankKey)
    OwlDefaults.standard.removeObject(forKey: OwlKeyboardSettings.settledRerankKey)
    OwlRerankRuntimeStatusRegistry.shared.reset()
  }
}
