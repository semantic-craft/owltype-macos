import AppKit

enum OwlOnboardingMetrics {
  static let width: CGFloat = 880
  static let height: CGFloat = 580
  static let illustrationWidth: CGFloat = 340
}

/// The schemes offered on the 选方案 step (id is the real Rime `schema_id` passed to
/// `onSelectSchema`; not-installed ids no-op gracefully, like the settings switcher).
private enum OnboardingScheme: String, CaseIterable, Identifiable {
  case pinyin, wubi, shuangpin
  var id: String { rawValue }
  var name: String { self == .pinyin ? "拼音" : self == .wubi ? "五笔" : "双拼" }
  var code: String { self == .pinyin ? "rime_ice" : self == .wubi ? "wubi86_jidian" : "double_pinyin" }
  var recommended: Bool { self == .pinyin }
}

final class OwlOnboardingView: NSView {
  private let onOpenSystemSettings: () -> Void
  private let onSelectSchema: (String) -> Void
  private let onOpenInputSettings: () -> Void
  private let onFinish: () -> Void
  private let isOwltypeEnabled: () -> Bool
  private var step: Int
  private var scheme = OnboardingScheme.pinyin
  private var applying = false
  private var deployed = false
  private var owlEnabled = false
  private var timer: Timer?
  private let stepNames = ["欢迎", "词库", "启用", "选方案", "试打"]

  override var fittingSize: NSSize { NSSize(width: OwlOnboardingMetrics.width, height: OwlOnboardingMetrics.height) }

  init(onOpenSystemSettings: @escaping () -> Void, onSelectSchema: @escaping (String) -> Void,
       onOpenInputSettings: @escaping () -> Void, onFinish: @escaping () -> Void,
       isOwltypeEnabled: @escaping () -> Bool = { false }, initialStep: Int = 0) {
    self.onOpenSystemSettings = onOpenSystemSettings
    self.onSelectSchema = onSelectSchema
    self.onOpenInputSettings = onOpenInputSettings
    self.onFinish = onFinish
    self.isOwltypeEnabled = isOwltypeEnabled
    step = min(4, max(0, initialStep))
    super.init(frame: NSRect(x: 0, y: 0, width: OwlOnboardingMetrics.width, height: OwlOnboardingMetrics.height))
    reload()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  private var title: String {
    ["欢迎使用法墨", "完整词库", "启用法墨输入法", "选择输入方案", "试打一下"][step]
  }
  private var desc: String {
    [
      "现代、本地、为简体中文而生的开源输入法 —— 由水杉 Rust 引擎驱动，词库与按键都在你掌心。",
      "拼音、双拼、五笔与英文词库及语言模型均已随安装包本地预置，无需联网下载，开箱即用。",
      "打开「系统设置 → 键盘 → 输入法」，在列表中勾选「法墨」即可。点下方按钮可直达设置面板。",
      "挑一个方案先用起来，随时能在设置里增删与切换。推荐从拼音开始。",
      "切换到法墨输入法，在下面打出第一句，确认输入已经正常。"
    ][step]
  }

  private func advance() {
    if step == 4 { onFinish(); return }
    if step == 2 && !owlEnabled {
      onOpenSystemSettings()
    } else if step == 3 && !deployed {
      guard !applying else { return }
      applying = true
      reload()
      onSelectSchema(scheme.code)
      DispatchQueue.main.asyncAfter(deadline: .now() + 1.05) { [weak self] in
        guard let self else { return }
        applying = false
        deployed = true
        if step == 3 { reload() }
      }
      return
    } else {
      step += 1
    }
    reload()
  }

  private func reload() {
    timer?.invalidate()
    subviews.forEach { $0.removeFromSuperview() }
    owlEnabled = isOwltypeEnabled()
    let progress = OwlForm.note(stepNames.joined(separator: "   ›   "), OwlAccessibilityID.Onboarding.stepper,
                                value: "\(step + 1)/5:\(stepNames[step])")
    let heading = OwlForm.label(title)
    heading.font = .systemFont(ofSize: 28, weight: .bold)
    let applyTitle = applying ? "应用中…" : (deployed ? "下一步" : "应用配置")
    let names = ["开始", "下一步", owlEnabled ? "继续" : "去启用", applyTitle, "开始使用"]
    let primary = OwlForm.button(names[step], OwlAccessibilityID.Onboarding.primaryButton, enabled: step != 4 && !(step == 3 && applying)) { [weak self] in self?.advance() }
    primary.value = names[step]
    primary.controlSize = .large
    primary.bezelColor = .controlAccentColor
    let later = OwlForm.button("稍后再试", OwlAccessibilityID.Onboarding.tryLaterButton, action: onFinish)
    var items: [NSView] = [progress, heading, OwlForm.label(desc)]
    switch step {
    case 0:
      items.append(OwlForm.card("本地运行 · 隐私优先", [OwlForm.note("水杉 Rust 引擎")]))
    case 1:
      items.append(OwlForm.card("完整词库已随包预置", [OwlForm.note("SQLite · v\(OwlRustCompatibleResources.packageVersion)")]))
    case 2:
      items.append(OwlForm.card("系统设置  ›  键盘  ›  输入法  ›  法墨", [
        OwlForm.label(owlEnabled ? "已启用" : "未启用", OwlAccessibilityID.Onboarding.enableStatus, value: owlEnabled ? "enabled" : "disabled"),
        OwlForm.button("重新检查", OwlAccessibilityID.Onboarding.recheckEnabled) { [weak self] in self?.reload() },
        OwlForm.note("若 macOS 弹出确认框，请点 Allow。若右上角已显示法墨但不能打字，请先移除法墨，再重新添加。")
      ]))
    case 3:
      items.append(OwlForm.row(OnboardingScheme.allCases.map { item in
        let button = OwlForm.choice(item.name + (item.recommended ? " · 推荐" : ""), item == scheme,
                                    OwlAccessibilityID.Onboarding.schemeCard(item.code)) { [weak self] in
          self?.scheme = item
          self?.reload()
        }
        button.setAccessibilityLabel("\(item.name) \(item.code)\(item.recommended ? " 推荐" : "")")
        button.isEnabled = !applying && !deployed
        button.controlSize = .large
        return button
      }, equal: true))
      if applying {
        let progress = NSProgressIndicator()
        progress.style = .bar
        progress.startAnimation(nil)
        items.append(progress)
      } else if deployed {
        items.append(OwlForm.note("配置已应用"))
      }
      items.append(OwlForm.button("在设置中管理方案 ›", OwlAccessibilityID.Onboarding.openInputSettings, action: onOpenInputSettings))
    default:
      items.append(practice(primary: primary, later: later))
    }
    var buttons: [NSView] = [primary]
    if step > 0 {
      buttons.append(OwlForm.button("上一步", OwlAccessibilityID.Onboarding.backButton) { [weak self] in
        self?.step -= 1
        self?.reload()
      })
    }
    buttons.append(NSView())
    buttons.append(step == 4 ? later : OwlForm.button("跳过", OwlAccessibilityID.Onboarding.skipButton, action: onFinish))
    let content = OwlForm.column(items + [NSView(), OwlForm.row(buttons)], spacing: 18)
    let symbol = ["keyboard", "books.vertical", "switch.2", "character.book.closed", "pencil.and.outline"][step]
    let illustration = NSImageView(image: NSImage(systemSymbolName: symbol, accessibilityDescription: nil) ?? NSImage())
    illustration.symbolConfiguration = .init(pointSize: 90, weight: .light)
    illustration.contentTintColor = OwlCandidateTheme.shenda.palette(for: effectiveAppearance).accent
    illustration.wantsLayer = true
    illustration.layer?.backgroundColor = illustration.contentTintColor?.withAlphaComponent(0.09).cgColor
    for view in [illustration, content] as [NSView] {
      view.translatesAutoresizingMaskIntoConstraints = false
      addSubview(view)
    }
    NSLayoutConstraint.activate([
      illustration.leadingAnchor.constraint(equalTo: leadingAnchor),
      illustration.topAnchor.constraint(equalTo: topAnchor),
      illustration.bottomAnchor.constraint(equalTo: bottomAnchor),
      illustration.widthAnchor.constraint(equalToConstant: OwlOnboardingMetrics.illustrationWidth),
      content.leadingAnchor.constraint(equalTo: illustration.trailingAnchor, constant: 32),
      content.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -32),
      content.topAnchor.constraint(equalTo: topAnchor, constant: 36),
      content.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -36)
    ])
  }

  private func practice(primary: NSButton, later: NSButton) -> NSView {
    let source = OwlForm.note("", OwlAccessibilityID.Onboarding.practiceSourceStatus)
    let result = OwlForm.note("等待手动输入完整句子；粘贴不计入", OwlAccessibilityID.Onboarding.practiceResult, value: "incomplete")
    let field = OwlPracticeField.make { _, complete, hint in
      result.stringValue = complete ? "试打成功，可以开始使用了" : (hint ?? "等待手动输入完整句子；粘贴不计入")
      result.semanticValue = complete ? "complete" : "incomplete"
      primary.isEnabled = complete
      later.isHidden = complete
    }
    field.heightAnchor.constraint(equalToConstant: 90).isActive = true
    let poll = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak source] timer in
      MainActor.assumeIsolated {
        guard let source else { timer.invalidate(); return }
        let active = OwlInstaller.InputMode(rawValue: OwlInstaller.currentInputSourceID() ?? "") != nil
        source.stringValue = active ? "当前已选中法墨" : "请从菜单栏切换到法墨"
        source.semanticValue = active ? "owltype" : "other"
      }
    }
    timer = poll
    poll.fire()
    return OwlForm.column([OwlForm.label(OwlPracticeProof.target), field, source, result,
      OwlForm.button("清空重试", OwlAccessibilityID.Onboarding.practiceReset) { [weak self] in self?.reload() }
    ])
  }
}
