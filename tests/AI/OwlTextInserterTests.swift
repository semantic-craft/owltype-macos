//
//  OwlTextInserterTests.swift
//  OwltypeTests — 技能输出回填插入（Vulcan 多策略兜底）
//
//  锁死梯子排序 + 编排 + 按 App 缓存（原语注入，无 AX/CGEvent）。真机三场景冒烟见 task AC7。
//  用 fresh OwlTextInserter() 实例避免 .shared 缓存跨测试泄漏。
//

import AppKit
import XCTest
@testable import Owltype

@MainActor
final class OwlTextInserterTests: XCTestCase {

  func testSelectionFallbackWithoutPIDOnlyCopies() {
    var copies: [String] = []
    let outcome = OwlSelectionReplacementFlow.write(
      "rewrite", target: .init { _ in .failed("AX unavailable") },
      paste: { _ in XCTFail("Paste without PID"); return true },
      copyOnly: { copies.append($0); return true })
    XCTAssertEqual(outcome, .copiedToClipboard)
    XCTAssertEqual(copies, ["rewrite"])
  }

  func testSelectionPasteRechecksOriginalFieldEvenWhenCached() {
    let original = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(1234), isSecure: false)
    let other = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)
    var focused: OwlTemplateHostDelivery.Field? = original
    let host = OwlAIWritebackCoordinator.HostTarget(
      processIdentifier: 1234, isActive: { true }, isTerminated: { false }, activate: {}, focusedField: { focused })
    let bundle = UUID().uuidString
    var writes: [String] = []
    var posted: [pid_t] = []
    var copied: [String] = []
    func write(_ text: String, pid: pid_t = 1234) -> OwlInsertOutcome {
      OwlSelectionReplacementFlow.write(
        text, target: .init { value in
          writes.append(value)
          return .failed("AX unavailable")
        }, bundleID: bundle, targetPID: pid, capturedField: original, host: { host }, isSecureInputEnabled: { false },
        targetedPaste: { value, destination, canPost in
          if value == "late change" { focused = other }
          guard canPost() else { return false }
          posted.append(destination)
          return true
        }, copyOnly: { copied.append($0); return true })
    }

    XCTAssertEqual(write("match"), .inserted(.paste))
    XCTAssertEqual(write("wrong PID", pid: 5678), .copiedToClipboard)
    XCTAssertEqual(write("late change"), .copiedToClipboard)
    XCTAssertEqual(write("changed field"), .copiedToClipboard)
    focused = nil
    XCTAssertEqual(write("missing field"), .copiedToClipboard)
    focused = .init(element: original.element, isSecure: true)
    XCTAssertEqual(write("secure"), .copiedToClipboard)
    XCTAssertEqual(writes, ["match"])
    XCTAssertEqual(posted, [1234])
    XCTAssertEqual(copied, ["wrong PID", "late change", "changed field", "missing field", "secure"])
  }

  func testCaretInsertionPrefersIMKThenFallsBackToPaste() {
    var pasteCalled = false
    let directOutcome = OwlTemplateHostDelivery.insertCaretOrFallback(
      "hello",
      privacy: .init(), imkInsert: { _ in true },
      paste: { _ in pasteCalled = true; return true },
      copyOnly: { _ in true }
    )
    XCTAssertEqual(directOutcome, .inserted(.imkInsert))
    XCTAssertFalse(pasteCalled)

    let fallbackOutcome = OwlTemplateHostDelivery.insertCaretOrFallback(
      "world",
      privacy: .init(), imkInsert: { _ in false },
      paste: { _ in pasteCalled = true; return true },
      copyOnly: { _ in true }
    )
    XCTAssertEqual(fallbackOutcome, .inserted(.paste))
    XCTAssertTrue(pasteCalled)
  }

  func testCaretUsesLiveRangeOverridesAfterPanelFocus() {
    let delegate = NSApp.owlAppDelegate
    let saved = delegate.clientWorkarounds
    defer { delegate.clientWorkarounds = saved }
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    delegate.clientWorkarounds = .init(forceDeniedCapabilitiesByBundleID: [client.appID: [.surroundingText]])
    let denied = OwlTemplateHostDelivery.insertCaretOrFallback("paste", client: client,
      bundleID: client.appID, privacy: .init(), paste: { _ in true })
    XCTAssertEqual(denied, .inserted(.paste))
    XCTAssertEqual(client.text.string, "")

    client.appID = "com.google.Chrome"
    delegate.clientWorkarounds = .init(forceAllowedCapabilitiesByBundleID: [client.appID: [.selectedRange, .surroundingText]])
    let allowed = OwlTemplateHostDelivery.insertCaretOrFallback("native", client: client,
      bundleID: client.appID, privacy: .init(), paste: { _ in XCTFail("unexpected paste"); return false }, copyOnly: { _ in false })
    XCTAssertEqual(allowed, .inserted(.imkInsert))
    XCTAssertEqual(client.text.string, "native")
  }

  func testReentrantSelectionCannotConsumeOuterFallback() {
    let inserter = OwlTextInserter()
    var pasted: [String] = []
    let outcome = inserter.insert("outer", bundleID: "com.outer", axSet: {
      _ = inserter.insert("inner", bundleID: "com.inner", axSet: { true },
        paste: { _ in false }, copyOnly: { _ in false })
      return false
    }, paste: { pasted.append($0); return true }, copyOnly: { _ in false })
    XCTAssertEqual(outcome, .inserted(.paste))
    XCTAssertEqual(pasted, ["outer"])
  }

  func testCaretRechecksSecureInputAfterCapabilityLookup() {
    let previous = OwlTemplateHostDelivery.electronHostLookup
    defer { OwlTemplateHostDelivery.electronHostLookup = previous }
    var secure = false
    OwlTemplateHostDelivery.electronHostLookup = { _, _ in secure = true; return false }
    let client = MockAIWritebackTextInputClient()
    var copies: [String] = []
    let coordinator = OwlAIWritebackCoordinator(
      paste: { _, _, _ in XCTFail("unexpected paste"); return false },
      copyOnly: { copies.append($0); return true }, isSecureInputEnabled: { secure })
    let outcome = coordinator.writeback(text: "answer", context: .typing(client: client, preedit: ""))
    XCTAssertEqual(outcome, .copiedToClipboard)
    XCTAssertEqual(copies, ["answer"])
    XCTAssertTrue(client.insertedTexts.isEmpty)
  }

  // MARK: - AC2 AX 成功

  func testAXSuccessInsertsDirectlyWithoutFallbacks() {
    var pasteCalled = false
    var copyCalled = false
    let inserter = OwlTextInserter()
    let outcome = inserter.insert(
      "x", bundleID: "com.a",
      axSet: { true },
      paste: { _ in pasteCalled = true; return true },
      copyOnly: { _ in copyCalled = true; return true }
    )
    XCTAssertEqual(outcome, .inserted(.axSelectedText))
    XCTAssertFalse(pasteCalled)
    XCTAssertFalse(copyCalled)
  }

  // MARK: - AC3 AX 失败 → paste

  func testPasteFallbackWhenAXFails() {
    var copyCalled = false
    let inserter = OwlTextInserter()
    let outcome = inserter.insert(
      "x", bundleID: "com.a",
      axSet: { false },
      paste: { _ in true },
      copyOnly: { _ in copyCalled = true; return true }
    )
    XCTAssertEqual(outcome, .inserted(.paste))
    XCTAssertFalse(copyCalled)
  }

  // MARK: - AC4 都失败 → clipboardOnly 终态

  func testClipboardOnlyWhenAXAndPasteFail() {
    var copied: String?
    let inserter = OwlTextInserter()
    let outcome = inserter.insert(
      "hello", bundleID: "com.a",
      axSet: { false },
      paste: { _ in false },
      copyOnly: { copied = $0; return true }
    )
    XCTAssertEqual(outcome, .copiedToClipboard)
    XCTAssertEqual(copied, "hello")
  }

  func testClipboardFallbackCannotOverwriteAnInFlightPaste() throws {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("original", forType: .string))
    var restore: (() -> Void)?
    XCTAssertTrue(OwlPasteInserter.paste("first", pasteboard: pasteboard, preflightPostEvent: { true },
      postKey: { true }, scheduleRestore: { restore = $0 }))

    let paste: (String) -> Bool = { text in
      OwlPasteInserter.paste(text, pasteboard: pasteboard, preflightPostEvent: { true }, postKey: { true })
    }
    let copy: (String) -> Bool = { OwlPasteInserter.copyOnly($0, pasteboard: pasteboard) }
    let caret = OwlTemplateHostDelivery.insertCaretOrFallback("second", paste: paste, copyOnly: copy)
    XCTAssertEqual(caret, .failed("插入失败。"))
    let selection = OwlTextInserter().insert("second", bundleID: nil, axSet: { false }, paste: paste, copyOnly: copy)
    XCTAssertEqual(selection, .failed("插入失败。"))
    XCTAssertEqual(pasteboard.string(forType: .string), "first")
    try XCTUnwrap(restore)()
    XCTAssertEqual(pasteboard.string(forType: .string), "original")
  }

  // MARK: - AC5 缓存

  func testCacheTriesLastWinnerFirst() {
    let inserter = OwlTextInserter()
    // 首次：AX 失败、paste 赢 → 缓存 com.a = .paste。
    _ = inserter.insert("x", bundleID: "com.a", axSet: { false }, paste: { _ in true }, copyOnly: { _ in true })
    // 二次：paste 应先试；axSet 不该被调用。
    var axCalled = false
    let outcome = inserter.insert(
      "y", bundleID: "com.a",
      axSet: { axCalled = true; return true },
      paste: { _ in true },
      copyOnly: { _ in true }
    )
    XCTAssertEqual(outcome, .inserted(.paste))
    XCTAssertFalse(axCalled)
  }

  func testCacheIsPerBundle() {
    let inserter = OwlTextInserter()
    _ = inserter.insert("x", bundleID: "com.a", axSet: { false }, paste: { _ in true }, copyOnly: { _ in true })
    // 另一个 bundle → 无缓存 → axSet 先试。
    var axCalled = false
    _ = inserter.insert(
      "y", bundleID: "com.b",
      axSet: { axCalled = true; return true },
      paste: { _ in true },
      copyOnly: { _ in true }
    )
    XCTAssertTrue(axCalled)
  }
}
