//
//  OwlSettingsActions+Stores.swift
//  Owltype
//
//  Store-backed button actions for the settings window.
//

import Foundation

extension OwlSettingsActions {
  // MARK: - AI provider profiles

  // Persistence goes through `OwlProviderRegistry`; these keep the form's editing snapshot current.

  static func providerProfileForRetry(
    _ profile: OwlProviderProfile, profiles: [OwlProviderProfile]
  ) -> OwlProviderProfile? {
    struct Reply: Decodable { let index: Int? }
    let reply: Reply = OwlAIBusinessCore.call("profileRetry", ["id": profile.id, "ids": profiles.map { $0.id }])
    return reply.index.map { profiles[$0] }
  }

  static func editingProfileAfterWorkspaceSave(
    _ editing: OwlProviderProfile?, profiles: [OwlProviderProfile]
  ) -> OwlProviderProfile? {
    guard let editing else { return nil }
    return providerProfileForRetry(editing, profiles: profiles) ?? editing
  }

  @discardableResult
  static func selectSchemaRow(
    _ schema: SchemaItem,
    currentSchemaID: String,
    onSelectSchema: (String) -> Void
  ) -> Bool {
    guard schema.id != currentSchemaID else { return false }
    onSelectSchema(schema.id)
    return true
  }
}

// MARK: - Provider registry copy

// The settings page's words for each registry outcome. Kept beside the other settings strings so
// the registry stays free of copy and every string stays as users already know it.

extension OwlProviderRegistry.UpsertOutcome {
  var statusText: String {
    switch self {
    case let .added(profile): return "已添加供应商「\(profile.displayName)」。"
    case .blankName: return "供应商名称不能为空。"
    case .insecureEndpoint: return "端点必须是 https。"
    case .invalidWorkspace: return "Workspace ID / API Host 格式无效。"
    case .failed: return "添加供应商失败。"
    }
  }
}

extension OwlProviderRegistry.EditOutcome {
  var statusText: String {
    switch self {
    case let .saved(profile):
      return "已保存「\(profile.displayName)」：\(profile.model.isEmpty ? "默认模型" : profile.model)。"
    case .insecureEndpoint: return "端点必须是 https。"
    case .needsReplacementKey: return OwlProviderRegistry.ProbeKey.replacementKeyPrompt
    case .failed: return "保存供应商失败。"
    }
  }
}

extension OwlProviderRegistry.WorkspaceOutcome {
  var statusText: String {
    switch self {
    case .saved(cleared: true): return "已清除 Workspace，百炼将使用通用 Responses 端点。"
    case .saved(cleared: false): return "已保存 Workspace API Host，所有 Qwen 供应商将共用。"
    case .invalidInput: return "Workspace ID / API Host 格式无效，未覆盖原配置。"
    case .needsReplacementKey: return OwlProviderRegistry.ProbeKey.replacementKeyPrompt
    case .failed: return "保存 Workspace API Host 失败。"
    }
  }
}

extension OwlProviderRegistry.DefaultOutcome {
  var statusText: String {
    switch self {
    case let .set(profile): return "已将「\(profile.displayName)」设为默认。"
    case .needsEdit: return "请先编辑并保存该供应商，再设为默认。"
    case .failed: return "设置默认供应商失败。"
    }
  }
}

extension OwlProviderRegistry.DeleteOutcome {
  var statusText: String {
    switch self {
    case let .deleted(profile): return "已删除供应商「\(profile.displayName)」。"
    case .failed: return "删除供应商失败。"
    }
  }
}

extension OwlProviderRegistry.KeyState {
  /// 三档而不是两档：「已验证」= 用这把 Key 真的调通过一次；「已设置」= Keychain 里有值但没验证过
  /// （可能已失效，实机踩过：Key 401 了，设置页仍写「已设置」）；「未设置」= 没有值。
  var statusText: String {
    switch self {
    case .missing: return "未设置"
    case .unverified: return "已设置·未验证"
    case .verified: return "已验证"
    case .unreadable: return "无法读取 Keychain"
    }
  }
}

extension OwlProviderRegistry.ProbeKey {
  static let replacementKeyPrompt = "更换地址后请重新填写 API Key。"
}
