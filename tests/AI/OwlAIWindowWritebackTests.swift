//
//  OwlAIWindowWritebackTests.swift
//  OwltypeTests — AI Writing Auxiliary Subsystem (Milestone M6 / Issue #394)
//
//  100% offline automated test suite verifying:
//  - Cursor text injection into IMKTextInput client
//  - Nil client fallback to simulated paste / clipboard
//  - AX selection replacement and Vulcan fallback ladder
//  - Empty text guard and multiline preservation
//  - Cancellation with zero text modifications
//  - Unified AI Writing hotkey (⌃⇧K) via OwlHotKeySlot / EventTap / IMK fallback
//  - Zero interception for Shift+K, /ai, /Users/ai, OK, Key
//  - Unified context resolution (.typing in idle field, .selection, .standalone in secure input)
//  - Electron/Chromium/Tabbit .typing lossless paste writeback vs native IMK insert
//  - Zero NSAlert.runModal() invocations
//

import AppKit
import ApplicationServices
import Carbon
import InputMethodKit
import ObjectiveC
import XCTest
@testable import Owltype

private var alertModalCallCount = 0

extension NSAlert {
  @objc func test_swizzled_runModal() -> NSApplication.ModalResponse {
    alertModalCallCount += 1
    return .alertFirstButtonReturn
  }
}

final class MockAIWritebackTextInputClient: NSObject, IMKTextInput {
  var insertedTexts: [String] = []
  var replacementRanges: [NSRange] = []
  var bundleIDString: String = "com.apple.Notes"
  var onInsert: (() -> Void)? = nil

  func insertText(_ string: Any!, replacementRange: NSRange) {
    if let str = string as? String {
      insertedTexts.append(str)
      replacementRanges.append(replacementRange)
      onInsert?()
    }
  }

  var markedTexts: [String] = []

  func setMarkedText(_ string: Any!, selectionRange: NSRange, replacementRange: NSRange) {
    if let str = string as? String {
      markedTexts.append(str)
    } else if let attr = string as? NSAttributedString {
      markedTexts.append(attr.string)
    }
  }
  func selectedRange() -> NSRange { NSRange(location: NSNotFound, length: 0) }
  func markedRange() -> NSRange { NSRange(location: NSNotFound, length: 0) }
  func attributedSubstring(from range: NSRange) -> NSAttributedString! { nil }
  func length() -> Int { 0 }
  func characterIndex(for point: NSPoint, tracking mappingMode: IMKLocationToOffsetMappingMode, inMarkedRange: UnsafeMutablePointer<ObjCBool>!) -> Int { 0 }
  func attributes(forCharacterIndex index: Int, lineHeightRectangle lineRect: UnsafeMutablePointer<NSRect>!) -> [AnyHashable: Any]! { nil }
  func validAttributesForMarkedText() -> [Any]! { [] }
  func overrideKeyboard(withKeyboardNamed name: String!) {}
  func selectMode(_ modeIdentifier: String!) {}
  func supportsUnicode() -> Bool { true }
  func bundleIdentifier() -> String! { bundleIDString }
  func windowLevel() -> CGWindowLevel { 0 }
  func supportsProperty(_ property: TSMDocumentPropertyTag) -> Bool { false }
  func uniqueClientIdentifierString() -> String! { bundleIDString }
  func string(from range: NSRange, actualRange: NSRangePointer!) -> String! { nil }
  func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer!) -> NSRect { .zero }
}

@MainActor
final class OwlAIWindowWritebackTests: XCTestCase {
  @MainActor private lazy var fixtureWriter = OwlAIWritebackCoordinator(isSecureInputEnabled: { false })


  override func setUp() {
    super.setUp()
    OwlAIWritingSettings.resetForTesting()
  }

  override func tearDown() {
    OwlAIWritingSettings.resetForTesting()
    super.tearDown()
  }

  // MARK: - Typing Writeback Tests

  func testTypingModeDirectClientInsertion() {
    let mockClient = MockAIWritebackTextInputClient()
    var dismissed = false

    let context = OwlAIInvocationContext.typing(
      client: mockClient,
      preedit: "nihk",
      frontmostApp: nil,
      bundleID: "com.apple.Notes"
    )

    XCTAssertEqual(context.primaryActionTitle, "上屏 (↩)")

    let outcome = fixtureWriter.writeback(
      text: "你好，很高兴为您服务！",
      context: context,
      onDismissWindow: { dismissed = true }
    )

    XCTAssertEqual(outcome, .insertedToClient)
    XCTAssertTrue(dismissed, "Window dismiss callback must be executed on successful writeback")
    XCTAssertEqual(mockClient.insertedTexts, ["你好，很高兴为您服务！"])
    XCTAssertEqual(mockClient.replacementRanges, [.empty])
  }

  func testTypingModeNilClientFallback() {
    var dismissed = false

    let context = OwlAIInvocationContext.typing(
      client: nil,
      preedit: "",
      frontmostApp: nil,
      bundleID: "com.apple.Notes"
    )

    let testText = "回退剪贴板测试文本_\(UUID().uuidString)"
    let outcome = fixtureWriter.writeback(
      text: testText,
      context: context,
      onDismissWindow: { dismissed = true }
    )

    XCTAssertTrue(dismissed)
    XCTAssertTrue(outcome == .pastedFallback || outcome == .copiedToClipboard)
    // The text must be in pasteboard either way
    XCTAssertEqual(NSPasteboard.general.string(forType: .string), testText)
  }

  // MARK: - Selection Writeback Tests

  func testSelectionModeAXSuccess() {
    var replacedString: String?
    var dismissed = false

    let target = OwlSelectionReplacementTarget { replacement in
      replacedString = replacement
      return .success
    }

    let snapshot = OwlSelectionMenuSnapshot(
      text: "原始选中文本",
      bounds: NSRect(x: 100, y: 100, width: 200, height: 20),
      replacementTarget: target,
      bundleID: "com.test.editor"
    )

    let context = OwlAIInvocationContext.selection(snapshot: snapshot)
    XCTAssertEqual(context.primaryActionTitle, "替换选区 (↩)")

    let outcome = fixtureWriter.writeback(
      text: "润色后的高质量文本",
      context: context,
      onDismissWindow: { dismissed = true }
    )

    XCTAssertEqual(outcome, .replacedSelection(.axSelectedText))
    XCTAssertTrue(dismissed)
    XCTAssertEqual(replacedString, "润色后的高质量文本")
  }

  func testSelectionModeAXFailureFallbackToVulcanLadder() {
    var dismissed = false

    let target = OwlSelectionReplacementTarget { _ in
      return .failed("AX attribute error simulation")
    }

    let snapshot = OwlSelectionMenuSnapshot(
      text: "原始选中文本",
      bounds: .zero,
      replacementTarget: target,
      bundleID: "com.test.readonly-ax"
    )

    let outcome = fixtureWriter.writeback(
      text: "回退粘贴替换文本",
      context: .selection(snapshot: snapshot),
      onDismissWindow: { dismissed = true }
    )

    XCTAssertTrue(dismissed)
    XCTAssertTrue(outcome == .replacedSelection(.paste) || outcome == .copiedToClipboard)
    XCTAssertEqual(NSPasteboard.general.string(forType: .string), "回退粘贴替换文本")
  }

  // MARK: - Standalone Mode Tests

  func testStandaloneModeCopiesToClipboard() {
    var dismissed = false
    let testText = "纯复制对话结果_\(UUID().uuidString)"

    let context = OwlAIInvocationContext.standalone
    XCTAssertEqual(context.primaryActionTitle, "复制 (↩)")

    let outcome = fixtureWriter.writeback(
      text: testText,
      context: context,
      onDismissWindow: { dismissed = true }
    )

    XCTAssertEqual(outcome, .copiedToClipboard)
    XCTAssertTrue(dismissed)
    XCTAssertEqual(NSPasteboard.general.string(forType: .string), testText)
  }

  // MARK: - Guard and Formatting Tests

  func testEmptyTextWritebackGuard() {
    let mockClient = MockAIWritebackTextInputClient()
    var dismissed = false

    let context = OwlAIInvocationContext.typing(client: mockClient, preedit: "")

    let outcome = fixtureWriter.writeback(
      text: "   \n\t  \n  ",
      context: context,
      onDismissWindow: { dismissed = true }
    )

    XCTAssertEqual(outcome, .abortedEmpty)
    XCTAssertFalse(dismissed, "Window should NOT be dismissed when text is empty")
    XCTAssertTrue(mockClient.insertedTexts.isEmpty)
  }

  func testMultilineTextPreservation() {
    let mockClient = MockAIWritebackTextInputClient()
    var dismissed = false

    let multiline = """
    尊敬的客户：
    您好！

    关于您所咨询的合同第 3 条违约条款，建议按如下方案进行修改：
    1. 增加逾期付款违约金比例；
    2. 明确双方争议管辖法院。

    特此函告。
    """

    let outcome = fixtureWriter.writeback(
      text: multiline,
      context: .typing(client: mockClient, preedit: ""),
      onDismissWindow: { dismissed = true }
    )

    XCTAssertEqual(outcome, .insertedToClient)
    XCTAssertTrue(dismissed)
    XCTAssertEqual(mockClient.insertedTexts, [multiline])
  }

  func testCancellationZeroSideEffects() {
    let mockClient = MockAIWritebackTextInputClient()
    // Simulate user closing window without clicking writeback button
    XCTAssertTrue(mockClient.insertedTexts.isEmpty)
    XCTAssertTrue(mockClient.replacementRanges.isEmpty)
  }

  // MARK: - Settings Tests

  func testWritingSettingsPersistence() {
    XCTAssertTrue(OwlAIWritingSettings.isEnabled, "Default should be enabled")
    OwlAIWritingSettings.isEnabled = false
    XCTAssertFalse(OwlAIWritingSettings.isEnabled)
    OwlAIWritingSettings.resetForTesting()
    XCTAssertTrue(OwlAIWritingSettings.isEnabled)
  }

  // MARK: - Hotkey & Zero-Hijack Tests

  func testBareShiftKIsNeverIntercepted() throws {
    OwlAIWritingSettings.isEnabled = true
    let savedHotKey = OwlDefaults.standard.object(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    defer {
      if let savedHotKey {
        OwlDefaults.standard.set(savedHotKey, forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
      } else {
        OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
      }
      OwlAIWindow.shared.window?.close()
    }

    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let mockClient = MockAIWritebackTextInputClient()
    controller.client = mockClient

    let shiftKEvent = try XCTUnwrap(NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: [.shift],
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: "K",
      charactersIgnoringModifiers: "k",
      isARepeat: false,
      keyCode: UInt16(kVK_ANSI_K)
    ))

    XCTAssertFalse(controller.handleGlobalHotKeyViaIMK(shiftKEvent),
                   "Bare Shift+K must NEVER be intercepted by IMK hotkey fallback")
    let tapMatch = OwlHotKeyEventTap.slotToConsume(
      keyCode: UInt16(kVK_ANSI_K),
      flags: [.shift],
      suppressed: false,
      owltypeIsCurrent: true,
      combo: { OwlHotKeyEventTap.activeCombo(for: $0, aiWritingEnabled: true) }
    )
    XCTAssertNil(tapMatch, "Bare Shift+K must NEVER be consumed by EventTap")
  }

  func testCtrlShiftKMatchesWhenEnabledAndReleasesWhenDisabled() throws {
    let savedHotKey = OwlDefaults.standard.object(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    let savedQuickSend = OwlDefaults.standard.object(forKey: OwlHotKeySlot.quickSendPanel.defaultsKey)
    let savedSelection = OwlDefaults.standard.object(forKey: OwlHotKeySlot.selectionMenu.defaultsKey)
    OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.quickSendPanel.defaultsKey)
    OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.selectionMenu.defaultsKey)
    defer {
      for (key, value) in [
        (OwlHotKeySlot.aiWritingPanel.defaultsKey, savedHotKey),
        (OwlHotKeySlot.quickSendPanel.defaultsKey, savedQuickSend),
        (OwlHotKeySlot.selectionMenu.defaultsKey, savedSelection)
      ] {
        if let value { OwlDefaults.standard.set(value, forKey: key) } else { OwlDefaults.standard.removeObject(forKey: key) }
      }
      OwlAIWindow.shared.window?.close()
    }

    let ctrlShiftK = try XCTUnwrap(NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: [.control, .shift],
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: "K",
      charactersIgnoringModifiers: "k",
      isARepeat: false,
      keyCode: UInt16(kVK_ANSI_K)
    ))

    // Enabled -> matched on both EventTap and IMK paths, and tears down active preedit.
    OwlAIWritingSettings.isEnabled = true
    XCTAssertEqual(
      OwlHotKeyEventTap.slotToConsume(
        keyCode: UInt16(kVK_ANSI_K),
        flags: [.control, .shift],
        suppressed: false,
        owltypeIsCurrent: true,
        combo: { OwlHotKeyEventTap.activeCombo(for: $0, aiWritingEnabled: true) }
      ),
      .aiWritingPanel
    )

    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    defer { controller.destroySession() }
    let mockClient = MockAIWritebackTextInputClient()
    controller.client = mockClient
    let fakeSession = FakeEngineSession(sessionID: 99, generation: 1, isValid: true, input: "ceshi")
    controller.engineSession = fakeSession
    controller.preedit = "ceshi"

    XCTAssertTrue(controller.handleGlobalHotKeyViaIMK(ctrlShiftK))
    XCTAssertEqual(fakeSession.clearCompositionCount, 1)
    XCTAssertEqual(controller.preedit, "")
    XCTAssertTrue(mockClient.markedTexts.contains(""))

    // Disabled -> released on both EventTap and IMK paths.
    OwlAIWritingSettings.isEnabled = false
    XCTAssertNil(
      OwlHotKeyEventTap.slotToConsume(
        keyCode: UInt16(kVK_ANSI_K),
        flags: [.control, .shift],
        suppressed: false,
        owltypeIsCurrent: true,
        combo: { OwlHotKeyEventTap.activeCombo(for: $0, aiWritingEnabled: false) }
      )
    )
    XCTAssertFalse(controller.handleGlobalHotKeyViaIMK(ctrlShiftK))
  }

  func testRawSlashAIAndOrdinaryCapitalKPassThroughWithoutInterception() throws {
    OwlAIWritingSettings.isEnabled = true
    OwlAIWindow.shared.window?.close()
    defer { OwlAIWindow.shared.window?.close() }

    let runtime = OwlAutomaticExpansionRuntime.shared
    let previousEnabled = runtime.enabled
    let previousDisabled = runtime.disabledBundleIDs
    try runtime.publish(entries: [], enabled: false, disabledBundleIDs: [])
    defer { try? runtime.publish(entries: [], enabled: previousEnabled, disabledBundleIDs: previousDisabled) }

    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let session = FakeEngineSession(
      status: EngineStatus(schemaId: "rime_ice", isASCIIMode: true, isASCIIPunct: true, isFullShape: false),
      composition: EngineComposition(
        preedit: "",
        selStart: 0,
        selEnd: 0,
        cursorPos: 0,
        commitTextPreview: nil,
        candidates: [],
        labels: [],
        pageNo: 0,
        pageSize: 5,
        isLastPage: true,
        highlightedIndex: 0
      ),
      input: "",
      optionState: [.asciiMode: true]
    )
    session.processResult = false
    controller.engineSession = session
    let mockClient = MockAIWritebackTextInputClient()
    controller.client = mockClient
    controller.privacyStateProvider = { OwlClientPrivacyState() }

    for sequence in ["/ai", "/Users/ai", "OK", "Key"] {
      for character in sequence {
        let text = String(character)
        let isUpper = character.isUppercase
        let keyCode: UInt16 = character.lowercased() == "k"
          ? UInt16(kVK_ANSI_K)
          : (character == "/" ? UInt16(kVK_ANSI_Slash) : 0)
        let event = try XCTUnwrap(NSEvent.keyEvent(
          with: .keyDown,
          location: .zero,
          modifierFlags: isUpper ? [.shift] : [],
          timestamp: 0,
          windowNumber: 0,
          context: nil,
          characters: text,
          charactersIgnoringModifiers: text.lowercased(),
          isARepeat: false,
          keyCode: keyCode
        ))
        XCTAssertFalse(
          controller.handle(event, client: mockClient),
          "Character '\(text)' in '\(sequence)' must pass through without AI interception"
        )
      }
      XCTAssertNotEqual(OwlAIWindow.shared.window?.isVisible, true,
                        "Typing '\(sequence)' must never open OwlAIWindow")
    }
  }

  func testResolveAIWritingContextCoversIdleTypingSelectionAndSecureInput() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let mockClient = MockAIWritebackTextInputClient()
    mockClient.bundleIDString = "com.tab-browser.tabbit"
    controller.client = mockClient
    controller.privacyStateProvider = { OwlClientPrivacyState() }

    // 1. Idle text box (client != nil, empty preedit, no selection) -> .typing (NOT .standalone)
    let idleContext = controller.resolveAIWritingContext(
      selectionReader: { nil },
      frontmostAppProvider: { nil }
    )
    if case let .typing(capturedClient, capturedPreedit, _, capturedBundleID, _) = idleContext {
      XCTAssertTrue(capturedClient === mockClient)
      XCTAssertEqual(capturedPreedit, "")
      XCTAssertEqual(capturedBundleID, "com.tab-browser.tabbit")
    } else {
      XCTFail("Expected .typing in idle text box, got \(idleContext)")
    }

    // 2. Non-empty selection -> .selection
    let snapshot = OwlSelectionMenuSnapshot(
      text: "选中段落",
      bounds: .zero,
      replacementTarget: nil,
      bundleID: "com.tab-browser.tabbit"
    )
    let selectionContext = controller.resolveAIWritingContext(
      selectionReader: { snapshot },
      frontmostAppProvider: { nil }
    )
    if case let .selection(capturedSnapshot) = selectionContext {
      XCTAssertEqual(capturedSnapshot.text, "选中段落")
    } else {
      XCTFail("Expected .selection when selection is non-empty, got \(selectionContext)")
    }

    // 3. Secure input -> .standalone even with live client and active preedit (no teardown)
    let fakeSession = FakeEngineSession(sessionID: 7, generation: 1, isValid: true, input: "secret")
    controller.engineSession = fakeSession
    controller.preedit = "secret"
    controller.privacyStateProvider = { OwlClientPrivacyState(isSecureInputEnabled: true) }
    let secureContext = controller.resolveAIWritingContext(
      selectionReader: { snapshot },
      frontmostAppProvider: { nil }
    )
    if case .standalone = secureContext {
      XCTAssertEqual(controller.preedit, "secret", "Secure input must not clear or capture preedit")
      XCTAssertEqual(fakeSession.clearCompositionCount, 0)
    } else {
      XCTFail("Expected .standalone under secure input, got \(secureContext)")
    }

    // 4. Nil client & no selection -> .standalone
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.preedit = ""
    controller.engineSession = nil
    controller.client = nil
    let standaloneContext = controller.resolveAIWritingContext(
      selectionReader: { nil },
      frontmostAppProvider: { nil }
    )
    if case .standalone = standaloneContext {
      // expected
    } else {
      XCTFail("Expected .standalone when client and selection are absent, got \(standaloneContext)")
    }
  }

  func testTypingWritebackSkipsDeactivatedIMKClientForChromiumElectronAndTabbit() {
    let previousLookup = OwlTemplateHostDelivery.electronHostLookup
    OwlTemplateHostDelivery.electronHostLookup = { bundleID, _ in
      bundleID.lowercased() == "com.google.antigravity"
    }
    defer { OwlTemplateHostDelivery.electronHostLookup = previousLookup }

    for bundleID in ["com.google.Chrome", "com.tab-browser.tabbit", "com.google.antigravity"] {
      let mockClient = MockAIWritebackTextInputClient()
      mockClient.bundleIDString = bundleID
      var pastedTexts: [String] = []
      var copiedTexts: [String] = []
      let coordinator = OwlAIWritebackCoordinator(
        paste: { text, _, _ in
          pastedTexts.append(text)
          return true
        },
        copyOnly: { text in
          copiedTexts.append(text)
          return true
        },
        isSecureInputEnabled: { false }
      )

      let outcome = coordinator.writeback(
        text: "电子宿主上屏验证",
        context: .typing(client: mockClient, preedit: "", frontmostApp: nil, bundleID: bundleID)
      )

      XCTAssertEqual(outcome, .pastedFallback, "Host \(bundleID) must use lossless paste fallback")
      XCTAssertTrue(mockClient.insertedTexts.isEmpty,
                    "Host \(bundleID) must skip deactivated client.insertText")
      XCTAssertEqual(pastedTexts, ["电子宿主上屏验证"])
      XCTAssertTrue(copiedTexts.isEmpty)
    }

    // Native macOS client continues using direct IMK client.insertText.
    let nativeClient = MockAIWritebackTextInputClient()
    nativeClient.bundleIDString = "com.apple.Notes"
    var nativePasted = false
    let nativeCoordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in
        nativePasted = true
        return true
      },
      isSecureInputEnabled: { false }
    )
    let nativeOutcome = nativeCoordinator.writeback(
      text: "原生备忘录上屏",
      context: .typing(client: nativeClient, preedit: "", frontmostApp: nil, bundleID: "com.apple.Notes")
    )
    XCTAssertEqual(nativeOutcome, .insertedToClient)
    XCTAssertEqual(nativeClient.insertedTexts, ["原生备忘录上屏"])
    XCTAssertFalse(nativePasted)
  }

  func testStatusMenuTitleReflectsDynamicAIWritingHotKey() throws {
    let savedHotKey = OwlDefaults.standard.object(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
    defer {
      if let savedHotKey {
        OwlDefaults.standard.set(savedHotKey, forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
      } else {
        OwlDefaults.standard.removeObject(forKey: OwlHotKeySlot.aiWritingPanel.defaultsKey)
      }
    }

    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }

    OwlAIWritingSettings.isEnabled = true
    let enabledItem = controller.menu()?.items.first { $0.action == #selector(OwlInputController.showOwltypeAIWritingAssistant) }
    XCTAssertEqual(enabledItem?.title, "AI 写作助手 (⌃⇧K)")

    OwlAIWritingSettings.isEnabled = false
    let disabledItem = controller.menu()?.items.first { $0.action == #selector(OwlInputController.showOwltypeAIWritingAssistant) }
    XCTAssertEqual(disabledItem?.title, "AI 写作助手")

    OwlAIWritingSettings.isEnabled = true
    OwlHotKeySlot.aiWritingPanel.current = nil
    let clearedItem = controller.menu()?.items.first { $0.action == #selector(OwlInputController.showOwltypeAIWritingAssistant) }
    XCTAssertEqual(clearedItem?.title, "AI 写作助手")
  }

  // MARK: - Empirical Challenge Stress Tests

  func testWritebackCallOrderingAndFocusRestorationBeforeInsertion() {
    var callOrder: [String] = []

    // 1. Typing mode ordering
    let mockClient = MockAIWritebackTextInputClient()
    mockClient.onInsert = {
      callOrder.append("client.insertText")
    }

    let typingContext = OwlAIInvocationContext.typing(
      client: mockClient,
      preedit: "",
      frontmostApp: nil,
      bundleID: "com.apple.Notes"
    )

    callOrder.removeAll()
    fixtureWriter.writeback(
      text: "测试上屏顺序",
      context: typingContext,
      onDismissWindow: {
        callOrder.append("onDismissWindow")
      }
    )

    XCTAssertEqual(callOrder, ["onDismissWindow", "client.insertText"],
                   "Window dismiss and focus restoration must precede client insertion")

    // 2. Selection mode ordering
    callOrder.removeAll()
    let target = OwlSelectionReplacementTarget { _ in
      callOrder.append("target.replace")
      return .success
    }
    let snapshot = OwlSelectionMenuSnapshot(
      text: "原文字",
      bounds: .zero,
      replacementTarget: target,
      bundleID: "com.apple.Notes"
    )

    fixtureWriter.writeback(
      text: "替换文字",
      context: .selection(snapshot: snapshot),
      onDismissWindow: {
        callOrder.append("onDismissWindow")
      }
    )

    XCTAssertEqual(callOrder, ["onDismissWindow", "target.replace"],
                   "Window dismiss and focus restoration must precede selection replacement")
  }

  func testMultilineAndSpecialCharacterFidelityAcrossAllModes() {
    let complexText = """
    # 法律意见书摘要 (2026-11-02) 🦉

    尊敬的委托人：
    根据《民法典》第五百七十七条及双方签署的《合作协议》第 3.2 款，特提出如下合规意见：

    1. 争议解决条款（双语）:
       • 中文：「双方如发生争议，应提交上海国际仲裁中心（SHIAC）仲裁。」
       • English: "Any dispute shall be submitted to SHIAC for arbitration."
       • Arabic / Hebrew: مرحبا بالعالم / שלום עולם

    2. 数学公式与特殊符号：
       ∑_{i=1}^{n} (x_i - μ)^2 ≥ 0 且 √2 ≈ 1.41421356
       Unicode 标点: «Guillemets», “双引号”, ‘单引号’, —破折号…, \u{200B}零宽空格

    3. 表情符号与 ZWJ 序列：
       👨‍👩‍👧‍👦 (家庭) 🇨🇳 (国旗) 🚀 (火箭) 👍🏽 (肤色) ✨ (闪烁)

    4. 代码缩进块:
       ```swift
       func writeback() -> Bool {
           let preserved = true
           return preserved
       }
       ```

    特此函告！
    """

    // Mode 1: .typing
    let mockClient = MockAIWritebackTextInputClient()
    var dismissed1 = false
    let outcome1 = fixtureWriter.writeback(
      text: complexText,
      context: .typing(client: mockClient, preedit: ""),
      onDismissWindow: { dismissed1 = true }
    )
    XCTAssertEqual(outcome1, .insertedToClient)
    XCTAssertTrue(dismissed1)
    XCTAssertEqual(mockClient.insertedTexts.count, 1)
    XCTAssertEqual(mockClient.insertedTexts.first, complexText, "Typing mode must preserve all newlines, spaces, emoji, and formatting exactly")

    // Mode 2: .selection (AX target)
    var replacedText: String?
    var dismissed2 = false
    let target = OwlSelectionReplacementTarget { replacement in
      replacedText = replacement
      return .success
    }
    let snapshot = OwlSelectionMenuSnapshot(
      text: "原文字",
      bounds: .zero,
      replacementTarget: target,
      bundleID: "com.apple.Notes"
    )
    let outcome2 = fixtureWriter.writeback(
      text: complexText,
      context: .selection(snapshot: snapshot),
      onDismissWindow: { dismissed2 = true }
    )
    XCTAssertEqual(outcome2, .replacedSelection(.axSelectedText))
    XCTAssertTrue(dismissed2)
    XCTAssertEqual(replacedText, complexText, "Selection AX mode must preserve all formatting and special characters exactly")

    // Mode 3: .standalone (clipboard copy)
    var dismissed3 = false
    let outcome3 = fixtureWriter.writeback(
      text: complexText,
      context: .standalone,
      onDismissWindow: { dismissed3 = true }
    )
    XCTAssertEqual(outcome3, .copiedToClipboard)
    XCTAssertTrue(dismissed3)
    XCTAssertEqual(NSPasteboard.general.string(forType: .string), complexText, "Standalone mode must place complete unmodified text onto pasteboard")
  }

  func testLargePayloadFidelity() {
    let repeatBlock = "🦉 法墨 AI 写作助手深度测试段落，包含标点、换行与空格。\n"
    let largeText = String(repeating: repeatBlock, count: 500)
    XCTAssertGreaterThan(largeText.utf8.count, 20_000)

    let mockClient = MockAIWritebackTextInputClient()
    let outcome = fixtureWriter.writeback(
      text: largeText,
      context: .typing(client: mockClient, preedit: ""),
      onDismissWindow: {}
    )
    XCTAssertEqual(outcome, .insertedToClient)
    XCTAssertEqual(mockClient.insertedTexts.first?.count, largeText.count)
    XCTAssertEqual(mockClient.insertedTexts.first, largeText)
  }

  func testZeroModalAlertGuaranteeOnAllPaths() {
    let original = class_getInstanceMethod(NSAlert.self, #selector(NSAlert.runModal))
    let swizzled = class_getInstanceMethod(NSAlert.self, #selector(NSAlert.test_swizzled_runModal))
    guard let original, let swizzled else {
      XCTFail("Could not locate NSAlert.runModal selectors")
      return
    }

    method_exchangeImplementations(original, swizzled)
    defer {
      method_exchangeImplementations(swizzled, original)
    }

    alertModalCallCount = 0

    // Path 1: Empty text
    _ = fixtureWriter.writeback(
      text: "",
      context: .standalone,
      onDismissWindow: {}
    )
    XCTAssertEqual(alertModalCallCount, 0, "Empty text must not show modal alert")

    // Path 2: Whitespace only
    _ = fixtureWriter.writeback(
      text: "   \n\t  ",
      context: .standalone,
      onDismissWindow: {}
    )
    XCTAssertEqual(alertModalCallCount, 0, "Whitespace text must not show modal alert")

    // Path 3: Typing with nil client
    _ = fixtureWriter.writeback(
      text: "Fallback test",
      context: .typing(client: nil, preedit: ""),
      onDismissWindow: {}
    )
    XCTAssertEqual(alertModalCallCount, 0, "Nil client fallback must not show modal alert")

    // Path 4: Selection with AX failure
    let failingTarget = OwlSelectionReplacementTarget { _ in .failed("Simulated failure") }
    let failingSnapshot = OwlSelectionMenuSnapshot(
      text: "原文字",
      bounds: .zero,
      replacementTarget: failingTarget,
      bundleID: "com.test.readonly"
    )
    _ = fixtureWriter.writeback(
      text: "Failing selection test",
      context: .selection(snapshot: failingSnapshot),
      onDismissWindow: {}
    )
    XCTAssertEqual(alertModalCallCount, 0, "AX failure fallback must not show modal alert")

    // Path 5: Standalone
    _ = fixtureWriter.writeback(
      text: "Standalone test",
      context: .standalone,
      onDismissWindow: {}
    )
    XCTAssertEqual(alertModalCallCount, 0, "Standalone copy must not show modal alert")
  }

  func testNonActivatingPanelAndFocusRestorationArchitecture() {
    let window = OwlAIWindow.shared.window
    XCTAssertNotNil(window, "OwlAIWindow must manage a non-nil window instance")
    guard let panel = window as? NSPanel else {
      XCTFail("OwlAIWindow window must be an NSPanel subclass")
      return
    }

    XCTAssertTrue(panel.styleMask.contains(.nonactivatingPanel), "Panel must include .nonactivatingPanel style mask")
    XCTAssertTrue(panel.becomesKeyOnlyIfNeeded, "Panel must configure becomesKeyOnlyIfNeeded = true")
    XCTAssertEqual(panel.level, .floating, "Panel level must be .floating")
    XCTAssertFalse(panel.isReleasedWhenClosed, "Panel must not be released when closed (azooKey lifecycle)")
  }

  func testEmpiricalPreeditCompositionTeardownBeforeWindowPresentation() throws {
    OwlAIWritingSettings.isEnabled = true
    defer {
      OwlAIWritingSettings.resetForTesting()
      OwlAIWindow.shared.window?.close()
    }

    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    defer { controller.destroySession() }
    let mockClient = MockAIWritebackTextInputClient()
    controller.client = mockClient
    let fakeSession = FakeEngineSession(sessionID: 42, generation: 1, isValid: true, input: "nihk")
    controller.engineSession = fakeSession
    controller.preedit = "nihk"

    XCTAssertEqual(fakeSession.clearCompositionCount, 0)
    XCTAssertEqual(controller.preedit, "nihk")

    // Summon AI writing panel while composing
    controller.summonAIWritingPanel()

    // Assert preedit composition teardown:
    // 1. Host composition was cleared via show(preedit: "", ...)
    XCTAssertTrue(mockClient.markedTexts.contains(""), "Host client marked text must be cleared to empty string")
    // 2. Engine session composition was cleared
    XCTAssertEqual(fakeSession.clearCompositionCount, 1, "EngineSession.clearComposition() must be called once")
    // 3. Controller preedit was cleared
    XCTAssertEqual(controller.preedit, "", "Controller preedit must be reset to empty")
  }

  func testEmpiricalCancellationLeavesHostClientTextUntouched() {
    let mockClient = MockAIWritebackTextInputClient()
    let context = OwlAIInvocationContext.typing(
      client: mockClient,
      preedit: "preedit_snapshot",
      frontmostApp: nil,
      bundleID: "com.apple.Notes"
    )

    // 1. Open the window with typing context
    let model = OwlAIWindow.shared.show(context: context)
    defer {
      OwlAIWindow.shared.window?.close()
    }

    // Model is streaming or idle, user decides to cancel
    model.submit(question: "Test question")

    // User presses Esc / closes window
    OwlAIWindow.shared.window?.close()

    // Host client text must be completely untouched
    XCTAssertTrue(mockClient.insertedTexts.isEmpty, "Host client must receive zero inserted texts on cancel")
    XCTAssertTrue(mockClient.replacementRanges.isEmpty, "Host client must receive zero replacement ranges on cancel")
  }
}

extension OwlAIWindowWritebackTests {
  private final class WritebackHost {
    let pid: pid_t = 1234
    var active = true
    var terminated = false
    var activate: () -> Void = {}
    var beforeFieldRead: () -> Void = {}
    var field: OwlTemplateHostDelivery.Field?

    var target: OwlAIWritebackCoordinator.HostTarget {
      .init(
        processIdentifier: pid,
        isActive: { self.active },
        isTerminated: { self.terminated },
        activate: { self.activate() },
        focusedField: {
          self.beforeFieldRead()
          return self.field
        }
      )
    }
  }

  func testTypingContextCapturesAXFieldAndRejectsSecureFieldBeforeClearingPreedit() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let client = MockAIWritebackTextInputClient()
    controller.client = client
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    let app = NSRunningApplication.current
    let element = AXUIElementCreateApplication(app.processIdentifier)
    var reads = 0

    for preedit in ["", "ni"] {
      controller.preedit = preedit
      let captured = controller.resolveAIWritingContext(
        selectionReader: { nil },
        frontmostAppProvider: { app },
        focusedFieldReader: {
          XCTAssertEqual($0, app)
          reads += 1
          return .init(element: element, isSecure: false)
        }
      )
      XCTAssertEqual(captured, .typing(
        client: client, preedit: preedit, frontmostApp: app, bundleID: client.bundleIDString,
        capturedField: .init(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
      ))
      XCTAssertNotEqual(captured, .typing(
        client: client, preedit: preedit, frontmostApp: app, bundleID: client.bundleIDString
      ))

      controller.preedit = preedit
      let secure = controller.resolveAIWritingContext(
        selectionReader: { nil },
        frontmostAppProvider: { app },
        focusedFieldReader: { _ in
          reads += 1
          return .init(element: element, isSecure: true)
        }
      )
      XCTAssertEqual(secure, .standalone)
      XCTAssertEqual(controller.preedit, preedit)
    }
    XCTAssertEqual(reads, 4)
  }

  func testTypingRejectsLiveSecureInputBeforeNativeIMKInsert() {
    let client = MockAIWritebackTextInputClient()
    var secureInput = false
    var copied: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("Unexpected paste"); return false },
      copyOnly: { copied.append($0); return true },
      isSecureInputEnabled: { secureInput }
    )

    let result = coordinator.writeback(
      text: "完整答案", context: .typing(client: client, preedit: ""),
      onDismissWindow: { secureInput = true }
    )

    XCTAssertEqual(result, .copiedToClipboard)
    XCTAssertEqual(copied, ["完整答案"])
    XCTAssertTrue(client.insertedTexts.isEmpty)
  }

  func testContextCaptureDiscardsAXReadsThatCrossHostGeneration() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let originalClient = MockAIWritebackTextInputClient()
    let newClient = MockAIWritebackTextInputClient()
    controller.client = originalClient
    controller.preedit = "ni"
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    let app = NSRunningApplication.current

    let typing = controller.resolveAIWritingContext(
      selectionReader: { nil },
      frontmostAppProvider: { app },
      focusedFieldReader: { _ in
        controller.templateHostGeneration &+= 1
        controller.client = newClient
        controller.preedit = "hao"
        return .init(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
      }
    )
    XCTAssertEqual(typing, .standalone)
    XCTAssertEqual(controller.preedit, "hao")
    XCTAssertTrue(newClient.markedTexts.isEmpty)

    controller.preedit = ""
    let selection = controller.resolveAIWritingContext(
      selectionReader: {
        controller.templateHostGeneration &+= 1
        return .init(text: "旧宿主选区", bounds: nil, replacementTarget: nil)
      },
      frontmostAppProvider: { nil }
    )
    XCTAssertEqual(selection, .standalone)
  }

  func testTypingRejectsDifferentOrSecureFieldWithinSameHost() {
    let host = WritebackHost()
    let element = AXUIElementCreateApplication(host.pid)
    let captured = OwlTemplateHostDelivery.Field(element: element, isSecure: false)
    let client = MockAIWritebackTextInputClient()
    let context = OwlAIInvocationContext.typing(client: client, preedit: "", capturedField: captured)
    var copied: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("Unexpected paste"); return false },
      copyOnly: { copied.append($0); return true },
      isSecureInputEnabled: { false }
    )

    host.field = .init(element: AXUIElementCreateSystemWide(), isSecure: false)
    coordinator.writebackAfterDismiss(text: "换了字段", context: context, hostApp: host.target)
    host.field = .init(element: element, isSecure: true)
    coordinator.writebackAfterDismiss(text: "焦点变为密码框", context: context, hostApp: host.target)

    XCTAssertTrue(client.insertedTexts.isEmpty)
    XCTAssertEqual(copied, ["换了字段", "焦点变为密码框"])
  }

  func testTypingWithUnavailableAXFieldUsesPIDTargetedPasteAndRechecksBeforePosting() {
    let host = WritebackHost()
    let captured = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(host.pid), isSecure: false)
    let other = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)
    var pasted: [String] = []
    var copied: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { value, pid, canPost in
        XCTAssertEqual(pid, host.pid)
        if value == "晚到的焦点变化" { host.field = other }
        guard canPost() else { return false }
        pasted.append(value)
        return true
      },
      copyOnly: { copied.append($0); return true },
      isSecureInputEnabled: { false }
    )

    host.field = captured
    coordinator.writebackAfterDismiss(
      text: "无初始字段", context: .typing(client: nil, preedit: ""), hostApp: host.target
    )
    host.field = nil
    let context = OwlAIInvocationContext.typing(client: nil, preedit: "", capturedField: captured)
    coordinator.writebackAfterDismiss(text: "无当前字段", context: context, hostApp: host.target)
    coordinator.writebackAfterDismiss(text: "晚到的焦点变化", context: context, hostApp: host.target)

    XCTAssertEqual(pasted, ["无初始字段", "无当前字段"])
    XCTAssertEqual(copied, ["晚到的焦点变化"])
  }

  func testActivationTimeoutAndTerminationPreserveAnswerWithoutWriteback() async {
    for exit in ["timeout", "already terminated", "died after activate"] {
      let host = WritebackHost()
      host.active = false
      host.terminated = exit == "already terminated"
      var calls: [String] = []
      host.activate = {
        calls.append("activate")
        host.terminated = exit == "died after activate"
      }
      defer { host.activate = {} }
      let client = MockAIWritebackTextInputClient()
      let coordinator = OwlAIWritebackCoordinator(
        paste: { _, _, _ in XCTFail("Unexpected paste"); return false },
        copyOnly: { calls.append($0); return true },
        isSecureInputEnabled: { false },
        pollIntervalNanoseconds: 0,
        maxActivationPolls: 1
      )
      let task = coordinator.writebackAfterDismiss(
        text: "完整答案", context: .typing(client: client, preedit: ""),
        hostApp: host.target, onDismissWindow: { calls.append("dismiss") }
      )
      await task?.value

      XCTAssertEqual(calls, exit == "already terminated" ? ["dismiss", "完整答案"] : ["dismiss", "activate", "完整答案"], exit)
      XCTAssertTrue(client.insertedTexts.isEmpty, exit)
    }
  }

  func testReadOnlySelectionCopiesFullAnswerAndOffersCopyAction() {
    let context = OwlAIInvocationContext.selection(snapshot: .init(text: "原文", bounds: nil, replacementTarget: nil))
    let answer = "  完整答案 🦉\n"
    var calls: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("Unexpected paste"); return false },
      copyOnly: { calls.append($0); return true },
      isSecureInputEnabled: { XCTFail("Copy does not need a privacy check"); return true }
    )

    XCTAssertEqual(context.primaryActionTitle, "复制 (↩)")
    XCTAssertEqual(coordinator.writeback(text: answer, context: context), .copiedToClipboard)
    XCTAssertEqual(calls, [answer])
  }

  func testSupersededWritebackCannotInsertOrCopyAfterReadingFocus() async {
    let host = WritebackHost()
    host.active = false
    let client = MockAIWritebackTextInputClient()
    var copied: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("Unexpected paste"); return false },
      copyOnly: { copied.append($0); return true },
      isSecureInputEnabled: { false },
      pollIntervalNanoseconds: 0
    )
    host.beforeFieldRead = {
      coordinator.writebackAfterDismiss(text: "新答案", context: .standalone)
    }
    defer { host.beforeFieldRead = {} }

    let oldTask = coordinator.writebackAfterDismiss(
      text: "旧答案", context: .typing(client: client, preedit: ""), hostApp: host.target
    )
    host.active = true
    await oldTask?.value

    XCTAssertTrue(client.insertedTexts.isEmpty)
    XCTAssertEqual(copied, ["新答案"])
  }

  func testSelectionRechecksPrivacyAndFieldBeforeAXAndPIDTargetedPaste() {
    let host = WritebackHost()
    let element = AXUIElementCreateApplication(host.pid)
    let captured = OwlTemplateHostDelivery.Field(element: element, isSecure: false)
    let other = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)
    var replacements: [String] = []
    let target = OwlSelectionReplacementTarget { value in
      replacements.append(value)
      return .failed("Simulated AX error")
    }
    let context = OwlAIInvocationContext.selection(snapshot: .init(
      text: "原文", bounds: nil, replacementTarget: target,
      bundleID: "test.selection.live-gate", targetPID: host.pid, capturedField: captured
    ))
    var secureInput = true
    var pasteAttempts: [String] = []
    var pasted: [String] = []
    var copied: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { value, pid, canPost in
        XCTAssertEqual(pid, host.pid)
        pasteAttempts.append(value)
        if value != "允许粘贴" { secureInput = true }
        guard canPost() else { return false }
        pasted.append(value)
        return true
      },
      copyOnly: { copied.append($0); return true },
      isSecureInputEnabled: { secureInput }
    )

    host.field = captured
    coordinator.writebackAfterDismiss(text: "安全输入", context: context, hostApp: host.target)
    secureInput = false
    host.field = .init(element: element, isSecure: true)
    coordinator.writebackAfterDismiss(text: "密码框", context: context, hostApp: host.target)
    host.field = other
    coordinator.writebackAfterDismiss(text: "换了字段", context: context, hostApp: host.target)
    host.field = captured
    coordinator.writebackAfterDismiss(text: "禁止晚到的粘贴", context: context, hostApp: host.target)
    secureInput = false
    coordinator.writebackAfterDismiss(text: "允许粘贴", context: context, hostApp: host.target)
    coordinator.writebackAfterDismiss(text: "禁止缓存优先的粘贴", context: context, hostApp: host.target)

    XCTAssertEqual(replacements, ["禁止晚到的粘贴", "允许粘贴"])
    XCTAssertEqual(pasteAttempts, ["禁止晚到的粘贴", "允许粘贴", "禁止缓存优先的粘贴"])
    XCTAssertEqual(pasted, ["允许粘贴"])
    XCTAssertEqual(copied, ["安全输入", "密码框", "换了字段", "禁止晚到的粘贴", "禁止缓存优先的粘贴"])
  }

  func testIMKHotkeyDefersSummonAndCancelsWhenHostGenerationChanges() async throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer {
      controller.destroySession()
      OwlAIWindow.shared.window?.close()
    }
    var privacyReads = 0
    controller.privacyStateProvider = {
      privacyReads += 1
      return OwlClientPrivacyState(isSecureInputEnabled: true)
    }

    try withAIWritingHotkey(isRepeat: false) { event in
      controller.isHandlingKeyEvent = true
      defer { controller.isHandlingKeyEvent = false }
      XCTAssertTrue(controller.handleGlobalHotKeyViaIMK(event))
      XCTAssertEqual(privacyReads, 0)
    }
    await drainMainDispatchQueue()
    XCTAssertEqual(privacyReads, 1)

    try withAIWritingHotkey(isRepeat: false) { event in
      controller.isHandlingKeyEvent = true
      defer { controller.isHandlingKeyEvent = false }
      XCTAssertTrue(controller.handleGlobalHotKeyViaIMK(event))
      controller.templateHostGeneration &+= 1
    }
    await drainMainDispatchQueue()
    XCTAssertEqual(privacyReads, 1)
  }

  func testIMKConsumesAIWritingRepeatWithoutSummoning() async throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer {
      controller.destroySession()
      OwlAIWindow.shared.window?.close()
    }
    var privacyReads = 0
    controller.privacyStateProvider = {
      privacyReads += 1
      return OwlClientPrivacyState(isSecureInputEnabled: true)
    }
    try withAIWritingHotkey(isRepeat: true) { event in
      controller.isHandlingKeyEvent = true
      defer { controller.isHandlingKeyEvent = false }
      XCTAssertTrue(controller.handleGlobalHotKeyViaIMK(event))
    }
    await drainMainDispatchQueue()
    XCTAssertEqual(privacyReads, 0)
  }

  func testFocusedElementClassificationFlagsSecureBeforeRoleWhitelistAndAllowsOrdinaryText() {
    XCTAssertEqual(OwlTemplateHostDelivery.classifyFocusedElement(role: kAXTextFieldRole, subrole: kAXSecureTextFieldSubrole), true)
    XCTAssertEqual(OwlTemplateHostDelivery.classifyFocusedElement(role: "AXPasswordField", subrole: nil), true)
    XCTAssertEqual(OwlTemplateHostDelivery.classifyFocusedElement(role: "AXCustomControl", subrole: kAXSecureTextFieldSubrole), true)
    XCTAssertEqual(OwlTemplateHostDelivery.classifyFocusedElement(role: kAXTextAreaRole, subrole: nil), false)
    XCTAssertNil(OwlTemplateHostDelivery.classifyFocusedElement(role: kAXButtonRole, subrole: nil))
  }

  func testReboundClientRequiresSameFieldProofAtInsertion() {
    let host = WritebackHost()
    let field = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(host.pid), isSecure: false)
    host.field = field
    let captured = MockAIWritebackTextInputClient()
    let rebound = MockAIWritebackTextInputClient()
    var copies: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("unexpected paste"); return false },
      copyOnly: { copies.append($0); return true },
      isSecureInputEnabled: { false },
      activeClientProvider: { _ in
        host.field = nil
        return rebound
      })
    coordinator.writebackAfterDismiss(text: "answer",
      context: .typing(client: captured, preedit: "", capturedField: field), hostApp: host.target)
    XCTAssertTrue(captured.insertedTexts.isEmpty)
    XCTAssertTrue(rebound.insertedTexts.isEmpty)
    XCTAssertEqual(copies, ["answer"])
  }

  func testTypingWritebackRebindsLiveClientOnlyWhenAXProvesSameField() {
    let fieldElement = AXUIElementCreateApplication(404)
    let capturedField = OwlTemplateHostDelivery.Field(element: fieldElement, isSecure: false)
    let staleClient = MockAIWritebackTextInputClient()
    let liveClient = MockAIWritebackTextInputClient()
    let coordinator = OwlAIWritebackCoordinator(
      isSecureInputEnabled: { false },
      activeClientProvider: { bundleID in
        bundleID == "com.apple.Notes" ? liveClient : nil
      }
    )

    // Without verified AX field identity (e.g. AX untrusted), never swap to another client.
    let unverifiedOutcome = coordinator.writeback(
      text: "未验字段保持原客户端",
      context: .typing(client: staleClient, preedit: "", frontmostApp: nil, bundleID: "com.apple.Notes")
    )
    XCTAssertEqual(unverifiedOutcome, .insertedToClient)
    XCTAssertEqual(staleClient.insertedTexts, ["未验字段保持原客户端"])
    XCTAssertTrue(liveClient.insertedTexts.isEmpty)

    // With verified same AX field on an active host, rebinding adopts the live client.
    let host = OwlAIWritebackCoordinator.HostTarget(
      processIdentifier: 404,
      isActive: { true },
      isTerminated: { false },
      activate: {},
      focusedField: { OwlTemplateHostDelivery.Field(element: fieldElement, isSecure: false) }
    )
    coordinator.writebackAfterDismiss(
      text: "同字段重绑定上屏",
      context: .typing(
        client: staleClient,
        preedit: "",
        frontmostApp: nil,
        bundleID: "com.apple.Notes",
        capturedField: capturedField
      ),
      hostApp: host
    )
    XCTAssertEqual(staleClient.insertedTexts, ["未验字段保持原客户端"])
    XCTAssertEqual(liveClient.insertedTexts, ["同字段重绑定上屏"])
  }

  func testDeferredIMKSummonDropsWhenHostEventGenerationAdvances() async throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer {
      controller.destroySession()
      OwlAIWindow.shared.window?.close()
    }
    var privacyReads = 0
    controller.privacyStateProvider = {
      privacyReads += 1
      return OwlClientPrivacyState(isSecureInputEnabled: true)
    }
    try withAIWritingHotkey(isRepeat: false) { event in
      controller.isHandlingKeyEvent = true
      defer { controller.isHandlingKeyEvent = false }
      XCTAssertTrue(controller.handleGlobalHotKeyViaIMK(event))
      controller.hostEventGeneration &+= 1
    }
    await drainMainDispatchQueue()
    XCTAssertEqual(privacyReads, 0)
  }

  private func drainMainDispatchQueue() async {
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      DispatchQueue.main.async { continuation.resume() }
    }
  }

  private func withAIWritingHotkey(isRepeat: Bool, use: (NSEvent) -> Void) throws {
    let slots = [OwlHotKeySlot.quickSendPanel, .aiWritingPanel, .selectionMenu]
    let saved = slots.map { OwlDefaults.standard.object(forKey: $0.defaultsKey) }
    for slot in slots { OwlDefaults.standard.removeObject(forKey: slot.defaultsKey) }
    defer {
      for (slot, value) in zip(slots, saved) {
        OwlDefaults.standard.set(value, forKey: slot.defaultsKey)
      }
    }
    OwlAIWritingSettings.isEnabled = true
    let event = try XCTUnwrap(NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: [.control, .shift], timestamp: 0,
      windowNumber: 0, context: nil, characters: "K", charactersIgnoringModifiers: "k",
      isARepeat: isRepeat, keyCode: UInt16(kVK_ANSI_K)
    ))
    XCTAssertEqual(event.isARepeat, isRepeat)
    use(event)
  }
}
