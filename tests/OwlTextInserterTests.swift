//
//  OwlTextInserterTests.swift
//  OwltypeTests — 技能输出回填插入（Vulcan 多策略兜底）
//
//  锁死梯子排序 + 编排 + 按 App 缓存（原语注入，无 AX/CGEvent）。真机三场景冒烟见 task AC7。
//  用 fresh OwlTextInserter() 实例避免 .shared 缓存跨测试泄漏。
//

import XCTest
@testable import Owltype

@MainActor
final class OwlTextInserterTests: XCTestCase {

  func testCaretInsertionPrefersIMKThenFallsBackToPaste() {
    var pasteCalled = false
    let directOutcome = OwlTemplateHostDelivery.insertCaretOrFallback(
      "hello",
      imkInsert: { _ in true },
      paste: { _ in pasteCalled = true; return true },
      copyOnly: { _ in true }
    )
    XCTAssertEqual(directOutcome, .inserted(.imkInsert))
    XCTAssertFalse(pasteCalled)

    let fallbackOutcome = OwlTemplateHostDelivery.insertCaretOrFallback(
      "world",
      imkInsert: { _ in false },
      paste: { _ in pasteCalled = true; return true },
      copyOnly: { _ in true }
    )
    XCTAssertEqual(fallbackOutcome, .inserted(.paste))
    XCTAssertTrue(pasteCalled)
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
