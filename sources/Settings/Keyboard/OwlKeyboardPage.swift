import AppKit

final class OwlKeyboardPage: OwlSettingsPageView {
  let host: OwlSettingsHost
  var keyboard: OwlKeyboardSettings { host.keyboard }
  enum Variant { case keyboard, shortcuts }
  let variant: Variant
  private var isAutoApplyingConfig = false
  weak var reverseLookup: OwlFormButton?
  let pinnedWordsCount = OwlForm.label("", OwlAccessibilityID.Shortcuts.pinnedWordsCount)
  private var applyFailure: String?
  private var fuzzyEnabledCount: Int { keyboard.fuzzySnapshot.enabledCount }
  enum KeyboardTab: String, CaseIterable {
    case scheme
    case pinyin
    case wubi
    case habits
  }

  private var keyboardTab: KeyboardTab = .scheme
  private var rerankRuntimeStatuses =
    OwlRerankRuntimeStatusRegistry.shared.snapshot()
  private var rerankStatusTimer: Timer?

  init(host: OwlSettingsHost, variant: Variant = .keyboard) {
    self.host = host
    self.variant = variant
    super.init()
    if variant == .keyboard {
      observeSettings { [weak self] in self?.reload() }
    } else {
      reload()
      observeSettings { [weak self] in
        let count = OwlPinnedWords.shared.words.count
        self?.pinnedWordsCount.stringValue = "已置顶 \(count) 个词"
        self?.pinnedWordsCount.semanticValue = "\(count)"
      }
    }
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window == nil { rerankStatusTimer?.invalidate() }
  }

  func reload() {
    rerankStatusTimer?.invalidate()
    var cards: [NSView] = []
    if let applyFailure { cards.append(OwlForm.label(applyFailure, OwlAccessibilityID.Keyboard.applyFailure)) }
    if variant == .shortcuts {
      cards += shortcuts
    } else {
      cards.append(OwlForm.segments(keyboardTab,
        options: [("方案与状态", .scheme), ("拼音设置", .pinyin), ("五笔设置", .wubi), ("标点与习惯", .habits)],
        id: OwlAccessibilityID.Keyboard.tabs, optionID: { OwlAccessibilityID.Keyboard.tab($0.rawValue) }, action: { [weak self] in
          self?.keyboardTab = $0
          self?.reload()
        }))
      switch keyboardTab {
      case .scheme:
        cards += [inputMethodCard, defaultStateCard, OwlForm.card("完整词库", [
          OwlForm.note("随包 SQLite 词库已就绪（v\(OwlRustCompatibleResources.packageVersion) · \(OwlRustCompatibleResources.configurationVersion)）",
                       OwlAccessibilityID.Keyboard.dictPackStatus, value: "ready:\(OwlRustCompatibleResources.packageVersion)")
        ])]
      case .pinyin: cards += [fuzzyCard, rerankCard]
      case .wubi: cards.append(wubiCard)
      case .habits: cards += habits
      }
    }
    displayCards(cards)
  }

  func setting(_ title: String, _ key: OwlKeyboardSwitch, _ id: String, enabled: @escaping () -> Bool = { true }) -> OwlFormButton {
    OwlForm.toggle(title, read: { [keyboard] in keyboard[key] }, id, enabled: { [weak self] in
      self?.isAutoApplyingConfig == false && enabled()
    }, action: { [weak self] in self?.setSwitch(key, $0) })
  }

  private var inputMethodCard: NSView {
    let rows = OwlInputMethod.allCases.map { method -> NSView in
      let select = OwlForm.choice(method.displayName, keyboard.inputMethod == method, OwlAccessibilityID.Keyboard.inputMethod(method.rawValue)) { [weak self] in
        guard let self else { return }
        keyboard.selectInputMethod(method, applyConfig: applyCurrentKeyboardSnapshot, onSelectSchema: host.selectSchema)
        reload()
      }
      select.isEnabled = !isAutoApplyingConfig
      let popup: OwlFormPopup
      switch method {
      case .doublePinyin:
        popup = OwlForm.popup("双拼方案", keyboard.doublePinyin, OwlDoublePinyin.allCases.map { ($0.displayName, $0) },
                              OwlAccessibilityID.Keyboard.doublePinyinPicker) { [weak self] scheme in
          guard let self else { return }
          keyboard.selectDoublePinyin(scheme, applyConfig: applyCurrentKeyboardSnapshot, onSelectSchema: host.selectSchema)
        }
        popup.alphaValue = Self.doublePinyinPickerOpacity(for: keyboard.inputMethod)
      case .wubi:
        popup = OwlForm.popup("五笔方案", keyboard.wubiScheme, OwlWubiScheme.allCases.map { ($0.displayName, $0) },
                              OwlAccessibilityID.Keyboard.wubiSchemePicker) { [weak self] scheme in
          guard let self else { return }
          keyboard.selectWubiScheme(scheme, applyConfig: applyCurrentKeyboardSnapshot, onSelectSchema: host.selectSchema)
        }
      default: return OwlForm.row([select, NSView()], equal: true)
      }
      popup.isEnabled = keyboard.inputMethod == method && !isAutoApplyingConfig
      return OwlForm.row([select, popup], equal: true)
    }
    return OwlForm.card("输入方式", rows + [OwlForm.note("拼音与双拼底座：雾凇拼音 rime-ice；五笔：极点五笔 86。")])
  }

  nonisolated static func isDoublePinyinPickerEnabled(for method: OwlInputMethod) -> Bool {
    method == .doublePinyin
  }

  nonisolated static func doublePinyinPickerOpacity(for method: OwlInputMethod) -> Double {
    isDoublePinyinPickerEnabled(for: method) ? 1 : 0.4
  }

  private var defaultStateCard: NSView {
    func picker(_ title: String, _ key: OwlKeyboardSwitch, _ live: OwlSettingsLiveOption, _ off: String, _ onLabel: String, _ id: String) -> NSView {
      OwlForm.row([OwlForm.label(title), OwlForm.popup(title, keyboard[key], [(off, false), (onLabel, true)], id) { [weak self] value in
        self?.setSwitch(key, value)
        self?.host.applyLiveOption(live, value)
      }], equal: true)
    }
    let manage = OwlForm.button("管理…", OwlAccessibilityID.Keyboard.manageAppEnglish) { [weak self] in
      guard let self else { return }
      let snapshot = keyboard.appEnglishBundleIDs
      OwlForm.sheet(OwlAppEnglishSheet(keyboard: keyboard) { [weak self] in
        guard let self else { return }
        if keyboard.appEnglishBundleIDs != snapshot { applyCurrentKeyboardSnapshot() }
        reload()
      }, in: window)
    }
    manage.value = appEnglishSummary
    return OwlForm.card("中英文与初始状态", appModeRows + [
      picker("初始中英文", .defaultAsciiMode, .defaultAsciiMode, "中文", "英文", OwlAccessibilityID.Keyboard.defaultAsciiMode),
      picker("简繁体", .traditionalOutput, .traditionalOutput, "简体", "繁体", OwlAccessibilityID.Keyboard.defaultTraditional),
      picker("全半角", .defaultFullShape, .defaultFullShape, "半角", "全角", OwlAccessibilityID.Keyboard.defaultFullShape),
      OwlForm.row([OwlForm.note("指定应用初始英文 · \(appEnglishSummary)"), manage])
    ])
  }

  private var wubiCard: NSView {
    let mode = OwlForm.segments(keyboard.wubiCandidateMode, options: OwlWubiCandidateMode.allCases.map { ($0.displayName, $0) },
                                id: OwlAccessibilityID.Keyboard.wubiCandidateMode,
                                optionID: { OwlAccessibilityID.Keyboard.wubiCandidateModeOption($0.rawValue) }, action: { [weak self] value in
      self?.persistAndApplyConfig { self?.keyboard.wubiCandidateMode = value }
    })
    return OwlForm.card("五笔", wubiLookupRows + [OwlForm.label("单字候选"), mode] + wubiCommitRows + [
      setting("空码自动清码", .wubiAutoClear, OwlAccessibilityID.Keyboard.wubiAutoClear),
      setting("` 临时英文", .wubiEnglishChannel, OwlAccessibilityID.Keyboard.wubiEnglishChannel),
      setting("记住我常用的词（个性化）", .wubiUserDictLearning, OwlAccessibilityID.Keyboard.wubiUserDictLearning)
    ])
  }

  func recorder(_ slot: OwlHotKeySlot) -> NSView {
    OwlHotKeyRecorder(slot: slot, palette: host.panel.skin.theme.palette(for: effectiveAppearance))
  }

  private var shortcuts: [NSView] {
    [
      OwlForm.card("中英文状态切换", [
        setting("使用 Shift 切换中英文", .shiftSwitchCJK, OwlAccessibilityID.Shortcuts.shiftSwitchCJK),
        setting("Caps Lock 切换西文", .goodOldCapsLock, OwlAccessibilityID.Shortcuts.goodOldCapsLock)
      ]),
      OwlForm.card("翻页与选词键", [
        setting("减号等号翻页", .pageMinusEquals, OwlAccessibilityID.Shortcuts.pageMinusEquals),
        setting("左右中括号翻页", .pageBrackets, OwlAccessibilityID.Shortcuts.pageBrackets),
        setting("逗号句号翻页", .pageCommaPeriod, OwlAccessibilityID.Shortcuts.pageCommaPeriod),
        setting("分号引号选 2/3 位", .select23Semicolon, OwlAccessibilityID.Shortcuts.select23Semicolon)
      ]),
      pinnedWordsCard,
      OwlForm.card("快捷片段", [recorder(.quickSendPanel)]),
      OwlForm.card("AI 写作面板", [recorder(.aiWritingPanel), OwlForm.note("默认快捷键为 ⌃⇧K，关闭 AI 对话面板时释放该组合键。")]),
      OwlForm.card("划词工具箱", [recorder(.selectionMenu), OwlForm.note("也可双击 ⌥（Option）唤起。")])
    ]
  }

  private var habits: [NSView] {
    [
      OwlForm.card("符号", [
        setting("中文下使用英文标点", .cjkPunctToggle, OwlAccessibilityID.Keyboard.cjkPunctToggle),
        setting("输入中文时 “/” 弹出符号选单", .slashSymbolMenu, OwlAccessibilityID.Keyboard.slashSymbolMenu),
        setting("输入中文时 “<” 弹出符号选单", .angleSymbolMenu, OwlAccessibilityID.Keyboard.angleSymbolMenu)
      ]),
      OwlForm.card("本地便捷输入", [
        OwlForm.toggle("中文与英文间加入空格", keyboard, \.cjkAlnumSpacing, OwlAccessibilityID.Keyboard.cjkAlnumSpacing)
      ] + smartPunctuationRows + [setting("成对输入", .autoPairBrackets, OwlAccessibilityID.Keyboard.autoPairBrackets)]),
      OwlForm.card("emoji 与快捷短语", [
        OwlForm.toggle("在候选中显示 emoji", read: { [keyboard] in keyboard.candidateEmojiEnabled }, OwlAccessibilityID.Keyboard.candidateEmoji, action: { [host] in
          host.keyboard.candidateEmojiEnabled = $0
          host.applyLiveOption(.emojiSuggestion, $0)
        }),
        setting("普通候选中显示快捷短语", .quickPhraseCandidates, OwlAccessibilityID.Keyboard.quickPhraseCandidates)
      ])
    ]
  }

  private var fuzzyCard: NSView {
    let open = OwlForm.button("设置模糊拼音", OwlAccessibilityID.Keyboard.fuzzyOpen, enabled: !isAutoApplyingConfig) { [weak self] in
      guard let self else { return }
      let snapshot = keyboard.fuzzySnapshot
      OwlForm.sheet(OwlFuzzySheet(keyboard: keyboard) { [weak self] in
        guard let self else { return }
        if keyboard.fuzzySnapshot != snapshot { applyKeyboardSnapshot(.fuzzy) }
        reload()
      }, in: window, size: NSSize(width: 460, height: 550))
    }
    open.value = "\(fuzzyEnabledCount)"
    return OwlForm.card("模糊拼音", [OwlForm.note("已开启 \(fuzzyEnabledCount) 项", OwlAccessibilityID.Keyboard.fuzzySummary, value: open.value), open])
  }

  private var rerankCard: NSView {
    let first = OwlForm.note("", OwlAccessibilityID.Keyboard.keyboardRerankStatus)
    let second = OwlForm.note("", OwlAccessibilityID.Keyboard.settledRerankStatus)
    func update(_ page: OwlKeyboardPage) {
      page.rerankRuntimeStatuses = OwlRerankRuntimeStatusRegistry.shared.snapshot()
      for (kind, field) in [(OwlRerankModelKind.keyboard, first), (.settled, second)] {
        field.stringValue = page.rerankStatusLine(kind)
        field.semanticValue = page.rerankStatusValue(kind)
      }
    }
    update(self)
    rerankStatusTimer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] timer in
      MainActor.assumeIsolated {
        guard let self else { timer.invalidate(); return }
        update(self)
      }
    }
    return OwlForm.card("本地轻量重排（实验）", [
      OwlForm.toggle("逐键候选重排", read: { [keyboard] in keyboard.keyboardRerankEnabled }, OwlAccessibilityID.Keyboard.keyboardRerank,
                     action: { [keyboard] in keyboard.keyboardRerankEnabled = $0 }),
      OwlForm.note("每次按键轻量排序。\(rerankResourceSummary(.keyboard))"), first,
      OwlForm.toggle("停顿候选重排", read: { [keyboard] in keyboard.settledRerankEnabled }, OwlAccessibilityID.Keyboard.settledRerank,
                     action: { [keyboard] in keyboard.settledRerankEnabled = $0 }),
      OwlForm.note("停顿 150 ms 后后台重排。\(rerankResourceSummary(.settled))"), second,
      OwlForm.note("模型来自 metasequoiaime/chinese-ime-lm model-v1，权重许可 Apache-2.0，完整 SHA-256 随模型 manifest 提供。")
    ])
  }

  private var appEnglishSummary: String {
    let ids = keyboard.appEnglishBundleIDs
    return ids.isEmpty ? "未指定应用（指定后该应用默认英文输入）" : "已指定 \(ids.count) 个应用"
  }

  private func persistAndApplyConfig(_ mutation: () -> Void) {
    guard !isAutoApplyingConfig else { return }
    mutation()
    applyCurrentKeyboardSnapshot()
  }

  /// Activate saved settings through the Rust plan. Safe options apply live; engine rebuilds
  /// and native session replacement wait for the current composition to finish.
  private func applyCurrentKeyboardSnapshot() {
    applyKeyboardSnapshot(.config)
  }

  private func applyKeyboardSnapshot(_ mode: OwlKeyboardApplyMode) {
    guard !isAutoApplyingConfig else { return }
    isAutoApplyingConfig = true

    DispatchQueue.main.async { [self] in
      do {
        let succeeded = try host.applyKeyboardSettings(mode)
        applyFailure = succeeded ? nil : Self.autoApplyStatusMessage(deploySucceeded: false)
      } catch {
        applyFailure = "应用失败，改动未生效，请查看诊断日志：\(error.localizedDescription)"
      }
      isAutoApplyingConfig = false
      reload()
    }
  }

  private func rerankResourceSummary(_ kind: OwlRerankModelKind) -> String {
    let descriptor = OwlRerankModelDescriptor.descriptor(for: kind)
    return "\(descriptor.version) · \(descriptor.license) · SHA-256 \(descriptor.sha256Prefix)…"
  }

  private func rerankStatusLine(_ kind: OwlRerankModelKind) -> String {
    guard keyboard.rerankEnabled(for: kind) else {
      return "状态：已关闭"
    }
    if let runtime = rerankRuntimeStatuses[kind] { return runtimeDescription(runtime.state) }
    return bundledStatus(kind)
  }

  private func runtimeDescription(_ state: String) -> String {
    switch state {
    case "ready":
      return "状态：已加载并完成 SHA-256 校验"
    case "loading":
      return "状态：正在后台校验并加载…"
    case "missing":
      return "状态：包内模型缺失，输入继续使用普通排序"
    case "corrupt":
      return "状态：模型校验失败，输入继续使用普通排序"
    case "oversized":
      return "状态：模型文件超出大小上限，已拒绝加载"
    case "error":
      return "状态：加载失败，输入继续使用普通排序"
    case "disabled":
      return "状态：已关闭"
    default:
      return "状态：\(state)"
    }
  }

  private func bundledStatus(_ kind: OwlRerankModelKind) -> String {
    let descriptor = OwlRerankModelDescriptor.descriptor(for: kind)
    guard let url = descriptor.url(sharedSupportURL: Bundle.main.sharedSupportURL) else {
      return "状态：应用资源目录不可用"
    }
    let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
    let size = (attributes?[.size] as? NSNumber)?.uint64Value
    guard let size else {
      return "状态：包内模型缺失"
    }
    guard size == descriptor.expectedSize else {
      return "状态：文件大小不符（\(size) bytes）"
    }
    return "状态：随包文件已就位，输入后加载"
  }

  private func rerankStatusValue(_ kind: OwlRerankModelKind) -> String {
    guard keyboard.rerankEnabled(for: kind) else { return "disabled" }
    if let runtime = rerankRuntimeStatuses[kind] { return runtime.state }
    let descriptor = OwlRerankModelDescriptor.descriptor(for: kind)
    guard let url = descriptor.url(sharedSupportURL: Bundle.main.sharedSupportURL) else { return "unavailable" }
    let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.uint64Value
    guard let size else { return "missing" }
    return size == descriptor.expectedSize ? "bundled" : "size_mismatch"
  }

  nonisolated static func autoApplyStatusMessage(deploySucceeded: Bool) -> String {
    if deploySucceeded { return "配置已生效。" }
    return "应用失败，改动未生效，请查看诊断日志。"
  }

  func setSwitch(_ toggle: OwlKeyboardSwitch, _ value: Bool) {
    let write = { [keyboard] in keyboard.set(toggle, value) }
    if toggle.row.reappliesConfiguration {
      persistAndApplyConfig(write)
    } else {
      write()
    }
    if toggle == .wubiZWildcard { reverseLookup?.refreshToggle() }
  }

}
