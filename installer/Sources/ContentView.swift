// ContentView — 两步式向导 UI（对齐微信输入法安装体验 + 四合一「安装 / 修复安装 / 清空修复 / 彻底卸载」）。
// 所有系统副作用集中在 Installer.swift 与 OwlInstallSession.swift；本文件负责预检展示、
// 四合一动作派发与第二步完成向导。

import Combine
import AppKit

final class InstallerViewModel: ObservableObject {
    enum Phase: Equatable {
        case idle
        case working
        case completed(InstallerActivationPolicy.CompletionSummary)
        case failure
    }

    @Published var preflight: InstallerActivationPolicy.PreflightReport = Installer.inspectPreflight()
    @Published var phase: Phase = .idle
    @Published var statusText: String = "支持一键安装、覆盖更新、修复安装、清空修复与彻底卸载。"
    @Published var isBusy: Bool = false

    func refreshPreflight() {
        let report = Installer.inspectPreflight()
        DispatchQueue.main.async {
            self.preflight = report
        }
    }

    func install() {
        runAction(progressText: "正在安装并配置法墨输入法…") {
            let result = try Installer.install()
            return InstallerActivationPolicy.completionSummary(
                for: .install(plan: result.plan, status: result.status))
        }
    }

    func repairInstall() {
        runAction(progressText: "正在清理残留、重置缓存并执行修复安装…") {
            let status = try Installer.repairInstall()
            return InstallerActivationPolicy.completionSummary(
                for: .repairInstall(status: status))
        }
    }

    func clearAndRepair() {
        runAction(progressText: "正在清理非标准副本、幽灵注册与系统输入法列表缓存…") {
            try Installer.clearAndRepair()
            return InstallerActivationPolicy.completionSummary(for: .clearAndRepair)
        }
    }

    func uninstall(keepUserData: Bool) {
        let progress = keepUserData
            ? "正在卸载法墨输入法（保留个人词库与设置）…"
            : "正在彻底卸载法墨输入法并清空用户数据…"
        runAction(progressText: progress) {
            try Installer.uninstall(keepUserData: keepUserData)
            return InstallerActivationPolicy.completionSummary(
                for: .uninstall(keepUserData: keepUserData))
        }
    }

    func activateAndOpenSettings() {
        DispatchQueue.global(qos: .userInitiated).async {
            Installer.activateAndOpenSettings()
            DispatchQueue.main.async {
                self.statusText = "✅ 已请求切换到法墨输入法并打开设置窗口。"
            }
        }
    }

    func openSystemKeyboardSettings() {
        Installer.openSystemKeyboardSettings()
    }

    func returnToMain() {
        refreshPreflight()
        phase = .idle
        statusText = "支持一键安装、覆盖更新、修复安装、清空修复与彻底卸载。"
    }

    static func failureText(for error: Error) -> String {
        if case InstallerError.userCancelled = error {
            return "已取消授权，未对系统做任何更改。"
        }
        if case InstallerError.activationFailed(let message) = error, message.contains("inputSourceNotEnabled") {
            return "❌ 系统尚未允许启用法墨输入法。\n"
                + "请点击「清空修复」或在「系统设置 → 键盘 → 输入法」中添加「法墨」。"
        }
        return "❌ " + error.localizedDescription
    }

    private func runAction(
        progressText: String,
        work: @escaping () throws -> InstallerActivationPolicy.CompletionSummary
    ) {
        isBusy = true
        phase = .working
        statusText = progressText
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            do {
                let summary = try work()
                let updatedPreflight = Installer.inspectPreflight()
                DispatchQueue.main.async {
                    self?.isBusy = false
                    self?.preflight = updatedPreflight
                    self?.phase = .completed(summary)
                    self?.statusText = summary.detail
                }
            } catch {
                let updatedPreflight = Installer.inspectPreflight()
                DispatchQueue.main.async {
                    self?.isBusy = false
                    self?.preflight = updatedPreflight
                    if case InstallerError.userCancelled = error {
                        self?.phase = .idle
                        self?.statusText = Self.failureText(for: error)
                    } else {
                        self?.phase = .failure
                        self?.statusText = Self.failureText(for: error)
                    }
                }
            }
        }
    }
}

final class ContentView: NSViewController {
    private let model = InstallerViewModel()
    private var subscription: AnyCancellable?
    private var pending = false

    override func loadView() {
        view = NSView(frame: NSRect(x: 0, y: 0, width: 520, height: 520))
        render()
        subscription = model.objectWillChange.sink { [weak self] in
            guard let self, !pending else { return }
            pending = true
            DispatchQueue.main.async { [weak self] in
                self?.pending = false
                self?.render()
            }
        }
    }

    private func render() {
        view.subviews.forEach { $0.removeFromSuperview() }
        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .centerX
        stack.spacing = 16
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.widthAnchor.constraint(equalToConstant: 456),
            stack.topAnchor.constraint(equalTo: view.topAnchor, constant: 28),
            stack.centerXAnchor.constraint(equalTo: view.centerXAnchor)
        ])
        if case let .completed(summary) = model.phase {
            let image = NSImageView(image: NSImage(systemSymbolName: "checkmark.circle.fill", accessibilityDescription: nil) ?? NSImage())
            image.symbolConfiguration = .init(pointSize: 52, weight: .medium)
            image.contentTintColor = .systemGreen
            stack.addArrangedSubview(image)
            stack.addArrangedSubview(label(summary.title, heading: true))
            stack.addArrangedSubview(label(model.statusText))
            if summary.showsActivateButton {
                stack.addArrangedSubview(button("切换到法墨并打开设置", #selector(activate), primary: true))
            }
            if summary.showsSystemSettingsButton {
                stack.addArrangedSubview(button("打开「系统设置 → 键盘 → 输入法」", #selector(settings)))
            }
            stack.addArrangedSubview(NSStackView(views: [
                button("返回维护面板", #selector(back)), button("完成退出", #selector(quit))
            ]))
        } else {
            let icon = NSImageView(image: NSApp.applicationIconImage)
            icon.imageScaling = .scaleProportionallyUpOrDown
            icon.widthAnchor.constraint(equalToConstant: 72).isActive = true
            icon.heightAnchor.constraint(equalToConstant: 72).isActive = true
            stack.addArrangedSubview(icon)
            stack.addArrangedSubview(label("法墨输入法", heading: true))
            stack.addArrangedSubview(label(model.preflight.statusHeadline))
            if let warning = model.preflight.anomalyWarning {
                stack.addArrangedSubview(label("⚠ " + warning, color: .systemOrange))
            }
            stack.addArrangedSubview(label("基础输入在本机完成、不联网。AI 默认关闭，需自行填入大模型 API Key。启用后相关文本直接发往所选服务商，法墨不中转也不留存数据。", color: .secondaryLabelColor))
            if model.isBusy {
                let progress = NSProgressIndicator()
                progress.style = .spinning
                progress.controlSize = .small
                progress.startAnimation(nil)
                stack.addArrangedSubview(progress)
            }
            stack.addArrangedSubview(button(model.preflight.primaryButtonTitle, #selector(install), primary: true))
            stack.addArrangedSubview(label(model.statusText, color: model.phase == .failure ? .systemRed : .secondaryLabelColor))
            stack.addArrangedSubview(label("维护与修复工具"))
            stack.addArrangedSubview(NSStackView(views: [
                button("修复安装", #selector(repair), help: "清理残留进程、杂散副本与缓存后强制重装，保留个人词库"),
                button("清空修复", #selector(clear), help: "清理多余副本、幽灵注册和输入法列表缓存，保留个人词库"),
                button("彻底卸载", #selector(uninstall), help: "停用并移除法墨，可选保留或清空个人词库")
            ]))
        }
        let size = NSSize(width: 520, height: ceil(stack.fittingSize.height) + 56)
        preferredContentSize = size
        if let window = view.window {
            window.setContentSize(size)
        } else {
            view.setFrameSize(size)
        }
    }

    private func label(_ text: String, heading: Bool = false, color: NSColor = .labelColor) -> NSTextField {
        let field = NSTextField(wrappingLabelWithString: text)
        field.alignment = .center
        field.textColor = color
        field.font = heading ? .boldSystemFont(ofSize: 22) : .systemFont(ofSize: 13)
        field.preferredMaxLayoutWidth = 456
        field.widthAnchor.constraint(equalToConstant: 456).isActive = true
        return field
    }

    private func button(_ title: String, _ selector: Selector, primary: Bool = false, help: String? = nil) -> NSButton {
        let button = NSButton(title: title, target: self, action: selector)
        button.isEnabled = !model.isBusy
        button.toolTip = help
        if primary {
            button.controlSize = .large
            button.keyEquivalent = "\r"
        }
        return button
    }

    @objc private func install() { model.install() }
    @objc private func repair() { model.repairInstall() }
    @objc private func clear() { model.clearAndRepair() }
    @objc private func activate() { model.activateAndOpenSettings() }
    @objc private func settings() { model.openSystemKeyboardSettings() }
    @objc private func back() { model.returnToMain() }
    @objc private func quit() { NSApp.terminate(nil) }

    @objc private func uninstall() {
        guard let window = view.window, !model.isBusy else { return }
        let alert = NSAlert()
        alert.messageText = "选择卸载方式"
        alert.informativeText = "卸载只会清理法墨自有文件与系统注册记录，绝不触碰 Squirrel、~/Library/Rime 或其他输入法。"
        alert.addButton(withTitle: "取消").keyEquivalent = "\u{1b}"
        alert.addButton(withTitle: "卸载但保留个人词库与设置")
        alert.addButton(withTitle: "彻底卸载并清空全部词库与配置").hasDestructiveAction = true
        alert.beginSheetModal(for: window) { [weak self] response in
            switch response {
            case .alertSecondButtonReturn: self?.model.uninstall(keepUserData: true)
            case .alertThirdButtonReturn: self?.model.uninstall(keepUserData: false)
            default: break
            }
        }
    }
}
