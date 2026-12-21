//
//  OwlInputController+Menu.swift
//  Owltype
//
//  Single responsibility: the status-menu builder (`menu()`) and all the `@objc`
//  action handlers it (and the notification observers) targets — toggles, show*
//  windows, the explicit AI cloud/local lanes, and the open*/deploy/sync items.
//  Moved verbatim out of OwlInputController.swift (god-object shrink, 2026-06-20);
//  no logic edits.
//

import InputMethodKit

extension OwlInputController {

  override func menu() -> NSMenu! {
    let flags = currentEngineStatusFlags()
    let cjkInput = NSMenuItem(title: OwlInputMenuTitles.cjkInput(asciiMode: flags.asciiMode), action: #selector(toggleASCIIModeFromMenu), keyEquivalent: "")
    cjkInput.target = self
    let traditionalInput = NSMenuItem(title: OwlInputMenuTitles.traditionalInput(traditional: flags.traditional), action: #selector(toggleTraditionalInputFromMenu), keyEquivalent: "")
    traditionalInput.target = self
    let asciiPunctuation = NSMenuItem(title: OwlInputMenuTitles.asciiPunctuation(asciiPunct: flags.asciiPunct), action: #selector(toggleASCIIPunctuationFromMenu), keyEquivalent: "")
    asciiPunctuation.target = self
    let fullShape = NSMenuItem(title: OwlInputMenuTitles.fullShape(fullShape: flags.fullShape), action: #selector(toggleFullShapeFromMenu), keyEquivalent: "h")
    fullShape.target = self
    fullShape.keyEquivalentModifierMask = [.option, .shift]
    // v0.2: open the SwiftUI settings window (additive UI; not on the key-event hot path).
    let owlSettings = NSMenuItem(title: OwlInputMenuTitles.settings, action: #selector(showOwltypeSettings), keyEquivalent: "")
    owlSettings.target = self
    // 快捷短语… / 剪贴板… — open the matching settings sub-page. Handlers + titles already
    // existed (showOwltypeQuickSend / showOwltypeClipboard) but were never added to the menu.
    let owlQuickSend = NSMenuItem(title: OwlInputMenuTitles.quickSend, action: #selector(showOwltypeQuickSend), keyEquivalent: "")
    owlQuickSend.target = self
    let owlClipboard = NSMenuItem(title: OwlInputMenuTitles.clipboard, action: #selector(showOwltypeClipboard), keyEquivalent: "")
    owlClipboard.target = self
    // module 7: open the 表情/符号 panel. target=self so picking inserts into THIS session's
    // live client via commit(string:). Additive UI; not on the key-event hot path.
    let owlEmoji = NSMenuItem(title: OwlInputMenuTitles.emoji, action: #selector(showOwltypeEmojiPanel), keyEquivalent: "")
    owlEmoji.target = self
    // 「任意提问」的状态栏入口已删除（产品决策 2026-07-26）：改造成划词技能兜底后它必须带着选区
    // 进（对选区下指令），而状态栏那一下永远是空选区，开出来的窗什么也加工不了。入口只剩划词菜单
    // (OwlSelectionMenuAction.ask)——自动弹出或热键召唤，两条都带选区。
    // 润色 moved into the 划词菜单 (OwlSelectionMenuAction.polish); no status-menu entry.
    // 「启用划词工具箱」总开关同样不进菜单栏（产品决策 2026-07-21）：默认关闭、只在设置→划词工具箱页
    // 开启，不提供随手打开的快捷入口；热键召唤是平行开关，不受总开关约束。
    let update = NSMenuItem(title: NSLocalizedString("Check for updates...", comment: "Menu item"), action: #selector(checkForUpdates), keyEquivalent: "")
    update.target = self

    let menu = NSMenu()
    menu.addItem(cjkInput)
    menu.addItem(traditionalInput)
    menu.addItem(asciiPunctuation)
    menu.addItem(fullShape)
    menu.addItem(.separator())
    let statusBar = NSMenuItem(title: "显示浮动状态栏", action: #selector(toggleInputStatusPanel), keyEquivalent: "")
    statusBar.target = self
    statusBar.state = MainActor.assumeIsolated { OwlInputStatusPanel.shared.isEnabled ? .on : .off }
    menu.addItem(statusBar)
    menu.addItem(owlSettings)
    menu.addItem(owlQuickSend)
    menu.addItem(owlClipboard)
    // 表情/符号 entry is always present — the panel is summoned from here. The old 启用 toggle
    // was removed (hiding the only entry point made the panel unreachable from anywhere).
    menu.addItem(owlEmoji)
    let aiWritingTitle: String = {
      if OwlAIWritingSettings.isEnabled, let label = OwlHotKeySlot.aiWritingPanel.current?.label {
        return "AI 写作助手 (\(label))"
      }
      return "AI 写作助手"
    }()
    let aiWriting = NSMenuItem(title: aiWritingTitle, action: #selector(showOwltypeAIWritingAssistant), keyEquivalent: "")
    aiWriting.target = self
    menu.addItem(aiWriting)
    menu.addItem(.separator())
    menu.addItem(update)

    debugLiveInputTrace("menu called items=\(menu.items.count) schema=\(schemaId) ascii=\(flags.asciiMode)")
    return menu
  }

  @objc func toggleInputStatusPanel() {
    MainActor.assumeIsolated { OwlInputStatusPanel.shared.toggleVisibility(self) }
  }

  @objc func deploy() {
    OwlLatencyTrace.event("button.open.deploy")
    engineRuntime.redeploy()
  }

  @objc func toggleASCIIModeFromMenu() {
    toggleEngineOption(.asciiMode)
  }

  @objc func toggleTraditionalInputFromMenu() {
    let traditional = !currentEngineStatusFlags().traditional
    // 全套简繁 option 一并切换（全拼/双拼走 `transcription`，五笔走 `zh_trad`），保证「简入繁出」
    // 对所有方案统一生效。同时记忆到 pref，让设置页的「简入繁出」开关保持同步。
    setTraditionalOutputOptions(traditional)
    OwlKeyboardSettings.live.traditionalOutput = traditional
    engineUpdate()
  }

  @objc func toggleASCIIPunctuationFromMenu() {
    let asciiPunct = !currentEngineStatusFlags().asciiPunct
    setEngineOption(.asciiPunct, asciiPunct)
    // 记忆到 pref，让设置页「中文下使用英文标点」开关 + 重启后状态保持同步（对标 toggleTraditionalInputFromMenu）。
    OwlKeyboardSettings.live.cjkPunctToggle = asciiPunct
    engineUpdate()
  }

  @objc func toggleFullShapeFromMenu() {
    let fullShape = !currentEngineStatusFlags().fullShape
    OwlKeyboardSettings.live.defaultFullShape = fullShape
    for controller in engineRuntime.liveControllers.allObjects where controller !== self {
      controller.setEngineOption(.fullShape, fullShape, notify: false)
    }
    setEngineOption(.fullShape, fullShape)
    engineUpdate()
  }

  // v0.2: forward to the delegate's SwiftUI settings window. Additive UI only;
  // this is the status-menu builder, not the key-event hot path.
  @objc func showOwltypeSettings() {
    OwlLatencyTrace.event("button.open.settings")
    NSApp.owlAppDelegate.showSettings()
  }

  @objc func showOwltypeClipboard() {
    OwlLatencyTrace.event("button.open.clipboard")
    NSApp.owlAppDelegate.showSettings(selectedPage: .clipboard)
  }

  // Global-hotkey matcher (#118): called from `handle()` for every keyDown while 法墨 is the
  // active IME — the ONLY hotkey path (Carbon registration is banned; it consumes the combo
  // system-wide without ever delivering in this IMK process). Consumes and triggers when the
  // event equals the 快捷短语面板 / 划词菜单 combo.
  func handleGlobalHotKeyViaIMK(_ event: NSEvent) -> Bool {
    let flags = event.modifierFlags
    if let combo = OwlHotKeySlot.quickSendPanel.current?.carbonCombo,
       OwlHotKeyMatcher.matches(combo, keyCode: event.keyCode, flags: flags) {
      OwlHotKeyMatcher.log.notice("imk-path fired: quickSend")
      showOwltypeQuickSend()
      return true
    }
    if OwlAIWritingSettings.isEnabled,
       let combo = OwlHotKeySlot.aiWritingPanel.current?.carbonCombo,
       OwlHotKeyMatcher.matches(combo, keyCode: event.keyCode, flags: flags) {
      if event.isARepeat { return true }
      OwlHotKeyMatcher.log.notice("imk-path fired: aiWritingPanel")
      summonAIWritingPanel()
      return true
    }
    if let combo = OwlHotKeySlot.selectionMenu.current?.carbonCombo,
       OwlHotKeyMatcher.matches(combo, keyCode: event.keyCode, flags: flags) {
      OwlHotKeyMatcher.log.notice("imk-path fired: selectionMenu")
      NSApp.owlAppDelegate.selectionMenuCoordinator?.summonForCurrentSelection()
      return true
    }
    return false
  }

  // 快捷短语… opens the runtime picker panel (mirrors showOwltypeEmojiPanel), not the settings page.
  // PR2 gives the panel a typed search field, so it becomes key (becomesKeyOnlyIfNeeded) while the
  // user types — which can deactivate the host IME session and nil `self.client`. So CAPTURE the
  // client up-front (mirroring candidate invocation); the panel reactivates the captured host
  // before invoking this handler, so inserting through the CAPTURED client reference lands the
  // phrase back in the original field. Without a verifiable target, preserve the result for
  // an explicit copy action. IRON RULE: never NSApp.activate here (that nils `client` — the
  // reason OwlAIWindow is copy-only). This ADDS a caller of the existing apply(.insertText:client:)
  // seam; the hot-path methods themselves are untouched.
  @objc func showOwltypeQuickSend() {
    if isHandlingKeyEvent {
      let generation = templateHostGeneration
      DispatchQueue.main.async { [weak self] in
        guard let self, self.templateHostGeneration == generation else { return }
        self.showOwltypeQuickSend()
      }
      return
    }
    OwlLatencyTrace.event("button.open.quickSend")
    let client = self.client
    let target = OwlTemplateHostDelivery(controller: self, client: client)
    target.endImmediateDelivery()
    NSApp.owlAppDelegate.showQuickSendPanel(
      onInvoke: { [weak self] content, broker, intent in
        if let self {
          self.invokeTemplate(content, broker: broker, capturedClient: client, intent: intent, target: target)
        } else {
          let invocation = OwlTemplateInvocation(content: content, broker: broker, deliver: nil, intent: intent)
          MainActor.assumeIsolated { OwlPromptFillSheet.shared.begin(invocation: invocation) }
        }
      }
    )
  }

  // v0.3.3: forward to the delegate's SwiftUI onboarding window. Additive UI only;
  // this is the status-menu builder, not the key-event hot path.
  @objc func showOwltypeOnboarding() {
    OwlLatencyTrace.event("button.open.onboarding")
    NSApp.owlAppDelegate.showOnboarding()
  }

  // module 7: open the 表情/符号 panel wired to insert at the cursor. The panel is
  // non-activating, so the host document keeps focus and this controller's `client` stays
  // alive; a pick routes to the EXISTING commit(string:) (a new caller — the hot-path
  // methods themselves are untouched). If by pick time there is no live client (rare: the
  // document went away while the panel floated), fall back to copying so the pick isn't lost.
  @objc func showOwltypeEmojiPanel() {
    OwlLatencyTrace.event("button.open.emoji")
    NSApp.owlAppDelegate.showEmojiPanel(onPick: { [weak self] glyph in
      guard let self else { return }
      if self.client != nil {
        self.commit(string: glyph)
      } else {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(glyph, forType: .string)
      }
    })
  }

  @objc func openLogFolder() {
    OwlLatencyTrace.event("button.open.logFolder")
    NSApp.owlAppDelegate.openLogFolder()
  }

  @objc func openDataFolder() {
    OwlLatencyTrace.event("button.open.rimeFolder")
    NSApp.owlAppDelegate.openDataFolder()
  }

  @objc func checkForUpdates() {
    OwlLatencyTrace.event("button.open.checkUpdates")
    NSApp.owlAppDelegate.checkForUpdates()
  }
}
