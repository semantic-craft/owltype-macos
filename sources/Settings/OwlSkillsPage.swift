import Foundation
import AppKit
import ApplicationServices
import Combine
import CoreGraphics
import Darwin

struct OwlAccessibilityProbePayload: Codable, Sendable, Equatable {
  let schema: String
  let bundleID: String
  let pid: Int32
  let osVersion: String
  let axState: String
  let processTrusted: Bool
  let allAppsTrusted: Bool?
  let postEventAccess: Bool
  let inputMonitoring: Bool
  let paneTitle: String

  enum CodingKeys: String, CodingKey {
    case schema
    case bundleID = "bundle_id"
    case pid
    case osVersion = "os_version"
    case axState = "ax_state"
    case processTrusted = "process_trusted"
    case allAppsTrusted = "all_apps_trusted"
    case postEventAccess = "post_event_access"
    case inputMonitoring = "input_monitoring"
    case paneTitle = "pane_title"
  }
}

private struct OwlAccessibilityTrustSnapshot {
  let state: OwlAccessibilitySettings.State
  let processTrusted: Bool
  let allAppsTrusted: Bool?
  let postEventTrusted: Bool
}

enum OwlAccessibilitySettings {
  enum State: String, Codable, Sendable, Equatable {
    case granted
    case needsRestart = "needs_restart"
    case limited
    case denied
  }

  typealias ProbePayload = OwlAccessibilityProbePayload

  private static let securityPrivacyAppexPath =
    "/System/Library/ExtensionKit/Extensions/SecurityPrivacyExtension.appex"
  private static let modernSettingsURLString =
    "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
  private static let legacySettingsURLString =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"

  static func parseOSVersion(_ raw: String) -> OperatingSystemVersion? {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }
    let parts = trimmed.split(separator: ".").map(String.init)
    guard let major = parts.first.flatMap(Int.init), major > 0 else { return nil }
    let minor = parts.count > 1 ? (Int(parts[1]) ?? 0) : 0
    let patch = parts.count > 2 ? (Int(parts[2]) ?? 0) : 0
    return OperatingSystemVersion(majorVersion: major, minorVersion: minor, patchVersion: patch)
  }

  static func currentOSVersion(
    environment: [String: String] = ProcessInfo.processInfo.environment
  ) -> OperatingSystemVersion {
    if let override = environment["MACOS_PERM_OS_VERSION"],
       let parsed = parseOSVersion(override) {
      return parsed
    }
    return ProcessInfo.processInfo.operatingSystemVersion
  }

  static func formatOSVersion(_ version: OperatingSystemVersion) -> String {
    "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)"
  }

  static func isMacOS270OrLater(_ version: OperatingSystemVersion = currentOSVersion()) -> Bool {
    version.majorVersion >= 27
  }

  static func isMacOS273OrLater(_ version: OperatingSystemVersion = currentOSVersion()) -> Bool {
    version.majorVersion > 27 || (version.majorVersion == 27 && version.minorVersion >= 3)
  }

  private static func loadCFStringSymbol(_ symbolName: String) -> String? {
    let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
    guard let sym = dlsym(rtldDefault, symbolName) else { return nil }
    let ref = sym.assumingMemoryBound(to: Optional<Unmanaged<CFString>>.self).pointee
    return ref?.takeUnretainedValue() as String?
  }

  static func targetBundleOptionKey() -> String? {
    loadCFStringSymbol("kAXTrustedCheckOptionTargetBundleIdentifier")
  }

  static func targetAllApplicationsValue() -> String {
    loadCFStringSymbol("kAXTrustedCheckTargetAllApplications") ?? "*"
  }

  /// 纯函数评估 macOS 27.3+ 四态权限（granted / needs_restart / limited / denied）。
  static func evaluateState(
    osVersion: OperatingSystemVersion,
    processTrusted: Bool,
    allAppsTrusted: Bool?,
    postEventTrusted: Bool
  ) -> State {
    if isMacOS273OrLater(osVersion) {
      let globalTrusted = allAppsTrusted ?? (processTrusted && postEventTrusted)
      if globalTrusted {
        return postEventTrusted ? .granted : .needsRestart
      }
      return processTrusted ? .limited : .denied
    }
    if isMacOS270OrLater(osVersion) {
      guard processTrusted else { return .denied }
      return postEventTrusted ? .granted : .needsRestart
    }
    return processTrusted ? .granted : .denied
  }

  /// 查询当前进程的完整四态辅助功能 / 系统保护覆盖状态（静默查询，绝不弹窗）。
  static func currentState(osVersion: OperatingSystemVersion = currentOSVersion()) -> State {
    queryTrustSnapshot(osVersion: osVersion).state
  }

  private static func queryTrustSnapshot(
    osVersion: OperatingSystemVersion = currentOSVersion()
  ) -> OwlAccessibilityTrustSnapshot {
    let processTrusted = AXIsProcessTrusted()
    var allAppsTrusted: Bool?
    if isMacOS273OrLater(osVersion), let targetKey = targetBundleOptionKey() {
      let checkDict = [targetKey: targetAllApplicationsValue()] as CFDictionary
      allAppsTrusted = AXIsProcessTrustedWithOptions(checkDict)
    }
    let postEventTrusted = CGPreflightPostEventAccess()
    let state = evaluateState(
      osVersion: osVersion,
      processTrusted: processTrusted,
      allAppsTrusted: allAppsTrusted,
      postEventTrusted: postEventTrusted
    )
    return OwlAccessibilityTrustSnapshot(
      state: state,
      processTrusted: processTrusted,
      allAppsTrusted: allAppsTrusted,
      postEventTrusted: postEventTrusted
    )
  }

  /// 当前进程是否已完整就绪（四态 == .granted，含 CGEvent 通道生效）。
  static var isTrusted: Bool { currentState() == .granted }

  /// 校验当前进程是否获准读取指定宿主 App 的辅助功能树，避免 macOS 27.3+ 下仅授权了无关单 App 时误判放行。
  static func isTargetTrusted(
    bundleIdentifier: String?,
    osVersion: OperatingSystemVersion = currentOSVersion(),
    processTrusted: () -> Bool = { AXIsProcessTrusted() },
    targetChecker: ((String) -> Bool)? = nil
  ) -> Bool {
    guard isMacOS273OrLater(osVersion) else {
      return processTrusted()
    }
    let trimmed = bundleIdentifier?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let targetValue = trimmed.isEmpty ? targetAllApplicationsValue() : trimmed
    if let targetChecker {
      return targetChecker(targetValue)
    }
    guard let targetKey = targetBundleOptionKey() else {
      return processTrusted() && CGPreflightPostEventAccess()
    }
    let checkDict = [targetKey: targetValue] as CFDictionary
    return AXIsProcessTrustedWithOptions(checkDict)
  }

  static func systemSettingsPreferredLanguages(
    environment: [String: String] = ProcessInfo.processInfo.environment
  ) -> [String] {
    if let rawOverride = environment["MACOS_PERM_LOCALE"]?.trimmingCharacters(in: .whitespacesAndNewlines),
       !rawOverride.isEmpty {
      let items = rawOverride
        .split(separator: ",")
        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        .filter { !$0.isEmpty }
      if !items.isEmpty { return items }
    }
    let settingsAppID = "com.apple.systempreferences" as CFString
    if let langs = CFPreferencesCopyAppValue("AppleLanguages" as CFString, settingsAppID) as? [String] {
      let cleaned = langs.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
      if !cleaned.isEmpty { return cleaned }
    }
    if let globalLangs = CFPreferencesCopyAppValue("AppleLanguages" as CFString, kCFPreferencesAnyApplication) as? [String] {
      let cleaned = globalLangs.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
      if !cleaned.isEmpty { return cleaned }
    }
    let preferred = Locale.preferredLanguages
    return preferred.isEmpty ? ["en-US"] : preferred
  }

  private static func chineseLocaleCandidate(for lower: String, keyMap: [String: String]) -> String? {
    if lower.hasPrefix("zh_hans") || ["zh", "zh_cn", "zh_sg"].contains(lower) {
      return keyMap["zh_cn"]
    }
    if lower.hasPrefix("zh_hant_hk") || lower.hasPrefix("zh_hant_mo") || lower == "zh_hk" {
      return keyMap["zh_hk"] ?? keyMap["zh_tw"]
    }
    if lower.hasPrefix("zh_hant") || lower == "zh_tw" {
      return keyMap["zh_tw"] ?? keyMap["zh_hk"]
    }
    return nil
  }

  static func matchLoctableLocale(preferredLanguages: [String], availableKeys: [String]) -> String {
    let keyMap = Dictionary(uniqueKeysWithValues: availableKeys.map { ($0.lowercased(), $0) })
    for raw in preferredLanguages {
      let norm = raw.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "-", with: "_")
      guard !norm.isEmpty else { continue }
      let lower = norm.lowercased()
      if let exact = keyMap[lower] ?? chineseLocaleCandidate(for: lower, keyMap: keyMap) {
        return exact
      }
      let parts = lower.split(separator: "_").map(String.init)
      if parts.count >= 2, let first = parts.first, let last = parts.last,
         let regionHit = keyMap["\(first)_\(last)"] {
        return regionHit
      }
      if let first = parts.first, let baseHit = keyMap[first] {
        return baseHit
      }
    }
    return keyMap["en"] ?? "en"
  }

  private static func loadLoctableStrings(appexPath: String) -> [String: [String: String]] {
    let loctableURL = URL(fileURLWithPath: appexPath)
      .appendingPathComponent("Contents/Resources/Localizable.loctable")
    guard let data = try? Data(contentsOf: loctableURL),
          let raw = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any]
    else { return [:] }
    var tables: [String: [String: String]] = [:]
    for (localeKey, value) in raw where localeKey != "LocProvenance" {
      guard let dict = value as? [String: Any] else { continue }
      tables[localeKey] = dict.compactMapValues { $0 as? String }
    }
    return tables
  }

  static func resolvedPaneTitle(
    osVersion: OperatingSystemVersion = currentOSVersion(),
    preferredLanguages: [String]? = nil,
    appexPath: String = securityPrivacyAppexPath
  ) -> String {
    let langs = preferredLanguages ?? systemSettingsPreferredLanguages()
    let tables = loadLoctableStrings(appexPath: appexPath)
    let available = tables.isEmpty ? ["en", "zh_CN", "zh_TW"] : Array(tables.keys)
    let localeKey = matchLoctableLocale(preferredLanguages: langs, availableKeys: available)
    let isTrad = localeKey == "zh_TW" || localeKey == "zh_HK"
    let isSimp = localeKey == "zh_CN"
    let table = tables[localeKey] ?? [:]

    if isMacOS273OrLater(osVersion) {
      if table["ACCESSIBILITY_BYPASS_ALLOW"] != nil,
         let live = table["ACCESSIBILITY"]?.trimmingCharacters(in: .whitespacesAndNewlines),
         !live.isEmpty {
        return live
      }
      return isTrad ? "覆蓋系統與App防護" : (isSimp ? "系统与App保护覆盖" : "System & App Protection Override")
    }
    if isMacOS270OrLater(osVersion) {
      return (isSimp || isTrad) ? "设备控制与数据访问" : "Device Control and Data Access"
    }
    if let live = table["ACCESSIBILITY_APPS"]?.trimmingCharacters(in: .whitespacesAndNewlines), !live.isEmpty {
      return live
    }
    return isTrad ? "輔助使用" : (isSimp ? "辅助功能" : "Accessibility")
  }

  static func settingsCandidateURLs(
    osVersion: OperatingSystemVersion = currentOSVersion()
  ) -> [URL] {
    let modern = URL(string: modernSettingsURLString)
    let legacy = URL(string: legacySettingsURLString)
    if isMacOS270OrLater(osVersion) {
      return [modern, legacy].compactMap { $0 }
    }
    return [legacy].compactMap { $0 }
  }

  /// 主动申请授权并预热 macOS 27.3+「最近请求 (Recently Requested)」列表。
  /// 在用户开启划词工具箱或点击前往授权时调用；在 27.3+ 下附带全局目标 `*` 请求覆盖系统保护。
  static func request() {
    let osVer = currentOSVersion()
    let state = currentState(osVersion: osVer)
    guard state == .denied || state == .limited else { return }
    let promptKey = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
    var dict: [String: Any] = [promptKey: true]
    if isMacOS273OrLater(osVer), let targetKey = targetBundleOptionKey() {
      dict[targetKey] = targetAllApplicationsValue()
    }
    _ = AXIsProcessTrustedWithOptions(dict as CFDictionary)
  }

  static func open() {
    let osVer = currentOSVersion()
    let state = currentState(osVersion: osVer)
    if state == .denied || state == .limited {
      request()
    }
    for url in settingsCandidateURLs(osVersion: osVer) where NSWorkspace.shared.open(url) {
      break
    }
  }

  /// 重启当前法墨进程以刷新 macOS 按 PID 缓存的 `CGPreflightPostEventAccess()` 拒绝态。
  /// 测试宿主下默认跳过，避免中断 XCTest 进程；可通过闭包注入单测。
  @discardableResult
  static func relaunchForFreshEventAccess(
    bundleURL: URL = Bundle.main.bundleURL,
    isTestMode: Bool = OwlTestStorage.isEnabled,
    spawnRelaunch: (URL) -> Bool = { targetURL in
      let task = Process()
      task.executableURL = URL(fileURLWithPath: "/bin/sh")
      task.arguments = ["-c", "sleep 0.4 && /usr/bin/open -g \"$1\"", "owltype-relaunch", targetURL.path]
      do {
        try task.run()
        return true
      } catch {
        return false
      }
    },
    terminate: () -> Void = { NSApp.terminate(nil) }
  ) -> Bool {
    guard !isTestMode else { return false }
    guard spawnRelaunch(bundleURL) else { return false }
    terminate()
    return true
  }

  /// 供 `macos-perm` 非激活早退探测调用：`--macos-perm-probe <out.json> [--prompt]`。
  static func runMacOSPermProbe(
    arguments: [String],
    environment: [String: String] = ProcessInfo.processInfo.environment
  ) -> Int32 {
    let filtered = arguments.filter { !$0.hasPrefix("-psn_") }
    var outputPath: String?
    var shouldPrompt = false
    var idx = 1
    while idx < filtered.count {
      let arg = filtered[idx]
      if arg == "--macos-perm-probe" {
        guard idx + 1 < filtered.count else {
          fputs("Owltype: --macos-perm-probe requires an output file path\n", stderr)
          return 2
        }
        let candidate = filtered[idx + 1].trimmingCharacters(in: .whitespacesAndNewlines)
        guard !candidate.isEmpty, !candidate.hasPrefix("-") else {
          fputs("Owltype: invalid --macos-perm-probe output path\n", stderr)
          return 2
        }
        outputPath = candidate
        idx += 2
      } else if arg == "--prompt" {
        shouldPrompt = true
        idx += 1
      } else {
        fputs("Owltype: unsupported flag with --macos-perm-probe: \(arg)\n", stderr)
        return 2
      }
    }
    guard let outputPath else {
      fputs("Owltype: missing --macos-perm-probe output path\n", stderr)
      return 2
    }

    let osVer = currentOSVersion(environment: environment)
    if shouldPrompt {
      let initial = currentState(osVersion: osVer)
      if initial == .denied || initial == .limited {
        let promptKey = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        var dict: [String: Any] = [promptKey: true]
        if isMacOS273OrLater(osVer), let targetKey = targetBundleOptionKey() {
          dict[targetKey] = targetAllApplicationsValue()
        }
        _ = AXIsProcessTrustedWithOptions(dict as CFDictionary)
      }
    }

    let snap = queryTrustSnapshot(osVersion: osVer)
    let langs = systemSettingsPreferredLanguages(environment: environment)
    let payload = ProbePayload(
      schema: "macos-perm-probe-v1",
      bundleID: Bundle.main.bundleIdentifier ?? "im.owltype.inputmethod.Owltype",
      pid: getpid(),
      osVersion: formatOSVersion(osVer),
      axState: snap.state.rawValue,
      processTrusted: snap.processTrusted,
      allAppsTrusted: snap.allAppsTrusted,
      postEventAccess: snap.postEventTrusted,
      inputMonitoring: CGPreflightListenEventAccess(),
      paneTitle: resolvedPaneTitle(osVersion: osVer, preferredLanguages: langs)
    )

    let outURL = URL(fileURLWithPath: outputPath)
    do {
      try FileManager.default.createDirectory(
        at: outURL.deletingLastPathComponent(),
        withIntermediateDirectories: true
      )
      let encoder = JSONEncoder()
      encoder.outputFormatting = .sortedKeys
      let data = try encoder.encode(payload)
      try data.write(to: outURL, options: .atomic)
      return 0
    } catch {
      fputs("Owltype: failed writing perm probe output: \(error)\n", stderr)
      return 1
    }
  }
}

// MARK: - 划词工具箱页

/// Selection-menu skill platform. This page only writes preferences and opens the
/// macOS Accessibility / System & App Protection Override pane; runtime coordinators own checks.
final class OwlSkillsPage: OwlSettingsPageView {
  private let host: OwlSettingsHost
  private var accessibilityState = OwlAccessibilitySettings.currentState()

  init(host: OwlSettingsHost) {
    self.host = host
    super.init()
    NotificationCenter.default.addObserver(self, selector: #selector(refresh), name: NSApplication.didBecomeActiveNotification, object: nil)
    reload()
  }

  @objc private func refresh() {
    accessibilityState = OwlAccessibilitySettings.currentState()
    reload()
  }

  private var permissionBadgeSymbol: String {
    switch accessibilityState {
    case .granted: return "checkmark.circle.fill"
    case .needsRestart: return "arrow.clockwise.circle.fill"
    case .limited: return "exclamationmark.shield.fill"
    case .denied: return "exclamationmark.triangle.fill"
    }
  }

  private var permissionBadgeTitle: String {
    switch accessibilityState {
    case .granted: return "已授权"
    case .needsRestart: return "已授权 · 点此重启生效"
    case .limited: return "范围受限 · 去升级"
    case .denied: return "未授权 · 去授权"
    }
  }

  private var permissionSubtitle: String {
    let paneTitle = OwlAccessibilitySettings.resolvedPaneTitle()
    switch accessibilityState {
    case .granted:
      return "划词工具箱与跨宿主全局热键已获完整授权（系统设置 → \(paneTitle)）。点右侧按钮可随时查看权限设置。"
    case .needsRestart:
      return "系统设置（\(paneTitle)）已完成授权，但当前运行进程的事件通道缓存尚未刷新：点右侧按钮重启法墨进程（或注销重登）即可使跨宿主热键与写回立即生效。"
    case .limited:
      return "当前仅获部分单应用授权（Choose Apps），全局热键与跨应用选区读取仍受限。点右侧按钮打开「\(paneTitle)」，将法墨切换为「覆盖系统保护 / Override System Protections」。"
    case .denied:
      return "划词工具箱需要读取当前选区。开启工具箱时会预热授权请求；请点右侧按钮打开系统设置「\(paneTitle)」完成授权，切回本窗口即自动更新。"
    }
  }

  private func reload() {
    let permission = OwlForm.button(permissionBadgeTitle, OwlAccessibilityID.Skills.accessibilityPermission) { [weak self] in
      if self?.accessibilityState == .needsRestart {
        OwlAccessibilitySettings.relaunchForFreshEventAccess()
      } else {
        OwlAccessibilitySettings.open()
      }
    }
    permission.image = NSImage(systemSymbolName: permissionBadgeSymbol, accessibilityDescription: nil)
    permission.imagePosition = .imageLeading
    permission.setAccessibilityLabel(accessibilityState == .granted ? "辅助功能已授权，点此打开权限设置" : "辅助功能未授权，点此前往授权")
    permission.value = accessibilityState == .granted ? "trusted" : "untrusted"
    let selection = OwlForm.card("启用与权限", [
      OwlForm.toggle("启用划词工具箱", host.skills.isEnabled, OwlAccessibilityID.Skills.selectionMenuEnabled) { [host] in
        host.skills.isEnabled = $0
        if $0 { host.perform(.requestAccessibility) }
      },
      OwlForm.note("选中文字后快速双击 ⌥（Option）键呼出工具箱。关闭后仍可用录制的快捷键呼出。"),
      OwlForm.row([OwlForm.label("辅助功能权限"), permission]), OwlForm.note(permissionSubtitle)
    ])
    let cloud = OwlForm.card("云端 AI（全局）", [
      OwlForm.toggle("启用云端 AI", host.ai.cloudEnabled, OwlAccessibilityID.Skills.cloudEnabled) { [weak self, host] in
        host.ai.cloudEnabled = $0
        self?.reload()
      },
      OwlForm.note("关闭后工具箱和全部内置技能停用。主动使用划词技能会发送所选文本，任意提问会发送输入的问题。主候选始终由本地水杉引擎计算。")
    ])
    let skills = OwlForm.card("内置技能", [
      OwlForm.toggle("任意提问", host.skills.askEnabled, OwlAccessibilityID.Skills.askAnything, enabled: host.ai.cloudEnabled) { [host] in host.skills.askEnabled = $0 },
      OwlForm.note("全部技能的兜底，也是工具箱的输入框：对选中文本直接下指令（改写、排版、拟回复…）或提问；只回结果、一键复制，不改动原文"),
      OwlForm.toggle("来源核验", host.skills.sourceVerificationEnabled, OwlAccessibilityID.Skills.sourceVerification, enabled: host.ai.cloudEnabled) { [host] in
        host.skills.sourceVerificationEnabled = $0
      },
      OwlForm.note("选中引文或法条，核验来源与版本是否一致"),
      OwlForm.toggle("辅助检索", host.skills.researchAssistEnabled, OwlAccessibilityID.Skills.researchAssist, enabled: host.ai.cloudEnabled) { [host] in host.skills.researchAssistEnabled = $0 },
      OwlForm.note("选中关键词，生成检索式与可查线索"),
      OwlForm.toggle("规范排版", host.skills.publishFormattingEnabled, OwlAccessibilityID.Skills.publishFormatting, enabled: host.ai.cloudEnabled) { [host] in host.skills.publishFormattingEnabled = $0 },
      OwlForm.note("选中从 PDF/网页复制的中文，修正冗余换行、引号与全半角，规范为大陆出版排版；内容一字不改"),
      OwlForm.toggle("划词翻译", host.skills.translationEnabled, OwlAccessibilityID.Skills.translation, enabled: host.ai.cloudEnabled) { [host] in host.skills.translationEnabled = $0 },
      OwlForm.note("选中文本，意译成中/英，结果在窗口显示、可复制，不改动原文"),
      OwlForm.toggle("润色", host.skills.polishEnabled, OwlAccessibilityID.Skills.polish, enabled: host.ai.cloudEnabled) { [host] in host.skills.polishEnabled = $0 },
      OwlForm.note("选中文本，AI 改写一版并直接替换原文；宿主不允许替换时改为复制到剪贴板"),
      OwlForm.toggle("提示词优化", host.skills.promptOptimizeEnabled, OwlAccessibilityID.Skills.promptOptimize, enabled: host.ai.cloudEnabled) { [host] in host.skills.promptOptimizeEnabled = $0 },
      OwlForm.note("选中写给 AI 的草稿提示词，改写成结构化提示词：补齐意图、目标、约束、产出形态，并按语义加上成对 XML 标签；预览确认后替换原文。用系统听写口述出草稿后选中即可"),
      OwlForm.toggle("任务书", host.skills.goalBriefEnabled, OwlAccessibilityID.Skills.goalBrief, enabled: host.ai.cloudEnabled) { [host] in host.skills.goalBriefEnabled = $0 },
      OwlForm.note("选中口述的模糊需求，按「目标七问」整理成 AI Agent 可独立执行的目标任务书：目的、完成态、证据、反作弊、边界、取舍逐节补齐，说不清的列进「未知」待你裁决；预览确认后替换原文")
    ])
    displayCards([selection, cloud, skills])
  }
}
