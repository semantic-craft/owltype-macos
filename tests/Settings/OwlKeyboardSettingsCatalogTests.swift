//
//  OwlKeyboardSettingsCatalogTests.swift
//  OwltypeTests
//
//  One parity check over every keyboard switch: defaults agree, stored values survive
//  reopening, and every engine option is a name the Rust FFI handles.
//

import Foundation
import XCTest
@testable import Owltype

final class OwlKeyboardSettingsCatalogTests: XCTestCase {
  private var suiteName = ""
  private var defaults: UserDefaults!

  override func setUp() {
    super.setUp()
    let isolated = makeIsolatedDefaultsSuite(prefix: "im.owltype.inputmethod.Owltype.catalog-tests")
    defaults = isolated.defaults
    suiteName = isolated.suiteName
  }

  override func tearDown() {
    defaults = nil
    suiteName = ""
    super.tearDown()
  }

  /// Keys and defaults that shipped before the catalog. They are user data: a row may be added,
  /// but none of these may be renamed or change default unintentionally.
  /// The two paging rows moved to 水杉's defaults on purpose (#315); 2.5.9 defaults pairing off.
  /// Stored values are untouched.
  private let shipped: [String: Bool] = [
    "OwlKeyboardWubiAutoCommitUnique": true, "OwlKeyboardWubiFifthCodeTopCommit": true,
    "OwlKeyboardWubiCodeHint": false, "OwlKeyboardWubiZWildcard": false,
    "OwlKeyboardWubiAutoClear": false, "OwlKeyboardWubiZReverseLookup": true,
    "OwlKeyboardWubiEnglishChannel": false, "OwlKeyboardWubiUserDictLearning": true,
    "OwlKeyboardPinyinQuickPhraseCandidates": false, "OwlKeyboardCJKPunctToggle": false,
    "OwlKeyboardShiftSwitchCJK": true, "OwlKeyboardGoodOldCapsLock": true,
    "OwlKeyboardPageMinusEquals": true, "OwlKeyboardPageBrackets": false,
    "OwlKeyboardPageCommaPeriod": true, "OwlKeyboardSelect23Semicolon": false,
    "OwlKeyboardSlashSymbolMenu": false, "OwlKeyboardAngleSymbolMenu": false,
    "OwlKeyboardTraditionalOutput": false, "OwlKeyboardDefaultAsciiMode": false,
    "OwlKeyboardDefaultFullShape": false, "OwlKeyboardAutoPairBrackets": false,
    "OwlKeyboardSmartPunctuation": true, "OwlKeyboardSmartPunctuationRepeat": true,
    "OwlKeyboardSmartPunctuationSpace": false, "OwlKeyboardCJKEnglishSpacing": false,
    "OwlKeyboardCJKNumberSpacing": false,
  ]

  func testEverySwitchHasItsShippedDefault() {
    let catalog = OwlKeyboardSettings(defaults: defaults)
    let keys = OwlKeyboardSwitch.allCases.map(\.key)
    XCTAssertEqual(Set(keys).count, keys.count, "two switches share a UserDefaults key")
    for toggle in OwlKeyboardSwitch.allCases {
      XCTAssertEqual(catalog.load(toggle), toggle.defaultValue, "\(toggle) unwritten key reads its default")
      if let shippedDefault = shipped[toggle.key] {
        XCTAssertEqual(toggle.defaultValue, shippedDefault, "\(toggle) changed a shipped default")
      }
    }
    XCTAssertTrue(Set(keys).isSuperset(of: shipped.keys), "a shipped key was renamed or dropped")
  }

  func testStoredValuesSurviveReopeningAndStayPlainBools() {
    let catalog = OwlKeyboardSettings(defaults: defaults)
    for toggle in OwlKeyboardSwitch.allCases {
      catalog.set(toggle, !toggle.defaultValue)
    }

    let reopened = OwlKeyboardSettings(defaults: defaults)
    for toggle in OwlKeyboardSwitch.allCases {
      let expected = !toggle.defaultValue
      XCTAssertEqual(reopened[toggle], expected, "\(toggle) load")
      XCTAssertEqual(defaults.object(forKey: toggle.key) as? Bool, expected, "\(toggle) stored form")
    }
    XCTAssertEqual(Set(defaults.persistentDomain(forName: suiteName)?.keys.map { $0 } ?? []),
                   Set(OwlKeyboardSwitch.allCases.map(\.key)), "set writes exactly its own key")
    XCTAssertTrue(reopened.cjkAlnumSpacing, "the derived spacing switch follows its two keys")
  }

  func testEngineOptionsAreTheNamesTheRustSessionHandles() throws {
    XCTAssertEqual(OwlKeyboardSwitch.engineOptions.map(\.name), [
      "wubi_auto_commit_unique", "wubi_fifth_code_top_commit", "wubi_code_hint", "wubi_z_wildcard",
      "wubi_auto_clear", "wubi_z_reverse_lookup", "wubi_english_channel", "wubi_user_dict_learning",
      "quick_phrase_candidates",
    ])
    XCTAssertEqual(OwlKeyboardSwitch.cjkPunctToggle.row.application, .sessionOption(.asciiPunct))

    // The FFI ignores unknown option names, so a typo would silently do nothing: every name must
    // be handled either by `apply_session_option` in `lib.rs` or staged in `configure` in
    // `session_runtime.rs`.
    let ffiDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("rust/crates/owl-msime-ffi/src")
    let libSource = try String(contentsOf: ffiDir.appendingPathComponent("lib.rs"), encoding: .utf8)
    let runtimeSource = try String(
      contentsOf: ffiDir.appendingPathComponent("session_runtime.rs"), encoding: .utf8)
    for option in OwlKeyboardSwitch.engineOptions {
      let handledInLib = libSource.contains("\"\(option.name)\" =>")
      let handledInConfigure = runtimeSource.contains("flag(\"\(option.name)\"")
        || runtimeSource.contains(".get(\"\(option.name)\"")
      XCTAssertTrue(
        handledInLib || handledInConfigure,
        "FFI has no set_option / configure handler for \(option.name)")
    }
    XCTAssertTrue(libSource.contains("\"\(EngineOption.asciiPunct.rawValue)\" =>"))
  }

  func testDirectWritesAndRemovalsInvalidateWarmCaches() {
    let store = OwlKeyboardSettings(defaults: defaults)
    let peer = OwlKeyboardSettings(defaults: defaults)
    for toggle in OwlKeyboardSwitch.allCases {
      store.set(toggle, !toggle.defaultValue)
      XCTAssertEqual(peer[toggle], !toggle.defaultValue)
      defaults.removeObject(forKey: toggle.key)
      XCTAssertEqual(store[toggle], toggle.defaultValue)
      defaults.set(!toggle.defaultValue, forKey: toggle.key)
      XCTAssertEqual(store[toggle], !toggle.defaultValue)
    }
    store.pageSize = 6
    XCTAssertEqual(store.pageSize, 6)
    defaults.set(5, forKey: "OwlKeyboardPageSize")
    XCTAssertEqual(store.pageSize, 5)
    let mask = store.fuzzyMask
    defaults.set(true, forKey: "OwlFuzzyZhZ")
    XCTAssertNotEqual(store.fuzzyMask, mask)
  }
}
