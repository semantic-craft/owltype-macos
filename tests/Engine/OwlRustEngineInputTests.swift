import Foundation
import Carbon
import Darwin
import SQLite3
import XCTest
@testable import Owltype

extension OwlRustEngineTests {
  func testWubi98ProfileSwitchUsesOfficialTableAndHints() throws {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardWubiScheme", "OwlKeyboardInputMethod", "OwlKeyboardWubiCodeHint"]
    let saved = keys.map { defaults.object(forKey: $0) }
    defer {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
    defaults.set(true, forKey: keys[2])
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }
    typeText("go", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "来")
    XCTAssertEqual(session.composition()?.candidates.first?.comment, "goi")
    session.clearComposition()
    XCTAssertTrue(session.selectSchema("wubi98"))
    typeText("gu", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "来")
    XCTAssertEqual(session.composition()?.candidates.first?.comment, "gusi")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "来")
    typeText("sbbv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
    session.clearComposition()
    XCTAssertTrue(session.selectSchema("wubi98_pinyin"))
    typeText("zhongguo", into: session)
    XCTAssertTrue(try XCTUnwrap(session.composition()).candidates.contains { $0.text == "中国" })
    session.clearComposition()
    XCTAssertTrue(session.selectSchema("wubi98_trad"))
    typeText("gu", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "來")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "來")
    XCTAssertTrue(session.selectSchema("wubi98_trad_pinyin"))
    typeText("zhongguo", into: session)
    XCTAssertTrue(try XCTUnwrap(session.composition()).candidates.contains { $0.text == "中國" })
    session.clearComposition()
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("go", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "来")
    XCTAssertEqual(session.composition()?.candidates.first?.comment, "goi")
    session.clearComposition()
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
    let choice = try XCTUnwrap(OwlWubiScheme(rawValue: "jidian98"))
    OwlKeyboardPreferences.inputMethod = .wubi
    OwlKeyboardSettings.live.selectWubiScheme(.pinyinMix, onSelectSchema: { schema in
      XCTAssertEqual(schema, "wubi86_jidian_pinyin")
    })
    XCTAssertEqual(OwlKeyboardPreferences.preferredSchemaID, "wubi86_jidian_pinyin")
    OwlKeyboardSettings.live.selectWubiScheme(choice, onSelectSchema: { schema in
      XCTAssertTrue(session.selectSchema(schema))
    })
    XCTAssertEqual(OwlKeyboardSettings.live.wubiScheme, choice)
    let choiceSchemaID = OwlKeyboardPreferences.preferredSchemaID
    XCTAssertEqual(choiceSchemaID, "wubi98")
    XCTAssertTrue(engine.selectSchema(choiceSchemaID))
    let restored = engine.createSession()
    defer { restored.destroy() }
    typeText("gu", into: restored)
    XCTAssertEqual(restored.composition()?.candidates.first?.text, "来")
    XCTAssertEqual(restored.composition()?.candidates.first?.comment, "gusi")
  }

  func testWubiNativeCodeHintsWildcardAndLookupUseCurrentSettings() throws {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardWubiCodeHint", "OwlKeyboardWubiZWildcard", "OwlKeyboardWubiZReverseLookup"]
    let saved = keys.map { defaults.object(forKey: $0) }
    defer {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
    keys.forEach { defaults.removeObject(forKey: $0) }
    XCTAssertFalse(OwlKeyboardSettingsCatalog.live.load(.wubiCodeHint), "Wubi code hints default off")
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    defaults.set(true, forKey: keys[0])
    typeText("i", into: session)
    let initial = try XCTUnwrap(session.composition())
    let chaoliu = try XCTUnwrap(initial.candidates.firstIndex { $0.text == "潮流" })
    // Literal native oracle: code=ifiy, typed=i => suffix fiy. Short-code 不 falls back to gii.
    XCTAssertEqual(initial.candidates[chaoliu].comment, "fiy")
    XCTAssertEqual(initial.candidates.first?.comment, "gii")
    let peek = session.peekCandidates(from: chaoliu, count: 1)
    XCTAssertEqual(peek.first?.text, "潮流")
    XCTAssertEqual(peek.first?.comment, "fiy")
    defaults.set(false, forKey: keys[0])
    session.clearComposition()
    typeText("i", into: session)
    XCTAssertNil(session.composition()?.candidates[chaoliu].comment)
    XCTAssertTrue(session.selectCandidate(chaoliu))
    XCTAssertEqual(session.takeCommit(), "潮流")

    // Hint-off native rendering retains the reverse-lookup annotation.
    typeText("znihao", into: session)
    let lookup = try XCTUnwrap(session.composition())
    let hello = try XCTUnwrap(lookup.candidates.firstIndex { $0.text == "你好" })
    XCTAssertEqual(lookup.candidates[hello].comment, "wqvb")
    session.clearComposition()
    defaults.set(true, forKey: keys[1])
    typeText("iz", into: session)
    XCTAssertEqual(session.input(), "iz")
    XCTAssertFalse(try XCTUnwrap(session.composition()).candidates.isEmpty)
    session.clearComposition()
    typeText("z", into: session)
    XCTAssertEqual(session.input(), "z")
    XCTAssertFalse(try XCTUnwrap(session.composition()).candidates.isEmpty,
                   "Leading z is wildcard, not a bare Pinyin lookup prefix")
    session.clearComposition()
    defaults.set(false, forKey: keys[1])
    defaults.set(false, forKey: keys[2])
    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    typeText("zhongguo", into: session)
    XCTAssertTrue(try XCTUnwrap(session.composition()).candidates.contains { $0.text == "中国" },
                  "Mixed input uses z as a spelling letter even when temporary lookup is disabled")
  }

  func testWubiFactoryPageUsesNativeSixCandidates() throws {
    let defaults = OwlDefaults.standard
    let key = "OwlKeyboardPageSize"
    let saved = defaults.object(forKey: key)
    defer {
      if let saved { defaults.set(saved, forKey: key) } else { defaults.removeObject(forKey: key) }
    }
    defaults.removeObject(forKey: key)
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }
    typeText("i", into: session)
    let page = try XCTUnwrap(session.composition())
    // Pinned native defaults and official dict-v2.1.19, default 4-row page.
    XCTAssertEqual(page.pageSize, 4)
    XCTAssertEqual(page.candidates.map(\.text), ["不", "水", "潮流", "潜流"])
  }

  func testWubiLearningDefaultsToNativeAndPreservesExplicitOptOut() throws {
    let defaults = OwlDefaults.standard
    let key = "OwlKeyboardWubiUserDictLearning"
    let saved = defaults.object(forKey: key)
    defer {
      if let saved { defaults.set(saved, forKey: key) } else { defaults.removeObject(forKey: key) }
    }
    for learning in [true, false] {
      if learning { defaults.removeObject(forKey: key) } else { defaults.set(false, forKey: key) }
      let engine = try makeSharedSupportSeedEngine(usePreparedGeneration: false)
      XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
      var session = engine.createSession()
      typeText("gggg", into: session)
      XCTAssertEqual(Array(try XCTUnwrap(session.composition()).candidates.prefix(2).map(\.text)), ["王", "五一"])
      XCTAssertTrue(session.selectCandidate(1))
      XCTAssertEqual(session.takeCommit(), "五一")
      session.destroy()
      XCTAssertTrue(engine.finalize())
      session = engine.createSession()
      typeText("gggg", into: session)
      // Independently pinned Host API: a single selection promotes 五一 only with learning on.
      XCTAssertEqual(session.composition()?.candidates.first?.text, learning ? "五一" : "王")
      session.destroy()
      XCTAssertTrue(engine.finalize())
      XCTAssertEqual(OwlKeyboardSettingsCatalog.live.load(.wubiUserDictLearning), learning)
    }
  }

  func testWubiCommitPreferencesApplyToCurrentSession() throws {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardWubiAutoCommitUnique", "OwlKeyboardWubiFifthCodeTopCommit"]
    let saved = keys.map { defaults.object(forKey: $0) }
    defer {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
    keys.forEach { defaults.removeObject(forKey: $0) }
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }

    // The fixed official table has one exact sebv row: 极限. The upstream default commits it.
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
    typeText("seb", into: session)
    defaults.set(false, forKey: keys[0])
    typeText("v", into: session)
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "sebv", "A changed setting must affect the next key without clearing composition")
    XCTAssertEqual(session.composition()?.candidates.first?.text, "极限")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "极限")
    defaults.set(true, forKey: keys[0])
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")

    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    typeText("gggg", into: session)
    XCTAssertNil(session.takeCommit())
    defaults.set(false, forKey: keys[1])
    // Pinned Host API extends mixed composition instead of topping 王 when top-commit is disabled.
    XCTAssertTrue(session.process(keycode: asciiKeycode("x"), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "ggggx")
    session.clearComposition()
    defaults.set(true, forKey: keys[1])
    typeText("gggg", into: session)
    let mixedFirst = try XCTUnwrap(session.composition()?.candidates.first?.text)
    typeText("x", into: session)
    XCTAssertEqual(session.takeCommit(), mixedFirst)
    XCTAssertEqual(session.input(), "x")
    XCTAssertEqual(session.composition()?.preedit, "x")
    session.clearComposition()

    // Upstream still tops in pure Wubi: the fifth letter cannot fit the four-code buffer.
    defaults.set(false, forKey: keys[1])
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("gggg", into: session)
    let pureFirst = try XCTUnwrap(session.composition()?.candidates.first?.text)
    typeText("x", into: session)
    XCTAssertEqual(session.takeCommit(), pureFirst)
    XCTAssertEqual(session.input(), "x")
    XCTAssertEqual(session.composition()?.preedit, "x")
    session.clearComposition()
    typeText("bbbx", into: session)
    XCTAssertFalse(session.process(keycode: asciiKeycode("x"), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "bbbx")
  }

  func testWubi86PureAndMixedSchemasZLookupAndPreferences() throws {
    let catalog = OwlKeyboardSettingsCatalog.live
    let origCodeHint = catalog.load(.wubiCodeHint)
    let origAutoClear = catalog.load(.wubiAutoClear)
    let origCandMode = OwlKeyboardPreferences.wubiCandidateMode
    let origZLookup = catalog.load(.wubiZReverseLookup)
    let origEngChannel = OwlKeyboardPreferences.wubiEnglishChannel
    defer {
      catalog.set(.wubiCodeHint, origCodeHint)
      catalog.set(.wubiAutoClear, origAutoClear)
      OwlKeyboardPreferences.wubiCandidateMode = origCandMode
      catalog.set(.wubiZReverseLookup, origZLookup)
      OwlKeyboardPreferences.wubiEnglishChannel = origEngChannel
    }

    catalog.set(.wubiCodeHint, false)
    catalog.set(.wubiAutoClear, false)
    OwlKeyboardPreferences.wubiCandidateMode = .normal
    catalog.set(.wubiZReverseLookup, true)
    OwlKeyboardPreferences.wubiEnglishChannel = false

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }

    // 1. Pure Wubi 4-code unique auto-commit: sebv -> 极限
    for scalar in "sebv".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertEqual(session.takeCommit(), "极限")
    XCTAssertEqual(session.input(), "")

    // 2. Z reverse lookup in pure Wubi: zhao -> 找 / 好 with Wubi code comment even when wubiCodeHint is false
    for scalar in "zhao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let zComp = try XCTUnwrap(session.composition())
    XCTAssertTrue(zComp.candidates.contains(where: { $0.text == "找" || $0.text == "好" }))
    XCTAssertTrue(zComp.candidates.contains(where: { ($0.comment ?? "").isEmpty == false }))
    session.clearComposition()

    // Multi-syllable z reverse lookup: zzhongguo -> 中国
    for scalar in "zzhongguo".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let zzComp = try XCTUnwrap(session.composition())
    XCTAssertTrue(zzComp.candidates.contains(where: { $0.text == "中国" }))
    session.clearComposition()

    // Disabling wubiZReverseLookup stops z from triggering pinyin lookup
    catalog.set(.wubiZReverseLookup, false)
    for scalar in "zhao".unicodeScalars {
      _ = session.process(keycode: scalar.value, modifiers: 0)
    }
    let zDisabledCandidates = session.composition()?.candidates.map(\.text) ?? []
    XCTAssertFalse(zDisabledCandidates.contains("找"))
    session.clearComposition()
    catalog.set(.wubiZReverseLookup, true)

    // 3. wubiAutoClear on 4-code empty miss (`bbbx` miss -> auto-cleared)
    catalog.set(.wubiAutoClear, true)
    for scalar in "bbbx".unicodeScalars {
      _ = session.process(keycode: scalar.value, modifiers: 0)
    }
    XCTAssertEqual(session.input(), "")
    catalog.set(.wubiAutoClear, false)

    // 4. wubiEnglishChannel (`hello)
    OwlKeyboardPreferences.wubiEnglishChannel = true
    for scalar in "`hello".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertEqual(session.input(), "`hello")
    let engComp = try XCTUnwrap(session.composition())
    XCTAssertTrue(engComp.candidates.contains(where: { $0.text.lowercased() == "hello" }))
    session.clearComposition()

    // 5. Switch to Mixed Wubi-Pinyin (`wubi86_jidian_pinyin`, #252-#254)
    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    for scalar in "jixu".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    // Must NOT auto-commit 曳光弹 on 4th key when pinyin "继续" also matches (#252).
    XCTAssertNil(session.takeCommit())
    let jixuComp = try XCTUnwrap(session.composition())
    let jixuTexts = jixuComp.candidates.map(\.text)
    XCTAssertTrue(jixuTexts.contains("继续"))
    XCTAssertTrue(jixuTexts.contains("曳光弹"))
    session.clearComposition()

    // Exact 3-key pinyin `edu` (`额度`) outranks 4-code Wubi completion `edui`/`eduq` (#251).
    for scalar in "edu".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let eduComp = try XCTUnwrap(session.composition())
    XCTAssertEqual(eduComp.candidates.first?.text, "额度")
    session.clearComposition()
  }

  func testMixedWubiExactPinyinCodeRowsAndSelectionIdentity() throws {
    let catalog = OwlKeyboardSettingsCatalog.live
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    let origCodeHint = catalog.load(.wubiCodeHint)
    let origAutoClear = catalog.load(.wubiAutoClear)
    let origZLookup = catalog.load(.wubiZReverseLookup)
    defer {
      OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode
      catalog.set(.wubiCodeHint, origCodeHint)
      catalog.set(.wubiAutoClear, origAutoClear)
      catalog.set(.wubiZReverseLookup, origZLookup)
    }

    OwlKeyboardPreferences.wubiCandidateMode = .normal
    catalog.set(.wubiCodeHint, true)
    catalog.set(.wubiAutoClear, false)
    catalog.set(.wubiZReverseLookup, true)

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian_pinyin"))
    let session = engine.createSession()
    defer { session.destroy() }

    // #251 AC 1: an exact pinyin word outranks Wubi rows that only complete a longer code.
    typeText("edu", into: session)
    let exactPinyin = try XCTUnwrap(session.composition())
    XCTAssertEqual(exactPinyin.candidates.first?.text, "额度")
    let eduCandidates = visibleAndPeekedCandidates(in: session)
    XCTAssertTrue(
      eduCandidates.contains(where: { $0.text == "膫" }),
      "edu candidates: \(eduCandidates.map(\.text))"
    )
    session.clearComposition()

    // The same letters without an exact pinyin word still return the full Wubi code.
    typeText("edui", into: session)
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "edui")
    XCTAssertTrue(
      visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "膫" }),
      "edui candidates: \(visibleAndPeekedCandidates(in: session).map(\.text))"
    )
    session.clearComposition()

    // Mixed Wubi can still answer a longer ASCII sequence with pinyin fallback, so the
    // key contract is that it stays open instead of silently committing or dropping keys.
    typeText("bbbx", into: session)
    XCTAssertEqual(session.input(), "bbbx")
    XCTAssertNil(session.takeCommit())
    XCTAssertNotNil(session.composition())
    session.clearComposition()

    // #251 AC 2: `ya` is exact pinyin for 讶 and also a prefix of Wubi codes yaht/ya.
    // The two routes surface one selectable row, not two indistinguishable copies.
    typeText("ya", into: session)
    let yaCandidates = visibleAndPeekedCandidates(in: session)
    let yaRows = yaCandidates.enumerated().filter { $0.element.text == "讶" }
    XCTAssertEqual(yaRows.count, 1)
    let yaIndex = try XCTUnwrap(yaRows.first?.offset)
    let yaToken = OwlCandidateToken(
      sessionID: session.sessionID,
      generation: session.generation,
      candidateID: yaIndex,
      isAbsolute: yaIndex >= (session.composition()?.pageSize ?? 0)
    )
    XCTAssertTrue(session.selectCandidate(yaToken))
    XCTAssertEqual(session.takeCommit(), "讶")

    // Paging keeps the upstream code rows and selection commits the
    // candidate visible on the page that the user actually navigated to.
    typeText("shi", into: session)
    let candidates = visibleAndPeekedCandidates(in: session)
    XCTAssertGreaterThan(candidates.count, (session.composition()?.pageSize ?? 9))
    // The official Wubi table keeps different code rows with the same text.
    // Native MSIME displays both 椒 rows; removing one changes later visible selection.
    XCTAssertEqual(Array(candidates.prefix(2).map(\.text)), ["椒", "椒"])
    XCTAssertTrue(session.changePage(up: false))
    let secondPage = try XCTUnwrap(session.composition())
    XCTAssertEqual(secondPage.pageNo, 1)
    XCTAssertFalse(secondPage.candidates.isEmpty)
    let secondPageFirst = try XCTUnwrap(secondPage.candidates.first?.text)
    XCTAssertTrue(session.process(keycode: UInt32(XK_1), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), secondPageFirst)
  }

  func testWubiSingleFirstModeReordersAmbiguousCandidates() throws {
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    defer { OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode }

    OwlKeyboardPreferences.wubiCandidateMode = .normal
    let normalEngine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(normalEngine.selectSchema("wubi86_jidian"))
    let normal = normalEngine.createSession()
    typeText("aaar", into: normal)
    XCTAssertEqual(normal.composition()?.candidates.first?.text, "工匠")
    normal.destroy()

    OwlKeyboardPreferences.wubiCandidateMode = .singleFirst
    let reorderedEngine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(reorderedEngine.selectSchema("wubi86_jidian"))
    let reordered = reorderedEngine.createSession()
    defer { reordered.destroy() }
    typeText("aaar", into: reordered)
    let first = try XCTUnwrap(reordered.composition()?.candidates.first?.text)
    XCTAssertEqual(first.unicodeScalars.count, 1)
    XCTAssertNotEqual(first, "工匠")
    XCTAssertTrue(visibleAndPeekedCandidates(in: reordered).contains(where: { $0.text == "工匠" }))
  }

  func testPureWubiAmbiguityFifthKeyBackspaceSpaceAndModeSwitch() throws {
    let catalog = OwlKeyboardSettingsCatalog.live
    let origAutoClear = catalog.load(.wubiAutoClear)
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    defer {
      catalog.set(.wubiAutoClear, origAutoClear)
      OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode
    }
    catalog.set(.wubiAutoClear, false)
    OwlKeyboardPreferences.wubiCandidateMode = .normal

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }

    // #252 AC 3: a unique four-code in pure Wubi commits on the fourth key. The next
    // physical key starts a new composition rather than disappearing.
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
    XCTAssertEqual(session.input(), "")
    typeText("n", into: session)
    XCTAssertEqual(session.input(), "n")
    session.clearComposition()

    // An ambiguous four-code stays open. The fifth key immediately commits its first
    // candidate instead of holding it in phrase_preedit.
    typeText("aaaa", into: session)
    XCTAssertNil(session.takeCommit())
    let ambiguous = try XCTUnwrap(session.composition())
    XCTAssertGreaterThan(ambiguous.candidates.count, 1)
    let firstAmbiguous = try XCTUnwrap(ambiguous.candidates.first?.text)
    typeText("x", into: session)
    XCTAssertEqual(session.takeCommit(), firstAmbiguous)
    XCTAssertEqual(session.input(), "x")
    XCTAssertEqual(session.composition()?.preedit, "x")
    session.clearComposition()

    // Backspace restores a shorter code and keeps its candidate list live.
    typeText("aaaa", into: session)
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.input(), "aaa")
    XCTAssertFalse(session.composition()?.candidates.isEmpty ?? true)
    typeText("r", into: session)
    XCTAssertEqual(session.input(), "aaar")
    XCTAssertTrue(session.composition()?.candidates.contains(where: { $0.text == "工匠" }) == true)
    session.clearComposition()

    // Space commits the visible first candidate of an ambiguous complete code.
    typeText("aaaa", into: session)
    let spaceCommit = try XCTUnwrap(session.composition()?.candidates.first?.text)
    XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), spaceCommit)
    XCTAssertEqual(session.input(), "")

    // #252 AC 1: the same jixu code remains open in mixed mode, then restores the
    // pure-Wubi top-on-fourth-key behavior when the mode is switched back.
    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    typeText("jixu", into: session)
    XCTAssertNil(session.takeCommit())
    let mixed = try XCTUnwrap(session.composition())
    XCTAssertTrue(mixed.candidates.contains(where: { $0.text == "继续" }))
    XCTAssertTrue(mixed.candidates.contains(where: { $0.text == "曳光弹" }))
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
  }

  func testMixedWubiPartialPhraseSelectionContinuesInPinyinTail() throws {
    let catalog = OwlKeyboardSettingsCatalog.live
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    let origWildcard = catalog.load(.wubiZWildcard)
    let origPageSize = OwlKeyboardPreferences.pageSize
    defer {
      catalog.set(.wubiZWildcard, origWildcard)
      OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode
      OwlKeyboardPreferences.pageSize = origPageSize
    }
    catalog.set(.wubiZWildcard, false)
    OwlKeyboardPreferences.wubiCandidateMode = .normal
    OwlKeyboardPreferences.pageSize = 6

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian_pinyin"))
    let session = engine.createSession()
    defer { session.destroy() }

    // #253 AC 1 and 3: selecting a leading pinyin word with the keyboard keeps the
    // composition open in phrase preedit; the remaining letters stay pinyin.
    typeText("nihaowo", into: session)
    let prefixPage = try XCTUnwrap(session.composition())
    XCTAssertEqual(prefixPage.pageSize, 6)
    XCTAssertFalse(prefixPage.candidates.contains { $0.text == "你好" })
    let prefixIndex = try pageToVisibleCandidate("你好", in: session)
    // Pinned W04 native/Swift trace: page1, visible row4 at native six-row page size.
    XCTAssertEqual(session.composition()?.pageNo, 1)
    XCTAssertEqual(prefixIndex, 4)
    XCTAssertLessThan(prefixIndex, prefixPage.pageSize)
    XCTAssertTrue(session.process(
      keycode: UInt32(XK_1) + UInt32(prefixIndex),
      modifiers: 0
    ))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "wo")
    let tail = try XCTUnwrap(session.composition())
    XCTAssertTrue(tail.preedit.contains("你好"))
    XCTAssertTrue(tail.candidates.contains(where: { $0.text == "我" }))

    // A setting that rebuilds the native engine must wait: rawInput contains only
    // "wo", so replaying it cannot restore the selected "你好" phrase prefix.
    catalog.set(.wubiZWildcard, true)
    XCTAssertTrue(engine.deployConfigFile("default.yaml", versionKey: "config_version"))
    XCTAssertEqual(session.input(), "wo")
    XCTAssertTrue(session.composition()?.preedit.contains("你好") == true)

    // Appending `men` updates the consumed reading to `women`; selecting the tail
    // with the mouse path commits one combined phrase.
    typeText("men", into: session)
    XCTAssertEqual(session.input(), "women")
    let tailPage = try XCTUnwrap(session.composition())
    let tailIndex = try XCTUnwrap(tailPage.candidates.firstIndex(where: { $0.text == "我们" }))
    XCTAssertTrue(session.selectCandidate(tailIndex))
    XCTAssertEqual(session.takeCommit(), "你好我们")
    XCTAssertEqual(session.input(), "")

    // A pure-Wubi selection commits at once and cannot leave a pinyin tail behind.
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("aaaa", into: session)
    let pureFirst = try XCTUnwrap(session.composition()?.candidates.first?.text)
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), pureFirst)
    XCTAssertEqual(session.input(), "")

    // #253 AC 2: clear, cancel and schema changes discard the tail. A following Wubi
    // code behaves as a fresh composition instead of inheriting pinyin state.
    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    typeText("nihaowo", into: session)
    let clearIndex = try pageToVisibleCandidate("你好", in: session)
    XCTAssertTrue(session.selectCandidate(clearIndex))
    XCTAssertEqual(session.input(), "wo")
    session.clearComposition()
    XCTAssertEqual(session.input(), "")
    typeText("ivjf", into: session)
    XCTAssertEqual(session.takeCommit(), "当时")

    typeText("nihaowo", into: session)
    let cancelIndex = try pageToVisibleCandidate("你好", in: session)
    XCTAssertTrue(session.selectCandidate(cancelIndex))
    XCTAssertEqual(session.input(), "wo")
    XCTAssertTrue(session.process(keycode: UInt32(XK_Escape), modifiers: 0))
    XCTAssertEqual(session.input(), "")
    typeText("ivjf", into: session)
    XCTAssertEqual(session.takeCommit(), "当时")

    typeText("nihaowo", into: session)
    let switchIndex = try pageToVisibleCandidate("你好", in: session)
    XCTAssertTrue(session.selectCandidate(switchIndex))
    XCTAssertEqual(session.input(), "wo")
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    XCTAssertEqual(session.input(), "")
    typeText("sebv", into: session)
    XCTAssertEqual(session.takeCommit(), "极限")
  }

  func testWubiZLookupUsesOnlyNativeSuffixAndDoesNotLearnPinyinFrequency() throws {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardWubiZReverseLookup", "OwlKeyboardWubiZWildcard", "OwlKeyboardWubiUserDictLearning"]
    let saved = keys.map { defaults.object(forKey: $0) }
    defer {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
    let catalog = OwlKeyboardSettingsCatalog.live
    catalog.set(.wubiZReverseLookup, true)
    catalog.set(.wubiZWildcard, false)
    catalog.set(.wubiUserDictLearning, true)
    let origPageSize = OwlKeyboardPreferences.pageSize
    OwlKeyboardPreferences.pageSize = 6
    defer { OwlKeyboardPreferences.pageSize = origPageSize }
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("zi", into: session)
    XCTAssertEqual(session.composition()?.candidates.count, 0, "native queries i, not the full spelling zi")
    XCTAssertEqual(session.composition()?.isLastPage, true)
    XCTAssertTrue(session.process(keycode: UInt32(XK_Return), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "i", "unanswered native lookup commits the suffix without marker z")
    typeText("zhai", into: session)
    let lookup = try XCTUnwrap(session.composition())
    XCTAssertEqual(lookup.candidates.map(\.text), ["还", "海", "孩", "害", "嗨", "亥"])
    XCTAssertEqual(lookup.candidates[1].comment, "itxu")
    XCTAssertTrue(session.selectCandidate(1))
    XCTAssertEqual(session.takeCommit(), "海")
    XCTAssertTrue(session.selectSchema("rime_ice"))
    typeText("hai", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "还",
      "native Wubi lookup selection must not promote the Pinyin row")
  }

  func testWubiZReverseLookupAcrossSchemasSwitchesDeletionAndSelection() throws {
    let catalog = OwlKeyboardSettingsCatalog.live
    let origZLookup = catalog.load(.wubiZReverseLookup)
    let origCodeHint = catalog.load(.wubiCodeHint)
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    defer {
      catalog.set(.wubiZReverseLookup, origZLookup)
      catalog.set(.wubiCodeHint, origCodeHint)
      OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode
    }
    OwlKeyboardPreferences.wubiCandidateMode = .normal
    catalog.set(.wubiCodeHint, false)
    catalog.set(.wubiZReverseLookup, true)

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let session = engine.createSession()
    defer { session.destroy() }

    // #254 AC 1 and 3: pure-Wubi reverse lookup is on even when ordinary code hints
    // are off, and the reverse-lookup rows carry their own Wubi-code comments.
    typeText("zhao", into: session)
    let zhao = visibleAndPeekedCandidates(in: session)
    let lookupRow = try XCTUnwrap(
      zhao.first(where: { $0.text == "好" }),
      "zhao candidates: \(zhao.map { "\($0.text)[\($0.comment ?? "")]" })"
    )
    XCTAssertTrue(lookupRow.comment?.isEmpty == false)
    session.clearComposition()

    typeText("a", into: session)
    XCTAssertNil(session.composition()?.candidates.first?.comment,
                 "Native hint-off rendering hides the engine full-code annotation")
    session.clearComposition()

    // Numeric and mouse selection both commit the reverse-lookup row.
    typeText("zhao", into: session)
    let firstLookupText = try XCTUnwrap(session.composition()?.candidates.first?.text)
    XCTAssertTrue(session.process(keycode: UInt32(XK_1), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), firstLookupText)

    typeText("zzhongguo", into: session)
    let lookupPage = try XCTUnwrap(session.composition())
    let lookupCandidates = visibleAndPeekedCandidates(in: session)
    XCTAssertGreaterThan(lookupCandidates.count, lookupPage.pageSize)
    let lookupIndex = try XCTUnwrap(
      lookupCandidates.firstIndex(where: { $0.text == "中国" }),
      "zzhongguo candidates: \(lookupCandidates.map(\.text))"
    )
    let lookupToken = OwlCandidateToken(
      sessionID: session.sessionID,
      generation: session.generation,
      candidateID: lookupIndex,
      isAbsolute: true
    )
    XCTAssertTrue(session.selectCandidate(lookupToken))
    XCTAssertEqual(session.takeCommit(), "中国")
    XCTAssertEqual(session.input(), "")

    // Multi-syllable reverse lookup and deleting the last key both leave a clean
    // composition that accepts the next code normally.
    typeText("zzhongguo", into: session)
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "中国" }))
    while session.input()?.isEmpty == false {
      XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    }
    XCTAssertEqual(session.input(), "")
    XCTAssertTrue(session.composition()?.candidates.isEmpty == true)
    typeText("a", into: session)
    XCTAssertTrue(session.composition()?.candidates.contains(where: { $0.text == "工" }) == true)
    session.clearComposition()

    // Turning the setting off disables the z-guided lookup in pure Wubi.
    catalog.set(.wubiZReverseLookup, false)
    XCTAssertFalse(session.process(keycode: UInt32(Character("z").asciiValue!), modifiers: 0))
    XCTAssertEqual(session.input(), "")

    // In mixed Wubi, z is an ordinary pinyin letter and the dedicated lookup switch
    // does not change that route.
    XCTAssertTrue(session.selectSchema("wubi86_jidian_pinyin"))
    typeText("zhao", into: session)
    XCTAssertEqual(session.input(), "zhao")
    XCTAssertFalse(visibleAndPeekedCandidates(in: session).isEmpty)
    session.clearComposition()
    catalog.set(.wubiZReverseLookup, true)
    typeText("zhao", into: session)
    XCTAssertEqual(session.input(), "zhao")
    XCTAssertFalse(visibleAndPeekedCandidates(in: session).isEmpty)
  }

  func testPinyinAutocorrectAmbiguityJianpinFuzzyReturnAndContinuation() throws {
    let previousPageSize = OwlKeyboardPreferences.pageSize
    OwlKeyboardPreferences.pageSize = 6
    defer { OwlKeyboardPreferences.pageSize = previousPageSize }
    let origFuzzy = OwlFuzzySnapshot.current()
    defer {
      OwlFuzzyPreferences.zhz = origFuzzy.zhz
      OwlFuzzyPreferences.chc = origFuzzy.chc
      OwlFuzzyPreferences.shs = origFuzzy.shs
      OwlFuzzyPreferences.nl = origFuzzy.nl
      OwlFuzzyPreferences.rl = origFuzzy.rl
      OwlFuzzyPreferences.fh = origFuzzy.fh
      OwlFuzzyPreferences.anang = origFuzzy.anang
      OwlFuzzyPreferences.eneng = origFuzzy.eneng
      OwlFuzzyPreferences.ining = origFuzzy.ining
    }
    OwlFuzzyPreferences.zhz = false
    OwlFuzzyPreferences.chc = false
    OwlFuzzyPreferences.shs = false
    OwlFuzzyPreferences.nl = false
    OwlFuzzyPreferences.rl = false
    OwlFuzzyPreferences.fh = false
    OwlFuzzyPreferences.anang = false
    OwlFuzzyPreferences.eneng = false
    OwlFuzzyPreferences.ining = false

    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("rime_ice"))
    let session = engine.createSession()
    defer { session.destroy() }

    // #256 AC 1: legal whole-syllable ambiguity stays literal instead of being
    // rewritten to one correction, while both common readings remain selectable.
    typeText("xian", into: session)
    XCTAssertEqual(session.input(), "xian")
    let xian = visibleAndPeekedCandidates(in: session)
    XCTAssertTrue(xian.contains(where: { $0.text == "先" }))
    XCTAssertTrue(xian.contains(where: { $0.text == "西安" }))
    session.clearComposition()

    // Initials are not treated as a misspelling: they remain a normal short input.
    typeText("nh", into: session)
    XCTAssertEqual(session.input(), "nh")
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "你好" }))
    session.clearComposition()

    // Committing raw input rejects the correction for this spelling. The FFI
    // regression above checks the corrected flag directly; this engine-facing test
    // checks that the exact input remains usable without surfacing a stale annotation.
    typeText("nihso", into: session)
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "你好" }))
    XCTAssertTrue(session.process(keycode: UInt32(XK_Return), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "nihso")
    typeText("nihso", into: session)
    XCTAssertEqual(session.input(), "nihso")
    let repeatedCorrection = visibleAndPeekedCandidates(in: session)
    XCTAssertFalse(
      repeatedCorrection.contains(where: { $0.text == "你好" && $0.comment == "nihso" }),
      "repeated nihso candidates: \(repeatedCorrection.map { "\($0.text)[\($0.comment ?? "")]" })"
    )

    // Backspace and retype keep the rejected spelling stable rather than reviving
    // the correction on a stale composition generation.
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.input(), "nihs")
    typeText("o", into: session)
    XCTAssertEqual(session.input(), "nihso")
    let retypedCorrection = visibleAndPeekedCandidates(in: session)
    XCTAssertFalse(
      retypedCorrection.contains(where: { $0.text == "你好" && $0.comment == "nihso" }),
      "retyped nihso candidates: \(retypedCorrection.map { "\($0.text)[\($0.comment ?? "")]" })"
    )
    session.clearComposition()

    // After a normal exact selection, continued typing starts from a clean
    // composition and does not carry stale autocorrect state.
    typeText("nihao", into: session)
    let niHaoIndex = try XCTUnwrap(session.composition()?.candidates.firstIndex(where: { $0.text == "你好" }))
    XCTAssertTrue(session.selectCandidate(niHaoIndex))
    XCTAssertEqual(session.takeCommit(), "你好")
    typeText("shijie", into: session)
    let shiJieIndex = try XCTUnwrap(session.composition()?.candidates.firstIndex(where: { $0.text == "世界" }))
    XCTAssertTrue(session.selectCandidate(shiJieIndex))
    XCTAssertEqual(session.takeCommit(), "世界")
    session.clearComposition()

    // The unmodified pinned host's exact order for zongguo without fuzzy rules,
    // then with its z-zh rule. The existing Swift switch maps to that same mask.
    typeText("zongguo", into: session)
    XCTAssertEqual(session.composition()?.candidates.map(\.text),
                   ["总国", "纵谷哦", "纵谷噢", "纵谷喔", "纵谷嚄", "宗谷哦"])
    session.clearComposition()
    OwlFuzzyPreferences.zhz = true
    XCTAssertTrue(engine.selectSchema("rime_ice"))
    let fuzzySession = engine.createSession()
    defer { fuzzySession.destroy() }
    typeText("zongguo", into: fuzzySession)
    XCTAssertEqual(fuzzySession.input(), "zongguo")
    XCTAssertEqual(fuzzySession.composition()?.candidates.map(\.text),
                   ["中国", "种过", "种果", "中果", "中过", "总国"])
  }

  // Exact first-page rows observed from the unmodified macOS 0.55.0 host API,
  // empty learning state and its default six-row page. #280 replaces #259's
  // former Chinese-only protection with the upstream mixed-input order.
  func testPinnedUpstreamMixedEnglishAndEmojiOrder() throws {
    let previousPageSize = OwlKeyboardPreferences.pageSize
    OwlKeyboardPreferences.pageSize = 6
    defer { OwlKeyboardPreferences.pageSize = previousPageSize }
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    for (input, expected) in [
      ("xi", ["系", "xi", "习", "喜", "西", "息"]),
      ("chan", ["产", "chan", "馋", "缠", "禅", "阐"]),
      ("nihao", ["你好", "👋", "妳好", "你好像", "你好好", "你好多"])
    ] {
      typeText(input, into: session)
      XCTAssertEqual(session.composition()?.candidates.map(\.text), expected, input)
      session.clearComposition()
    }
  }

  func testMixedChineseEnglishRankingCompletionPagingPinBackspaceAndLatency() throws {
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertTrue(engine.selectSchema("rime_ice"))
    let session = engine.createSession()
    defer { session.destroy() }

    // Exact English words and desktop prefixes of at least five letters are selectable
    // through the bounded candidate list. The display spelling of GitHub is preserved.
    for input in ["hello", "dir", "github"] {
      typeText(input, into: session)
      let candidates = visibleAndPeekedCandidates(in: session)
      let expected = input == "github" ? "GitHub" : input
      XCTAssertTrue(candidates.contains(where: { $0.text == expected }))
      session.clearComposition()
    }
    for (prefix, expected) in [("githu", "GitHub")] {
      typeText(prefix, into: session)
      let candidates = visibleAndPeekedCandidates(in: session)
      XCTAssertTrue(candidates.contains(where: { $0.text == expected }))
      session.clearComposition()
    }

    // Short exact English remains valid, but shorter-than-five prefixes do not
    // request English completions in the pinned desktop host.
    for (prefix, excluded) in [("hel", "hello"), ("gith", "GitHub")] {
      typeText(prefix, into: session)
      XCTAssertFalse(visibleAndPeekedCandidates(in: session).contains { $0.text == excluded })
      session.clearComposition()
    }

    // Returning raw input always commits exactly what was typed.
    typeText("owltypo", into: session)
    XCTAssertEqual(session.input(), "owltypo")
    XCTAssertTrue(session.process(keycode: UInt32(XK_Return), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "owltypo")

    // Multi-page expansion exposes each candidate once, and cursor/page changes do
    // not lose or duplicate words.
    typeText("shi", into: session)
    let expanded = visibleAndPeekedCandidates(in: session, count: 200)
    XCTAssertGreaterThan(expanded.count, session.composition()?.pageSize ?? 9)
    XCTAssertEqual(expanded.map(\.text).count, Set(expanded.map(\.text)).count)
    var visited = Set(session.composition()?.candidates.map(\.text) ?? [])
    while session.composition()?.isLastPage == false {
      XCTAssertTrue(session.changePage(up: false))
      let pageTexts = session.composition()?.candidates.map(\.text) ?? []
      XCTAssertTrue(visited.isDisjoint(with: pageTexts))
      visited.formUnion(pageTexts)
    }
    session.clearComposition()

    // A pinned candidate keeps its exact input identity and leads on replay.
    typeText("you", into: session)
    let pinTarget = try XCTUnwrap(
      visibleAndPeekedCandidates(in: session).first(where: { $0.text == "又" })?.text
    )
    session.setProperty(name: OwlPinnedWords.property, value: "you\t0\t\(pinTarget)")
    session.clearComposition()
    typeText("you", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, pinTarget)
    XCTAssertEqual(session.composition()?.candidates.first?.comment, "置顶")
    session.clearComposition()

    // Backspace preserves the live prefix and still finds the expected completion.
    typeText("github", into: session)
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.input(), "githu")
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "GitHub" }))
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.input(), "gith")
    session.clearComposition()

    // The production seed answers a six-letter full reading well inside one frame
    // budget at the engine boundary; this is not native host latency evidence.
    let started = Date()
    typeText("zhongguo", into: session)
    XCTAssertTrue(
      visibleAndPeekedCandidates(in: session).contains(where: { $0.text == "中国" })
    )
    XCTAssertLessThan(Date().timeIntervalSince(started), 1.0)
  }

  func testPinyinTypoAutocorrectAndMixedChineseEnglishCandidates() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    // Pinned 0.55.0: neighbor, transposition and missing-letter correction; the
    // extra-letter spelling nihaao is also legal pinyin and retains its literal top row.
    for (typo, expected) in [("nihso", "你好"), ("niaho", "你好"), ("zhngguo", "中国"), ("nihaao", "你哈傲")] {
      for scalar in typo.unicodeScalars {
        XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
      }
      let comp = try XCTUnwrap(session.composition())
      let all = comp.candidates + session.peekCandidates(from: comp.pageSize, count: 15)
      XCTAssertTrue(all.contains(where: { $0.text == expected }), "Expected \(expected) for typo \(typo)")
      session.clearComposition()
    }

    // #259 AC 2 & 3: Direct English word & prefix completion (`hello`, `github`)
    for scalar in "github".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let ghComp = try XCTUnwrap(session.composition())
    let ghAll = ghComp.candidates + session.peekCandidates(from: ghComp.pageSize, count: 10)
    XCTAssertTrue(ghAll.contains(where: { $0.text == "GitHub" }))
    session.clearComposition()

    // Pinned full resources replace the former Owl-only mixed lexicon. Keep the
    // actual upstream top row rather than requiring words absent from its table.
    for (input, expected) in [("xguang", "星光"), ("txu", "剃须"), ("upan", "普安")] {
      typeText(input, into: session)
      XCTAssertEqual(session.composition()?.candidates.first?.text, expected)
      session.clearComposition()
    }
  }

  func testOwlEnhancementsRequireExplicitKWithoutChangingOrdinaryCandidates() throws {
    let userDir = try makeHostPhraseUserDirectory()
    let baselineDir = try makeHostPhraseUserDirectory()
    var entry = OwlTemplateEntry(title: "增强测试", body: "模板正文")
    entry.trigger = "ni"
    entry.invocationMode = .candidate
    try OwlTemplateStore.save(.init(entries: [entry]), dataDir: userDir)
    let engine = try makeHostPhraseEngine(userDataURL: userDir)
    let baselineEngine = try makeHostPhraseEngine(userDataURL: baselineDir)
    let session = engine.createSession()
    let baseline = baselineEngine.createSession()
    defer { session.destroy(); baseline.destroy() }
    typeText("ni", into: session)
    typeText("ni", into: baseline)
    XCTAssertEqual(visibleAndPeekedCandidates(in: session).map(\.text),
                   visibleAndPeekedCandidates(in: baseline).map(\.text))
    let visible = try XCTUnwrap(session.composition()?.candidates.first?.text)
    XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), visible)
    XCTAssertNil(session.takeCommit())
    let templateText = "\(OwlTemplateStore.candidatePrefix)\(entry.id.uuidString)]\(entry.title)"
    XCTAssertTrue(session.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("n", into: session)
    XCTAssertFalse(visibleAndPeekedCandidates(in: session).contains { $0.text == templateText })
    XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
    XCTAssertNotEqual(session.takeCommit(), templateText)
    session.clearComposition()
    XCTAssertTrue(session.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("ni", into: session)
    let candidates = visibleAndPeekedCandidates(in: session)
    let index = try XCTUnwrap(candidates.firstIndex { $0.text == templateText })
    XCTAssertTrue(session.selectCandidate(OwlCandidateToken(sessionID: session.sessionID,
      generation: session.generation, candidateID: index, isAbsolute: true)))
    XCTAssertEqual(session.takeCommit(), templateText)
    XCTAssertEqual(session.lastCommittedInput(), "Kni")
    XCTAssertEqual(OwlTemplateStore.resolveCandidate(code: session.lastCommittedInput(), text: templateText,
      loadLibrary: { try OwlTemplateStore.load(dataDir: userDir) })?.id, entry.id)
    XCTAssertNil(session.takeCommit())
    XCTAssertTrue(session.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("ni", into: session)
    XCTAssertTrue(session.process(keycode: UInt32(XK_Escape), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    typeText("ni", into: session)
    XCTAssertFalse(visibleAndPeekedCandidates(in: session).contains { $0.text == templateText })
  }

  func testUnifiedHostPhrasesIgnoreLegacyCatalogAndDropDeletedTemplates() throws {
    let userDir = try makeHostPhraseUserDirectory()
    var entry = OwlTemplateEntry(title: "项目记录", body: "整理项目记录")
    entry.trigger = "owlrecord"
    entry.invocationMode = .candidate
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: [entry]),
      dataDir: userDir
    )
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: userDir), .unified)

    // These stale projections must not be merged back after migration to the unified store.
    try writeHostPhrase(
      "📝遗留提示词\towlreport\t100000\n",
      fileName: "owl_prompts.txt",
      to: userDir
    )
    try writeHostPhrase(
      "legacy@example.com\towlmail\t100000\n",
      fileName: "owl_quick_send.txt",
      to: userDir
    )
    try writeHostPhrase(
      "共享短语\towlcustom\t100000\n",
      fileName: "custom_phrase.txt",
      to: userDir
    )

    let engine = try makeHostPhraseEngine(userDataURL: userDir)
    let session = engine.createSession()
    defer { session.destroy() }

    session.setOption(.traditional, true)
    for scalar in "Kowlrecord".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let ftComp = try XCTUnwrap(session.composition())
    let templatePrefix = "\(OwlTemplateStore.candidatePrefix)\(entry.id.uuidString)]"
    XCTAssertTrue(ftComp.candidates.first?.text.hasPrefix(templatePrefix) == true)
    XCTAssertTrue(session.selectCandidate(0))
    let committedTemplate = try XCTUnwrap(session.takeCommit())
    XCTAssertEqual(session.lastCommittedInput(), "Kowlrecord")
    XCTAssertEqual(
      OwlTemplateStore.resolveCandidate(
        code: session.lastCommittedInput(),
        text: committedTemplate,
        loadLibrary: { try OwlTemplateStore.load(dataDir: userDir) }
      )?.id,
      entry.id
    )
    session.setOption(.traditional, false)

    for (input, staleText) in [("owlreport", "📝遗留提示词"), ("owlmail", "legacy@example.com")] {
      for scalar in ("K" + input).unicodeScalars {
        XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
      }
      let comp = try XCTUnwrap(session.composition())
      XCTAssertFalse(comp.candidates.contains(where: { $0.text == staleText }))
      session.clearComposition()
    }

    for scalar in "Kowlcustom".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    XCTAssertEqual(try XCTUnwrap(session.composition()).candidates.first?.text, "共享短语")
    session.clearComposition()

    // Deleting the committed record refreshes the projection without touching the seed table.
    try OwlTemplateStore.save(
      OwlTemplateLibrary(),
      dataDir: userDir
    )
    XCTAssertTrue(engine.deployConfigFile("default.yaml", versionKey: "config_version"))
    for scalar in "Kowlrecord".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let deletedComp = try XCTUnwrap(session.composition())
    XCTAssertFalse(
      deletedComp.candidates.contains {
        $0.text.hasPrefix(OwlTemplateStore.candidatePrefix)
      }
    )
    session.clearComposition()

    // This native row is in the pinned full resource set (the old synthetic X光 row is not).
    typeText("yyds", into: session)
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains { $0.text == "永远滴神" })
    session.clearComposition()
    XCTAssertTrue(session.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("yy", into: session)
    XCTAssertTrue(visibleAndPeekedCandidates(in: session).contains { $0.text == "永远滴神" },
                  "native database K prefix matching survives the Owl enhancement boundary")
  }

  func testRefreshHostPhrasesSkipsComposingSessionAndSelectSchemaStillLoadsUpdatedPhrases() throws {
    let userDir = try makeHostPhraseUserDirectory()
    let engine = try makeHostPhraseEngine(userDataURL: userDir)
    let session = engine.createSession()
    defer { session.destroy() }

    typeText("ni", into: session)
    XCTAssertEqual(session.input(), "ni")
    let composingBefore = try XCTUnwrap(session.composition())
    XCTAssertFalse(composingBefore.preedit.isEmpty)

    var entry = OwlTemplateEntry(title: "即时短语", body: "即时内容")
    entry.trigger = "owllive"
    entry.invocationMode = .candidate
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry]), dataDir: userDir)

    XCTAssertTrue(engine.refreshHostPhrases())
    XCTAssertEqual(session.input(), "ni", "host phrase refresh must not wipe an active composition")
    typeText("h", into: session)
    XCTAssertEqual(session.input(), "nih", "Rust session keeps the in-flight composition intact")
    XCTAssertFalse(try XCTUnwrap(session.composition()).candidates.isEmpty)

    session.clearComposition()
    XCTAssertTrue(engine.refreshHostPhrases())
    for scalar in "Kowllive".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let expectedPrefix = "\(OwlTemplateStore.candidatePrefix)\(entry.id.uuidString)]"
    XCTAssertTrue(
      try XCTUnwrap(session.composition()).candidates.contains { $0.text.hasPrefix(expectedPrefix) },
      "idle refresh loads the saved template candidate"
    )

    var updated = OwlTemplateEntry(title: "切方案短语", body: "切换内容")
    updated.trigger = "owlswitch"
    updated.invocationMode = .candidate
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [updated]), dataDir: userDir)

    XCTAssertTrue(session.selectSchema("rime_ice"))
    XCTAssertEqual(session.input(), "")
    for scalar in "Kowlswitch".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let switchedPrefix = "\(OwlTemplateStore.candidatePrefix)\(updated.id.uuidString)]"
    XCTAssertTrue(
      try XCTUnwrap(session.composition()).candidates.contains { $0.text.hasPrefix(switchedPrefix) },
      "selectSchema clears active composition before syncing idle-gated host phrases"
    )
  }

  func testHostPhraseModesEmptyAndUnavailableFailClosed() throws {
    let emptyDir = try makeHostPhraseUserDirectory()
    try writeHostPhrase(
      "共享短语\towlcustom\t100000\n",
      fileName: "custom_phrase.txt",
      to: emptyDir
    )
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: emptyDir), .empty)
    let emptyEngine = try makeHostPhraseEngine(userDataURL: emptyDir)
    let emptySession = emptyEngine.createSession()
    defer { emptySession.destroy() }
    for scalar in "Kowlcustom".unicodeScalars {
      XCTAssertTrue(emptySession.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    XCTAssertEqual(try XCTUnwrap(emptySession.composition()).candidates.first?.text, "共享短语")

    let unavailableDir = try makeHostPhraseUserDirectory()
    try writeHostPhrase(
      "📝旧提示词\towlreport\t100000\n",
      fileName: "owl_prompts.txt",
      to: unavailableDir
    )
    try writeHostPhrase(
      "old@example.com\towlmail\t100000\n",
      fileName: "owl_quick_send.txt",
      to: unavailableDir
    )
    try writeHostPhrase(
      "不可回退短语\towlcustom\t100000\n",
      fileName: "custom_phrase.txt",
      to: unavailableDir
    )
    try writeHostPhrase(
      "{not-json",
      fileName: OwlTemplateStore.fileName,
      to: unavailableDir
    )
    guard case .unavailable = OwlTemplateStore.mode(dataDir: unavailableDir) else {
      return XCTFail("corrupt unified state must block host phrase loading")
    }
    let unavailableEngine = try makeHostPhraseEngine(userDataURL: unavailableDir)
    let unavailableSession = unavailableEngine.createSession()
    defer { unavailableSession.destroy() }
    for (input, staleText) in [
      ("owlreport", "📝旧提示词"),
      ("owlmail", "old@example.com"),
      ("owlcustom", "不可回退短语")
    ] {
      for scalar in ("K" + input).unicodeScalars {
        XCTAssertTrue(unavailableSession.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
      }
      let comp = try XCTUnwrap(unavailableSession.composition())
      XCTAssertFalse(comp.candidates.contains(where: { $0.text == staleText }))
      unavailableSession.clearComposition()
    }
  }

  func testUnifiedHostCandidateDigitAndMouseSelectionStayAligned() throws {
    let userDir = try makeHostPhraseUserDirectory()
    var entry = OwlTemplateEntry(title: "映射测试", body: "模板正文")
    entry.trigger = "owlmapping"
    entry.invocationMode = .candidate
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: [entry]),
      dataDir: userDir
    )
    let templateText = "\(OwlTemplateStore.candidatePrefix)\(entry.id.uuidString)]\(entry.title)"
    try writeHostPhrase(
      "自定义映射\towlmapping\t100000\n",
      fileName: "custom_phrase.txt",
      to: userDir
    )

    let engine = try makeHostPhraseEngine(userDataURL: userDir)
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "Kowlmapping".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let composition = try XCTUnwrap(session.composition())
    let templateIndex = try XCTUnwrap(composition.candidates.firstIndex { $0.text == templateText })
    XCTAssertTrue(composition.candidates.contains(where: { $0.text == "自定义映射" }))
    XCTAssertGreaterThanOrEqual(composition.candidates.count, 2)
    XCTAssertEqual(Array(composition.labels.prefix(composition.candidates.count)),
                   (1...composition.candidates.count).map(String.init))

    let digitKeycode = UInt32(XK_1) + UInt32(templateIndex)
    XCTAssertTrue(session.process(keycode: digitKeycode, modifiers: 0))
    XCTAssertEqual(session.takeCommit(), templateText)
    XCTAssertEqual(session.lastCommittedInput(), "Kowlmapping")
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(
      OwlTemplateStore.resolveCandidate(
        code: session.lastCommittedInput(),
        text: templateText,
        loadLibrary: { try OwlTemplateStore.load(dataDir: userDir) }
      )?.id,
      entry.id
    )

    for scalar in "Kowlmapping".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let mouseComposition = try XCTUnwrap(session.composition())
    let mouseIndex = try XCTUnwrap(mouseComposition.candidates.firstIndex { $0.text == templateText })
    let token = OwlCandidateToken(
      sessionID: session.sessionID,
      generation: session.generation,
      candidateID: mouseIndex,
      isAbsolute: false
    )
    XCTAssertTrue(session.selectCandidate(token))
    XCTAssertEqual(session.takeCommit(), templateText)
    XCTAssertEqual(session.lastCommittedInput(), "Kowlmapping")
    XCTAssertNil(session.takeCommit())

    for scalar in "Kowlmapping".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    XCTAssertTrue(session.process(keycode: UInt32(XK_Escape), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.composition()?.preedit, "")
    XCTAssertTrue(session.composition()?.candidates.isEmpty == true)

    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    for scalar in "Kowlmapping".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    let switched = try XCTUnwrap(session.composition())
    XCTAssertEqual(switched.candidates.filter { $0.text == templateText }.count, 1)
    XCTAssertNil(session.takeCommit())
  }

  func testSharedQuickPhrasePreferenceMatchesNativeWubiOrderingAndKeepsK() throws {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardPinyinQuickPhraseCandidates", "OwlKeyboardPageSize"]
    let saved = keys.map { defaults.object(forKey: $0) }
    defer {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
    defaults.removeObject(forKey: keys[0])
    OwlKeyboardPreferences.pageSize = 6
    XCTAssertFalse(OwlKeyboardPreferences.quickPhraseCandidates)
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    XCTAssertTrue(session.selectSchema("wubi86_jidian"))
    typeText("xx", into: session)
    let first = try XCTUnwrap(session.composition())
    let plain = first.candidates + session.peekCandidates(from: 6, count: 100)
    // Pinned native, official resources: OFF has50 rows; ON appends the phrase after all50.
    XCTAssertEqual(first.candidates.map(\.text), ["比", "缘", "丝", "比价", "纰", "丝丝"])
    XCTAssertEqual(plain.count, 50)
    XCTAssertFalse(plain.contains { $0.text == "示例大学" })
    session.clearComposition()
    for scalar in "Kxx".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value,
        modifiers: scalar.value == asciiKeycode("K") ? kShiftMask.rawValue : 0))
    }
    XCTAssertTrue(try XCTUnwrap(session.composition()).candidates.contains { $0.text == "示例大学" })
    session.clearComposition()
    defaults.set(true, forKey: keys[0])
    XCTAssertTrue(OwlKeyboardPreferences.quickPhraseCandidates, "existing stored value retains shared meaning")
    typeText("xx", into: session)
    let enabled = try XCTUnwrap(session.composition())
    let all = enabled.candidates + session.peekCandidates(from: 6, count: 100)
    XCTAssertEqual(enabled.candidates.map(\.text), ["比", "缘", "丝", "比价", "纰", "丝丝"])
    XCTAssertEqual(all.count, 51)
    XCTAssertEqual(all.firstIndex { $0.text == "示例大学" }, 50)
  }

  func testNativeQuickPhrasePreferencePreservesLiveComposition() throws {
    let saved = OwlKeyboardPreferences.quickPhraseCandidates
    let page = OwlKeyboardPreferences.pageSize
    defer {
      OwlKeyboardPreferences.quickPhraseCandidates = saved
      OwlKeyboardPreferences.pageSize = page
    }
    OwlKeyboardPreferences.pageSize = 6
    OwlKeyboardPreferences.quickPhraseCandidates = false
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    XCTAssertTrue(session.selectSchema("rime_ice"))
    typeText("addr", into: session)
    let plain = try XCTUnwrap(session.composition())
    XCTAssertEqual(plain.candidates.map(\.text), ["奥迪当然", "爱的当然", "安迪当然", "addr", "按当地", "按到底"])
    let generation = session.generation
    OwlKeyboardSettings.live.quickPhraseCandidates.toggle()
    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertEqual(session.input(), "addr")
    XCTAssertEqual(session.generation, generation, "native settings queue until composition is idle")
    XCTAssertEqual(session.composition()?.candidates.map(\.text), plain.candidates.map(\.text))
    session.clearComposition()
    typeText("addr", into: session)
    let enabled = try XCTUnwrap(session.composition())
    XCTAssertEqual(enabled.candidates.map(\.text),
      ["奥迪当然", "爱的当然", "安迪当然", "addr", "示例大学示例校区1栋101", "示例省示例市示例区示例路1号"])
    OwlKeyboardSettings.live.quickPhraseCandidates.toggle()
    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertEqual(session.input(), "addr")
    XCTAssertEqual(session.composition()?.candidates.map(\.text), enabled.candidates.map(\.text))
    session.clearComposition()
    typeText("addr", into: session)
    XCTAssertEqual(session.composition()?.candidates.map(\.text), plain.candidates.map(\.text))
  }

  func testWubiDoesNotLeakLegacyCustomPhraseOrUsurpFirstSlotForHostPhrases() throws {
    let origCandidateMode = OwlKeyboardPreferences.wubiCandidateMode
    defer { OwlKeyboardPreferences.wubiCandidateMode = origCandidateMode }
    OwlKeyboardPreferences.wubiCandidateMode = .normal

    let engine = try makeSharedSupportSeedEngine()
    for schema in ["wubi86_jidian", "wubi86_jidian_pinyin"] {
      XCTAssertTrue(engine.selectSchema(schema))
      let session = engine.createSession()
      defer { session.destroy() }

      typeText("i", into: session)
      let iComp = try XCTUnwrap(session.composition(), "schema: \(schema)")
      XCTAssertEqual(iComp.candidates.first?.text, "不", "schema: \(schema)")
      for leaked in ["一", "以", "已", "亦"] {
        XCTAssertFalse(
          iComp.candidates.contains(where: { $0.text == leaked }),
          "schema \(schema) leaked \(leaked) into `i`: \(iComp.candidates.map(\.text))"
        )
      }
      session.clearComposition()

      typeText("go", into: session)
      let goComp = try XCTUnwrap(session.composition(), "schema: \(schema)")
      XCTAssertEqual(goComp.candidates.first?.text, "来", "schema: \(schema)")
      XCTAssertFalse(
        goComp.candidates.contains(where: { $0.text == "go" }),
        "schema \(schema) leaked English `go` into `go`: \(goComp.candidates.map(\.text))"
      )
      session.clearComposition()
    }

    // Host phrases remain explicit Owl enhancements: ordinary Wubi keeps the primary row,
    // and K plus the complete trigger can still invoke the user's entry.
    let userDir = try makeHostPhraseUserDirectory()
    try writeHostPhrase(
      "自定一\ti\t100000\n自定GO\tgo\t100000\n",
      fileName: "custom_phrase.txt",
      to: userDir
    )
    let customEngine = try makeHostPhraseEngine(userDataURL: userDir)
    XCTAssertTrue(customEngine.selectSchema("wubi86_jidian"))
    let customSession = customEngine.createSession()
    defer { customSession.destroy() }

    typeText("i", into: customSession)
    let customIComp = try XCTUnwrap(customSession.composition())
    XCTAssertEqual(customIComp.candidates.first?.text, "不")
    XCTAssertFalse(customIComp.candidates.contains { $0.text == "自定一" })
    customSession.clearComposition()
    XCTAssertTrue(customSession.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("i", into: customSession)
    XCTAssertTrue(visibleAndPeekedCandidates(in: customSession).contains { $0.text == "自定一" })
    customSession.clearComposition()

    typeText("go", into: customSession)
    let customGoComp = try XCTUnwrap(customSession.composition())
    XCTAssertEqual(customGoComp.candidates.first?.text, "来")
    XCTAssertFalse(customGoComp.candidates.contains { $0.text == "自定GO" })
    customSession.clearComposition()
    XCTAssertTrue(customSession.process(keycode: asciiKeycode("K"), modifiers: kShiftMask.rawValue))
    typeText("go", into: customSession)
    XCTAssertTrue(visibleAndPeekedCandidates(in: customSession).contains { $0.text == "自定GO" })
  }
}
