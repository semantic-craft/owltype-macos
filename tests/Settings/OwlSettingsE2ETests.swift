//
//  OwlSettingsE2ETests.swift
//  OwltypeTests
//
//  End-to-end contracts for settings that must persist, generate the intended Rime
//  patches, or reach the runtime homes used by the input method.
//

import Foundation
import Observation
import XCTest
@testable import Owltype

final class OwlSettingsE2ETests: XCTestCase {
  private var tempDirs: [URL] = []

  override func tearDown() {
    for dir in tempDirs {
      try? FileManager.default.removeItem(at: dir)
    }
    tempDirs = []
    super.tearDown()
  }

  func testKeyboardSettingsPersistAndReachRimePatchAndRuntimeTransforms() throws {
    let defaults = makeIsolatedDefaults(prefix: "KeyboardE2E")
    let keyboard = OwlKeyboardSettings(defaults: defaults)
    keyboard.inputMethod = .wubi
    keyboard.wubiScheme = .pinyinMix
    keyboard.doublePinyin = .mspy
    keyboard.shiftSwitchCJK = false
    keyboard.cjkPunctToggle = true
    keyboard.pageSize = 9
    keyboard.pageMinusEquals = true
    keyboard.pageBrackets = true
    keyboard.pageCommaPeriod = true
    keyboard.select23Semicolon = true
    keyboard.slashSymbolMenu = true
    keyboard.cjkAlnumSpacing = true
    keyboard.appEnglishBundleIDs = ["com.apple.Terminal", "bad:key", "com.apple.Terminal"]
    keyboard.set(.wubiCodeHint, true)
    keyboard.set(.wubiAutoClear, true)
    keyboard.wubiCandidateMode = .singleOnly
    keyboard.zhz = true
    keyboard.chc = true
    keyboard.anang = true

    let reopened = OwlKeyboardSettings(defaults: defaults)
    XCTAssertEqual(reopened.inputMethod, .wubi)
    XCTAssertEqual(reopened.wubiScheme, .pinyinMix)
    XCTAssertEqual(reopened.doublePinyin, .mspy)
    XCTAssertFalse(reopened.shiftSwitchCJK)
    XCTAssertEqual(reopened.pageSize, 9)
    XCTAssertTrue(reopened.slashSymbolMenu)
    XCTAssertEqual(reopened.appEnglishBundleIDs, ["com.apple.Terminal"])
    XCTAssertEqual(reopened.fuzzySnapshot.enabledCount, 3)

    XCTAssertEqual(OwlCommitTransform.apply(to: "法墨AI第3条", settings: reopened), "法墨 AI 第 3 条")
    XCTAssertEqual(OwlCommitTransform.apply(to: "1. 第一项\n", settings: reopened), "1. 第一项\n")
  }

  func testPanelEmojiSkinAIAndExperimentalSettingsPersistToRuntimeHomes() throws {
    let defaults = makeIsolatedDefaults(prefix: "SettingsE2E")
    let host = OwlSettingsHost.stub(defaults: defaults)
    let panelSettings = host.panel
    panelSettings.edit(.appearance(.dark))
    panelSettings.edit(.size(.large))
    panelSettings.edit(.orientation(.vertical))
    panelSettings.edit(.font(.notoSerifSC))
    panelSettings.edit(.animationsEnabled(false))
    panelSettings.edit(.skin(.wuda))
    host.ai.cloudEnabled = true
    host.ai.deepSeekModel = "deepseek-reasoner"

    host.skills.polishEnabled = false
    host.ai.aiAssociationEnabled = true
    host.ai.aiEnglishCandidateEnabled = true
    host.ai.jevDiscriminativeRerankEnabled = true
    host.ai.aiWritingPanelEnabled = false
    host.ai.askWebSearchEnabled = true
    host.keyboard.candidateEmojiEnabled = false
    host.keyboard.keyboardRerankEnabled = true
    host.keyboard.settledRerankEnabled = true

    let reopened = OwlSettingsHost.stub(defaults: defaults)
    XCTAssertFalse(reopened.skills.polishEnabled)
    XCTAssertTrue(reopened.ai.aiAssociationEnabled)
    XCTAssertTrue(reopened.ai.aiEnglishCandidateEnabled)
    XCTAssertTrue(reopened.ai.jevDiscriminativeRerankEnabled)
    XCTAssertFalse(reopened.ai.aiWritingPanelEnabled)
    XCTAssertTrue(reopened.ai.askWebSearchEnabled)
    XCTAssertFalse(reopened.keyboard.candidateEmojiEnabled)
    XCTAssertTrue(reopened.keyboard.keyboardRerankEnabled)
    XCTAssertTrue(reopened.keyboard.settledRerankEnabled)
    XCTAssertEqual(reopened.panel.snapshot().appearance, .dark)
    XCTAssertEqual(reopened.panel.snapshot().size, .large)
    XCTAssertTrue(reopened.panel.snapshot().orientation.isVertical(engineVertical: false, schemaID: "rime_ice"))
    XCTAssertEqual(reopened.panel.snapshot().font.selection, .notoSerifSC)
    XCTAssertFalse(reopened.panel.snapshot().animationsEnabled)
    XCTAssertEqual(reopened.panel.snapshot().skin, .wuda)
    XCTAssertTrue(reopened.ai.cloudEnabled)
    XCTAssertEqual(reopened.ai.deepSeekModel, "deepseek-v4-pro")
  }

  func testIsolatedRerankChangesDoNotRefreshLiveInputSessions() {
    let keyboard = OwlKeyboardSettings(defaults: makeIsolatedDefaults())
    let observer = NotificationCenter.default.addObserver(
      forName: .owlRerankPreferencesDidChange, object: nil, queue: nil
    ) { _ in XCTFail("Isolated writes must not reach the live controller") }
    defer { NotificationCenter.default.removeObserver(observer) }
    keyboard.keyboardRerankEnabled.toggle()
    keyboard.settledRerankEnabled.toggle()
  }

  func testOpenSettingsObservesExternalEdits() {
    let defaults = makeIsolatedDefaults()
    let host = OwlSettingsHost.stub(defaults: defaults)
    let changes = expectation(description: "Views invalidated")
    changes.expectedFulfillmentCount = 4
    withObservationTracking { _ = host.keyboard.traditionalOutput } onChange: { changes.fulfill() }
    withObservationTracking { _ = host.panel.skin } onChange: { changes.fulfill() }
    withObservationTracking { _ = host.ai.aiWritingPanelEnabled } onChange: { changes.fulfill() }
    withObservationTracking { _ = host.skills.polishEnabled } onChange: { changes.fulfill() }
    defaults.set(true, forKey: "OwlKeyboardTraditionalOutput")
    defaults.set("wuda", forKey: "OwlSkin")
    defaults.set(false, forKey: "OwlAIWritingPanelEnabled")
    defaults.set(false, forKey: "OwlSkillPolishEnabled")
    wait(for: [changes], timeout: 1)
    XCTAssertTrue(host.keyboard.traditionalOutput)
    XCTAssertEqual(host.panel.skin, .wuda)
    XCTAssertFalse(host.ai.aiWritingPanelEnabled)
    XCTAssertFalse(host.skills.polishEnabled)
  }

  func testStoreBackedSettingsUseIsolatedLocalStorage() throws {
    let dataDir = try makeTempDir()
    let defaults = makeIsolatedDefaults(prefix: "OwlSettingsE2E")

    var template = OwlTemplateEntry(title: "法墨测试", body: "法墨测试")
    template.trigger = "mtycs"
    template.invocationMode = .candidate
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: [template]),
      dataDir: dataDir
    )
    XCTAssertEqual(try OwlTemplateStore.load(dataDir: dataDir).entries, [template])

    XCTAssertFalse(OwlClipboardStore.isEnabled(defaults: defaults))
    OwlClipboardStore.setEnabled(true, defaults: defaults)
    XCTAssertTrue(OwlClipboardStore.isEnabled(defaults: defaults))
    let clipboard = try OwlClipboardStore.capture("  判决摘要  ", root: dataDir, now: Date(timeIntervalSince1970: 0))
    XCTAssertEqual(clipboard.map(\.text), ["判决摘要"])
    try OwlClipboardStore.clear(root: dataDir)
    XCTAssertTrue(OwlClipboardStore.load(root: dataDir).isEmpty)
  }

  private func makeTempDir() throws -> URL {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-settings-e2e", isDirectory: true)
      .appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    tempDirs.append(dir)
    return dir
  }
}
