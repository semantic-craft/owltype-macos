import Foundation
import AppKit
import ApplicationServices
import Combine
import CoreGraphics
import Darwin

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
      OwlForm.toggle("启用划词工具箱", read: { [host] in host.skills.isEnabled }, OwlAccessibilityID.Skills.selectionMenuEnabled, action: { [host] in
        host.skills.isEnabled = $0
        if $0 { host.perform(.requestAccessibility) }
      }),
      OwlForm.note("选中文字后快速双击 ⌥（Option）键呼出工具箱。关闭后仍可用录制的快捷键呼出。"),
      OwlForm.row([OwlForm.label("辅助功能权限"), permission]), OwlForm.note(permissionSubtitle)
    ])
    let cloud = OwlForm.card("云端 AI（全局）", [
      OwlForm.toggle("启用云端 AI", host.ai, \.cloudEnabled, OwlAccessibilityID.Skills.cloudEnabled),
      OwlForm.note("关闭后工具箱和全部内置技能停用。主动使用划词技能会发送所选文本，任意提问会发送输入的问题。主候选始终由本地水杉引擎计算。")
    ])
    let skills = OwlForm.card("内置技能", [
      OwlForm.toggle("任意提问", host.skills, \.askEnabled, OwlAccessibilityID.Skills.askAnything, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("全部技能的兜底，也是工具箱的输入框：对选中文本直接下指令（改写、排版、拟回复…）或提问；只回结果、一键复制，不改动原文"),
      OwlForm.toggle("来源核验", host.skills, \.sourceVerificationEnabled, OwlAccessibilityID.Skills.sourceVerification, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中引文或法条，核验来源与版本是否一致"),
      OwlForm.toggle("辅助检索", host.skills, \.researchAssistEnabled, OwlAccessibilityID.Skills.researchAssist, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中关键词，生成检索式与可查线索"),
      OwlForm.toggle("规范排版", host.skills, \.publishFormattingEnabled, OwlAccessibilityID.Skills.publishFormatting, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中从 PDF/网页复制的中文，修正冗余换行、引号与全半角，规范为大陆出版排版；内容一字不改"),
      OwlForm.toggle("划词翻译", host.skills, \.translationEnabled, OwlAccessibilityID.Skills.translation, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中文本，意译成中/英，结果在窗口显示、可复制，不改动原文"),
      OwlForm.toggle("润色", host.skills, \.polishEnabled, OwlAccessibilityID.Skills.polish, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中文本，AI 改写一版并直接替换原文；宿主不允许替换时改为复制到剪贴板"),
      OwlForm.toggle("提示词优化", host.skills, \.promptOptimizeEnabled, OwlAccessibilityID.Skills.promptOptimize, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中写给 AI 的草稿提示词，改写成结构化提示词：补齐意图、目标、约束、产出形态，并按语义加上成对 XML 标签；预览确认后替换原文。用系统听写口述出草稿后选中即可"),
      OwlForm.toggle("任务书", host.skills, \.goalBriefEnabled, OwlAccessibilityID.Skills.goalBrief, enabled: { [host] in host.ai.cloudEnabled }),
      OwlForm.note("选中口述的模糊需求，按「目标七问」整理成 AI Agent 可独立执行的目标任务书：目的、完成态、证据、反作弊、边界、取舍逐节补齐，说不清的列进「未知」待你裁决；预览确认后替换原文")
    ])
    displayCards([selection, cloud, skills])
  }
}
