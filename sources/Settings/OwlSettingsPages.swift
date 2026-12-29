import AppKit
import Observation

final class OwlAboutPage: OwlSettingsPageView {
  private let state: OwlSettingsSession
  private let host: OwlSettingsHost

  init(state: OwlSettingsSession, host: OwlSettingsHost) {
    self.state = state
    self.host = host
    super.init()
    observe()
  }

  private func observe() {
    withObservationTracking { reload() } onChange: { [weak self] in
      DispatchQueue.main.async { [weak self] in self?.observe() }
    }
  }

  private func reload() {
    var rows: [[NSView]] = []
    func infoRow(label: String, value: String, accessibilityID: String? = nil, accessibilityValue: String? = nil) {
      let text = OwlForm.label(value, accessibilityID, value: accessibilityValue ?? value)
      text.isSelectable = true
      rows.append([OwlForm.note(label), text])
    }
    infoRow(label: "法墨输入法", value: appVersionDisplay, accessibilityID: OwlAccessibilityID.About.appVersion)
    infoRow(label: "构建标识", value: appBuildIdentityDisplay, accessibilityID: OwlAccessibilityID.About.buildIdentity)
    infoRow(label: "设计与开发", value: "深圳大学法律人工智能实训实验室")
    if !state.engineVersion.isEmpty {
      infoRow(label: "水杉 Rust 引擎", value: state.engineVersion, accessibilityID: OwlAccessibilityID.About.engineVersion)
    }
    infoRow(label: "已安装方案", value: "\(state.schemas.count) 个", accessibilityID: OwlAccessibilityID.About.schemaCount, accessibilityValue: "\(state.schemas.count)")
    if !state.currentInputSourceDisplayName.isEmpty {
      infoRow(label: "当前系统输入源", value: state.currentInputSourceDisplayName, accessibilityID: OwlAccessibilityID.About.currentInputSource)
    }

    let grid = NSGridView(views: rows)
    grid.rowSpacing = 10
    grid.columnSpacing = 32
    grid.column(at: 0).width = 118
    let info = OwlForm.card("关于法墨", [grid,
      OwlForm.button("检查更新", OwlAccessibilityID.About.checkForUpdates, enabled: host.canCheckForUpdates()) { [host] in host.perform(.checkForUpdates) }
    ])
    let actions: [(String, String, OwlSettingsHost.Action)] = [
      (OwlInputMenuTitles.deploy, OwlAccessibilityID.About.deploy, .redeploy),
      (OwlInputMenuTitles.resetUserDict, OwlAccessibilityID.About.resetUserDict, .resetUserDict),
      (OwlInputMenuTitles.configFolder, OwlAccessibilityID.About.configFolder, .openDataFolder),
      (OwlInputMenuTitles.logs, OwlAccessibilityID.About.logs, .openLogFolder),
      (OwlInputMenuTitles.onboarding, OwlAccessibilityID.About.onboarding, .showOnboarding)
    ]
    var buttons: [NSView] = actions.map { title, id, action in
      OwlForm.button(title, id) { [host] in host.perform(action) }
    }
    if !state.statusMessage.isEmpty { buttons.append(OwlForm.note(state.statusMessage, OwlAccessibilityID.Settings.statusLine)) }
    displayCards([info, OwlForm.card("维护与诊断", buttons), OwlForm.card("致谢与开源许可", [
      OwlForm.note("Squirrel（鼠须管） · GPLv3"),
      OwlForm.note("水杉输入法（Metasequoia IME） · GPLv3 · Rust 引擎"),
      OwlForm.note("雾凇拼音 rime-ice（iDvel） · GPLv3 · 拼音底座"),
      OwlForm.note("极点五笔86（KyleBing） · Apache-2.0 · 五笔全套")
    ])])
  }

  private var appVersionDisplay: String {
    Self.versionDisplay(info: Bundle.main.infoDictionary)
  }

  private var appBuildIdentityDisplay: String {
    Self.buildIdentityDisplay(bundleIdentifier: Bundle.main.bundleIdentifier)
  }

  nonisolated static func versionDisplay(info: [String: Any]?) -> String {
    let short = info?["CFBundleShortVersionString"] as? String
    let build = info?["CFBundleVersion"] as? String
    switch (short, build) {
    case let (.some(version), .some(b)): return "\(version) (\(b))"
    case let (.some(version), .none): return version
    case let (.none, .some(b)): return b
    default: return "未知"
    }
  }

  nonisolated static func buildIdentityDisplay(bundleIdentifier: String?) -> String {
    bundleIdentifier?.isEmpty == false ? bundleIdentifier! : "未知"
  }

}

final class OwlDiagnosticsPage: OwlSettingsPageView {
  private var makeDefaultStatus = OwlDiagnosticsPage.makeDefaultStatusText(nil)
  private var request: Task<Void, Never>?

  override init() {
    super.init()
    displayCards([OwlForm.note("正在读取诊断…")])
    refresh()
  }

  private func refresh() {
    request?.cancel()
    let sources = OwlInstaller().owlSourceStates()
    let currentID = OwlInstaller.currentInputSourceID()
    request = Task { [weak self] in
      let snapshot = await Task.detached(priority: .utility) {
        OwlTISDiagnostics.buildReport(sources: sources, currentID: currentID)
      }.value
      if !Task.isCancelled { self?.show(snapshot) }
    }
  }

  private func show(_ report: OwlTISReport) {
    var summary: [NSView] = [
      OwlForm.label(report.summary.code ?? "全部可判定 TIS 层健康", OwlAccessibilityID.Diagnostics.summaryCode, value: report.summary.code ?? "healthy")
    ]
    if let message = report.summary.userMessage { summary.append(OwlForm.note(message)) }
    summary.append(OwlForm.note(report.summary.actionable))
    var identity: [NSView] = []
    func line(label: String, value: String) {
      let field = OwlForm.label("\(label)　\(value)")
      field.isSelectable = true
      identity.append(field)
    }
    line(label: "已安装", value: report.identity.installed ? "是" : "否")
    line(label: "Bundle ID 匹配", value: report.identity.bundleIDMatches ? "是" : "否")
    line(label: "安装路径", value: report.identity.installPath)
    line(label: "当前系统输入源", value: report.currentSourceID ?? "无")
    line(label: "数据目录", value: report.dataRoot.path)
    line(label: "数据目录存在", value: report.dataRoot.exists ? "是" : "否")
    identity.append(OwlForm.button("设为系统默认输入法", OwlAccessibilityID.Diagnostics.makeDefault,
                                    enabled: !OwlTestStorage.isEnabled) { [weak self] in
      self?.makeDefaultStatus = Self.makeDefaultStatusText(OwlInstaller().makeDefault())
      self?.refresh()
    })
    identity.append(OwlForm.note(makeDefaultStatus, OwlAccessibilityID.Diagnostics.makeDefaultStatus))
    displayCards([
      OwlForm.card("诊断概要", summary),
      OwlForm.card("六层激活诊断", report.layers.map(layerRow)),
      OwlForm.card("安装与数据", identity),
      OwlForm.card("支持", [OwlForm.row([
        OwlForm.button("刷新", OwlAccessibilityID.Diagnostics.refresh) { [weak self] in self?.refresh() },
        OwlForm.button("导出诊断包", OwlAccessibilityID.Diagnostics.exportBundle) { [weak self] in self?.exportSupportBundle(report) }
      ])])
    ])
  }

  func layerRow(_ layer: LayerResult) -> NSView {
    let title = OwlForm.label("\(Self.glyph(layer.ok))  \(Self.layerName(layer.layer))",
                              OwlAccessibilityID.Diagnostics.layerRow(layer.layer.rawValue),
                              value: layer.ok == true ? "ok" : (layer.ok == false ? "failed" : "unknown"))
    let detail = OwlForm.note(layer.detail)
    detail.isSelectable = true
    var rows: [NSView] = [title]
    if let code = layer.code { rows.append(OwlForm.label(code)) }
    return OwlForm.column(rows + [detail], spacing: 4)
  }

  nonisolated static func makeDefaultStatusText(_ result: OwlInstaller.MakeDefaultResult?) -> String {
    switch result {
    case .none:
      return "把法墨切成当前输入源，系统会记住它：下次登录自动恢复法墨。（macOS 没有「默认输入法」开关，这就是「默认」的全部含义。）"
    case .alreadyDefault(let mode):
      return "\(mode.displayName)已经是当前系统输入源，下次登录会自动恢复它。"
    case .madeDefault(let mode):
      return "已设为默认：\(mode.displayName)。下次登录会自动恢复它。"
    case .failed(let reason):
      return "未能设为默认：\(reason)"
    }
  }

  // MARK: Actions

  nonisolated static func glyph(_ result: Bool?) -> String {
    switch result {
    case .some(true): return "✓"
    case .some(false): return "✗"
    case .none: return "—"
    }
  }

  nonisolated static func layerName(_ layer: ActivationLayer) -> String {
    switch layer {
    case .register: return "注册 register"
    case .enumerate: return "枚举 enumerate"
    case .enable: return "启用 enable"
    case .select: return "选中 select"
    case .menuVisible: return "菜单可见 menuVisible"
    case .clientAttach: return "客户端连接 clientAttach"
    }
  }

  // MARK: Support bundle export

  private func exportSupportBundle(_ report: OwlTISReport) {
    let panel = NSSavePanel()
    panel.nameFieldStringValue = "owl-diagnostics.txt"
    panel.title = "导出法墨诊断支持包"
    guard panel.runModal() == .OK, let url = panel.url else { return }
    let text = Self.supportBundleText(report: report)
    try? text.write(to: url, atomically: true, encoding: .utf8)
  }

  /// Assemble the redacted support bundle: version/OS header + report JSON + recent unified logs.
  nonisolated static func supportBundleText(report: OwlTISReport) -> String {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
    let json = (try? encoder.encode(report)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
    let version = OwlAboutPage.versionDisplay(info: Bundle.main.infoDictionary)
    let system = ProcessInfo.processInfo.operatingSystemVersionString
    let raw = """
    # 法墨诊断支持包
    版本: \(version)
    系统: \(system)

    ## TIS 六层诊断 (JSON)
    \(json)

    ## 最近日志（子系统 im.owltype.inputmethod.Owltype，近 30 分钟）
    \(recentUnifiedLogs())

    \(OwlInstallSelfCheckRecord.supportBundleSection())

    \(OwlLogoutDiagnostics.supportBundleSection())
    """
    return redact(raw)
  }

  /// 脱敏：把用户主目录路径（含用户名）收敛成 ~。ponytail: 主目录是唯一 PII 面——
  /// 报告本身只含 TIS/身份/路径、无密钥；日志将来若带更多敏感字段再扩。
  nonisolated static func redact(_ text: String) -> String {
    text.replacingOccurrences(of: NSHomeDirectory(), with: "~")
  }

  /// Owltype 用统一日志（无文件日志）。窄子系统谓词 + 近 30 分钟 compact，够快、有界。
  /// 先读到 EOF 再 waitUntilExit（避免 launchctl 式管道满死锁）；输出 64KB 上界；
  /// 失败/空则给「控制台」App 指引。
  nonisolated static func recentUnifiedLogs() -> String {
    let hint = "（近 30 分钟无子系统日志。如需更多，请在「控制台」App 按子系统 im.owltype.inputmethod.Owltype 过滤导出。）"
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/log")
    process.arguments = [
      "show", "--last", "30m", "--style", "compact",
      "--predicate", "subsystem == \"im.owltype.inputmethod.Owltype\""
    ]
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = Pipe()
    do {
      try process.run()
      // Read to EOF *before* waiting — a full pipe buffer would otherwise deadlock the child.
      let data = pipe.fileHandleForReading.readDataToEndOfFile()
      process.waitUntilExit()
      let text = (String(data: data, encoding: .utf8) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
      guard !text.isEmpty else { return hint }
      return String(text.suffix(64 * 1024))
    } catch {
      return "（无法读取统一日志：\(error.localizedDescription)。请在「控制台」App 按子系统 im.owltype.inputmethod.Owltype 过滤。）"
    }
  }
}
