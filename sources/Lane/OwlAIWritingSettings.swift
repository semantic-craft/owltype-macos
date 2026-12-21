//
//  OwlAIWritingSettings.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M6 / Issue #394)
//

import Foundation

enum OwlAIWritingSettings: Sendable {
  static let enabledKey = OwlAISettingsStore.aiWritingPanelEnabledKey

  static var isEnabled: Bool {
    get { OwlAISettingsStore.live.aiWritingPanelEnabled }
    set { OwlAISettingsStore.live.aiWritingPanelEnabled = newValue }
  }
}
