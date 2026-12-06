import XCTest
import AppKit
import Carbon
@testable import Owltype

final class OwlAutomaticExpansionTests: XCTestCase {
  private func entry(_ trigger: String, body: String = "  正文\n\t🙂{clipboard}  ",
                     mode: OwlTemplateEntry.ExpansionMode = .immediate) -> OwlTemplateEntry {
    var entry = OwlTemplateEntry(title: "合成测试", body: body)
    entry.trigger = trigger
    entry.invocationMode = .automatic
    entry.expansionMode = mode
    return entry
  }

  func testImmediateMatchPreservesBodyAndConsumesLastKeyExactlyOnce() throws {
    let entry = entry(";;Ab_1-")
    let index = try OwlAutomaticExpansionIndex(entries: [entry])
    let recognizer = OwlAutomaticExpansionRecognizer()
    for char in ";;Ab_1" {
      XCTAssertEqual(recognizer.consume(.text(String(char)), index: index, canStart: true), .mark(recognizer.buffer))
    }
    XCTAssertEqual(recognizer.consume(.text("-"), index: index), .invoke(entry, trigger: ";;Ab_1-"))
    XCTAssertFalse(recognizer.isRecognizing)
    XCTAssertEqual(recognizer.consume(.text("x"), index: index), .passThrough)
    XCTAssertNil(recognizer.takePending())
  }

  func testSingleSemicolonReturnsToOriginalPunctuationBeforeCurrentKey() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;a")])
    let recognizer = OwlAutomaticExpansionRecognizer()
    XCTAssertEqual(recognizer.consume(.text(";"), index: index, canStart: true), .mark(";"))
    XCTAssertEqual(recognizer.consume(.text("x"), index: index),
                   .restore(";", replaySemicolon: true, consumeKey: false))
    XCTAssertNil(recognizer.takePending())
  }

  func testNoMatchAndInvalidCharacterRestoreWithoutDoubleTyping() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;abc")])
    let recognizer = OwlAutomaticExpansionRecognizer()
    for char in ";;a" { _ = recognizer.consume(.text(String(char)), index: index, canStart: true) }
    XCTAssertEqual(recognizer.consume(.text("z"), index: index),
                   .restore(";;az", replaySemicolon: false, consumeKey: true))
    for char in ";;a" { _ = recognizer.consume(.text(String(char)), index: index, canStart: true) }
    XCTAssertEqual(recognizer.consume(.text("?"), index: index),
                   .restore(";;a", replaySemicolon: false, consumeKey: false))
  }

  func testBackspaceOnlyEditsOwnedBufferAndEscapePreservesIt() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;abc")])
    let recognizer = OwlAutomaticExpansionRecognizer()
    for char in ";;a" { _ = recognizer.consume(.text(String(char)), index: index, canStart: true) }
    XCTAssertEqual(recognizer.consume(.backspace, index: index), .mark(";;"))
    XCTAssertEqual(recognizer.consume(.escape, index: index),
                   .restore(";;", replaySemicolon: false, consumeKey: true))
    XCTAssertEqual(recognizer.consume(.escape, index: index), .passThrough)
    _ = recognizer.consume(.text(";"), index: index, canStart: true)
    XCTAssertEqual(recognizer.consume(.backspace, index: index), .clear)
    XCTAssertEqual(recognizer.consume(.backspace, index: index), .passThrough)
  }

  func testEligibilityAndCaseAreExact() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;A")])
    let recognizer = OwlAutomaticExpansionRecognizer()
    XCTAssertEqual(recognizer.consume(.text(";"), index: index), .passThrough)
    for char in ";;" { _ = recognizer.consume(.text(String(char)), index: index, canStart: true) }
    XCTAssertEqual(recognizer.consume(.text("a"), index: index),
                   .restore(";;a", replaySemicolon: false, consumeKey: true))
  }

  func testInvalidAutomaticEntriesAndPrefixConflictsAreRejected() {
    for invalid in [";;", "x", ";;空", ";;a b", ";;a."] {
      XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [entry(invalid)]))
    }
    XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [entry(";;a"), entry(";;a")]))
    XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [entry(";;a"), entry(";;ab")]))
    XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [entry(";;ab"), entry(";;a")]))
    var dynamic = entry(";;dynamic"); dynamic.bodyType = .template
    XCTAssertNoThrow(try OwlAutomaticExpansionIndex(entries: [dynamic]))
    dynamic.body = "{argument name=}"
    XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [dynamic]))
    var delimiter = entry(";;a"); delimiter.expansionMode = .delimiterDrop
    XCTAssertNoThrow(try OwlAutomaticExpansionIndex(entries: [delimiter]))
    var search = entry("unsupported imported keyword"); search.invocationMode = .searchOnly
    XCTAssertNoThrow(try OwlAutomaticExpansionIndex(entries: [search, entry(";;a")]))
  }

  func testInterruptedPendingIsTakenBeforeReentrantFinalize() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;abc")])
    let recognizer = OwlAutomaticExpansionRecognizer()
    for char in ";;a" { _ = recognizer.consume(.text(String(char)), index: index, canStart: true) }
    XCTAssertEqual(recognizer.takePending(), ";;a")
    XCTAssertNil(recognizer.takePending(), "Second lifecycle callback must not commit twice")
    XCTAssertEqual(recognizer.consume(.text("b"), index: index), .passThrough)
  }

  func testScopeRejectsSelectionsInvalidRangesAndWordInteriors() {
    let scope = OwlAutomaticExpansionScope.self
    let absent = NSRange(location: NSNotFound, length: NSNotFound)
    XCTAssertTrue(scope.canStart(selection: NSRange(location: 0, length: 0), marked: absent, preceding: nil))
    XCTAssertTrue(scope.canStart(selection: NSRange(location: 5, length: 0), marked: absent, preceding: " "))
    XCTAssertFalse(scope.canStart(selection: NSRange(location: 5, length: 0), marked: absent, preceding: "a"))
    XCTAssertFalse(scope.canStart(selection: NSRange(location: 5, length: 0), marked: absent, preceding: ";"))
    XCTAssertFalse(scope.canStart(selection: NSRange(location: 5, length: 0), marked: absent, preceding: nil))
    XCTAssertFalse(scope.canStart(selection: NSRange(location: 5, length: 1), marked: absent, preceding: " "))
    XCTAssertFalse(scope.canStart(selection: absent, marked: absent, preceding: " "))
    XCTAssertFalse(scope.canStart(selection: NSRange(location: 0, length: 0), marked: NSRange(location: 0, length: 1), preceding: nil))
  }

  func testMarkedOwnershipRequiresExactTextRangeAndCaret() {
    let range = NSRange(location: 8, length: 3)
    let end = NSRange(location: 11, length: 0)
    XCTAssertTrue(OwlAutomaticExpansionScope.owns(start: 8, text: ";;a", marked: range, selection: end, substring: ";;a"))
    XCTAssertFalse(OwlAutomaticExpansionScope.owns(start: 8, text: ";;a", marked: range, selection: end, substring: ";;b"))
    XCTAssertFalse(OwlAutomaticExpansionScope.owns(start: 8, text: ";;a", marked: range, selection: NSRange(location: 10, length: 0), substring: ";;a"))
    XCTAssertFalse(OwlAutomaticExpansionScope.owns(start: Int.max, text: ";;a", marked: range, selection: end, substring: ";;a"))
  }

  func testRuntimeDefaultsOffAndFailedPublishRetainsPreviousSnapshot() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    XCTAssertFalse(runtime.allows(bundleID: "test.host"))
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: ["test.disabled"])
    let revision = runtime.revision
    XCTAssertTrue(runtime.allows(bundleID: "test.host"))
    XCTAssertFalse(runtime.allows(bundleID: "TEST.DISABLED"))
    XCTAssertFalse(runtime.allows(bundleID: nil))
    XCTAssertThrowsError(try runtime.publish(entries: [entry("bad")], enabled: true, disabledBundleIDs: []))
    XCTAssertEqual(runtime.revision, revision)
    XCTAssertTrue(runtime.allows(bundleID: "test.host"))
  }

  func testReloadWithoutDefaultsArgumentUsesIsolatedOwlDefaults() throws {
    XCTAssertTrue(OwlDefaults.isRunningUnitTests)
    XCTAssertFalse(OwlDefaults.standard === UserDefaults.standard)
    let defaults = OwlDefaults.standard
    let key = OwlAutomaticExpansionRuntime.enabledKey
    let original = defaults.object(forKey: key)
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("OwlAutoDefaults-" + UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer {
      if let original { defaults.set(original, forKey: key) } else { defaults.removeObject(forKey: key) }
      try? FileManager.default.removeItem(at: directory)
    }
    let runtime = OwlAutomaticExpansionRuntime()
    defaults.set(true, forKey: key)
    try runtime.reload(dataDir: directory)
    XCTAssertTrue(runtime.enabled)
    defaults.set(false, forKey: key)
    try runtime.reload(dataDir: directory)
    XCTAssertFalse(runtime.enabled)
  }


  private func context(_ preedit: String = "") -> EngineComposition {
    EngineComposition(preedit: preedit, selStart: 0, selEnd: preedit.utf8.count,
      cursorPos: preedit.utf8.count, commitTextPreview: preedit.isEmpty ? nil : "候选",
      candidates: [], labels: [], pageNo: 0, pageSize: 5, isLastPage: true,
      highlightedIndex: 0)
  }

  func testControllerEntryStartsForRealIdleContextsInThreeModes() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: [])
    for (schema, ascii) in [("rime_ice", false), ("wubi86", false), ("rime_ice", true)] {
      let engineSession = FakeEngineSession(status: EngineStatus(schemaId: schema, isASCIIMode: ascii,
        isASCIIPunct: ascii, isFullShape: false), composition: context(), input: "", optionState: [.asciiMode: ascii])
      let recognizer = OwlAutomaticExpansionRecognizer()
      var marked = ""
      let handled = OwlAutomaticExpansionControllerEntry.start(input: .text(";"), bundleID: "test.host",
        runtime: runtime, engineSession: engineSession) {
        guard case .mark(let text) = recognizer.consume(.text(";"), index: runtime.index, canStart: true) else { return false }
        marked = text
        return true
      }
      XCTAssertTrue(handled, "A valid idle context is non-nil for " + schema)
      XCTAssertEqual(marked, ";")
      XCTAssertTrue(engineSession.processedKeys.isEmpty, "Reserved prefix must not also reach Rime")
    }
  }

  func testControllerEntryRejectsExistingCompositionAndFailedReads() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: [])
    for (raw, composition) in [(Optional("ni"), Optional(context("ni"))), (nil, Optional(context())), (Optional(""), nil)] {
      let engineSession = FakeEngineSession(composition: composition, input: raw)
      XCTAssertFalse(OwlAutomaticExpansionControllerEntry.start(input: .text(";"), bundleID: "test.host",
        runtime: runtime, engineSession: engineSession) { XCTFail("Must leave the original Rime/candidate path alone"); return true })
    }
  }

  func testControllerEntryDoesNotProbeHostForOrdinaryInputOrDisabledApp() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: ["test.disabled"])
    let engineSession = FakeEngineSession(composition: context(), input: "")
    for (text, bundle) in [("ordinary", "test.host"), (";", "test.disabled")] {
      XCTAssertFalse(OwlAutomaticExpansionControllerEntry.start(input: .text(text), bundleID: bundle,
        runtime: runtime, engineSession: engineSession) { XCTFail("Ordinary input must not probe the host"); return true })
    }
  }

  private func emptyHost() -> OwlAutomaticExpansionObservation {
    OwlAutomaticExpansionObservation(selection: NSRange(location: 0, length: 0),
      marked: NSRange(location: NSNotFound, length: 0), documentLength: 0, nearbyText: "")
  }

  func testControllerMarkedWriteRefusalReturnsOriginalKeyToPunctuationPath() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: [])
    let engineSession = FakeEngineSession(composition: context(), input: "")
    var document = ""
    let handled = OwlAutomaticExpansionControllerEntry.start(input: .text(";"), bundleID: "test.host",
      runtime: runtime, engineSession: engineSession) {
      let outcome = OwlAutomaticExpansionMarkDelivery.perform(before: emptyHost(), write: {},
        isCurrent: { true }, owns: { false }, readAfter: { emptyHost() })
      XCTAssertEqual(outcome, .rejectedWithoutChange)
      return outcome != .rejectedWithoutChange
    }
    XCTAssertFalse(handled)
    // The ordinary host/Rime path receives the key once after the unchanged refusal.
    if !handled { document += "；" }
    XCTAssertEqual(document, "；")
  }

  func testControllerMarkedWriteSynchronousFinalizeDoesNotReplayText() {
    let recognizer = OwlAutomaticExpansionRecognizer()
    let index = try! OwlAutomaticExpansionIndex(entries: [entry(";;a")])
    _ = recognizer.consume(.text(";"), index: index, canStart: true)
    var current = true
    var document = ""
    let outcome = OwlAutomaticExpansionMarkDelivery.perform(before: emptyHost(), write: {
      if let pending = recognizer.takePending() { document += pending }
      current = false
      XCTAssertNil(recognizer.takePending(), "Nested finalize must not submit twice")
    }, isCurrent: { current }, owns: { false }, readAfter: { self.emptyHost() })
    XCTAssertEqual(outcome, .sessionEnded)
    XCTAssertEqual(document, ";")
  }

  func testControllerSingleSemicolonKeepsOriginalPunctuationBeforeShift() {
    let engineSession = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: false])
    var document = ""
    OwlAutomaticExpansionControllerEntry.processModifiers(pending: ";", shouldFinish: true, finishSemicolon: {
      OwlAutomaticExpansionControllerEntry.replaySemicolon(keycode: 59, modifiers: 2, process: { code, modifiers in
        let handled = engineSession.process(keycode: code, modifiers: modifiers)
        engineSession.pendingCommit = engineSession.option(.asciiMode) ? ";" : "；"
        return handled
      }, update: { document += engineSession.takeCommit() ?? "" }, isCurrent: { true }, insertLiteral: { document += ";" })
    }, process: { engineSession.setOption(.asciiMode, true) })
    XCTAssertEqual(document, "；")
    XCTAssertEqual(engineSession.processedKeys.count, 1)
    XCTAssertEqual(engineSession.processedKeys.first?.keycode, 59)
    XCTAssertEqual(engineSession.processedKeys.first?.modifiers, 2)
    XCTAssertTrue(engineSession.option(.asciiMode))
  }

  func testControllerPunctuationCandidateRemainsInOriginalRimeFlow() {
    let engineSession = FakeEngineSession(composition: context(), input: "")
    var shownCandidates: [String] = []
    var inserts: [String] = []
    OwlAutomaticExpansionControllerEntry.replaySemicolon(keycode: 59, modifiers: 0, process: { code, modifiers in
      let handled = engineSession.process(keycode: code, modifiers: modifiers)
      engineSession.scriptedComposition = EngineComposition(preedit: ";", selStart: 0, selEnd: 1, cursorPos: 1,
        commitTextPreview: "；", candidates: [EngineCandidate(text: "；", comment: nil)], labels: ["1"],
        pageNo: 0, pageSize: 5, isLastPage: true, highlightedIndex: 0)
      return handled
    }, update: { shownCandidates = engineSession.composition()?.candidates.map(\.text) ?? [] },
      isCurrent: { true }, insertLiteral: { inserts.append(";") })
    XCTAssertEqual(shownCandidates, ["；"])
    XCTAssertTrue(inserts.isEmpty, "A Rime punctuation menu must not also insert a literal semicolon")
  }

  func testControllerReplayDoesNotFallbackAfterSynchronousFocusLoss() {
    var current = true
    var inserted: [String] = []
    OwlAutomaticExpansionControllerEntry.replaySemicolon(keycode: 59, modifiers: 0,
      process: { _, _ in false }, update: { current = false }, isCurrent: { current },
      insertLiteral: { inserted.append(";") })
    XCTAssertTrue(inserted.isEmpty, "A fallback cannot write into a new focus after finalize")
  }


  func testControllerDoesNotWriteAfterReadbackReentersFocusChange() {
    var writes = 0
    let outcome = OwlAutomaticExpansionMarkDelivery.perform(before: emptyHost(),
      write: { writes += 1 }, isCurrent: { false }, owns: { XCTFail("stale host"); return false },
      readAfter: { XCTFail("stale host"); return nil })
    XCTAssertEqual(outcome, .sessionEnded)
    XCTAssertEqual(writes, 0, "A focus change during the pre-write read must not write into the new client")
  }


  func testControllerOrdinaryInputAndDisabledExpansionDoNotReadBundleID() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    let engineSession = FakeEngineSession(composition: context(), input: "")
    var bundleReads = 0
    func readBundle() -> String? { bundleReads += 1; return "test.host" }
    XCTAssertFalse(OwlAutomaticExpansionControllerEntry.start(input: .text(";"), bundleID: readBundle(),
      runtime: runtime, engineSession: engineSession) { XCTFail("disabled"); return true })
    try runtime.publish(entries: [entry(";;a")], enabled: true, disabledBundleIDs: [])
    for _ in 0..<1000 {
      XCTAssertFalse(OwlAutomaticExpansionControllerEntry.start(input: .text("a"), bundleID: readBundle(),
        runtime: runtime, engineSession: engineSession) { XCTFail("ordinary input"); return true })
    }
    XCTAssertEqual(bundleReads, 0)
  }

  private let delimiters = [" ", "\t", "\n", ",", ".", "?", "!", ":", "，", "。", "？", "！", "："]

  private func type(_ text: String, into recognizer: OwlAutomaticExpansionRecognizer,
                    index: OwlAutomaticExpansionIndex) -> OwlAutomaticExpansionRecognizer.Step {
    var step = OwlAutomaticExpansionRecognizer.Step.passThrough
    for character in text { step = recognizer.consume(.text(String(character)), index: index, canStart: true) }
    return step
  }

  private func key(_ code: Int, text: String?, flags: NSEvent.ModifierFlags = []) -> OwlKeyEvent {
    let chars = text ?? ""
    let event = NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: flags,
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: chars,
      charactersIgnoringModifiers: chars,
      isARepeat: false,
      keyCode: UInt16(code)
    )!
    return OwlKeyEvent(event: event, lastModifiers: [])
  }

  func testDelimiterModesWaitForEveryExactDelimiterAndPreserveEntry() throws {
    for mode in [OwlTemplateEntry.ExpansionMode.delimiterKeep, .delimiterDrop] {
      let item = entry(";;Ab_1-", mode: mode)
      let index = try OwlAutomaticExpansionIndex(entries: [item])
      for delimiter in delimiters {
        let recognizer = OwlAutomaticExpansionRecognizer()
        XCTAssertEqual(type(";;Ab_1-", into: recognizer, index: index), .mark(";;Ab_1-"))
        let step = recognizer.consume(.text(delimiter), index: index)
        XCTAssertEqual(step, .invoke(item, trigger: ";;Ab_1-", delimiter: delimiter))
        XCTAssertEqual(step.trailingText, mode == .delimiterKeep ? delimiter : "")
        XCTAssertNil(recognizer.takePending(), "Commit state is consumed before host delivery")
        XCTAssertEqual(recognizer.consume(.text(delimiter), index: index), .passThrough)
      }
    }
  }

  func testImmediateModeDoesNotConsumeFollowingDelimiter() throws {
    let item = entry(";;a")
    let index = try OwlAutomaticExpansionIndex(entries: [item])
    for delimiter in delimiters {
      let recognizer = OwlAutomaticExpansionRecognizer()
      let step = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(step, .invoke(item, trigger: ";;a"))
      XCTAssertEqual(step.trailingText, "")
      XCTAssertEqual(recognizer.consume(.text(delimiter), index: index), .passThrough)
    }
  }

  func testPrefixValidationDependsOnShorterModeInBothInsertionOrders() {
    let modes: [OwlTemplateEntry.ExpansionMode] = [.immediate, .delimiterKeep, .delimiterDrop]
    for shortMode in modes {
      for longMode in modes {
        let short = entry(";;a", mode: shortMode)
        let long = entry(";;ab", mode: longMode)
        for entries in [[short, long], [long, short]] {
          if shortMode == .immediate {
            XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: entries)) {
              XCTAssertEqual($0 as? OwlAutomaticExpansionIndex.ValidationError, .immediatePrefixConflict)
            }
          } else {
            XCTAssertNoThrow(try OwlAutomaticExpansionIndex(entries: entries))
          }
        }
        XCTAssertThrowsError(try OwlAutomaticExpansionIndex(entries: [short, entry(";;a", mode: longMode)])) {
          XCTAssertEqual($0 as? OwlAutomaticExpansionIndex.ValidationError, .duplicateTrigger)
        }
      }
    }
  }

  func testLongerWordContinuesAfterCompleteShortWordWithoutFallbackExpansion() throws {
    let short = entry(";;a", mode: .delimiterKeep)
    for longMode in [OwlTemplateEntry.ExpansionMode.immediate, .delimiterKeep, .delimiterDrop] {
      let long = entry(";;ab", mode: longMode)
      let index = try OwlAutomaticExpansionIndex(entries: [short, long])
      let recognizer = OwlAutomaticExpansionRecognizer()
      XCTAssertEqual(type(";;a", into: recognizer, index: index), .mark(";;a"))
      XCTAssertEqual(recognizer.consume(.text(" "), index: index), .invoke(short, trigger: ";;a", delimiter: " "))
      _ = type(";;a", into: recognizer, index: index)
      let step = recognizer.consume(.text("b"), index: index)
      if longMode == .immediate { XCTAssertEqual(step, .invoke(long, trigger: ";;ab")) }
      else {
        XCTAssertEqual(step, .mark(";;ab"))
        XCTAssertEqual(recognizer.consume(.text("！"), index: index), .invoke(long, trigger: ";;ab", delimiter: "！"))
      }
      _ = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(.text("x"), index: index), .restore(";;ax", replaySemicolon: false, consumeKey: true))
      XCTAssertEqual(recognizer.consume(.text("\n"), index: index), .passThrough)
    }
  }

  func testUnmatchedAndSingleSemicolonDelimitersPreserveOriginalKey() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;abc", mode: .delimiterDrop)])
    for delimiter in delimiters {
      let recognizer = OwlAutomaticExpansionRecognizer()
      _ = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(.text(delimiter), index: index),
                     .restore(";;a", replaySemicolon: false, consumeKey: false))
      _ = type(";", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(.text(delimiter), index: index),
                     .restore(";", replaySemicolon: true, consumeKey: false))
      XCTAssertEqual(recognizer.consume(.text(delimiter), index: index), .passThrough)
    }
  }

  func testOtherWhitespacePunctuationAndMultiCharacterEventsDoNotConfirm() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;a", mode: .delimiterKeep)])
    for text in ["\u{00a0}", "\u{3000}", ";", "；", "/", "\r", "\r\n", "  ", "中文", "🙂"] {
      let recognizer = OwlAutomaticExpansionRecognizer()
      _ = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(.text(text), index: index),
                     .restore(";;a", replaySemicolon: false, consumeKey: false))
    }
  }

  func testDelimiterWordCanBackspaceCancelAndStartFresh() throws {
    let index = try OwlAutomaticExpansionIndex(entries: [entry(";;ab", mode: .delimiterDrop)])
    let recognizer = OwlAutomaticExpansionRecognizer()
    _ = type(";;ab", into: recognizer, index: index)
    XCTAssertEqual(recognizer.consume(.backspace, index: index), .mark(";;a"))
    XCTAssertEqual(recognizer.consume(.text("b"), index: index), .mark(";;ab"))
    XCTAssertEqual(recognizer.consume(.escape, index: index), .restore(";;ab", replaySemicolon: false, consumeKey: true))
    XCTAssertEqual(recognizer.consume(.text("\n"), index: index), .passThrough)
    _ = type(";;ab", into: recognizer, index: index)
    XCTAssertEqual(recognizer.takePending(), ";;ab")
    XCTAssertNil(recognizer.takePending(), "Repeated lifecycle finalization cannot restore twice")
    XCTAssertEqual(recognizer.consume(.text("\t"), index: index), .passThrough)
    XCTAssertEqual(type(";;ab", into: recognizer, index: index), .mark(";;ab"))
  }

  func testReturnAndTabClassificationUsesTextWhileNavigationAndShortcutsInterrupt() {
    let classify = OwlAutomaticExpansionEventInput.classify
    XCTAssertEqual(classify(key(kVK_Return, text: "\r")), .text("\n"))
    XCTAssertEqual(classify(key(kVK_Tab, text: "\t")), .text("\t"))
    for flags: NSEvent.ModifierFlags in [.shift, .control, .command, .option] {
      XCTAssertEqual(classify(key(kVK_Return, text: "\r", flags: flags)), .interrupt)
      XCTAssertEqual(classify(key(kVK_Tab, text: "\t", flags: flags)), .interrupt)
    }
    XCTAssertEqual(classify(key(kVK_ANSI_KeypadEnter, text: "\u{3}")), .interrupt)
    XCTAssertEqual(classify(key(kVK_ANSI_Slash, text: "?", flags: .shift)), .text("?"))
    XCTAssertEqual(classify(key(kVK_ANSI_1, text: "!", flags: .shift)), .text("!"))
    XCTAssertEqual(classify(key(kVK_ANSI_Semicolon, text: ":", flags: .shift)), .text(":"))
    XCTAssertEqual(classify(key(kVK_ANSI_Period, text: "。")), .text("。"))
  }

  func testReturnAndTabProductionInputOnlyConfirmCompleteWords() throws {
    let item = entry(";;abc", mode: .delimiterKeep)
    let index = try OwlAutomaticExpansionIndex(entries: [item])
    for (code, text, expected) in [(kVK_Return, "\r", "\n"), (kVK_Tab, "\t", "\t")] {
      let input = OwlAutomaticExpansionEventInput.classify(key(code, text: text))
      let recognizer = OwlAutomaticExpansionRecognizer()
      XCTAssertEqual(recognizer.consume(input, index: index, canStart: true), .passThrough)
      _ = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(input, index: index), .restore(";;a", replaySemicolon: false, consumeKey: false))
      _ = type(";;abc", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(input, index: index), .invoke(item, trigger: ";;abc", delimiter: expected))
    }
  }

  func testOrdinaryTabAndReturnDoNotReadHostOrStealComposition() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry(";;a", mode: .delimiterKeep)], enabled: true, disabledBundleIDs: [])
    let engineSession = FakeEngineSession(composition: context("ni"), input: "ni")
    var bundleReads = 0
    func bundle() -> String? { bundleReads += 1; return "test.host" }
    for (code, text) in [(kVK_Return, "\r"), (kVK_Tab, "\t")] {
      let input = OwlAutomaticExpansionEventInput.classify(key(code, text: text))
      XCTAssertFalse(OwlAutomaticExpansionControllerEntry.start(input: input, bundleID: bundle(), runtime: runtime,
        engineSession: engineSession) { XCTFail("Normal composition must remain with Rime"); return true })
    }
    XCTAssertEqual(bundleReads, 0)
    XCTAssertEqual(engineSession.input(), "ni")
    XCTAssertTrue(engineSession.processedKeys.isEmpty)
  }

  func testDelimiterModesRespectCaseAndWordBoundaries() throws {
    let item = entry(";;A", mode: .delimiterKeep)
    let index = try OwlAutomaticExpansionIndex(entries: [item])
    let recognizer = OwlAutomaticExpansionRecognizer()
    XCTAssertEqual(type(";;a", into: recognizer, index: index), .restore(";;a", replaySemicolon: false, consumeKey: true))
    XCTAssertEqual(recognizer.consume(.text(" "), index: index), .passThrough)
    for preceding in ["a", "0", "_", "-", "中"] {
      let canStart = OwlAutomaticExpansionScope.canStart(selection: NSRange(location: 1, length: 0),
        marked: NSRange(location: NSNotFound, length: 0), preceding: preceding)
      XCTAssertEqual(recognizer.consume(.text(";"), index: index, canStart: canStart), .passThrough)
    }
  }

  func testPendingReviewCannotExecuteOrShadowAReviewedAutomaticEntry() throws {
    var pending = entry(";;a", mode: .immediate)
    pending.reviewState = .pending
    XCTAssertTrue(try OwlAutomaticExpansionIndex(entries: [pending]).isEmpty)
    let active = entry(";;ab", mode: .delimiterKeep)
    let index = try OwlAutomaticExpansionIndex(entries: [pending, active])
    let recognizer = OwlAutomaticExpansionRecognizer()
    XCTAssertEqual(type(";;a", into: recognizer, index: index), .mark(";;a"))
    XCTAssertEqual(recognizer.consume(.text(" "), index: index), .restore(";;a", replaySemicolon: false, consumeKey: false))
    _ = type(";;ab", into: recognizer, index: index)
    XCTAssertEqual(recognizer.consume(.text(" "), index: index), .invoke(active, trigger: ";;ab", delimiter: " "))
    pending.trigger = active.trigger
    XCTAssertNoThrow(try OwlAutomaticExpansionIndex(entries: [pending, active]))
    pending.trigger = "unsupported imported keyword"
    pending.bodyType = .template
    XCTAssertTrue(try OwlAutomaticExpansionIndex(entries: [pending]).isEmpty)
  }

  func testDelimiterInvocationPreviewDeliveryAndExplicitCopyShareExactText() throws {
    let body = " \t中文👩🏽‍💻 e\u{301}\r\n  第二行\t{clipboard} {cursor}\n "
    for mode in [OwlTemplateEntry.ExpansionMode.delimiterKeep, .delimiterDrop] {
      let item = entry(";;body", body: body, mode: mode)
      let index = try OwlAutomaticExpansionIndex(entries: [item])
      for delimiter in delimiters {
        let recognizer = OwlAutomaticExpansionRecognizer()
        _ = type(";;body", into: recognizer, index: index)
        let step = recognizer.consume(.text(delimiter), index: index)
        guard case .invoke(let selected, _, _) = step else { return XCTFail("Expected match") }
        var delivered: [String] = []
        var copied: [String] = []
        let broker = OwlPanelInsertionBroker(captureFrontmost: { XCTFail("No focus window for plain text"); return nil },
          pasteboardWrite: { copied.append($0); return true })
        let invocation = OwlTemplateInvocation(content: .template(selected), broker: broker,
          deliver: { delivered.append($0.text); return .confirmed }, trailingText: step.trailingText,
          captureContext: { _ in XCTFail("Plain text must not read context"); return .init() })
        let expected = body + (mode == .delimiterKeep ? delimiter : "")
        XCTAssertEqual(Array(invocation.evaluate(values: [:]).previewText.utf8), Array(expected.utf8))
        invocation.start { _ in XCTFail("Plain text needs no input sheet") }
        XCTAssertFalse(invocation.confirm(values: [:]))
        XCTAssertEqual(delivered, [expected])
        XCTAssertEqual(invocation.retainedResult?.text, expected)
        XCTAssertTrue(copied.isEmpty, "No automatic clipboard write")
        XCTAssertTrue(invocation.copyResult())
        XCTAssertEqual(copied, [expected])
        XCTAssertEqual(selected, item, "Do not append the delimiter into the stored body")
      }
    }
  }

  func testUnverifiedDelimiterDeliveryRetainsSuffixWithoutRetryOrAutoCopy() throws {
    let item = entry(";;a", mode: .delimiterKeep)
    var deliveries = 0
    var copies: [String] = []
    var presentations = 0
    let broker = OwlPanelInsertionBroker(captureFrontmost: { nil }, pasteboardWrite: { copies.append($0); return true })
    let invocation = OwlTemplateInvocation(content: .template(item), broker: broker,
      deliver: { _ in deliveries += 1; return .attemptedUnverified }, trailingText: "\n")
    invocation.start { _ in presentations += 1 }
    XCTAssertEqual(deliveries, 1)
    XCTAssertEqual(presentations, 1)
    XCTAssertEqual(invocation.outcome, .attemptedUnverified)
    XCTAssertEqual(invocation.retainedResult?.text, item.body + "\n")
    XCTAssertFalse(invocation.confirm(values: [:]))
    XCTAssertEqual(deliveries, 1)
    XCTAssertTrue(copies.isEmpty)
    XCTAssertTrue(invocation.copyResult())
    XCTAssertEqual(copies, [item.body + "\n"])
  }

  @MainActor
  func testSaveAndDeleteEachRefreshBoundRuntimeOnce() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("OwlCommitTests-" + UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    let defaults = makeIsolatedDefaults(prefix: "OwlCommitTests")
    defaults.set(true, forKey: OwlAutomaticExpansionRuntime.enabledKey)
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.reload(dataDir: root, defaults: defaults)
    let item = entry(";;commit")
    let beforeSave = runtime.revision
    try OwlTemplateStore.save(.init(entries: [item]), dataDir: root)
    XCTAssertEqual(runtime.revision, beforeSave + 1)
    XCTAssertEqual(type(";;commit", into: OwlAutomaticExpansionRecognizer(), index: runtime.index),
                   .invoke(item, trigger: ";;commit"))

    let saved = try OwlTemplateStore.load(dataDir: root)
    let beforeDelete = runtime.revision
    let deleted = try OwlTemplateStore.delete(id: item.id, expected: saved, dataDir: root)
    XCTAssertTrue(deleted.entries.isEmpty)
    XCTAssertTrue(runtime.index.isEmpty)
    XCTAssertEqual(runtime.revision, beforeDelete + 1)
  }

  @MainActor
  func testChangedImportRefreshesBoundRuntimeOnceAndRepeatedImportDoesNotRefresh() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("OwlImportCommitTests-" + UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: root) }
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    let defaults = makeIsolatedDefaults(prefix: "OwlImportCommitTests")
    defaults.set(true, forKey: OwlAutomaticExpansionRuntime.enabledKey)
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.reload(dataDir: root, defaults: defaults)
    let importer = OwlRaycastImport(dataDir: root)
    let source = try JSONSerialization.data(withJSONObject: [["name": "导入", "text": "导入正文", "keyword": ";;import"]])
    let preview = try importer.preview(data: source)
    XCTAssertEqual(preview.selectedCount, 1)
    let beforeImport = runtime.revision
    let imported = try importer.commit(preview)
    XCTAssertEqual(imported.entries.count, 1)
    XCTAssertEqual(runtime.revision, beforeImport + 1)

    let libraryURL = root.appendingPathComponent(OwlTemplateStore.fileName)
    let savedBytes = try Data(contentsOf: libraryURL)
    let repeated = try importer.preview(data: source)
    XCTAssertEqual(repeated.selectedCount, 0)
    let beforeRepeatedImport = runtime.revision
    let unchanged = try importer.commit(repeated)
    XCTAssertEqual(unchanged, imported)
    XCTAssertEqual(try Data(contentsOf: libraryURL), savedBytes)
    XCTAssertEqual(runtime.revision, beforeRepeatedImport)
  }

  @MainActor
  func testSavedExpansionModeRefreshesBoundRuntimeAndFailedConflictKeepsPreviousMode() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("OwlDelimiterTests-" + UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    let defaults = makeIsolatedDefaults(prefix: "OwlDelimiterTests")
    defer { try? FileManager.default.removeItem(at: root) }
    defaults.set(true, forKey: OwlAutomaticExpansionRuntime.enabledKey)
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.reload(dataDir: root, defaults: defaults)
    var item = entry(";;a")
    for mode in [OwlTemplateEntry.ExpansionMode.immediate, .delimiterKeep, .delimiterDrop] {
      item.expansionMode = mode
      try OwlTemplateStore.save(.init(entries: [item]), dataDir: root)
      XCTAssertEqual(try OwlTemplateStore.load(dataDir: root).entries.first?.expansionMode, mode)
      let recognizer = OwlAutomaticExpansionRecognizer()
      let step = type(";;a", into: recognizer, index: runtime.index)
      if mode == .immediate { XCTAssertEqual(step, .invoke(item, trigger: ";;a")) }
      else {
        XCTAssertEqual(step, .mark(";;a"))
        XCTAssertEqual(recognizer.consume(.text("\t"), index: runtime.index), .invoke(item, trigger: ";;a", delimiter: "\t"))
      }
    }
    let revision = runtime.revision
    var conflict = item
    conflict.expansionMode = .immediate
    XCTAssertThrowsError(try OwlTemplateStore.save(.init(entries: [conflict, entry(";;ab")]), dataDir: root))
    XCTAssertEqual(try OwlTemplateStore.load(dataDir: root).entries, [item])
    XCTAssertEqual(runtime.revision, revision)
    XCTAssertTrue(runtime.allows(bundleID: "test.host"))
    try runtime.publish(entries: [item], enabled: true, disabledBundleIDs: ["TEST.HOST"])
    XCTAssertFalse(runtime.allows(bundleID: "test.host"))
  }

  func testCompleteDelimiterWordInterruptedBeforeConfirmationIsRestoredOnce() throws {
    for mode in [OwlTemplateEntry.ExpansionMode.delimiterKeep, .delimiterDrop] {
      let index = try OwlAutomaticExpansionIndex(entries: [entry(";;a", mode: mode)])
      let recognizer = OwlAutomaticExpansionRecognizer()
      _ = type(";;a", into: recognizer, index: index)
      XCTAssertEqual(recognizer.consume(.interrupt, index: index), .restore(";;a", replaySemicolon: false, consumeKey: false))
      XCTAssertNil(recognizer.takePending())
      XCTAssertEqual(recognizer.consume(.text("\n"), index: index), .passThrough)
    }
  }

  func testDefaultEnabledIsTrueWhenUnsetAndDynamicPrefixLookupMatchesIndex() throws {
    let defaults = makeIsolatedDefaults(prefix: "OwlAutoDefaultOn")
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("OwlAutoDefaultOn-" + UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }

    XCTAssertTrue(OwlAutomaticExpansionRuntime.isEnabled(in: defaults))
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.reload(dataDir: root, defaults: defaults)
    XCTAssertTrue(runtime.enabled)

    defaults.set(false, forKey: OwlAutomaticExpansionRuntime.enabledKey)
    XCTAssertFalse(OwlAutomaticExpansionRuntime.isEnabled(in: defaults))
    try runtime.reload(dataDir: root, defaults: defaults)
    XCTAssertFalse(runtime.enabled)

    let index = try OwlAutomaticExpansionIndex(entries: [entry(";system1"), entry("/eli5"), entry(":sig")])
    XCTAssertTrue(index.hasPrefix(";"))
    XCTAssertTrue(index.hasPrefix("/"))
    XCTAssertTrue(index.hasPrefix(":"))
    XCTAssertFalse(index.hasPrefix("\\"))
    XCTAssertFalse(index.hasPrefix("a"))
    XCTAssertFalse(index.hasPrefix(";;"))

    var finished = false
    OwlAutomaticExpansionControllerEntry.processModifiers(pending: "/", shouldFinish: false, finishSemicolon: { finished = true }, process: {})
    XCTAssertFalse(finished)
    OwlAutomaticExpansionControllerEntry.processModifiers(pending: "/", shouldFinish: true, finishSemicolon: { finished = true }, process: {})
    XCTAssertTrue(finished)
  }

  private func keyEvent(_ text: String, code: UInt16 = 0, flags: NSEvent.ModifierFlags = []) -> NSEvent {
    NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: flags,
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: text,
      charactersIgnoringModifiers: text,
      isARepeat: false,
      keyCode: code
    )!
  }

  @MainActor
  private func withSharedAutomaticEntries(_ entries: [OwlTemplateEntry], body: () throws -> Void) throws {
    let runtime = OwlAutomaticExpansionRuntime.shared
    let previousEnabled = runtime.enabled
    let previousDisabled = runtime.disabledBundleIDs
    try runtime.publish(entries: entries, enabled: true, disabledBundleIDs: [])
    defer { try? runtime.publish(entries: [], enabled: previousEnabled, disabledBundleIDs: previousDisabled) }
    try body()
  }

  @MainActor
  func testPreeditAutomaticExpansionWorksInElectronAndChromiumWithoutIMKReadbackOrAX() throws {
    let system1 = entry(";system1", body: "系统一提示词")
    let idea = entry(";;idea", body: "灵感模板")
    let eli5 = entry("/eli5", body: "五岁孩子也能懂")
    let sig = entry(":sig", body: "此致敬礼", mode: .delimiterKeep)

    try withSharedAutomaticEntries([system1, idea, eli5, sig]) {
      for bundleID in ["com.microsoft.VSCode", "com.google.Chrome", "com.apple.TextEdit"] {
        let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
        controller.destroySession()
        defer { controller.destroySession() }
        let session = FakeEngineSession(
          status: EngineStatus(schemaId: "rime_ice", isASCIIMode: false, isASCIIPunct: false, isFullShape: false),
          composition: context(),
          input: "",
          optionState: [.asciiMode: false]
        )
        controller.engineSession = session
        let client = HabitsTextClient()
        client.appID = bundleID
        client.exposesText = false
        controller.client = client

        var presentedCount = 0
        controller.templateInvocationPresenter = { invocation in
          invocation.start { _ in presentedCount += 1 }
        }

        for (typed, expected) in [
          (";system1", "系统一提示词"),
          (";;idea", "灵感模板"),
          ("/eli5", "五岁孩子也能懂"),
          (":sig ", "此致敬礼 ")
        ] {
          client.text.string = ""
          client.text.setSelectedRange(NSRange(location: 0, length: 0))
          for ch in typed {
            let code: UInt16 = ch == " " ? 49 : 0
            XCTAssertTrue(controller.handle(keyEvent(String(ch), code: code), client: client),
                          "Expected \(typed) char '\(ch)' handled in \(bundleID)")
          }
          XCTAssertEqual(client.text.string, expected, "Failed expansion of \(typed) in \(bundleID)")
          XCTAssertFalse(client.text.hasMarkedText(), "Marked text must be cleared after \(typed) in \(bundleID)")
          XCTAssertEqual(presentedCount, 0, "No unverified sheet may appear for \(typed) in \(bundleID)")
        }
      }
    }
  }

  @MainActor
  func testChineseAdjacentAutomaticExpansionWorksWithoutLeadingWhitespace() throws {
    let system1 = entry(";system1", body: "【展开内容】")
    try withSharedAutomaticEntries([system1]) {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      defer { controller.destroySession() }
      controller.engineSession = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: false])
      let client = HabitsTextClient()
      client.appID = "com.google.Chrome"
      client.exposesText = false
      client.text.string = "测试"
      client.text.setSelectedRange(NSRange(location: 2, length: 0))
      controller.client = client
      controller.templateInvocationPresenter = { invocation in
        invocation.start { _ in XCTFail("Immediate expansion must not open sheet") }
      }

      for ch in ";system1" {
        XCTAssertTrue(controller.handle(keyEvent(String(ch)), client: client))
      }
      XCTAssertEqual(client.text.string, "测试【展开内容】")
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testSinglePrefixMissReplaysRealCharacterAndMultiCharMissFlushesWithoutDrops() throws {
    let system1 = entry(";system1", body: "系统一")
    let eli5 = entry("/eli5", body: "简化解释")
    try withSharedAutomaticEntries([system1, eli5]) {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      defer { controller.destroySession() }
      let session = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: false])
      controller.engineSession = session
      let client = HabitsTextClient()
      client.appID = "com.google.Chrome"
      client.exposesText = false
      controller.client = client

      // Single ';' followed by non-matching 'x': replays ';' into Rime (fullwidth '；') and passes 'x' through.
      XCTAssertTrue(controller.handle(keyEvent(";", code: 41), client: client))
      XCTAssertEqual(client.text.string, ";")
      XCTAssertTrue(client.text.hasMarkedText())
      session.pendingCommit = "；"
      _ = controller.handle(keyEvent("x", code: 7), client: client)
      XCTAssertEqual(client.text.string, "；", "Single ';' miss must replay through Rime into fullwidth '；'")
      XCTAssertFalse(client.text.hasMarkedText())
      XCTAssertEqual(session.processedKeys.first?.keycode, 59)

      // Single '/' miss when engine rejects (ASCII mode): falls back to literal '/', never hardcoded ';'.
      client.text.string = ""
      client.text.setSelectedRange(NSRange(location: 0, length: 0))
      session.setOption(.asciiMode, true)
      session.processResult = false
      XCTAssertTrue(controller.handle(keyEvent("/", code: 44), client: client))
      XCTAssertFalse(controller.handle(keyEvent("z", code: 6), client: client))
      XCTAssertEqual(client.text.string, "/", "Single '/' miss must insert literal '/', not ';'")
      XCTAssertFalse(client.text.hasMarkedText())

      // Multi-char miss ';sysz' flushes all typed characters without dropping 'z'.
      client.text.string = ""
      client.text.setSelectedRange(NSRange(location: 0, length: 0))
      for ch in ";sys" {
        XCTAssertTrue(controller.handle(keyEvent(String(ch)), client: client))
      }
      XCTAssertTrue(controller.handle(keyEvent("z", code: 6), client: client))
      XCTAssertEqual(client.text.string, ";sysz")
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testSecureInputAndPasswordFieldsStrictlyBlockAutomaticExpansion() throws {
    let system1 = entry(";system1", body: "敏感展开")
    try withSharedAutomaticEntries([system1]) {
      for privacy in [
        OwlClientPrivacyState(isSecureInputEnabled: true),
        OwlClientPrivacyState(isPasswordLike: true)
      ] {
        let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
        controller.destroySession()
        defer { controller.destroySession() }
        controller.engineSession = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: true])
        controller.privacyStateProvider = { privacy }
        let client = HabitsTextClient()
        client.appID = "com.google.Chrome"
        controller.client = client

        XCTAssertFalse(controller.handleAutomaticExpansion(keyEvent(";", code: 41)))
        XCTAssertFalse(controller.automaticRecognizer.isRecognizing)
        XCTAssertEqual(client.text.string, "")
      }
    }
  }

  @MainActor
  func testParameterizedPreeditAutomaticExpansionClearsMarkedTriggerBeforeSheet() throws {
    var paramEntry = entry(";review", body: "审阅：{argument name=topic}")
    paramEntry.bodyType = .template
    try withSharedAutomaticEntries([paramEntry]) {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      defer { controller.destroySession() }
      controller.engineSession = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: true])
      let client = HabitsTextClient()
      client.appID = "com.microsoft.VSCode"
      client.exposesText = false
      controller.client = client

      let presented = expectation(description: "fill sheet presented")
      var capturedInvocation: OwlTemplateInvocation?
      controller.templateInvocationPresenter = { invocation in
        capturedInvocation = invocation
        invocation.start { _ in
          XCTAssertFalse(client.text.hasMarkedText(), "Marked trigger must be cleared before sheet takes focus")
          XCTAssertEqual(client.text.string, "", "Trigger text must not remain in document before sheet")
          presented.fulfill()
        }
      }

      for ch in ";review" {
        XCTAssertTrue(controller.handle(keyEvent(String(ch)), client: client))
      }
      // Synchronous clear already happened before handle() returned.
      XCTAssertFalse(client.text.hasMarkedText())
      XCTAssertEqual(client.text.string, "")
      wait(for: [presented], timeout: 2)
      XCTAssertEqual(capturedInvocation?.state, .awaitingConfirmation)
      capturedInvocation?.cancel()
    }
  }

}

extension OwlAutomaticExpansionTests {
  @MainActor
  func testShiftReleaseKeepsShiftedAutomaticTriggersAndASCIIMode() throws {
    try withSharedAutomaticEntries([entry(":sig", body: "Signature"), entry(";A", body: "Uppercase")]) {
      for startsWithColon in [true, false] {
        try withShiftTapSession { controller, client, session in
          if !startsWithColon {
            XCTAssertTrue(controller.handle(keyEvent(";", code: 41), client: client))
          }
          _ = controller.handle(try shiftEvent(down: true), client: client)
          let shifted = startsWithColon ? keyEvent(":", code: 41, flags: .shift) : keyEvent("A", flags: .shift)
          XCTAssertTrue(controller.handle(shifted, client: client))
          _ = controller.handle(try shiftEvent(down: false), client: client)
          XCTAssertFalse(session.option(.asciiMode))

          if startsWithColon {
            for character in "sig" {
              XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
            }
          }
          XCTAssertEqual(client.text.string, startsWithColon ? "Signature" : "Uppercase")
          XCTAssertFalse(client.text.hasMarkedText())
        }
      }
    }
  }

  @MainActor
  func testBareShiftTapReplaysSemicolonBeforeSwitchingMode() throws {
    try withSharedAutomaticEntries([entry(";A")]) {
      try withShiftTapSession { controller, client, session in
        XCTAssertTrue(controller.handle(keyEvent(";", code: 41), client: client))
        _ = controller.handle(try shiftEvent(down: true), client: client)
        XCTAssertTrue(client.text.hasMarkedText(), "Shift down must keep the pending semicolon")
        _ = controller.handle(try shiftEvent(down: false), client: client)
        XCTAssertEqual(client.text.string, "；")
        XCTAssertFalse(client.text.hasMarkedText())
        XCTAssertTrue(session.option(.asciiMode))
      }
    }
  }

  @MainActor
  private func withShiftTapSession(_ body: (OwlInputController, HabitsTextClient, OwlRustSession) throws -> Void) throws {
    let previousShiftTap = OwlKeyboardPreferences.shiftSwitchCJK
    OwlKeyboardPreferences.shiftSwitchCJK = true
    defer { OwlKeyboardPreferences.shiftSwitchCJK = previousShiftTap }
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.google.Chrome"
    client.exposesText = false
    controller.client = client
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.createSession()
    let session = try XCTUnwrap(controller.engineSession)
    XCTAssertTrue(session.isValid)
    session.setOption(.asciiMode, false)
    session.setOption(.asciiPunct, false)
    controller.templateInvocationPresenter = { invocation in
      invocation.start { _ in XCTFail("Immediate expansion must not open sheet") }
    }
    try body(controller, client, session)
  }

  private func shiftEvent(down: Bool) throws -> NSEvent {
    let event = try XCTUnwrap(CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(kVK_Shift), keyDown: down))
    event.type = .flagsChanged
    event.flags = down ? .maskShift : []
    return try XCTUnwrap(NSEvent(cgEvent: event))
  }

  @MainActor
  func testSlashSnippetAndBuiltInAICommandBothWork() throws {
    let previous = OwlAIWritingSettings.isEnabled
    OwlAIWritingSettings.isEnabled = true
    defer { OwlAIWritingSettings.isEnabled = previous }

    for trigger in ["/eli5", "/ask", "/ai"] {
      try withSharedAutomaticEntries([entry(trigger, body: "Snippet")]) {
        let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
        controller.destroySession()
        defer { controller.destroySession(); OwlAIWindow.shared.close() }
        let session = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: true])
        session.processResult = false
        controller.engineSession = session
        let client = HabitsTextClient()
        client.appID = "com.google.Chrome"
        client.exposesText = false
        controller.client = client
        controller.privacyStateProvider = { OwlClientPrivacyState() }
        controller.templateInvocationPresenter = { invocation in
          invocation.start { _ in XCTFail("Immediate expansion must not open sheet") }
        }

        for character in "/ai" {
          XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client), trigger)
        }
        XCTAssertEqual(OwlAIWindow.shared.window?.isVisible, trigger != "/ai")
        XCTAssertEqual(client.text.string, trigger == "/ai" ? "Snippet" : "")
        XCTAssertFalse(client.text.hasMarkedText())
        if trigger == "/eli5" {
          OwlAIWindow.shared.close()
          assertSlashMissAndSnippet(controller, client: client)
        }
      }
    }
  }

  @MainActor
  func testSlashHandoffFlushesPriorBufferedAICommand() throws {
    try withAutomaticAIHost(trigger: "/eli5") { controller, client in
      for character in "/a/ai" {
        XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
      }
      XCTAssertEqual(client.text.string, "/a")
      XCTAssertEqual(OwlAIWindow.shared.window?.isVisible, true)
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testSlashSnippetFlushesOlderAICommandBeforeMarkingNewPrefix() throws {
    try withAutomaticAIHost(trigger: "/eli5") { controller, client in
      for character in "/a/eli5" {
        XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
      }
      XCTAssertEqual(client.text.string, "/aSnippet")
      let handled = controller.handle(keyEvent("i"), client: client)
      XCTAssertFalse(handled)
      if !handled { client.insertText("i", replacementRange: .empty) }
      XCTAssertEqual(client.text.string, "/aSnippeti")
      XCTAssertNotEqual(OwlAIWindow.shared.window?.isVisible, true)
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testExpiredAutomaticSlashPrefixRestoresTextInsteadOfInvokingAI() throws {
    try withAutomaticAIHost(trigger: "/ask") { controller, client in
      for character in "/a" {
        XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
      }
      controller.aiCommandDetector.timeout = 0.01
      Thread.sleep(forTimeInterval: 0.02)
      XCTAssertTrue(controller.handle(keyEvent("i"), client: client))
      XCTAssertEqual(client.text.string, "/ai")
      XCTAssertNotEqual(OwlAIWindow.shared.window?.isVisible, true)
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testExpiredSlashHandoffRestoresOlderAITextBeforeNewPrefix() throws {
    try withAutomaticAIHost(trigger: "/eli5") { controller, client in
      for character in "/a/" {
        XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
      }
      controller.aiCommandDetector.timeout = 0.01
      Thread.sleep(forTimeInterval: 0.02)
      XCTAssertFalse(controller.handle(keyEvent("a"), client: client))
      client.insertText("a", replacementRange: .empty)
      XCTAssertEqual(client.text.string, "/a/a")
      XCTAssertNotEqual(OwlAIWindow.shared.window?.isVisible, true)
    }
  }

  @MainActor
  private func withAutomaticAIHost(trigger: String, body: (OwlInputController, HabitsTextClient) -> Void) throws {
    let previous = OwlAIWritingSettings.isEnabled
    OwlAIWritingSettings.isEnabled = true
    OwlAIWindow.shared.close()
    defer { OwlAIWritingSettings.isEnabled = previous; OwlAIWindow.shared.close() }
    try withSharedAutomaticEntries([entry(trigger, body: "Snippet")]) {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      defer { controller.destroySession() }
      let session = FakeEngineSession(composition: context(), input: "", optionState: [.asciiMode: true])
      session.processResult = false
      controller.engineSession = session
      let client = HabitsTextClient()
      client.appID = "com.google.Chrome"
      client.exposesText = false
      controller.client = client
      controller.privacyStateProvider = { OwlClientPrivacyState() }
      body(controller, client)
    }
  }

  @MainActor
  private func assertSlashMissAndSnippet(_ controller: OwlInputController, client: HabitsTextClient) {
    for character in "/a" {
      XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
    }
    XCTAssertFalse(controller.handle(keyEvent("x", code: 7), client: client))
    XCTAssertEqual(client.text.string, "/a")
    XCTAssertFalse(client.text.hasMarkedText())
    client.insertText("x", replacementRange: .empty)
    for character in "/eli5" {
      XCTAssertTrue(controller.handle(keyEvent(String(character)), client: client))
    }
    XCTAssertEqual(client.text.string, "/axSnippet")
    XCTAssertFalse(client.text.hasMarkedText())
  }
}
