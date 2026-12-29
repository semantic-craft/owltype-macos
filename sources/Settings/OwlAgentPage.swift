//
//  OwlAgentPage.swift
//  Owltype
//
//  设置 → Agent 接入 (#208): the switch, which templates agents may read, the configuration a
//  user pastes into Antigravity CLI or Grok Build, and the redacted call log. `OwlAgentSettings` holds the logic so
//  tests can drive it without the view.
//

import AppKit
import Combine

enum OwlAgentSettings {
  static func helperPath(bundle: Bundle = .main) -> String {
    bundle.bundleURL.appendingPathComponent("Contents/Helpers/owltype-mcp").path
  }

  struct CliConfig: Decodable {
    let agyCommand: String
    let grokCommand: String
    let grokConfig: String
    let cliInstallUserCommand: String
    let cliInstallSystemCommand: String
  }

  enum CLIInstallError: LocalizedError, Equatable {
    case helperMissing(String)
    case targetIsDirectory(String)
    case conflictExistingFile(String)

    var errorDescription: String? {
      switch self {
      case .helperMissing(let path):
        return "未找到法墨命令行工具：\(path)"
      case .targetIsDirectory(let path):
        return "目标路径是目录，无法安装：\(path)"
      case .conflictExistingFile(let path):
        return "目标位置已有同名文件，已保留原文件：\(path)"
      }
    }
  }

  struct CLIInstallOutcome: Equatable {
    let installedPath: String
    let targetPath: String
    let alreadyLinked: Bool
    let onPath: Bool
  }

  static func defaultUserCLIBinDirectory() -> URL {
    if OwlTestStorage.isEnabled {
      return OwlApp.userDir.appendingPathComponent("local-bin", isDirectory: true)
    }
    return FileManager.default.homeDirectoryForCurrentUser
      .appendingPathComponent(".local/bin", isDirectory: true)
  }

  static func bridgeStatusValue(
    enabled: Bool,
    isIsolatedTestMode: Bool = OwlTestStorage.isEnabled,
    isLiveBridgeRunning: Bool = !OwlTestStorage.isEnabled && OwlAgentAccess.shared.bridge != nil
  ) -> String {
    guard enabled else { return "disabled" }
    if isIsolatedTestMode { return "listening" }
    return isLiveBridgeRunning ? "listening" : "disabled"
  }

  static func isUserCLIInstalled(
    helperPath: String = helperPath(),
    binDirectory: URL = defaultUserCLIBinDirectory()
  ) -> Bool {
    let targetPath = URL(fileURLWithPath: helperPath).resolvingSymlinksInPath().standardizedFileURL.path
    let installedURL = binDirectory.appendingPathComponent("owltype")
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: installedURL.path),
          (attrs[.type] as? FileAttributeType) == .typeSymbolicLink,
          let destination = try? FileManager.default.destinationOfSymbolicLink(atPath: installedURL.path) else {
      return false
    }
    if destination == targetPath { return true }
    guard FileManager.default.fileExists(atPath: installedURL.path) else { return false }
    return installedURL.resolvingSymlinksInPath().standardizedFileURL.path == targetPath
  }

  static func installUserCLI(
    helperPath: String = helperPath(),
    binDirectory: URL = defaultUserCLIBinDirectory(),
    pathEnvironment: String? = ProcessInfo.processInfo.environment["PATH"]
  ) throws -> CLIInstallOutcome {
    let manager = FileManager.default
    guard manager.fileExists(atPath: helperPath) else {
      throw CLIInstallError.helperMissing(helperPath)
    }
    let targetPath = URL(fileURLWithPath: helperPath).resolvingSymlinksInPath().standardizedFileURL.path
    try manager.createDirectory(at: binDirectory, withIntermediateDirectories: true)
    let installedURL = binDirectory.appendingPathComponent("owltype")
    var alreadyLinked = false

    do {
      let attrs = try manager.attributesOfItem(atPath: installedURL.path)
      let fileType = attrs[.type] as? FileAttributeType
      if fileType == .typeDirectory {
        throw CLIInstallError.targetIsDirectory(installedURL.path)
      }
      if fileType == .typeSymbolicLink {
        let destination = try manager.destinationOfSymbolicLink(atPath: installedURL.path)
        let pointsToSame = destination == targetPath
          || (manager.fileExists(atPath: installedURL.path)
              && installedURL.resolvingSymlinksInPath().standardizedFileURL.path == targetPath)
        if pointsToSame {
          alreadyLinked = true
        } else if destination.hasSuffix("/owltype-mcp") || !manager.fileExists(atPath: installedURL.path) {
          try replaceSymlinkAtomically(targetPath: targetPath, destinationURL: installedURL)
        } else {
          throw CLIInstallError.conflictExistingFile(installedURL.path)
        }
      } else {
        throw CLIInstallError.conflictExistingFile(installedURL.path)
      }
    } catch let error as NSError where error.domain == NSCocoaErrorDomain && error.code == NSFileReadNoSuchFileError {
      try manager.createSymbolicLink(atPath: installedURL.path, withDestinationPath: targetPath)
    }

    let canonicalBin = binDirectory.resolvingSymlinksInPath().standardizedFileURL.path
    let onPath = (pathEnvironment ?? "")
      .split(separator: ":")
      .contains { entry in
        let path = String(entry)
        return path == binDirectory.path || path == canonicalBin
          || URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL.path == canonicalBin
      }
    return CLIInstallOutcome(
      installedPath: installedURL.path,
      targetPath: targetPath,
      alreadyLinked: alreadyLinked,
      onPath: onPath
    )
  }

  private static func replaceSymlinkAtomically(targetPath: String, destinationURL: URL) throws {
    let manager = FileManager.default
    let stagingURL = destinationURL.deletingLastPathComponent()
      .appendingPathComponent(".owltype.tmp.\(UUID().uuidString)")
    try manager.createSymbolicLink(atPath: stagingURL.path, withDestinationPath: targetPath)
    if Darwin.rename(stagingURL.path, destinationURL.path) != 0 {
      let code = errno
      try? manager.removeItem(at: stagingURL)
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(code))
    }
  }

  static func cliConfig(helperPath: String) -> CliConfig {
    OwlAppCore.required(.agent, "cli_config", ["helper_path": helperPath])
  }

  /// Templates the page lists: everything that can be exposed, pending imports excluded.
  static func listedTemplates(_ library: OwlTemplateLibrary) -> [OwlTemplateEntry] {
    OwlTemplateStore.sorted(library.entries.filter { !$0.isPendingReview })
  }

  /// Turns exposure on or off for one template and saves, refusing if the library changed on disk.
  static func setExposed(_ exposed: Bool, id: UUID, in library: OwlTemplateLibrary,
                         save: (OwlTemplateLibrary, OwlTemplateLibrary) throws -> Void) throws -> OwlTemplateLibrary {
    var next = library
    guard let index = next.entries.firstIndex(where: { $0.id == id }) else { return library }
    next.entries[index].isExposedToAgents = exposed
    try save(next, library)
    return next
  }

  private static let outcomeTitles: [String: String] = OwlAppCore.required(.agent, "outcome_titles", [:])

  static func outcomeTitle(_ outcome: String) -> String {
    outcomeTitles[outcome] ?? outcome
  }
}

final class OwlAgentPage: OwlSettingsPageView {
  private let defaults: UserDefaults
  private var subscriptions = Set<AnyCancellable>()
  private var enabled: Bool { OwlAgentAccessPreferences.isEnabled(defaults) }
  private var allowConfigWrite: Bool { OwlAgentAccessPreferences.isConfigWriteAllowed(defaults) }
  private struct CLIStatus {
    let kind: String
    let message: String

    static func initial() -> CLIStatus {
      OwlAgentSettings.isUserCLIInstalled()
        ? CLIStatus(kind: "installed", message: "已安装到 ~/.local/bin/owltype")
        : CLIStatus(kind: "not_installed", message: "尚未安装到 ~/.local/bin")
    }
  }

  private var isLiveBridgeRunning = !OwlTestStorage.isEnabled && OwlAgentAccess.shared.bridge != nil
  private var cliStatus = CLIStatus.initial()
  private var library: OwlTemplateLibrary?
  private var entries: [OwlTemplateEntry] = []
  private var libraryNote = ""
  private var libraryRevision = UUID()
  private var records: [OwlAgentCallRecord] = []
  private var logRevision = UUID()
  private var status = ""
  private var copied = ""

  private static let cliConfig = OwlAgentSettings.cliConfig(helperPath: OwlAgentSettings.helperPath())

  private var bridgeStatusValue: String {
    OwlAgentSettings.bridgeStatusValue(
      enabled: enabled,
      isIsolatedTestMode: OwlTestStorage.isEnabled,
      isLiveBridgeRunning: isLiveBridgeRunning
    )
  }

  init(defaults: UserDefaults) {
    self.defaults = defaults
    super.init()
    let center = NotificationCenter.default
    observeSettings(defaults: defaults) { [weak self] in self?.refreshBridgeStatus() }
    center.publisher(for: OwlTemplateStore.libraryDidCommit).receive(on: DispatchQueue.main)
      .sink { [weak self] _ in self?.loadTemplates() }.store(in: &subscriptions)
    center.publisher(for: OwlAgentCallLog.didChange).receive(on: DispatchQueue.main)
      .sink { [weak self] _ in self?.loadLog() }.store(in: &subscriptions)
    reload()
    loadTemplates()
    loadLog()
  }

  private func loadTemplates() {
    libraryRevision = UUID()
    Task { [weak self] in
      await self?.reloadLibrary()
      self?.reload()
    }
  }

  private func loadLog() {
    logRevision = UUID()
    Task { [weak self, logRevision] in
      let snapshot = await Task.detached(priority: .utility) { OwlAgentCallLog.shared.records }.value
      guard let self, logRevision == self.logRevision else { return }
      records = snapshot
      reload()
    }
  }

  private weak var bridge: OwlPanelLabel?
  private weak var access: OwlFormButton?
  private weak var write: OwlFormButton?

  private func refreshBridgeStatus() {
    isLiveBridgeRunning = !OwlTestStorage.isEnabled && OwlAgentAccess.shared.bridge != nil
    access?.showToggle(enabled)
    write?.showToggle(allowConfigWrite)
    bridge?.stringValue = bridgeStatusValue == "listening" ? "本地桥接状态：监听中" : "本地桥接状态：未启动"
    bridge?.semanticValue = bridgeStatusValue
  }

  private func reload() {
    let toggle = OwlForm.toggle("允许本机 Agent 连接", read: { [weak self] in self?.enabled == true }, OwlAccessibilityID.Agent.enabledToggle, action: { [weak self, defaults] in
      OwlAgentAccessPreferences.setEnabled($0, defaults)
      self?.refreshBridgeStatus()
    })
    let permission = OwlForm.toggle("允许 Agent 修改本机配置", read: { [weak self] in self?.allowConfigWrite == true }, OwlAccessibilityID.Agent.allowConfigWriteToggle, action: { [defaults] in
      OwlAgentAccessPreferences.setConfigWriteAllowed($0, defaults)
    })
    let label = OwlForm.note("", OwlAccessibilityID.Agent.bridgeStatus)
    access = toggle
    write = permission
    bridge = label
    refreshBridgeStatus()
    let switches = OwlForm.card("Agent 接入", [
      toggle, label, permission,
      OwlForm.note("仅允许可逆的键盘、输入模式与置顶词配置改动，不涉及破坏性操作或密钥读取。"),
      OwlForm.note("只接受本机同一用户由法墨自带的 owltype-mcp 发起的连接。Agent 只能读取下面开放的模板。写入文字前会弹出预览，由你确认后写入一次，不会按回车。")
    ])
    var rows: [NSView] = []
    if library == nil {
      rows.append(OwlForm.note(libraryNote.isEmpty ? "正在读取模板…" : libraryNote))
    } else if entries.isEmpty {
      rows.append(OwlForm.note("还没有模板。可在「快捷片段」页新建。"))
    } else {
      for entry in entries {
        rows.append(OwlForm.toggle(entry.title, entry.isExposedToAgents, OwlAccessibilityID.Agent.templateExposure(entry.id.uuidString)) { [weak self] in
          self?.setExposed($0, entry.id)
          self?.reload()
        })
      }
    }
    if !status.isEmpty { rows.append(OwlForm.note(status, OwlAccessibilityID.Agent.status)) }
    let config = OwlForm.card("接入本机 Agent", [
      OwlForm.note("Antigravity CLI · 在终端运行"), snippet(Self.cliConfig.agyCommand, id: "agy"),
      OwlForm.note("Grok Build · 运行命令，或把配置加入 ~/.grok/config.toml"),
      snippet(Self.cliConfig.grokCommand, id: "command"), snippet(Self.cliConfig.grokConfig, id: "config"),
      OwlForm.button("安装 owltype CLI 到 ~/.local/bin", OwlAccessibilityID.Agent.installCLIButton) { [weak self] in
        self?.installUserCLI()
        self?.reload()
      },
      OwlForm.note(cliStatus.message, OwlAccessibilityID.Agent.cliInstallStatus, value: cliStatus.kind),
      snippet(Self.cliConfig.cliInstallUserCommand, id: "cli-user"), snippet(Self.cliConfig.cliInstallSystemCommand, id: "cli-system")
    ])
    var log: [NSView] = [OwlForm.note("只记录时间、客户端、工具和结果，不记录参数、模板正文或写入的文字。")]
    for record in records.prefix(50) {
      log.append(OwlForm.note("\(Self.dateFormatter.string(from: record.at))　\(record.client)　\(record.method)　\(OwlAgentSettings.outcomeTitle(record.outcome))"))
    }
    if records.isEmpty {
      log.append(OwlForm.note("还没有调用。"))
    } else {
      log.append(OwlForm.button("清空记录", OwlAccessibilityID.Agent.clearLog) { [weak self] in
        OwlAgentCallLog.shared.clear()
        self?.records = []
        self?.reload()
      })
    }
    displayCards([switches, OwlForm.card("开放给 Agent 的模板", rows), config, OwlForm.card("调用记录", log)])
  }

  private func snippet(_ text: String, id: String) -> NSView {
    let field = OwlForm.note(text)
    field.isSelectable = true
    let button = OwlForm.button(copied == id ? "已复制" : "复制", OwlAccessibilityID.Agent.copySnippet(id)) { [weak self] in
      NSPasteboard.general.clearContents()
      NSPasteboard.general.setString(text, forType: .string)
      self?.copied = id
      self?.reload()
    }
    button.value = copied == id ? "copied" : "ready"
    return OwlForm.row([field, button])
  }

  private func installUserCLI() {
    do {
      let outcome = try OwlAgentSettings.installUserCLI()
      let message = if outcome.alreadyLinked {
        outcome.onPath ? "已安装且已是最新链接" : "已安装（请确认 ~/.local/bin 在 PATH 中）"
      } else {
        outcome.onPath ? "安装完成：~/.local/bin/owltype" : "安装完成（请将 ~/.local/bin 加入 PATH）"
      }
      cliStatus = CLIStatus(kind: "installed", message: message)
    } catch {
      let message = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
      cliStatus = CLIStatus(kind: "error", message: message)
    }
  }

  private func reloadLibrary() async {
    let revision = libraryRevision
    let result = await Task.detached(priority: .userInitiated) {
      Result {
        let library = try OwlTemplateStore.load()
        return (library, OwlAgentSettings.listedTemplates(library))
      }
    }.value
    guard !Task.isCancelled, revision == libraryRevision else { return }
    switch result {
    case .success(let snapshot):
      (library, entries) = snapshot
      libraryNote = ""
    case .failure(let error):
      library = nil
      libraryNote = "模板库暂时读不出来：\(error.localizedDescription)"
    }
  }

  private func setExposed(_ exposed: Bool, _ id: UUID) {
    guard let library else { return }
    do {
      self.library = try OwlAgentSettings.setExposed(exposed, id: id, in: library) {
        try OwlTemplateStore.save($0, expectedLibrary: $1)
      }
      if let index = entries.firstIndex(where: { $0.id == id }) {
        entries[index].isExposedToAgents = exposed
      }
      status = ""
    } catch {
      status = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
      loadTemplates()
    }
  }

  private static let dateFormatter: DateFormatter = {
    let formatter = DateFormatter()
    formatter.dateStyle = .short
    formatter.timeStyle = .medium
    return formatter
  }()
}

extension OwlAgentSettings.CliConfig {
  enum CodingKeys: String, CodingKey {
    case agyCommand = "agy_command"
    case grokCommand = "grok_command"
    case grokConfig = "grok_config"
    case cliInstallUserCommand = "cli_install_user_command"
    case cliInstallSystemCommand = "cli_install_system_command"
  }
}
