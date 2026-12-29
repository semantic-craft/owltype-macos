import AppKit

final class OwlAIPage: OwlSettingsPageView {
  private let host: OwlSettingsHost
  private var profileButtons: [String: OwlFormButton] = [:]
  private var profileDescriptions: [String: NSTextField] = [:]
  private let statusLabel = OwlForm.note("", OwlAccessibilityID.AI.providerStatus)
  private var registry = OwlProviderRegistry()
  private var providers: [OwlProviderProfile] = []
  private var didLoadProviders = false
  private var defaultProviderID: String?
  private var providerKeyStates: [String: OwlProviderRegistry.KeyState] = [:]
  private var keyStatusRevision = UUID()
  private var providerID = OwlLLMProviderCatalog.customID
  private var providerName = ""
  private var providerEndpoint = "https://api.openai.com/v1/chat/completions"
  private weak var modelMenu: OwlFormPopup?
  private var providerModel = "" {
    didSet { syncModelMenu() }
  }

  private func syncModelMenu() {
    guard let modelMenu else { return }
    modelMenu.selectItem(at: modelMenu.itemTitles.firstIndex(of: providerModel) ?? -1)
    modelMenu.semanticValue = providerModel.isEmpty ? "empty" : providerModel
  }

  private var providerKeyInput = ""
  private var providerStatus = "" { didSet { statusLabel.stringValue = providerStatus } }
  /// Hint for the active preset's key format; shown as the API Key field prompt.
  private var providerKeyHint = ""
  /// Live model ids pulled by 「拉取最新」; merged after the preset's curated models.
  private var fetchedModels: [String] = []
  /// Non-nil = the form is editing this saved profile instead of adding a new one. Editing keeps the
  /// profile's `id`/`secretName`, so 换模型 doesn't need the key re-pasted (see
  /// `OwlProviderRegistry.replaceEndpoint`).
  private var editingProfile: OwlProviderProfile?
  /// 百炼 Workspace ID / API Host。非密钥，所有 Qwen 供应商档案共用这一项。
  private var qwenWorkspaceInput = ""
  private var qwenWorkspaceKeyInput = ""

  init(host: OwlSettingsHost) {
    self.host = host
    super.init()
    observeSettings { [weak self, host] in
      let enabled = host.ai.aiWritingPanelEnabled
      if !enabled { self?.writingRecorder?.stopRecording() }
      self?.writingRecorder?.isHidden = !enabled
    }
    displayCards([OwlForm.note("正在读取供应商…")])
    Task { [weak self] in
      let initial = await Task.detached(priority: .userInitiated) {
        let profiles = OwlDefaults.isRunningUnitTests ? [] : OwlProviderProfileStore.shared.profiles()
        return (profiles, OwlQwenWorkspaceSettings.apiHost())
      }.value
      guard let self, !Task.isCancelled else { return }
      (providers, qwenWorkspaceInput) = initial
      if qwenWorkspaceInput.isEmpty,
         let profile = providers.first(where: { OwlLLMProviderCatalog.inferredProviderID(for: $0) == "qwen" }),
         let host = OwlQwenWorkspace.apiHost(from: profile.endpoint) {
        qwenWorkspaceInput = host
      }
      didLoadProviders = true
      reload()
      refreshProviderKeyStates()
    }
  }

  private func refreshProviderKeyStates() {
    keyStatusRevision = UUID()
    Task { [weak self] in await self?.loadKeyStatus() }
  }

  private func loadKeyStatus() async {
    guard didLoadProviders else { return }
    let revision = keyStatusRevision
    let profiles = providers
    let snapshot = await Task.detached(priority: .utility) {
      let reader = OwlProviderRegistry()
      let defaultID = reader.defaultProfile?.id
      guard !OwlTestStorage.isEnabled else {
        return (defaultID, [String: OwlProviderRegistry.KeyState]())
      }
      let states = Dictionary(
        profiles.map { ($0.id, reader.keyState(for: $0)) },
        uniquingKeysWith: { first, _ in first }
      )
      return (defaultID, states)
    }.value
    guard !Task.isCancelled, revision == keyStatusRevision else { return }
    (defaultProviderID, providerKeyStates) = snapshot
    updateProfiles()
  }

  private func providerRowAccessibilityValue(_ profile: OwlProviderProfile, isActive: Bool) -> String {
    let keyStatus = providerKeyStates[profile.id]?.rawValue ?? "pending"
    return isActive ? "default,\(keyStatus)" : keyStatus
  }

  // MARK: - AI 能力与联网搜索

  /// The search provider and answering model the 联网 copy names, from the provider capabilities.
  nonisolated static var searchName: String { OwlProviderCapabilities.askSearch.searchDisplayName ?? "" }
  nonisolated static var searchModel: String { OwlProviderCapabilities.askSearch.model }

  private func updateProfiles() {
    for profile in providers {
      let isActive = defaultProviderID == profile.id
      let button = profileButtons[profile.id]
      button?.setAccessibilityLabel(isActive ? "\(profile.displayName)（当前默认）" : "设为默认：\(profile.displayName)")
      button?.select(isActive)
      button?.value = providerRowAccessibilityValue(profile, isActive: isActive)
      button?.setAccessibilitySelected(isActive)
      profileDescriptions[profile.id]?.stringValue = "\(profile.model.isEmpty ? "默认模型" : profile.model) · \(OwlLLMProviderCatalog.capabilitySummary(for: profile))"
        + " · \(providerKeyStates[profile.id]?.statusText ?? "密钥状态待确认")"
    }
  }

  private func providerRow(_ profile: OwlProviderProfile) -> NSView {
    let button = OwlForm.button(profile.displayName, OwlAccessibilityID.AI.providerRow(profile.id)) { [weak self] in
      guard let self, defaultProviderID != profile.id else { return }
      setDefaultProvider(profile)
      refreshProviderKeyStates()
    }
    let description = OwlForm.note("")
    profileButtons[profile.id] = button
    profileDescriptions[profile.id] = description
    let edit = OwlForm.button("修改", OwlAccessibilityID.AI.providerEdit(profile.id)) { [weak self] in
      self?.beginEdit(profile)
      self?.reload()
    }
    edit.setAccessibilityLabel("修改模型：\(profile.displayName)")
    return OwlForm.column([OwlForm.row([button, edit,
      OwlForm.button("删除供应商", OwlAccessibilityID.AI.providerDelete(profile.id)) { [weak self] in
        self?.deleteProvider(profile)
        self?.reload()
      }
    ]), description])
  }

  private func reload() {
    profileButtons.removeAll()
    profileDescriptions.removeAll()
    var rows = providers.map(providerRow)
    updateProfiles()
    if providers.isEmpty { rows.append(OwlForm.note("还没有配置 AI 供应商。从下方选择预设，或接入自定义 OpenAI 兼容端点。")) }
    if let editingProfile {
      rows.append(OwlForm.label("修改 · \(editingProfile.displayName)"))
    } else {
      let presets = OwlLLMProviderCatalog.presets
      let popup = OwlForm.popup("选择供应商预设", providerName.isEmpty ? "" : providerID,
        presets.map { ($0.displayName, $0.id) } + [("自定义（OpenAI 兼容）", OwlLLMProviderCatalog.customID)],
        OwlAccessibilityID.AI.providerPreset) { [weak self] id in
          guard let self else { return }
          if let preset = presets.first(where: { $0.id == id }) { fillPreset(preset) } else { fillCustomPreset() }
          reload()
        }
      popup.semanticValue = providerName.isEmpty ? "unselected" : providerName
      rows.append(OwlForm.row([OwlForm.label("选择供应商预设"), popup], equal: true))
    }
    if isCustomProvider {
      rows.append(OwlForm.field("https 端点", providerEndpoint, OwlAccessibilityID.AI.providerEndpoint) { [weak self] in self?.providerEndpoint = $0 })
    } else {
      let endpoint = OwlForm.note(URL(string: providerEndpoint)?.host ?? "empty", OwlAccessibilityID.AI.providerEndpoint)
      if providerID == "qwen" { rows += workspaceFields(endpoint) }
      rows.append(endpoint)
    }
    let model = OwlForm.field("模型，如 gpt-4o / deepseek-chat", providerModel, OwlAccessibilityID.AI.providerModel) { [weak self] in self?.providerModel = $0 }
    if availableModels.isEmpty {
      rows.append(model)
    } else {
      let popup = OwlForm.popup("选择模型", providerModel, availableModels.map { ($0, $0) }, OwlAccessibilityID.AI.providerModelMenu) { [weak self, weak model] in
        self?.providerModel = $0
        model?.stringValue = $0
      }
      modelMenu = popup
      syncModelMenu()
      rows.append(OwlForm.row([model, popup], equal: true))
    }
    let key = OwlForm.field(secureFieldPrompt, providerKeyInput, OwlAccessibilityID.AI.providerKey, secure: true) { [weak self] in self?.providerKeyInput = $0 }
    rows.append(OwlForm.row([key, OwlForm.button("粘贴", OwlAccessibilityID.AI.providerPasteKey) { [weak self, weak key] in
      self?.pasteProviderKey()
      key?.stringValue = self?.providerKeyInput ?? ""
    }]))
    var actions: [NSView] = [
      OwlForm.button("拉取最新", OwlAccessibilityID.AI.providerFetchModels) { [weak self] in self?.fetchModels() },
      OwlForm.button("验证连通性", OwlAccessibilityID.AI.providerCheckConnectivity) { [weak self] in self?.checkConnectivity() }
    ]
    if editingProfile == nil {
      actions.append(OwlForm.button("添加并设为默认", OwlAccessibilityID.AI.providerAdd) { [weak self] in
        self?.addProvider()
        self?.reload()
      })
    } else {
      actions += [
        OwlForm.button("保存修改", OwlAccessibilityID.AI.providerSaveEdit) { [weak self] in self?.saveEdit(); self?.reload() },
        OwlForm.button("取消", OwlAccessibilityID.AI.providerCancelEdit) { [weak self] in self?.cancelEdit(); self?.reload() }
      ]
    }
    statusLabel.removeFromSuperview()
    rows += [OwlForm.row(actions), statusLabel]
    displayCards([OwlForm.card("AI 供应商", rows), capabilities])
  }

  private func workspaceFields(_ endpoint: NSTextField) -> [NSView] {
    let help = OwlForm.note(qwenWorkspaceHelp)
    let field = OwlForm.field("Workspace ID 或 API Host", qwenWorkspaceInput, OwlAccessibilityID.AI.qwenWorkspaceHost) { [weak self] input in
      guard let self else { return }
      qwenWorkspaceInput = input
      let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
      if trimmed.isEmpty {
        providerEndpoint = OwlLLMProviderCatalog.qwenResponsesEndpoint
      } else if let url = OwlQwenWorkspace.responsesEndpoint(for: trimmed) {
        providerEndpoint = url.absoluteString
      }
      help.stringValue = qwenWorkspaceHelp
      endpoint.stringValue = URL(string: providerEndpoint)?.host ?? "empty"
    }
    return [OwlForm.row([field, OwlForm.button("保存空间", OwlAccessibilityID.AI.qwenWorkspaceSave) { [weak self] in
      self?.saveQwenWorkspaceSetting()
      self?.reload()
      self?.refreshProviderKeyStates()
    }]), OwlForm.field("新 Workspace 的 API Key（换空间时必填）", qwenWorkspaceKeyInput,
                        OwlAccessibilityID.AI.qwenWorkspaceKey, secure: true) { [weak self] in self?.qwenWorkspaceKeyInput = $0 }, help]
  }

  private weak var writingRecorder: OwlHotKeyRecorder?

  private var capabilities: NSView {
    let recorder = OwlHotKeyRecorder(slot: .aiWritingPanel, palette: host.panel.skin.theme.palette(for: effectiveAppearance))
    writingRecorder = recorder
    recorder.isHidden = !host.ai.aiWritingPanelEnabled
    return OwlForm.card("AI 能力与搜索", [
      OwlForm.toggle("AI 联想", host.ai, \.aiAssociationEnabled, OwlAccessibilityID.AI.aiAssociation),
      OwlForm.note("打字停顿 120ms 后触发云端生成式「AI 联想」，首条 AI 候选固定在候选窗首页末位展示且带 AI 徽标，前排本地候选不跳变。"),
      OwlForm.toggle("英文模式 AI 候选", host.ai, \.aiEnglishCandidateEnabled, OwlAccessibilityID.AI.aiEnglishCandidate),
      OwlForm.note("在英文输入模式下停顿同样提供云端 AI 候选补全与联想。"),
      OwlForm.toggle("Jev 选词", host.ai, \.jevDiscriminativeRerankEnabled, OwlAccessibilityID.AI.jevRerank),
      OwlForm.note("打字停顿后基于上文语义从本地候选列表中智能提权最匹配词条至首位，零词表外幻觉。"),
      OwlForm.toggle("AI 对话面板", host.ai, \.aiWritingPanelEnabled, OwlAccessibilityID.AI.aiWritingPanel),
      OwlForm.note("按快捷键（默认 ⌃⇧K）呼出非激活 AI 对话面板，支持一键上屏与替换选区。"),
      recorder,
      OwlForm.toggle("联网搜索", host.ai, \.askWebSearchEnabled, OwlAccessibilityID.AI.askWebSearch),
      OwlForm.note("供「任意提问」和「来源核验」使用，需配置 \(Self.searchName) 密钥。\(Self.searchModel) 作答并附来源；无可用档案时，任意提问退回普通问答。")
    ])
  }

  private var qwenWorkspaceHelp: String {
    let trimmed = qwenWorkspaceInput.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else {
      return "留空时使用 dashscope.aliyuncs.com 通用 Responses 端点。"
    }
    guard let host = OwlQwenWorkspace.normalizedAPIHost(trimmed) else {
      return "格式无效：请填 ws-…，或 ws-….cn-beijing.maas.aliyuncs.com。"
    }
    return "API Host：\(host)"
  }

  /// One 「label · control」 row: a fixed-width right-aligned label + the control filling the rest,
  /// so every control lines up on a single left edge.
  private var isCustomProvider: Bool { providerID == OwlLLMProviderCatalog.customID }

  /// The preset's built-in model(s) — the always-available fallback shown before / without a fetch.
  ///
  /// 编辑态下把该供应商**当前用的**模型排在最前：预设里写死的那个型号会过时（供应商发新版比我们发版
  /// 快），当前值不在列表里就会给人「只能选回旧型号」的错觉。
  private var curatedModels: [String] {
    OwlAppCore.required(.provider, "curatedModels", ["providerID": providerID, "current": editingProfile?.model ?? ""])
  }

  private var availableModels: [String] {
    OwlProviderModelList.merged(curated: curatedModels, fetched: fetchedModels)
  }

  /// The API Key field prompt — the active preset's key-format hint, or a generic line.
  /// 编辑态改口径：留空不再是「稍后再填」，而是「保持已存的 Key 不变」。
  private var secureFieldPrompt: String {
    let hint = providerKeyHint.isEmpty ? "" : "\(providerKeyHint)，"
    return editingProfile == nil
      ? "API Key（\(hint)写入 Keychain，可留空稍后再填）"
      : "API Key（\(hint)留空＝保持现有 Key 不变）"
  }

  /// Prefill the add form from a one-tap preset; the user only pastes the key. The model field
  /// starts at the preset's default; `curatedModels` lists the alternatives in 选择模型.
  private func fillPreset(_ preset: OwlLLMProviderPreset) {
    providerID = preset.id
    providerName = preset.displayName
    if preset.id == "qwen" {
      providerEndpoint = resolvedQwenEndpoint()?.absoluteString ?? preset.endpoint
    } else {
      providerEndpoint = preset.endpoint
    }
    providerModel = preset.model
    providerKeyHint = preset.keyHint
    fetchedModels = []
    providerStatus = ""
  }

  /// Reset the add form to a blank generic OpenAI-compatible entry.
  private func fillCustomPreset() {
    providerID = OwlLLMProviderCatalog.customID
    providerName = "自定义（OpenAI 兼容）"
    providerEndpoint = "https://api.openai.com/v1/chat/completions"
    providerModel = ""
    providerKeyHint = ""
    fetchedModels = []
    providerStatus = ""
  }

  private func addProvider() {
    guard let effectiveEndpoint = prepareProviderEndpoint() else { return }
    // Custom entries have no preset name — derive one from the endpoint host so rows stay distinct.
    let name = isCustomProvider
      ? "自定义 · \(URL(string: providerEndpoint)?.host ?? "OpenAI 兼容")"
      : providerName
    // 每家一条：registry 在同一次写入里换掉同一供应商的旧配置；失败时旧配置与其 Key 原样保留。
    let form = OwlProviderRegistry.Form(
      providerID: providerID,
      displayName: name,
      endpoint: effectiveEndpoint,
      model: providerModel,
      qwenWorkspace: providerID == "qwen" ? qwenWorkspaceInput : nil)
    let change = registry.upsert(form, key: providerKeyInput)
    providers = change.profiles
    providerStatus = change.outcome.statusText
    refreshProviderKeyStates()
    guard case .added = change.outcome else { return }
    if providerID == "qwen" { qwenWorkspaceInput = OwlQwenWorkspaceSettings.apiHost() }
    fillCustomPreset()
    providerName = ""       // back to the empty 「选择 LLM 预设…」 prompt
    providerKeyInput = ""
  }

  /// 「拉取最新」: GET the provider's `/models` with the typed endpoint + key, merge into the model
  /// dropdown. Curated preset models remain the fallback if the fetch fails or returns nothing.
  private func fetchModels() {
    guard let effectiveEndpoint = prepareProviderEndpoint(),
          let endpoint = URL(string: effectiveEndpoint),
          OwlProviderRegistry.isHTTPS(endpoint) else {
      providerStatus = "端点必须是 https"; return
    }
    let probedProfile = editingProfile
    guard let key = probeKey(missing: "请先填入 API Key 再拉取", endpoint: endpoint) else { return }
    let authStyle = OwlProviderAuthHeaderStyle.bearer
    providerStatus = "拉取模型中…"
    Task { [self] in
      do {
        let models = try await OwlProviderModelList.fetch(endpoint: endpoint, apiKey: key, authStyle: authStyle)
        await MainActor.run { [self] in
          fetchedModels = models
          if providerModel.isEmpty { providerModel = availableModels.first ?? "" }
          providerStatus = models.isEmpty ? "已连接，但未解析到模型" : "拉到 \(models.count) 个模型，点右侧下拉选择"
          // 这一次 `/models` 是拿这把 Key 真的调通的 —— 记下来，行状态才敢写「已验证」。
          // 新增或换 Key 时 profile 还没存这把 Key，由 registry 在保存同一组端点 + Key 时补标。
          registry.probeSucceeded(endpoint: endpoint, key: key, editing: probedProfile)
          providers = registry.profiles
          reload()
          refreshProviderKeyStates()
        }
      } catch {
        await MainActor.run { [self] in providerStatus = "拉取失败，请检查端点与 Key" }
      }
    }
  }

  /// 「验证连通性」：拿表单里这组 端点 + 模型 + Key 真发一次最小请求。
  ///
  /// 与 `fetchModels` 共用「Key 字段为空且端点同源才读取 Keychain」的规则 —— 已配好的一家 Key 字段永远是
  /// 空的（只写不回显），不回落就等于「已存在的供应商永远验不了」。
  ///
  /// 成功也要落一次「已验证」：这是拿这把 Key 真的调通了，比 `/models` 更有说服力。
  private func checkConnectivity() {
    guard let effectiveEndpoint = prepareProviderEndpoint(),
          let endpoint = URL(string: effectiveEndpoint),
          OwlProviderRegistry.isHTTPS(endpoint) else {
      providerStatus = "端点必须是 https"; return
    }
    let model = OwlAppCore.required(.provider, "trim", ["text": providerModel]) as String
    guard !model.isEmpty else { providerStatus = "请先填模型再验证"; return }
    let probedProfile = editingProfile
    guard let key = probeKey(missing: "请先填入 API Key 再验证", endpoint: endpoint) else { return }
    let authStyle = OwlProviderAuthHeaderStyle.bearer

    providerStatus = "验证中…（\(model)）"
    Task { [self] in
      let outcome = await OwlProviderConnectivityCheck.run(
        endpoint: endpoint, providerID: providerID, model: model,
        apiKey: key, authStyle: authStyle)
      await MainActor.run { [self] in
        providerStatus = outcome.statusText
        guard outcome.isOK else { return }
        // 与 `fetchModels` 同一条。
        registry.probeSucceeded(endpoint: endpoint, key: key, editing: probedProfile)
        providers = registry.profiles
        refreshProviderKeyStates()
      }
    }
  }

  /// The key 「拉取最新」 and 「验证连通性」 send, or nil after showing why there is none.
  private func probeKey(missing: String, endpoint: URL) -> String? {
    switch registry.probeKey(editing: editingProfile, endpoint: endpoint, typedKey: providerKeyInput) {
    case let .key(key):
      return key
    case .missing:
      providerStatus = missing
    case .needsReplacementKey:
      providerStatus = OwlProviderRegistry.ProbeKey.replacementKeyPrompt
    }
    return nil
  }

  private func saveQwenWorkspaceSetting() {
    let change = registry.applyQwenWorkspace(qwenWorkspaceInput, key: qwenWorkspaceKeyInput)
    providers = change.profiles
    editingProfile = OwlSettingsActions.editingProfileAfterWorkspaceSave(
      editingProfile, profiles: change.profiles)
    providerStatus = change.outcome.statusText
    guard case .saved = change.outcome else { return }
    qwenWorkspaceKeyInput = ""
    qwenWorkspaceInput = OwlQwenWorkspaceSettings.apiHost()
    if providerID == "qwen" {
      providerEndpoint = OwlQwenWorkspaceSettings.responsesEndpoint().absoluteString
    }
  }

  private func resolvedQwenEndpoint() -> URL? {
    let value: String? = OwlAppCore.required(.provider, "resolvedWorkspace", ["input": qwenWorkspaceInput])
    return value.flatMap(URL.init(string:))
  }

  /// Qwen 的端点由 Workspace 输入生成；其他供应商仍使用原端点字段。
  private func prepareProviderEndpoint() -> String? {
    guard providerID == "qwen" else { return providerEndpoint }
    guard let endpoint = resolvedQwenEndpoint() else {
      providerStatus = "Workspace ID / API Host 格式无效。"
      return nil
    }
    providerEndpoint = endpoint.absoluteString
    return providerEndpoint
  }

  /// Load a saved provider into the form so its model / endpoint can be changed in place.
  private func beginEdit(_ profile: OwlProviderProfile) {
    editingProfile = profile
    providerID = OwlLLMProviderCatalog.formProviderID(for: profile)
    providerName = profile.displayName
    providerEndpoint = profile.endpoint.absoluteString
    if providerID == "qwen" {
      qwenWorkspaceInput = OwlQwenWorkspace.apiHost(from: profile.endpoint)
        ?? OwlQwenWorkspaceSettings.apiHost()
      providerEndpoint = resolvedQwenEndpoint()?.absoluteString ?? profile.endpoint.absoluteString
    }
    providerModel = profile.model
    providerKeyHint = OwlLLMProviderCatalog.preset(id: providerID)?.keyHint ?? ""
    providerKeyInput = ""
    fetchedModels = []
    providerStatus = "点「拉取最新」看该供应商当前有哪些模型，选好后点「保存修改」。"
  }

  private func cancelEdit() {
    editingProfile = nil
    fillCustomPreset()
    providerName = ""
    providerKeyInput = ""
    providerStatus = ""
  }

  /// Save the edited profile in place — keeps its Keychain entry unless a new key was typed.
  private func saveEdit() {
    guard let profile = editingProfile else { return }
    guard let effectiveEndpoint = prepareProviderEndpoint() else { return }
    let change = registry.replaceEndpoint(
      of: profile,
      endpoint: effectiveEndpoint,
      model: providerModel,
      key: providerKeyInput,
      qwenWorkspace: providerID == "qwen" ? qwenWorkspaceInput : nil
    )
    providers = change.profiles
    providerStatus = change.outcome.statusText
    refreshProviderKeyStates()
    if case .saved = change.outcome {
      if providerID == "qwen" { qwenWorkspaceInput = OwlQwenWorkspaceSettings.apiHost() }
      editingProfile = nil
      fillCustomPreset()
      providerName = ""
      providerKeyInput = ""
      providerStatus = change.outcome.statusText
    } else {
      editingProfile = OwlSettingsActions.providerProfileForRetry(profile, profiles: change.profiles)
    }
  }

  /// 一键从剪贴板填入 API Key（比 ⌘V / 右键更显眼，绕开菜单快捷键问题）。仍走现有的「添加并设为默认」持久化。
  private func pasteProviderKey() {
    if let text = NSPasteboard.general.string(forType: .string) {
      providerKeyInput = OwlAppCore.required(.provider, "trim", ["text": text])
    }
  }

  private func setDefaultProvider(_ profile: OwlProviderProfile) {
    let change = registry.setDefault(profile)
    providers = change.profiles
    providerStatus = change.outcome.statusText
  }

  private func deleteProvider(_ profile: OwlProviderProfile) {
    let change = registry.delete(profile)
    providers = change.profiles
    providerStatus = change.outcome.statusText
    refreshProviderKeyStates()
    // 删掉的正是正在编辑的那条 → 表单退回新增态，否则「保存修改」会写回一条已删除的 profile。
    if editingProfile?.id == profile.id {
      editingProfile = nil
      fillCustomPreset()
      providerName = ""
      providerKeyInput = ""
    }
  }

}
