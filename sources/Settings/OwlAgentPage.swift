//
//  OwlAgentPage.swift
//  Owltype
//
//  设置 → Agent 接入 (#208): the switch, which templates agents may read, the configuration a
//  user pastes into Antigravity CLI or Grok Build, and the redacted call log. `OwlAgentSettings` holds the logic so
//  tests can drive it without the view.
//

import AppKit
import SwiftUI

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

    enum CodingKeys: String, CodingKey {
      case agyCommand = "agy_command"
      case grokCommand = "grok_command"
      case grokConfig = "grok_config"
      case cliInstallUserCommand = "cli_install_user_command"
      case cliInstallSystemCommand = "cli_install_system_command"
    }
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
    OwlAppCore.required([
      "operation": "agent_rule",
      "rule": "cli_config",
      "args": ["helper_path": helperPath]
    ])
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

  static func outcomeTitle(_ outcome: String) -> String {
    struct OutcomeTitleResult: Decodable {
      let title: String
    }
    let res: OutcomeTitleResult = OwlAppCore.required([
      "operation": "agent_rule",
      "rule": "outcome_title",
      "args": ["outcome": outcome]
    ])
    return res.title
  }
}

struct OwlAgentPage: View {
  let palette: OwlCandidatePalette
  let theme: OwlCandidateTheme
  let reduceTransparency: Bool

  private struct CLIStatus {
    let kind: String
    let message: String

    static func initial() -> CLIStatus {
      OwlAgentSettings.isUserCLIInstalled()
        ? CLIStatus(kind: "installed", message: "已安装到 ~/.local/bin/owltype")
        : CLIStatus(kind: "not_installed", message: "尚未安装到 ~/.local/bin")
    }
  }

  @State private var enabled = OwlAgentAccessPreferences.isEnabled()
  @State private var allowConfigWrite = OwlAgentAccessPreferences.isConfigWriteAllowed()
  @State private var isLiveBridgeRunning = !OwlTestStorage.isEnabled && OwlAgentAccess.shared.bridge != nil
  @State private var cliStatus = CLIStatus.initial()
  @State private var library: OwlTemplateLibrary?
  @State private var entries: [OwlTemplateEntry] = []
  @State private var libraryNote = ""
  @State private var libraryRevision = UUID()
  @State private var records: [OwlAgentCallRecord] = []
  @State private var logRevision = UUID()
  @State private var status = ""
  @State private var copied = ""

  private static let cliConfig = OwlAgentSettings.cliConfig(helperPath: OwlAgentSettings.helperPath())

  var body: some View {
    ScrollView {
      VStack(spacing: 20) {
        switchCard
        templatesCard
        configCard
        logCard
      }
      .padding(20)
    }
    .onAppear { syncPreferences() }
    .task(id: libraryRevision) { await reloadLibrary() }
    .task(id: logRevision) {
      let revision = logRevision
      let snapshot = await Task.detached(priority: .utility) { OwlAgentCallLog.shared.records }.value
      guard !Task.isCancelled, revision == logRevision else { return }
      records = snapshot
    }
    .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
      .receive(on: DispatchQueue.main)) { _ in
      syncPreferences()
    }
    .onReceive(NotificationCenter.default.publisher(for: OwlAgentCallLog.didChange)) { _ in
      logRevision = UUID()
    }
    .onReceive(NotificationCenter.default.publisher(for: OwlTemplateStore.libraryDidCommit)
      .receive(on: DispatchQueue.main)) { _ in
      libraryRevision = UUID()
    }
  }

  private var bridgeStatusValue: String {
    OwlAgentSettings.bridgeStatusValue(
      enabled: enabled,
      isIsolatedTestMode: OwlTestStorage.isEnabled,
      isLiveBridgeRunning: isLiveBridgeRunning
    )
  }

  private var switchCard: some View {
    SettingsCard(title: "Agent 接入", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 12) {
        SettingsToggleRow(
          title: "允许本机 Agent 连接",
          isOn: enabled,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Agent.enabledToggle
        ) {
          enabled.toggle()
          OwlAgentAccessPreferences.setEnabled(enabled)
          refreshBridgeStatus()
        }
        HStack(spacing: 8) {
          Circle()
            .fill(bridgeStatusValue == "listening" ? Color.green : palette.ink3.opacity(0.4))
            .frame(width: 8, height: 8)
            .accessibilityHidden(true)
          Text(bridgeStatusValue == "listening" ? "本地桥接状态：监听中" : "本地桥接状态：未启动")
            .font(.system(size: 12))
            .foregroundStyle(palette.ink2)
            .accessibilityIdentifier(OwlAccessibilityID.Agent.bridgeStatus)
            .accessibilityValue(bridgeStatusValue)
          Spacer()
        }
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(
          title: "允许 Agent 修改本机配置",
          subtitle: "仅允许可逆的键盘、输入模式与置顶词配置改动，不涉及破坏性操作或密钥读取。",
          isOn: allowConfigWrite,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Agent.allowConfigWriteToggle
        ) {
          allowConfigWrite.toggle()
          OwlAgentAccessPreferences.setConfigWriteAllowed(allowConfigWrite)
        }
        SettingsCardDivider(palette: palette)
        note("只接受本机同一用户、由法墨自带的 owltype-mcp 发起的连接。Agent 看不到你正在输入的内容，"
          + "只能读取下面开放的模板；它请求写入文字时，会先弹出预览，由你确认后写入一次，不会按回车。")
      }
    }
  }

  private var templatesCard: some View {
    SettingsCard(title: "开放给 Agent 的模板", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 10) {
        if library != nil {
          if entries.isEmpty { note("还没有模板。可在「快捷片段」页新建。") }
          ForEach(entries) { entry in
            SettingsToggleRow(
              title: entry.title,
              isOn: entry.isExposedToAgents,
              palette: palette,
              accessibilityID: OwlAccessibilityID.Agent.templateExposure(entry.id.uuidString)
            ) { setExposed(!entry.isExposedToAgents, entry.id) }
          }
        } else if libraryNote.isEmpty {
          ProgressView("正在读取模板…").controlSize(.small)
        } else {
          note(libraryNote)
        }
        if !status.isEmpty {
          note(status)
            .accessibilityIdentifier(OwlAccessibilityID.Agent.status)
            .accessibilityValue(status)
        }
      }
    }
  }

  private var configCard: some View {
    SettingsCard(title: "接入本机 Agent", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 10) {
        note("Antigravity CLI：在终端运行。")
        snippet(Self.cliConfig.agyCommand, id: "agy")
        note("Grok Build：运行这条命令，或把下面的配置加入 ~/.grok/config.toml（可等待写入确认）。")
        snippet(Self.cliConfig.grokCommand, id: "command")
        snippet(Self.cliConfig.grokConfig, id: "config")
        SettingsCardDivider(palette: palette)
        note("命令行工具（owltype CLI）：一键安装软链接到 ~/.local/bin，或在终端手动安装。")
        HStack(spacing: 10) {
          Button("安装 owltype CLI 到 ~/.local/bin") { installUserCLI() }
            .buttonStyle(.bordered)
            .accessibilityIdentifier(OwlAccessibilityID.Agent.installCLIButton)
          Text(cliStatus.message)
            .font(.system(size: 12))
            .foregroundStyle(cliStatus.kind == "error" ? Color.red : palette.ink3)
            .accessibilityIdentifier(OwlAccessibilityID.Agent.cliInstallStatus)
            .accessibilityValue(cliStatus.kind)
          Spacer(minLength: 0)
        }
        snippet(Self.cliConfig.cliInstallUserCommand, id: "cli-user")
        snippet(Self.cliConfig.cliInstallSystemCommand, id: "cli-system")
      }
    }
  }

  private var logCard: some View {
    SettingsCard(title: "调用记录", palette: palette, theme: theme, reduceTransparency: reduceTransparency) {
      VStack(alignment: .leading, spacing: 8) {
        note("只记录时间、客户端、工具和结果，不记录参数、模板正文或写入的文字。")
        if records.isEmpty {
          note("还没有调用。")
        } else {
          ForEach(Array(records.prefix(50).enumerated()), id: \.offset) { _, record in
            HStack(spacing: 10) {
              Text(Self.dateFormatter.string(from: record.at)).foregroundStyle(palette.ink3)
              Text(record.client)
              Text(record.method).font(.system(size: 12, design: .monospaced))
              Spacer()
              Text(OwlAgentSettings.outcomeTitle(record.outcome)).foregroundStyle(palette.ink3)
            }
            .font(.system(size: 12))
          }
          Button("清空记录") { OwlAgentCallLog.shared.clear(); records = [] }
            .buttonStyle(.bordered)
            .accessibilityIdentifier(OwlAccessibilityID.Agent.clearLog)
        }
      }
    }
  }

  private func snippet(_ text: String, id: String) -> some View {
    HStack(alignment: .top, spacing: 8) {
      Text(text)
        .font(.system(size: 12, design: .monospaced))
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 6).fill(palette.ink.opacity(0.05)))
      Button(copied == id ? "已复制" : "复制") {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        copied = id
      }
      .buttonStyle(.bordered)
      .accessibilityIdentifier(OwlAccessibilityID.Agent.copySnippet(id))
      .accessibilityValue(copied == id ? "copied" : "ready")
    }
  }

  private func note(_ text: String) -> some View {
    Text(text)
      .font(.system(size: 12))
      .foregroundStyle(palette.ink3)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func syncPreferences() {
    let nextEnabled = OwlAgentAccessPreferences.isEnabled()
    let nextAllowWrite = OwlAgentAccessPreferences.isConfigWriteAllowed()
    if enabled != nextEnabled { enabled = nextEnabled }
    if allowConfigWrite != nextAllowWrite { allowConfigWrite = nextAllowWrite }
    refreshBridgeStatus()
  }

  private func refreshBridgeStatus() {
    guard !OwlTestStorage.isEnabled else { return }
    isLiveBridgeRunning = OwlAgentAccess.shared.bridge != nil
    DispatchQueue.main.async {
      isLiveBridgeRunning = OwlAgentAccess.shared.bridge != nil
    }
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
      libraryRevision = UUID()
    }
  }

  private static let dateFormatter: DateFormatter = {
    let formatter = DateFormatter()
    formatter.dateStyle = .short
    formatter.timeStyle = .medium
    return formatter
  }()
}
