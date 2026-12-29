import AppKit
import UniformTypeIdentifiers

/// Resolves a bundle ID to a display name + icon, and runs the system app picker. All
/// AppKit, no new dependency. Unresolvable IDs (uninstalled / hand-typed from the old
/// text field) degrade to the raw ID + a generic icon so they stay visible and removable.
enum OwlAppEnglishCatalog {
  static func appURL(for bundleID: String) -> URL? {
    NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID)
  }

  static func displayName(for bundleID: String) -> String {
    guard let url = appURL(for: bundleID) else { return bundleID }
    let name = FileManager.default.displayName(atPath: url.path)
    return name.hasSuffix(".app") ? String(name.dropLast(4)) : name
  }

  static func icon(for bundleID: String) -> NSImage {
    if let url = appURL(for: bundleID) {
      return NSWorkspace.shared.icon(forFile: url.path)
    }
    return NSWorkspace.shared.icon(for: .applicationBundle)
  }

  /// System open panel scoped to /Applications, .app only. Returns the picked app's
  /// bundle identifier, or nil if cancelled / unreadable.
  static func pickApplicationBundleID() -> String? {
    let panel = NSOpenPanel()
    panel.message = "选择一个应用，在没有状态记忆时使用英文输入"
    panel.prompt = "选择"
    panel.allowedContentTypes = [.application]
    panel.allowsMultipleSelection = false
    panel.canChooseDirectories = false
    panel.canChooseFiles = true
    panel.directoryURL = URL(fileURLWithPath: "/Applications")
    guard panel.runModal() == .OK, let url = panel.url else { return nil }
    return Bundle(url: url)?.bundleIdentifier
  }
}

final class OwlAppEnglishSheet: OwlSettingsPageView {
  private let keyboard: OwlKeyboardSettings
  private let done: () -> Void

  init(keyboard: OwlKeyboardSettings, done: @escaping () -> Void) {
    self.keyboard = keyboard
    self.done = done
    super.init()
    reload()
  }

  private func reload() {
    let rows = keyboard.appEnglishBundleIDs.map { id in
      let icon = NSImageView(image: OwlAppEnglishCatalog.icon(for: id))
      icon.widthAnchor.constraint(equalToConstant: 28).isActive = true
      icon.heightAnchor.constraint(equalToConstant: 28).isActive = true
      return OwlForm.row([icon, OwlForm.column([OwlForm.label(OwlAppEnglishCatalog.displayName(for: id)), OwlForm.note(id)]),
        OwlForm.button("移除", OwlAccessibilityID.Keyboard.appEnglishRemove(id)) { [weak self] in
          self?.keyboard.appEnglishBundleIDs.removeAll { $0 == id }
          self?.reload()
        }
      ])
    }
    displayCards([OwlForm.card("指定应用初始英文", [
      OwlForm.note("没有状态记忆时以英文开始，已有记忆时恢复上次选择。"),
      OwlForm.row([
        OwlForm.button("添加…", OwlAccessibilityID.Keyboard.appEnglishAdd) { [weak self] in
          guard let self, let id = OwlAppEnglishCatalog.pickApplicationBundleID(), !keyboard.appEnglishBundleIDs.contains(id) else { return }
          keyboard.appEnglishBundleIDs.append(id)
          reload()
        },
        OwlForm.button("完成", OwlAccessibilityID.Keyboard.appEnglishDone) { [weak self] in
          self?.dismissSheet()
          self?.done()
        }
      ])
    ] + rows)])
  }
}
