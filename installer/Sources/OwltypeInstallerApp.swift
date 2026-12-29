// OwltypeInstaller — 法墨输入法独立首装安装器（运行在用户 Aqua GUI 会话）。
//
// 设计要点（首装免注销专题 07-02，微信法首装免注销）：
//   - 普通带窗口 App（非 agent），单窗一键安装 + 一个卸载。
//   - 提权仅用于把内嵌的 Owltype.app 拷进 /Library/Input Methods/（NSAppleScript admin）。
//   - TIS register + enable「父条目」都在本进程内做（登录用户 Aqua 会话已签名 GUI 进程，满足
//     enable 的全部真必要条件）；是否 enable 由复合幂等判据决定（InstallerActivationPolicy）。
//   - 拷贝完成后跑 `Owltype --activate-once` + `open Owltype.app` 发布 IMK endpoint，再由
//     OwlInstallSession 在用户会话完成启用、选择读回、服务刷新和进程自检。
//   - 更新/修复也走同一安装器路径，不要求先卸载旧版本；更新整段跳过 enable（防幽灵态）。

import AppKit

@MainActor
enum OwltypeInstallerApp {
    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        let window = NSWindow(contentViewController: ContentView())
        window.title = "法墨安装器"
        window.styleMask = [.titled, .closable, .miniaturizable]
        window.isReleasedWhenClosed = false
        self.window = window
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}
