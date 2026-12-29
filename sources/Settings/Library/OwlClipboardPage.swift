//
//  OwlClipboardPage.swift
//  法墨输入法 (Owltype) — 剪贴板 (Clipboard) settings page + store
//
//  Boundary (ADR-0001 / 0002 / 0003): AppKit settings UI only.
//

import Foundation
import AppKit

struct OwlClipboardEntry: Identifiable, Codable, Equatable, Sendable {
  let id: UUID
  let text: String
  let createdAt: Date

  init(id: UUID = UUID(), text: String, createdAt: Date = Date()) {
    self.id = id
    self.text = text
    self.createdAt = createdAt
  }
}

enum OwlClipboardError: LocalizedError, Equatable {
  case emptyText

  var errorDescription: String? {
    switch self {
    case .emptyText: return "当前剪贴板没有可捕获的纯文本。"
    }
  }
}

enum OwlClipboardStore {
  static let enabledKey = "OwlClipboardPanelEnabled"
  static let fileName = "clipboard-history.json"
  static let maxEntries = 20
  static let maxCharacters = 2_000

  static func isEnabled(defaults: UserDefaults = OwlDefaults.standard) -> Bool {
    defaults.bool(forKey: enabledKey)
  }

  static func setEnabled(_ value: Bool, defaults: UserDefaults = OwlDefaults.standard) {
    defaults.set(value, forKey: enabledKey)
  }

  static func fileURL(root: URL = OwlApp.userDir) -> URL {
    // Sits directly in the Owltype user dir, like its siblings (learn-log.json, projects/…).
    root.appendingPathComponent(fileName)
  }

  static func load(root: URL = OwlApp.userDir) -> [OwlClipboardEntry] {
    let url = fileURL(root: root)
    let data = try? Data(contentsOf: url)
    guard let data, let decoded = try? JSONDecoder().decode([OwlClipboardEntry].self, from: data) else {
      return []
    }
    return normalized(decoded)
  }

  static func save(_ entries: [OwlClipboardEntry], root: URL = OwlApp.userDir) throws {
    let url = fileURL(root: root)
    try OwlPrivateStorage.prepareDirectory(url.deletingLastPathComponent())
    let data = try JSONEncoder().encode(normalized(entries))
    try data.write(to: url, options: .atomic)
    try OwlPrivateStorage.hardenFile(url)
  }

  static func capture(_ rawText: String?, root: URL = OwlApp.userDir, now: Date = Date()) throws -> [OwlClipboardEntry] {
    let text = clean(rawText)
    guard !text.isEmpty else { throw OwlClipboardError.emptyText }
    let entry = OwlClipboardEntry(text: text, createdAt: now)
    let next = [entry] + load(root: root).filter { $0.text != text }
    try save(next, root: root)
    return load(root: root)
  }

  static func clear(root: URL = OwlApp.userDir) throws {
    let url = fileURL(root: root)
    if FileManager.default.fileExists(atPath: url.path) {
      try FileManager.default.removeItem(at: url)
    }
  }

  static func normalized(_ entries: [OwlClipboardEntry]) -> [OwlClipboardEntry] {
    var seen = Set<String>()
    var out: [OwlClipboardEntry] = []
    for entry in entries {
      let text = clean(entry.text)
      guard !text.isEmpty, !seen.contains(text) else { continue }
      seen.insert(text)
      out.append(OwlClipboardEntry(id: entry.id, text: text, createdAt: entry.createdAt))
      if out.count == maxEntries { break }
    }
    return out
  }

  private static func clean(_ rawText: String?) -> String {
    String((rawText ?? "").trimmingCharacters(in: .whitespacesAndNewlines).prefix(maxCharacters))
  }
}

// MARK: - 剪贴板

final class OwlClipboardPage: OwlSettingsPageView {
  private let defaults: UserDefaults
  private var enabled: Bool { defaults.bool(forKey: OwlClipboardStore.enabledKey) }
  private var entries: [OwlClipboardEntry] = []
  private var historyEdited = false
  private var status = ""

  init(defaults: UserDefaults) {
    self.defaults = defaults
    super.init()
    observeSettings(defaults: defaults) { [weak self] in self?.reload() }
    Task { [weak self] in
      let history = await Task.detached(priority: .utility) { OwlClipboardStore.load() }.value
      guard let self, !historyEdited else { return }
      entries = history
      reload()
    }
  }

  private func reload() {
    let privacy = OwlForm.card("本地剪贴板", [
      OwlForm.toggle("启用剪贴板面板", read: { [weak self] in self?.enabled == true }, OwlAccessibilityID.Clipboard.enabledToggle, action: { [weak self] value in
        guard let self else { return }
        status = OwlSettingsActions.setClipboardEnabled(value) { self.defaults.set($0, forKey: OwlClipboardStore.enabledKey) }
        reload()
      }),
      OwlForm.note("历史只保存在本机 Owltype 目录，不同步，也不会进入云端 AI 或本地模型请求。")
    ])
    var actions: [NSView] = [OwlForm.row([
      OwlForm.button("捕获当前剪贴板", OwlAccessibilityID.Clipboard.captureButton, enabled: enabled) { [weak self] in
        self?.captureCurrentPasteboard()
        self?.reload()
      },
      OwlForm.button("清空记录", OwlAccessibilityID.Clipboard.clearButton, enabled: !entries.isEmpty) { [weak self] in
        self?.clearAll()
        self?.reload()
      }
    ])]
    if !status.isEmpty { actions.append(OwlForm.note(status, OwlAccessibilityID.Clipboard.status)) }
    var rows: [NSView] = entries.map { entry in
      let text = OwlForm.label(entry.text)
      text.maximumNumberOfLines = 3
      text.isSelectable = true
      let row = OwlForm.column([text, OwlForm.note(Self.dateFormatter.string(from: entry.createdAt))])
      row.setAccessibilityIdentifier(OwlAccessibilityID.Clipboard.entryRow(entry.id.uuidString))
      return row
    }
    if rows.isEmpty { rows.append(OwlForm.note("还没有剪贴板记录。", OwlAccessibilityID.Clipboard.historyEmpty)) }
    displayCards([privacy, OwlForm.card("操作", actions), OwlForm.card("本地历史", rows)])
  }

  private func captureCurrentPasteboard() {
    guard enabled else {
      status = "先启用剪贴板面板。"
      return
    }
    do {
      let result = try OwlSettingsActions.captureClipboard(
        enabled: enabled,
        text: NSPasteboard.general.string(forType: .string)
      ) {
        try OwlClipboardStore.capture($0)
      }
      if let next = result.entries {
        historyEdited = true
        entries = next
      }
      status = result.status
    } catch {
      status = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
    }
  }

  private func clearAll() {
    do {
      let result = try OwlSettingsActions.clearClipboard {
        try OwlClipboardStore.clear()
      }
      historyEdited = true
      entries = result.entries
      status = result.status
    } catch {
      status = (error as? LocalizedError)?.errorDescription ?? String(describing: error)
    }
  }

  private static let dateFormatter: DateFormatter = {
    let formatter = DateFormatter()
    formatter.dateStyle = .short
    formatter.timeStyle = .short
    return formatter
  }()
}
