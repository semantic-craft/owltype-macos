import Foundation
import Observation

/// One installed input schema shown in the settings UI.
struct SchemaItem: Identifiable, Sendable, Equatable {
  let id: String
  let name: String
}

/// Sidebar pages of the NavigationSplitView settings window.
enum OwlSettingsPage: String, CaseIterable, Identifiable, Sendable {
  case keyboard
  case shortcuts
  case appearance
  case schemes
  case quickSend
  case clipboard
  case project
  case ai
  case agent
  case skin
  case diagnostics
  case about

  var id: String { rawValue }

  static var visibleCases: [OwlSettingsPage] {
    allCases.filter { $0 != .schemes }
  }

  var title: String {
    switch self {
    case .keyboard: return "键盘输入"
    case .shortcuts: return "快捷键设置"
    case .appearance: return "候选窗设置"
    case .schemes: return "输入方案"
    case .quickSend: return "快捷片段"
    case .clipboard: return "剪贴板"
    case .project: return "划词工具箱"
    case .ai: return "AI 配置"
    case .agent: return "Agent 接入"
    case .skin: return "皮肤外观"
    case .diagnostics: return "诊断"
    case .about: return "关于"
    }
  }

  var symbol: String {
    switch self {
    case .keyboard: return "keyboard"
    case .shortcuts: return "command"
    case .appearance: return "macwindow"
    case .schemes: return "character.book.closed"
    case .quickSend: return "text.badge.plus"
    case .clipboard: return "doc.on.clipboard"
    case .project: return "wand.and.sparkles"
    case .ai: return "sparkles"
    case .agent: return "point.3.connected.trianglepath.dotted"
    case .skin: return "paintbrush"
    case .diagnostics: return "stethoscope"
    case .about: return "info.circle"
    }
  }
}

/// Live-session options pushed immediately from keyboard settings without redeploying.
enum OwlSettingsLiveOption: Sendable, Equatable {
  case defaultAsciiMode
  case traditionalOutput
  case defaultFullShape
  case emojiSuggestion
}

/// Ephemeral presentation state for an open settings window. User preferences live in their
/// domain `@Observable` stores (`OwlKeyboardSettings`, `OwlCandidatePanelSettings`,
/// `OwlAISettingsStore`, `OwlSkillsSettingsStore`), never mirrored here.
@Observable
final class OwlSettingsSession {
  var selectedPage: OwlSettingsPage
  var engineVersion: String
  var schemas: [SchemaItem]
  var currentSchemaId: String
  var currentInputSourceDisplayName: String
  var statusMessage: String

  init(
    selectedPage: OwlSettingsPage = .keyboard,
    engineVersion: String = "",
    schemas: [SchemaItem] = [],
    currentSchemaId: String = "",
    currentInputSourceDisplayName: String = "",
    statusMessage: String = ""
  ) {
    self.selectedPage = selectedPage
    self.engineVersion = engineVersion
    self.schemas = schemas
    self.currentSchemaId = currentSchemaId
    self.currentInputSourceDisplayName = currentInputSourceDisplayName
    self.statusMessage = statusMessage
  }
}

/// Narrow host adapter connecting the SwiftUI settings UI to the domain stores and runtime
/// actions. Production wires it from `OwlApplicationDelegate` / `EngineRuntime`; UI tests
/// and unit tests pass `OwlSettingsHost.stub(...)`.
struct OwlSettingsHost {
  let defaults: UserDefaults
  let inputMemory: OwlAppInputMemory
  let keyboard: OwlKeyboardSettings
  let panel: OwlCandidatePanelSettings
  let ai: OwlAISettingsStore
  let skills: OwlSkillsSettingsStore

  let selectSchema: (String) -> Void
  let applyKeyboardSettings: (OwlKeyboardApplyMode) throws -> Bool
  let applyLiveOption: (OwlSettingsLiveOption, Bool) -> Void
  let canCheckForUpdates: () -> Bool
  let perform: (Action) -> Void

  enum Action {
    case requestAccessibility
    case panelPreferencesChanged, templatesChanged, redeploy, resetUserDict
    case openDataFolder, openLogFolder, showOnboarding, checkForUpdates
  }

  func editPanel(_ edit: OwlCandidatePanelSettings.Edit) {
    panel.edit(edit) { perform(.panelPreferencesChanged) }
  }

  static func stub(
    defaults: UserDefaults = OwlDefaults.standard,
    selectSchema: @escaping (String) -> Void = { _ in },
    perform: @escaping (Action) -> Void = { _ in }
  ) -> Self {
    Self(
      defaults: defaults,
      inputMemory: OwlAppInputMemory(defaults: defaults),
      keyboard: OwlKeyboardSettings(defaults: defaults),
      panel: OwlCandidatePanelSettings(defaults: defaults),
      ai: OwlAISettingsStore(defaults: defaults),
      skills: OwlSkillsSettingsStore(defaults: defaults),
      selectSchema: selectSchema,
      applyKeyboardSettings: { _ in true },
      applyLiveOption: { _, _ in },
      canCheckForUpdates: { false },
      perform: perform
    )
  }
}
