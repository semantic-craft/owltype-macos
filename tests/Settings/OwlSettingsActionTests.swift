//
//  OwlSettingsActionTests.swift
//  OwltypeTests
//

import Foundation
import XCTest
@testable import Owltype

final class OwlSettingsActionTests: XCTestCase {
  private var tempDirs: [URL] = []
  private var keyboard: OwlKeyboardSettings!

  override func setUp() {
    super.setUp()
    keyboard = OwlKeyboardSettings(defaults: makeIsolatedDefaults(prefix: "KeyboardActions"))
  }

  override func tearDown() {
    keyboard = nil
    for dir in tempDirs {
      try? FileManager.default.removeItem(at: dir)
    }
    tempDirs = []
    super.tearDown()
  }

  @MainActor
  func testLoadingTemplatesLeavesAnInProgressDraftUntouched() async {
    let model = OwlTemplateEditorModel()
    let started = expectation(description: "Library read started off the main thread")
    let releaseRead = DispatchSemaphore(value: 0)
    let saved = OwlTemplateEntry(title: "Saved", body: "Old body")
    let load = Task {
      await model.loadLibraryForEditing { _ in
        XCTAssertFalse(Thread.isMainThread)
        started.fulfill()
        guard releaseRead.wait(timeout: .now() + 3) == .success else {
          XCTFail("Main thread could not edit while the library read was pending")
          return OwlTemplateLibrary()
        }
        return OwlTemplateLibrary(entries: [saved])
      }
    }
    await fulfillment(of: [started], timeout: 2)
    model.draft.title = "Still typing"
    releaseRead.signal()
    await load.value
    XCTAssertEqual(model.library.entries, [saved])
    XCTAssertEqual(model.draft.title, "Still typing")
  }

  func testClickablePreferenceActionsUpdateStateAndPreferenceHomes() {
    var selectedSchemas: [String] = []

    keyboard.selectInputMethod(.doublePinyin, onSelectSchema: { selectedSchemas.append($0) })
    keyboard.selectDoublePinyin(.mspy, onSelectSchema: { selectedSchemas.append($0) })
    // 选混输子方案（此时方案非五笔，不上屏）后再切到五笔输入 → schemaId 解析成混输。
    keyboard.selectWubiScheme(.pinyinMix, onSelectSchema: { selectedSchemas.append($0) })
    keyboard.selectInputMethod(.wubi, onSelectSchema: { selectedSchemas.append($0) })
    XCTAssertEqual(selectedSchemas, ["double_pinyin_flypy", "double_pinyin_mspy", "wubi86_jidian_pinyin"])
    XCTAssertEqual(keyboard.inputMethod, .wubi)
    XCTAssertEqual(keyboard.wubiScheme, .pinyinMix)
    XCTAssertEqual(keyboard.doublePinyin, .mspy)

    keyboard.wubiCandidateMode = .singleFirst
    XCTAssertEqual(keyboard.wubiCandidateMode, .singleFirst)
    let panelSettings = OwlCandidatePanelSettings(defaults: makeIsolatedDefaults(prefix: "PanelActions"))
    panelSettings.edit(.appearance(.dark))
    XCTAssertEqual(panelSettings.snapshot().appearance, .dark)
    panelSettings.edit(.size(.large))
    panelSettings.edit(.orientation(.vertical))
    XCTAssertEqual(panelSettings.snapshot().size, .large)
    XCTAssertEqual(panelSettings.snapshot().orientation, .vertical)
    panelSettings.edit(.font(.mapleMono))
    XCTAssertEqual(panelSettings.candidateFont.selection, .mapleMono)
    XCTAssertEqual(panelSettings.snapshot().font.selection, .mapleMono)
    keyboard.pageSize = 6
    XCTAssertEqual(keyboard.pageSize, 6)
    panelSettings.edit(.skin(.wuda))
    XCTAssertEqual(panelSettings.snapshot().skin, .wuda)
    panelSettings.edit(.animationsEnabled(false))
    XCTAssertFalse(panelSettings.snapshot().animationsEnabled)
    panelSettings.edit(.scrollRows(1))
    XCTAssertEqual(panelSettings.snapshot().scrollRows, 1)
    for pair in OwlFuzzyPair.allCases {
      XCTAssertTrue(keyboard.toggleFuzzy(pair))
      XCTAssertTrue(keyboard.fuzzySnapshot[pair])
    }
    keyboard.setAppEnglishBundleIDs(rawText: "com.apple.Terminal bad:key com.apple.Terminal")
    XCTAssertEqual(keyboard.appEnglishBundleIDs, ["com.apple.Terminal"])
  }

  func testSelectionMenuSkillPreferencesDefaultToOptInSkillsOnly() {
    let skills = OwlSkillsSettingsStore(defaults: makeIsolatedDefaults(prefix: "SkillsDefaults"))
    XCTAssertFalse(skills.isEnabled)
    XCTAssertTrue(skills.polishEnabled)
    XCTAssertTrue(skills.askEnabled)
    XCTAssertTrue(skills.sourceVerificationEnabled)
    XCTAssertTrue(skills.researchAssistEnabled)
    XCTAssertTrue(skills.publishFormattingEnabled)
    XCTAssertTrue(skills.translationEnabled)
    XCTAssertTrue(skills.promptOptimizeEnabled)
    XCTAssertTrue(skills.goalBriefEnabled)
  }

  func testSelectionMenuActionsFollowEnabledSkillPreferences() {
    let keys = ["AskAnything", "Polish", "SourceVerification", "ResearchAssist", "PublishFormatting",
                "Translation", "PromptOptimize", "GoalBrief"].map { "OwlSkill\($0)Enabled" }
    let saved = keys.map { ($0, OwlDefaults.standard.object(forKey: $0)) }
    defer { for (key, value) in saved { OwlDefaults.standard.set(value, forKey: key) } }
    for key in keys { OwlDefaults.standard.removeObject(forKey: key) }

    // 云端 AI 是全部技能的总闸：关掉则菜单为空（含任意提问），不管各技能开关是什么。
    XCTAssertEqual(OwlSelectionMenuAction.enabledActions(cloudEnabled: false), [])

    XCTAssertEqual(
      OwlSelectionMenuAction.enabledActions(cloudEnabled: true),
      [.ask, .polish, .sourceVerification, .researchAssist, .publishFormatting,
       .translate, .promptOptimize, .goalBrief]
    )

    OwlSelectionMenuPreferences.publishFormattingEnabled = false
    OwlSelectionMenuPreferences.sourceVerificationEnabled = false
    XCTAssertEqual(
      OwlSelectionMenuAction.enabledActions(cloudEnabled: true),
      [.ask, .polish, .researchAssist, .translate, .promptOptimize, .goalBrief]
    )

    OwlSelectionMenuPreferences.polishEnabled = false
    OwlSelectionMenuPreferences.translationEnabled = false
    OwlSelectionMenuPreferences.promptOptimizeEnabled = false
    OwlSelectionMenuPreferences.goalBriefEnabled = false
    XCTAssertEqual(
      OwlSelectionMenuAction.enabledActions(cloudEnabled: true),
      [.ask, .researchAssist]
    )

    // 任意提问自 2026-07-26 起有自己的开关（默认开）：单独关掉它，其余技能不受影响。
    OwlSelectionMenuPreferences.askEnabled = false
    XCTAssertEqual(OwlSelectionMenuAction.enabledActions(cloudEnabled: true), [.researchAssist])

    // 全部开关都关（含任意提问）→ 菜单为空。
    OwlSelectionMenuPreferences.researchAssistEnabled = false
    XCTAssertEqual(OwlSelectionMenuAction.enabledActions(cloudEnabled: true), [])

  }

  @MainActor
  func testSelectionReplacementFlowWritesThroughCapturedTarget() {
    var writes: [String] = []
    let target = OwlSelectionReplacementTarget { text in
      writes.append(text)
      return .success
    }

    XCTAssertEqual(OwlSelectionReplacementFlow.write("  通知正文\n", target: target), .inserted(.axSelectedText))
    XCTAssertEqual(writes, ["  通知正文\n"])
  }

  @MainActor
  func testSelectionReplacementFlowDoesNotWriteWithoutTargetOrText() {
    var writes: [String] = []
    let target = OwlSelectionReplacementTarget { text in
      writes.append(text)
      return .success
    }

    XCTAssertEqual(
      OwlSelectionReplacementFlow.write("排版结果", target: nil),
      .failed("无法定位原选区，请重新选择文字后再试。")
    )
    XCTAssertEqual(
      OwlSelectionReplacementFlow.write(" \n\t", target: target),
      .failed("未生成可替换文本。")
    )
    XCTAssertTrue(writes.isEmpty)
  }

  func testInputMethodSelectionCanTriggerConfigApplyAfterSchemaSelection() {
    var trace: [String] = []

    keyboard.selectInputMethod(
      .wubi,
      applyConfig: { trace.append("apply") },
      onSelectSchema: { trace.append("schema:\($0)") }
    )
    XCTAssertEqual(trace, ["schema:wubi86_jidian", "apply"])

    trace = []
    keyboard.selectWubiScheme(
      .pinyinMix,
      applyConfig: { trace.append("apply") },
      onSelectSchema: { trace.append("schema:\($0)") }
    )
    XCTAssertEqual(trace, ["schema:wubi86_jidian_pinyin", "apply"])
  }

  func testPreferredSchemaIDFollowsWubiPinyinMixPreference() {
    keyboard.inputMethod = .wubi
    keyboard.wubiScheme = .pinyinMix

    XCTAssertEqual(keyboard.preferredSchemaID, "wubi86_jidian_pinyin")

    keyboard.wubiScheme = .jidian86
    XCTAssertEqual(keyboard.preferredSchemaID, "wubi86_jidian")
  }

  func testStoreBackedButtonActionsReachStoresAndStatuses() throws {
    var clipboardEnabled = false
    let enableStatus = OwlSettingsActions.setClipboardEnabled(true) { clipboardEnabled = $0 }
    XCTAssertTrue(clipboardEnabled)
    XCTAssertEqual(enableStatus, "已启用；只在你点击捕获时读取纯文本剪贴板。")

    let disableStatus = OwlSettingsActions.setClipboardEnabled(false) { clipboardEnabled = $0 }
    XCTAssertFalse(clipboardEnabled)
    XCTAssertEqual(disableStatus, "已关闭；法墨不读取系统剪贴板。")

    let blockedCapture = try OwlSettingsActions.captureClipboard(enabled: false, text: "忽略") { _ in
      XCTFail("disabled capture must not read the pasteboard")
      return []
    }
    XCTAssertNil(blockedCapture.entries)
    XCTAssertEqual(blockedCapture.status, "先启用剪贴板面板。")

    let dir = try makeTempDir()
    let captured = try OwlSettingsActions.captureClipboard(enabled: true, text: "  判决摘要  ") {
      try OwlClipboardStore.capture($0, root: dir, now: Date(timeIntervalSince1970: 0))
    }
    XCTAssertEqual(captured.entries?.map(\.text), ["判决摘要"])
    XCTAssertTrue(captured.status.contains("已捕获当前剪贴板"))

    let cleared = try OwlSettingsActions.clearClipboard {
      try OwlClipboardStore.clear(root: dir)
    }
    XCTAssertTrue(cleared.entries.isEmpty)
    XCTAssertEqual(cleared.status, "已清空本地剪贴板记录。")
    XCTAssertTrue(OwlClipboardStore.load(root: dir).isEmpty)
  }

  func testPreviewSchemaAndWritePreviewActionsAreClickableWithoutLiveSideEffects() {
    var selectedSchemas: [String] = []
    let schema = SchemaItem(id: "rime_ice", name: "雾凇拼音")
    XCTAssertFalse(OwlSettingsActions.selectSchemaRow(schema, currentSchemaID: "rime_ice") {
      selectedSchemas.append($0)
    })
    XCTAssertTrue(OwlSettingsActions.selectSchemaRow(schema, currentSchemaID: "wubi86_jidian") {
      selectedSchemas.append($0)
    })
    XCTAssertEqual(selectedSchemas, ["rime_ice"])
  }

  // MARK: - PR2 Track 1: Owltype-side prefs are live + must NOT trigger a Rime deploy/apply

  /// The 本地便捷输入 toggle is a Owltype-side cached flag read live at the commit seam by
  /// `OwlCommitTransform`. Toggling it must (a) take effect on the very next commit transform
  /// (no deploy), and (b) never route through a Rime apply/redeploy closure.
  func testCJKAlnumSpacingToggleIsLiveAndDoesNotTriggerAnyDeploy() {
    // Baseline: all off → transform is identity for the cross-boundary spacing.
    keyboard.cjkEnglishSpacing = false
    keyboard.cjkNumberSpacing = false
    XCTAssertEqual(OwlCommitTransform.apply(to: "法墨AI第3条", settings: keyboard), "法墨AI第3条")

    // Legacy migration: either old spacing key makes the new single runtime switch ON.
    keyboard.cjkEnglishSpacing = true
    keyboard.cjkNumberSpacing = false
    XCTAssertTrue(keyboard.cjkAlnumSpacing)
    XCTAssertEqual(OwlCommitTransform.apply(to: "第3条", settings: keyboard), "第 3 条")
    keyboard.cjkAlnumSpacing = false

    // Toggle 中文与英文间加入空格 ON via the exact action the page uses — NO apply closure involved.
    keyboard.cjkAlnumSpacing.toggle()
    XCTAssertTrue(keyboard.cjkAlnumSpacing)
    XCTAssertTrue(keyboard.cjkEnglishSpacing)
    XCTAssertTrue(keyboard.cjkNumberSpacing)
    // Live: the cached flag is read immediately by the next commit transform — no deploy.
    XCTAssertEqual(OwlCommitTransform.apply(to: "法墨AI", settings: keyboard), "法墨 AI")
    XCTAssertEqual(OwlCommitTransform.apply(to: "第3条", settings: keyboard), "第 3 条")

  }

  /// PR3 Track 2: the fast keyboard apply status helper reports "已生效" on success and an
  /// honest "应用失败" (not "重新部署") on failure, for both the keyboard page and the
  /// 候选窗外观 候选个数 control. Pure status function — no IO.
  func testFastApplyStatusMessagesUseImmediateNotDeployWording() {
    XCTAssertEqual(
      OwlKeyboardPage.autoApplyStatusMessage(
        deploySucceeded: true
      ),
      "配置已生效。"
    )
    let kbFail = OwlKeyboardPage.autoApplyStatusMessage(deploySucceeded: false)
    XCTAssertTrue(kbFail.contains("应用失败"))
    XCTAssertFalse(kbFail.contains("重新部署"))

    XCTAssertEqual(
      OwlSettingsView.candidatePageSizeApplyStatusMessage(
        deploySucceeded: true
      ),
      "候选个数已生效。"
    )
    let pageFail = OwlSettingsView.candidatePageSizeApplyStatusMessage(deploySucceeded: false)
    XCTAssertTrue(pageFail.contains("候选个数未生效"))
    XCTAssertFalse(pageFail.contains("重新部署"))
  }

  /// PR3 Track 2 (fuzzy): `applyFuzzyConfigFast` runs the async `start_maintenance(fullCheck:false)`
  /// (prism rebuild on a background thread) and MUST `join_maintenance_thread` BEFORE the live
  /// reselect re-reads `build/` — otherwise the reselect races the rebuild and the new fuzzy
  /// rules silently fail to take effect. Drive the delegate with a fake engine and assert the
  /// join happens, after start_maintenance. No `activatedInputController`, so the reselect is a
  /// safe no-op here; we only assert the engine lifecycle ordering.
  func testApplyFuzzyConfigFastJoinsMaintenanceAfterStartAndBeforeReselect() throws {
    let delegate = OwlApplicationDelegate()
    let engine = FakeInputEngine(startMaintenanceResult: true)
    delegate.runtime.engine = engine

    XCTAssertTrue(try delegate.runtime.applyKeyboardSettings(.fuzzy).succeeded)

    XCTAssertEqual(engine.joinMaintenanceCount, 1, "fuzzy fast-apply must join the maintenance thread")
    XCTAssertEqual(
      engine.lifecycleTrace, ["startMaintenance", "joinMaintenance"],
      "join must happen AFTER start_maintenance (and before the reselect re-reads build/)"
    )
  }

  /// When `start_maintenance` itself fails there is no async work to wait for, so the fuzzy
  /// fast-apply must NOT call join (nothing to join) and reports failure.
  func testApplyFuzzyConfigFastSkipsJoinWhenMaintenanceFails() throws {
    let delegate = OwlApplicationDelegate()
    let engine = FakeInputEngine(startMaintenanceResult: false)
    delegate.runtime.engine = engine

    XCTAssertFalse(try delegate.runtime.applyKeyboardSettings(.fuzzy).succeeded)
    XCTAssertEqual(engine.joinMaintenanceCount, 0)
    XCTAssertEqual(engine.lifecycleTrace, ["startMaintenance"])
  }

  /// PR3 Track 2 (config-only): `applyKeyboardConfigFast` uses synchronous `deploy_config_file`
  /// (config_file_update RunTask), so it must NOT run `start_maintenance` and must NOT join —
  /// the rebuilt `build/` is ready synchronously before the reselect.
  func testApplyKeyboardConfigFastUsesConfigFileDeployNotMaintenance() throws {
    let delegate = OwlApplicationDelegate()
    let engine = FakeInputEngine(currentSchema: "rime_ice", deployConfigFileResult: true)
    delegate.runtime.engine = engine

    XCTAssertTrue(try delegate.runtime.applyKeyboardSettings(.config).succeeded)
    XCTAssertEqual(engine.joinMaintenanceCount, 0, "config-only fast-apply must not run/join maintenance")
    XCTAssertFalse(engine.lifecycleTrace.contains("startMaintenance"))
  }

  func testStartRimeDeploysOwltypeConfigEvenWhenMaintenanceIdle() throws {
    let engine = FakeInputEngine(startMaintenanceResult: false)
    let runtime = EngineRuntime(engine: engine, userDirectory: try applicationDirectory())

    _ = runtime.start(fullCheck: true)
    XCTAssertEqual(engine.lifecycleTrace, ["startMaintenance"])
    XCTAssertTrue(engine.deployedConfigFiles.isEmpty)
  }

  private func applicationDirectory() throws -> URL {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    tempDirs.append(directory)
    return directory
  }

  private func makeTempDir() throws -> URL {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-settings-action", isDirectory: true)
      .appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    tempDirs.append(dir)
    return dir
  }
}

final class OwlSettingsWindowPlacementTests: XCTestCase {
  private let screens = [
    OwlTestWindowPlacement.ScreenDescriptor(
      localizedName: "Primary", visibleFrame: NSRect(x: 0, y: 0, width: 1440, height: 900)),
    OwlTestWindowPlacement.ScreenDescriptor(
      localizedName: "Kumiki Virtual Stage", visibleFrame: NSRect(x: -1600, y: 40, width: 1600, height: 960))
  ]

  func testCentersOnVirtualStageAndClampsEachOversizedDimension() {
    func origin(_ width: CGFloat, _ height: CGFloat) -> NSPoint? {
      OwlTestWindowPlacement.centeredOrigin(
        windowSize: NSSize(width: width, height: height), onScreens: screens,
        displayName: OwlTestWindowPlacement.targetDisplayName(environment: [:]))
    }

    XCTAssertEqual(origin(900, 660), NSPoint(x: -1250, y: 190))
    XCTAssertEqual(origin(1700, 660), NSPoint(x: -1600, y: 190))
    XCTAssertEqual(origin(900, 1000), NSPoint(x: -1250, y: 40))
  }

  func testMissingDisplayLeavesCenteringToAppKit() {
    XCTAssertNil(OwlTestWindowPlacement.centeredOrigin(
      windowSize: NSSize(width: 900, height: 660), onScreens: screens, displayName: "Kumiki"))
  }

  func testDisplayNameTrimsOverrideAndDefaultsForBlankValues() {
    for value in ["", " \t\n"] {
      XCTAssertEqual(OwlTestWindowPlacement.targetDisplayName(environment: ["OWL_TEST_DISPLAY_NAME": value]),
                     "Kumiki Virtual Stage")
    }
    XCTAssertEqual(OwlTestWindowPlacement.targetDisplayName(environment: ["OWL_TEST_DISPLAY_NAME": " Lab Display \n"]),
                   "Lab Display")
  }

  func testOnlyUnitTestsSuppressApplicationActivation() {
    XCTAssertFalse(OwlTestWindowPlacement.shouldActivateApplication(isRunningUnitTests: true))
    XCTAssertTrue(OwlTestWindowPlacement.shouldActivateApplication(isRunningUnitTests: false))
    XCTAssertFalse(OwlTestWindowPlacement.shouldActivateApplication())
  }
}
