//
//  OwlAICandidatePreferences.swift
//  Owltype — Lane A: Cloud AI Candidate & Association Preferences (#392)
//
//  Manages user settings for cloud AI candidate associations and English mode
//  AI candidate completions. Backed by OwlDefaults.
//

import Foundation

enum OwlAICandidatePreferences: Sendable {
  static let aiAssociationEnabledKey = OwlAISettingsStore.aiAssociationEnabledKey
  static let aiEnglishCandidateEnabledKey = OwlAISettingsStore.aiEnglishCandidateEnabledKey
  static let jevDiscriminativeRerankEnabledKey = OwlAISettingsStore.jevDiscriminativeRerankEnabledKey

  static var aiAssociationEnabled: Bool {
    get { OwlAISettingsStore.live.aiAssociationEnabled }
    set { OwlAISettingsStore.live.aiAssociationEnabled = newValue }
  }

  static var aiEnglishCandidateEnabled: Bool {
    get { OwlAISettingsStore.live.aiEnglishCandidateEnabled }
    set { OwlAISettingsStore.live.aiEnglishCandidateEnabled = newValue }
  }

  static var jevDiscriminativeRerankEnabled: Bool {
    get { OwlAISettingsStore.live.jevDiscriminativeRerankEnabled }
    set { OwlAISettingsStore.live.jevDiscriminativeRerankEnabled = newValue }
  }
}
