//
//  OwlRustEngineTests.swift
//  OwltypeTests
//
//  Unit and integration tests for the narrow C-ABI Rust engine adapter
//  (`OwlRustEngine` / `OwlRustSession`) backing #249.
//

import Foundation
import Carbon
import Darwin
import SQLite3
import XCTest
@testable import Owltype

final class OwlRustEngineTests: XCTestCase {
  private static let preparedSeed = OwlPreparedEngineFixture()

  override static func tearDown() {
    XCTAssertNoThrow(try preparedSeed.remove())
    super.tearDown()
  }

  func testAppCoreABIRejectsBadRequestsAndDecodesNull() throws {
    let enabled: Bool = try OwlAppCore.call(["operation": "initial_ascii_mode", "bundle_id": "com.example.Editor",
      "english_bundle_ids": ["com.example.Editor"], "default_ascii": false
    ] as OwlFields)
    XCTAssertTrue(enabled)
    let missing: String? = try OwlAppCore.call(.pure, "onboarding_practice_hint", ["has_other_source": false])
    XCTAssertNil(missing)
    for (request, version, code) in [
      (["operation": "unknown"], UInt32(1), "invalid_request"),
      (["operation": "unknown"], UInt32(2), "abi_mismatch"),
      (["operation": "utf16_range", "text": "😀", "location": 1, "length": 0], UInt32(1), "invalid_request")
    ] as [(OwlFields, UInt32, String)] {
      XCTAssertThrowsError(try OwlAppCore.call(request, version: version) as Bool) { error in
        XCTAssertEqual(error as? OwlAppCore.Failure, .init(code: code))
      }
    }
  }


  // Opt-in transport for scripts/pinyin-parity.py. Uses the same public host seam as IMK;
  // all preferences and learning state are isolated from the installed input method.
  func testExportPinyinParityTrace() throws {
    let environment = ProcessInfo.processInfo.environment
    guard let requestPath = environment["OWL_PINYIN_PARITY_REQUEST"],
          let outputPath = environment["OWL_PINYIN_PARITY_OUTPUT"] else {
      throw XCTSkip("Run scripts/pinyin-parity.py with a current .xctestrun to export a trace")
    }
    let request = try XCTUnwrap(JSONSerialization.jsonObject(
      with: Data(contentsOf: URL(fileURLWithPath: requestPath))) as? [String: Any])
    let events = try XCTUnwrap(request["events"] as? [[String: Any]])
    let resources = URL(fileURLWithPath: try XCTUnwrap(request["resources"] as? String))
    let defaults = OwlDefaults.standard
    XCTAssertTrue(OwlDefaults.isRunningUnitTests)
    let saved = defaults.persistentDomain(forName: OwlDefaults.testSuiteName)
    defaults.removePersistentDomain(forName: OwlDefaults.testSuiteName)
    defer {
      defaults.removePersistentDomain(forName: OwlDefaults.testSuiteName)
      if let saved { defaults.setPersistentDomain(saved, forName: OwlDefaults.testSuiteName) }
    }
    OwlKeyboardPreferences.pageSize = try XCTUnwrap(request["page_size"] as? Int)
    // The runner owns this fresh temporary root across separate test-host processes.
    let stateRoot = try XCTUnwrap(request["state_root"] as? String)
    let temporary = URL(fileURLWithPath: stateRoot)
    try FileManager.default.createDirectory(at: temporary, withIntermediateDirectories: true)
    let engine = OwlRustEngine(sharedSupportURL: resources, userDataURL: temporary,
                               activeGenerationProvider: { nil })
    var session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    let schema = request["schema"] as? String ?? "rime_ice"
    guard session.selectSchema(schema) else {
      XCTFail("Requested parity schema is unsupported: \(schema)")
      return
    }
    let commands: [String: UInt32] = [
      "backspace": 0xff08, "commit": 0xff0d, "cancel": 0xff1b,
      "left": 0xff51, "right": 0xff53, "home": 0xff50, "end": 0xff57,
      "delete": 0xffff, "next-page": 0xff56, "previous-page": 0xff55
    ]
    var steps: [[String: Any]] = []
    for event in events {
      let op = try XCTUnwrap(event["op"] as? String)
      let consumed: Bool
      switch op {
      case "quick-phrases":
        OwlKeyboardPreferences.quickPhraseCandidates = event["enabled"] as? Bool ?? false
        XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
        consumed = true
      case "schema":
        XCTAssertTrue(session.selectSchema(try XCTUnwrap(event["schema"] as? String)))
        session.setOption(.linear, event["left_right"] as? Bool ?? true)
        consumed = true
      case "character":
        let value = try XCTUnwrap(event["value"] as? String)
        let scalar = try XCTUnwrap(value.unicodeScalars.first)
        XCTAssertEqual(value.utf8.count, 1)
        consumed = session.process(keycode: scalar.value, modifiers: 0)
      case "command":
        let value = try XCTUnwrap(event["value"] as? String)
        let parts = value.split(separator: "-", maxSplits: 1).map(String.init)
        let chord = parts.count == 2 && ["ctrl", "shift"].contains(parts[0])
        let key = chord ? parts[1] : value
        let modifiers = chord ? (parts[0] == "ctrl" ? kControlMask.rawValue : kShiftMask.rawValue) : 0
        consumed = session.process(keycode: try XCTUnwrap(commands[key]), modifiers: modifiers)
      case "select":
        let index = try XCTUnwrap(event["index"] as? Int)
        let visible = try XCTUnwrap(session.composition())
        XCTAssertTrue(visible.candidates.indices.contains(index))
        consumed = session.selectCandidate(index)
      case "remove":
        let index = try XCTUnwrap(event["index"] as? Int)
        consumed = session.removeCandidate(OwlCandidateToken(
          sessionID: session.sessionID, generation: session.generation, candidateID: index))
      case "restart":
        session.destroy()
        XCTAssertTrue(engine.finalize(), "Restart must close cached learning handles")
        session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
        XCTAssertTrue(session.selectSchema(schema))
        consumed = true
      default:
        XCTFail("Unsupported parity event: \(op)")
        return
      }
      let composition = try XCTUnwrap(session.composition())
      steps.append([
        "event": event, "consumed": consumed, "input": session.input() ?? "",
        "preedit": composition.preedit, "caret": session.caretPos(),
        "page": composition.pageNo, "page_size": composition.pageSize,
        "has_more": !composition.isLastPage, "highlighted": composition.highlightedIndex,
        "candidates": composition.candidates.map(\.text),
        "commit": session.takeCommit() as Any? ?? NSNull()
      ])
    }
    let result: [String: Any] = [
      "run_id": try XCTUnwrap(request["run_id"] as? String),
      "steps": steps,
      "preferences": defaults.persistentDomain(forName: OwlDefaults.testSuiteName) ?? [:],
      "configuration": ["schema": schema, "page_size": OwlKeyboardPreferences.pageSize,
                        "wubi_auto_commit_unique": OwlKeyboardSettingsCatalog.live.load(.wubiAutoCommitUnique),
                        "wubi_fifth_code_top_commit": OwlKeyboardSettingsCatalog.live.load(.wubiFifthCodeTopCommit),
                        "wubi_code_hint": OwlKeyboardSettingsCatalog.live.load(.wubiCodeHint),
                        "wubi_z_wildcard": OwlKeyboardSettingsCatalog.live.load(.wubiZWildcard),
                        "wubi_auto_clear": OwlKeyboardSettingsCatalog.live.load(.wubiAutoClear),
                        "wubi_candidate_mode": OwlKeyboardPreferences.wubiCandidateMode.rawValue,
                        "wubi_z_reverse_lookup": OwlKeyboardSettingsCatalog.live.load(.wubiZReverseLookup),
                        "wubi_english_channel": OwlKeyboardPreferences.wubiEnglishChannel,
                        "wubi_user_dict_learning": OwlKeyboardSettingsCatalog.live.load(.wubiUserDictLearning),
                        "rerank": OwlRerankConfiguration.current(sharedSupportURL: resources).serialized() ?? ""]
    ]
    try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
      .write(to: URL(fileURLWithPath: outputPath), options: .atomic)
  }

  private static func resolveSharedSupportSeedDir(filePath: StaticString = #filePath) -> URL {
    if let bundled = Bundle.main.sharedSupportURL,
       FileManager.default.fileExists(
         atPath: bundled.appendingPathComponent("msime/msime-pinyin.db").path
       ) {
      return bundled
    }
    return URL(fileURLWithPath: "\(filePath)").deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("data/owl-rime", isDirectory: true)
  }

  func makeSharedSupportSeedEngine(usePreparedGeneration: Bool = true) throws -> OwlRustEngine {
    let seedDir = Self.resolveSharedSupportSeedDir()
    let pinyinDB = seedDir.appendingPathComponent("msime/msime-pinyin.db")
    guard FileManager.default.fileExists(atPath: pinyinDB.path) else {
      throw XCTSkip("msime-pinyin.db not generated yet at \(pinyinDB.path)")
    }
    let userDir = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-rust-engine-test-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: userDir, withIntermediateDirectories: true)
    addTeardownBlock {
      try? FileManager.default.removeItem(at: userDir)
    }
    let engine = try usePreparedGeneration
      ? Self.preparedSeed.makeEngine(sharedSupportURL: seedDir, userDataURL: userDir)
      : OwlRustEngine(sharedSupportURL: seedDir, userDataURL: userDir)
    engine.setup(
      OwlEngineTraits(
        sharedDataDir: seedDir,
        userDataDir: userDir
      )
    )
    return engine
  }

  private func removeResourceTestTree(_ root: URL) {
    guard FileManager.default.fileExists(atPath: root.path) else { return }
    do {
      try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: root.path)
      let enumerator = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isDirectoryKey])
      while let url = enumerator?.nextObject() as? URL {
        if try url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true {
          try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: url.path)
        }
      }
      try FileManager.default.removeItem(at: root)
    } catch { XCTFail("isolated resource cleanup failed: \(error)") }
  }

  func typeText(
    _ text: String,
    into session: OwlRustSession,
    file: StaticString = #filePath,
    line: UInt = #line
  ) {
    for scalar in text.unicodeScalars {
      XCTAssertTrue(
        session.process(keycode: scalar.value, modifiers: 0),
        "Expected \(String(scalar)) in \(text) to be consumed",
        file: file,
        line: line
      )
    }
  }

  private func classifiedCapsLockTransition(
    physicalLockBefore: Bool,
    file: StaticString = #filePath,
    line: UInt = #line
  ) throws -> (keycode: UInt32, modifiers: UInt32) {
    let lastModifiers: NSEvent.ModifierFlags = physicalLockBefore ? [.capsLock] : []
    let cgEvent = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(kVK_CapsLock), keyDown: true)!
    cgEvent.type = .flagsChanged
    cgEvent.flags = physicalLockBefore ? CGEventFlags(rawValue: 0) : .maskAlphaShift
    let event = OwlKeyEvent(event: NSEvent(cgEvent: cgEvent)!, lastModifiers: lastModifiers)
    guard case let .flagsChanged(revert, events, _, handled) =
      OwlUserActionClassifier.classify(event) else {
      XCTFail("Expected classified Caps Lock flagsChanged", file: file, line: line)
      return (keycode: 0, modifiers: 0)
    }
    XCTAssertTrue(events.isEmpty, file: file, line: line)
    XCTAssertFalse(handled, file: file, line: line)
    guard let transition = revert else {
      XCTFail("Expected a Caps Lock revert event", file: file, line: line)
      return (keycode: 0, modifiers: 0)
    }
    XCTAssertEqual(transition.keycode, UInt32(XK_Caps_Lock), file: file, line: line)
    return transition
  }

  func asciiKeycode(_ character: Character) -> UInt32 {
    UInt32(character.asciiValue!)
  }

  func pageToVisibleCandidate(_ text: String, in session: OwlRustSession) throws -> Int {
    var page = try XCTUnwrap(session.composition())
    while !page.candidates.contains(where: { $0.text == text }) && !page.isLastPage {
      let previous = page.pageNo
      XCTAssertTrue(session.process(keycode: UInt32(XK_Page_Down), modifiers: 0))
      page = try XCTUnwrap(session.composition())
      XCTAssertGreaterThan(page.pageNo, previous)
      if page.pageNo <= previous { break }
    }
    return try XCTUnwrap(page.candidates.firstIndex { $0.text == text })
  }

  func visibleAndPeekedCandidates(
    in session: OwlRustSession,
    count: Int = 100
  ) -> [EngineCandidate] {
    guard let composition = session.composition() else { return [] }
    let start = composition.pageSize
    return composition.candidates + session.peekCandidates(from: start, count: count)
  }

  func makeHostPhraseUserDirectory() throws -> URL {
    let userDir = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-rust-host-phrases-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: userDir, withIntermediateDirectories: true)
    addTeardownBlock { try? FileManager.default.removeItem(at: userDir) }
    return userDir
  }

  func makeHostPhraseEngine(userDataURL: URL) throws -> OwlRustEngine {
    let seedDir = Self.resolveSharedSupportSeedDir()
    let pinyinDB = seedDir.appendingPathComponent("msime/msime-pinyin.db")
    guard FileManager.default.fileExists(atPath: pinyinDB.path) else {
      throw XCTSkip("msime-pinyin.db not generated yet at \(pinyinDB.path)")
    }
    return try Self.preparedSeed.makeEngine(sharedSupportURL: seedDir, userDataURL: userDataURL)
  }

  private func waitForSettledRerankReady(
    _ session: OwlRustSession,
    timeout: TimeInterval = 30
  ) {
    let deadline = Date().addingTimeInterval(timeout)
    repeat {
      session.syncRerankPreferences()
      if session.settledRerankReady {
        return
      }
      RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    } while Date() < deadline
    XCTFail("settled rerank model did not become ready within \(timeout) seconds")
  }

  func writeHostPhrase(
    _ contents: String,
    fileName: String,
    to userDataURL: URL
  ) throws {
    try contents.write(
      to: userDataURL.appendingPathComponent(fileName),
      atomically: true,
      encoding: .utf8
    )
  }

  func testRerankConfigurationDefaultsOffAndUsesStablePackagePaths() throws {
    let defaults = OwlDefaults.standard
    let keyboardKey = "OwlExperimentalKeyboardRerankEnabled"
    let settledKey = "OwlExperimentalSettledRerankEnabled"
    let savedKeyboard = defaults.object(forKey: keyboardKey)
    let savedSettled = defaults.object(forKey: settledKey)
    defer {
      if let savedKeyboard {
        defaults.set(savedKeyboard, forKey: keyboardKey)
      } else {
        defaults.removeObject(forKey: keyboardKey)
      }
      if let savedSettled {
        defaults.set(savedSettled, forKey: settledKey)
      } else {
        defaults.removeObject(forKey: settledKey)
      }
    }
    defaults.removeObject(forKey: keyboardKey)
    defaults.removeObject(forKey: settledKey)

    let root = URL(fileURLWithPath: "/private/tmp/owl-rerank-config", isDirectory: true)
    let disabled = OwlRerankConfiguration.current(sharedSupportURL: root)
    XCTAssertFalse(disabled.keyboard.enabled)
    XCTAssertFalse(disabled.settled.enabled)
    XCTAssertEqual(
      disabled.keyboard.path,
      root.appendingPathComponent("msime/models/keyboard-model.bin").path
    )
    XCTAssertEqual(
      disabled.settled.path,
      root.appendingPathComponent("msime/models/settled-model.bin").path
    )

    let first = try XCTUnwrap(disabled.serialized())
    XCTAssertEqual(first, disabled.serialized())
    XCTAssertTrue(first.contains("\"expected_sha256\""))
    XCTAssertTrue(first.contains(OwlRerankModelDescriptor.descriptor(for: .keyboard).expectedSHA256))
    XCTAssertTrue(first.contains(OwlRerankModelDescriptor.descriptor(for: .settled).expectedSHA256))

    OwlExperimentalPreferences.keyboardRerankEnabled = true
    OwlExperimentalPreferences.settledRerankEnabled = true
    let enabled = OwlRerankConfiguration.current(sharedSupportURL: root)
    XCTAssertTrue(enabled.keyboard.enabled)
    XCTAssertTrue(enabled.settled.enabled)
    XCTAssertNotEqual(enabled.serialized(), first)
    OwlExperimentalPreferences.keyboardRerankEnabled = false
    let desktopOnly = OwlRerankConfiguration.current(sharedSupportURL: root)
    XCTAssertFalse(desktopOnly.keyboard.enabled)
    XCTAssertTrue(desktopOnly.settled.enabled)
    OwlExperimentalPreferences.keyboardRerankEnabled = true
    OwlExperimentalPreferences.settledRerankEnabled = false
    let keyboardOnly = OwlRerankConfiguration.current(sharedSupportURL: root)
    XCTAssertTrue(keyboardOnly.keyboard.enabled)
    XCTAssertFalse(keyboardOnly.settled.enabled)
  }

  func testSettledRerankTicketPreservesFullGenerationAndRejectsStalePresentations() {
    let highGeneration = (UInt64(1) << 63) | 0x5a5a
    let ticket = OwlSettledRerankTicket(
      sessionID: 42,
      generation: highGeneration,
      rawInput: "nihao",
      configurationEpoch: 7
    )
    XCTAssertTrue(ticket.isCurrent(
      sessionID: 42,
      generation: highGeneration,
      rawInput: "nihao",
      configurationEpoch: 7
    ))
    XCTAssertFalse(ticket.isCurrent(
      sessionID: 43,
      generation: highGeneration,
      rawInput: "nihao",
      configurationEpoch: 7
    ))
    XCTAssertFalse(ticket.isCurrent(
      sessionID: 42,
      generation: highGeneration + 1,
      rawInput: "nihao",
      configurationEpoch: 7
    ))
    XCTAssertFalse(ticket.isCurrent(
      sessionID: 42,
      generation: highGeneration,
      rawInput: "nihaoa",
      configurationEpoch: 7
    ))
    XCTAssertFalse(ticket.isCurrent(
      sessionID: 42,
      generation: highGeneration,
      rawInput: "nihao",
      configurationEpoch: 8
    ))
  }

  func testSettledRerankRefreshesVisibleSnapshotBeforeDigitSelection() throws {
    let defaults = OwlDefaults.standard
    let keyboardKey = "OwlExperimentalKeyboardRerankEnabled"
    let settledKey = "OwlExperimentalSettledRerankEnabled"
    let savedKeyboard = defaults.object(forKey: keyboardKey)
    let savedSettled = defaults.object(forKey: settledKey)
    defer {
      if let savedKeyboard {
        defaults.set(savedKeyboard, forKey: keyboardKey)
      } else {
        defaults.removeObject(forKey: keyboardKey)
      }
      if let savedSettled {
        defaults.set(savedSettled, forKey: settledKey)
      } else {
        defaults.removeObject(forKey: settledKey)
      }
    }
    OwlExperimentalPreferences.keyboardRerankEnabled = false
    OwlExperimentalPreferences.settledRerankEnabled = true

    for usesToken in [false, true] {
      // Each selection path starts with a blank learning journal.
      let engine = try makeSharedSupportSeedEngine()
      let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
      defer { session.destroy() }
      waitForSettledRerankReady(session)

      // Pinned 0.55.0 with the official dictionary keeps zhongguoren unchanged.
      // The desktop model changes this sentence's first two rows in a blank state.
      typeText("tamenzaijiaoshi", into: session)
      let before = try XCTUnwrap(session.composition())
      let beforeGeneration = session.generation

      let started = session.startSettledRerank()
      let moved: Bool
      let current: Bool
      if let token = started.token {
        var result = OwlSettledRerankPollResult(
          pending: true,
          current: false,
          moved: false,
          error: nil
        )
        let deadline = Date().addingTimeInterval(30)
        repeat {
          RunLoop.current.run(until: Date().addingTimeInterval(0.02))
          result = session.pollSettledRerank(token: token, accept: true)
        } while result.pending && Date() < deadline
        XCTAssertFalse(result.pending, "settled rerank poll did not finish")
        XCTAssertNil(result.error)
        moved = result.moved
        current = result.current
      } else {
        XCTAssertNil(started.error)
        moved = started.moved
        current = started.current
      }

      XCTAssertTrue(current)
      XCTAssertTrue(moved, "real settled model must move the tamenzaijiaoshi candidate order")
      let refreshed = try XCTUnwrap(session.composition())
      XCTAssertGreaterThan(session.generation, beforeGeneration)
      XCTAssertNotEqual(
        refreshed.candidates.map(\.text),
        before.candidates.map(\.text),
        "a moved settled result must refresh the visible candidate order"
      )
      let visibleFirst = try XCTUnwrap(refreshed.candidates.first)
      if usesToken {
        let stale = OwlCandidateToken(
          sessionID: session.sessionID,
          generation: beforeGeneration,
          candidateID: 0,
          isAbsolute: false
        )
        XCTAssertFalse(session.selectCandidate(stale))
        XCTAssertNil(session.takeCommit())
        let fresh = OwlCandidateToken(
          sessionID: session.sessionID,
          generation: session.generation,
          candidateID: 0,
          isAbsolute: false
        )
        XCTAssertTrue(session.selectCandidate(fresh))
      } else {
        XCTAssertTrue(session.process(keycode: UInt32(XK_1), modifiers: 0))
      }
      XCTAssertEqual(
        session.takeCommit(),
        visibleFirst.text,
        "selection must commit the candidate currently visible after reranking"
      )
    }
  }

  func testEngineMetadataAndSchemaSelection() throws {
    let engine = try makeSharedSupportSeedEngine()
    XCTAssertEqual(engine.version(), "msime-rust-0.1")
    let schemas = engine.schemaList()
    XCTAssertTrue(schemas.contains(where: { $0.id == "rime_ice" }))
    XCTAssertEqual(engine.currentSchema(), "rime_ice")
    XCTAssertTrue(engine.selectSchema("rime_ice"))
    XCTAssertTrue(engine.selectSchema("double_pinyin_flypy"))
    XCTAssertEqual(engine.currentSchema(), "double_pinyin_flypy")
    XCTAssertFalse(engine.selectSchema("unknown_schema"))
  }

  func testRustAppEnglishListOverridesTheDefaultWithoutBecomingGlobal() {
    let listed = OwlRustSchemaMap.initialASCIIMode(
      forApp: "com.example.Editor",
      englishBundleIDs: ["com.example.Editor"],
      defaultASCIIMode: false
    )
    let unlisted = OwlRustSchemaMap.initialASCIIMode(
      forApp: "com.example.Notes",
      englishBundleIDs: ["com.example.Editor"],
      defaultASCIIMode: false
    )

    XCTAssertTrue(listed)
    XCTAssertFalse(unlisted)
  }

  func testShuangpinSemicolonSpellingPrecedesCandidateShortcut() throws {
    let original = OwlKeyboardPreferences.select23Semicolon
    defer { OwlKeyboardPreferences.select23Semicolon = original }
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    for shortcut in [false, true] {
      OwlKeyboardPreferences.select23Semicolon = shortcut
      for schema in ["double_pinyin_sogou", "double_pinyin_ziguang"] {
        session.clearComposition()
        XCTAssertTrue(session.selectSchema(schema))
        typeText("y;", into: session)
        XCTAssertNil(session.takeCommit(), "\(schema), shortcut=\(shortcut)")
        XCTAssertEqual(session.composition()?.preedit, "y;")
        XCTAssertFalse(session.composition()?.candidates.isEmpty ?? true)
        // Backspace must restore the semicolon as a spelling key.
        XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
        XCTAssertEqual(session.composition()?.preedit, "y")
        typeText(";", into: session)
        let visible = try XCTUnwrap(session.composition()?.candidates.first?.text)
        XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
        XCTAssertEqual(session.takeCommit(), visible)
      }
    }
  }

  func testSegmentChordEditsPinyinRatherThanPassingToHost() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    for (schema, code, leftCaret) in [("double_pinyin_flypy", "nihc", 2), ("rime_ice", "nihao", 2)] {
      XCTAssertTrue(session.selectSchema(schema))
      typeText(code, into: session)
      XCTAssertTrue(session.process(keycode: UInt32(XK_Left), modifiers: kControlMask.rawValue))
      XCTAssertEqual(session.caretPos(), leftCaret)
      XCTAssertTrue(session.process(keycode: UInt32(XK_Right), modifiers: kShiftMask.rawValue))
      XCTAssertEqual(session.caretPos(), code.utf8.count)
      XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: kControlMask.rawValue))
      XCTAssertEqual(session.input(), "ni")
      session.clearComposition()
      XCTAssertFalse(session.process(keycode: UInt32(XK_Left), modifiers: kControlMask.rawValue))
    }
  }

  func testShuangpinSegmentEditingAndShoudaoSelection() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    let savedInputMethod = OwlKeyboardPreferences.inputMethod
    let savedDoublePinyin = OwlKeyboardPreferences.doublePinyin
    defer {
      OwlKeyboardPreferences.inputMethod = savedInputMethod
      OwlKeyboardPreferences.doublePinyin = savedDoublePinyin
    }
    OwlKeyboardPreferences.inputMethod = .doublePinyin
    OwlKeyboardPreferences.doublePinyin = .shoudao
    XCTAssertEqual(OwlKeyboardPreferences.preferredSchemaID, "double_pinyin_shoudao")
    XCTAssertTrue(session.selectSchema(OwlKeyboardPreferences.preferredSchemaID))
    typeText("nihd", into: session)
    XCTAssertTrue(session.composition()?.candidates.contains { $0.text == "你好" } == true)
    session.setOption(.linear, false)
    XCTAssertTrue(session.process(keycode: UInt32(XK_Left), modifiers: 0))
    XCTAssertEqual(session.caretPos(), 2, "double pinyin edits whole syllables")
    XCTAssertTrue(session.process(keycode: UInt32(XK_Right), modifiers: 0))
    XCTAssertEqual(session.caretPos(), 4)
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertNotNil(session.takeCommit())
  }

  func testIncompleteGenerationCannotOmitAuxiliaryResources() throws {
    let temporary = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-incomplete-generation-\(UUID().uuidString)")
    let msime = temporary.appendingPathComponent("msime", isDirectory: true)
    try FileManager.default.createDirectory(at: msime, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: temporary) }
    for name in OwlRustCompatibleResources.requiredFiles where name != "msime-others.db" {
      let file = msime.appendingPathComponent(name)
      try FileManager.default.createDirectory(
        at: file.deletingLastPathComponent(), withIntermediateDirectories: true
      )
      try Data("stub".utf8).write(to: file)
    }
    XCTAssertThrowsError(
      try OwlRustCompatibleResources.validateBundledResources(sharedSupport: temporary)
    )
  }

  func testDirectBundledResourceEnvironmentLoadsSharedSupportAndCreatesSession() throws {
    let user = URL(fileURLWithPath: "/private/tmp/owl-pinned-update-\(UUID().uuidString)")
    defer { removeResourceTestTree(user) }
    let seed = Self.resolveSharedSupportSeedDir()
    let environment = OwlRustResourceEnvironment.production(
      userRoot: user,
      sharedSupportURL: seed
    )
    let generation = try environment.activeGeneration()
    XCTAssertEqual(
      OwlRustCompatibleResources.wubiDictionaryDigest,
      "sha256:4e2cbf9143c67a9c19f700770a659decebdec8408072f0ffed368fe65077a3f6"
    )
    XCTAssertEqual(generation.contentID, OwlRustCompatibleResources.contentID)
    let engine = OwlRustEngine(sharedSupportURL: seed, userDataURL: user)
    let session = engine.createSession()
    defer { session.destroy() }
    XCTAssertTrue(session.isValid)
    typeText("tadefangjian", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "他的房间")
  }

  func testActivatedGenerationUsesItsOwnAuxiliaryResources() throws {
    let seed = Self.resolveSharedSupportSeedDir()
    let temporary = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-complete-generation-\(UUID().uuidString)")
    let resources = temporary.appendingPathComponent("msime")
    try FileManager.default.createDirectory(at: resources, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: temporary) }
    for name in ["msime-pinyin.db", "msime-english.db", "msime-bigram.bin", "msime-trigram.bin"] {
      try FileManager.default.copyItem(at: seed.appendingPathComponent("msime/" + name),
                                      to: resources.appendingPathComponent(name))
    }
    var database: OpaquePointer?
    XCTAssertEqual(sqlite3_open(resources.appendingPathComponent("msime-others.db").path, &database), SQLITE_OK)
    defer { sqlite3_close(database) }
    XCTAssertEqual(sqlite3_exec(database, """
      CREATE TABLE emoji (emoji TEXT PRIMARY KEY, category TEXT, sort_order INTEGER, keywords TEXT, pinyin TEXT);
      CREATE TABLE emoji_pinyin (key TEXT, emoji TEXT, sort_order INTEGER, PRIMARY KEY(key, emoji));
      INSERT INTO emoji VALUES ('🦉🦉', 'Nature', 0, '苹果', 'pingguo');
      INSERT INTO emoji_pinyin VALUES ('pingguo', '🦉🦉', 0);
      """, nil, nil, nil), SQLITE_OK)
    try FileManager.default.copyItem(at: seed.appendingPathComponent("msime/models"),
                                    to: resources.appendingPathComponent("models"))
    let missingBundle = temporary.appendingPathComponent("bundle")
    try FileManager.default.createDirectory(at: missingBundle, withIntermediateDirectories: true)
    let savedSettled = OwlExperimentalPreferences.settledRerankEnabled
    let savedKeyboard = OwlExperimentalPreferences.keyboardRerankEnabled
    OwlExperimentalPreferences.keyboardRerankEnabled = false
    OwlExperimentalPreferences.settledRerankEnabled = true
    defer {
      OwlExperimentalPreferences.settledRerankEnabled = savedSettled
      OwlExperimentalPreferences.keyboardRerankEnabled = savedKeyboard
    }
    let generation = OwlRustResourceGeneration(resourcesURL: resources, contentID: "complete-resource-test")
    let engine = OwlRustEngine(sharedSupportURL: missingBundle,
      userDataURL: temporary.appendingPathComponent("user"), activeGenerationProvider: { generation })
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    session.setOption(.emojiSuggestion, true)
    typeText("pingguo", into: session)
    let candidates = session.peekCandidates(from: 0, count: 100)
    XCTAssertTrue(candidates.contains { $0.text == "🦉🦉" }, "the activated auxiliary database must be used")
    XCTAssertFalse(candidates.contains { $0.text == "🍎" || $0.text == "🍏" }, "do not mix bundled auxiliary data")
    waitForSettledRerankReady(session)
    session.clearComposition()
    // On the pinned dictionary the settled model moves this sentence's first two rows.
    typeText("tamenzaijiaoshi", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "他们在教师")
    let started = session.startSettledRerank()
    if let token = started.token {
      var result = session.pollSettledRerank(token: token, accept: true)
      let deadline = Date().addingTimeInterval(30)
      while result.pending && Date() < deadline {
        RunLoop.current.run(until: Date().addingTimeInterval(0.01))
        result = session.pollSettledRerank(token: token, accept: true)
      }
      XCTAssertFalse(result.pending)
      XCTAssertTrue(result.current)
      XCTAssertTrue(result.moved)
      XCTAssertNil(result.error)
    } else {
      XCTAssertTrue(started.current)
      XCTAssertTrue(started.moved)
      XCTAssertNil(started.error)
    }
    XCTAssertEqual(session.composition()?.candidates.first?.text, "他们在教室",
                   "generation-owned model must score even when bundle models are unavailable")
  }

  func testRustSessionSelectsCustomShuangpinProfilesAndRejectsUnknownSchema() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    let cases = [
      ("double_pinyin_sogou", "nihk"),
      ("double_pinyin_ziguang", "nihq"),
      ("double_pinyin_jiajia", "nihd")
    ]
    for (schema, code) in cases {
      session.clearComposition()
      XCTAssertTrue(session.selectSchema(schema), schema)
      XCTAssertEqual(session.status()?.schemaId, schema)
      typeText(code, into: session)
      XCTAssertEqual(session.composition()?.preedit, code, schema)
      XCTAssertTrue(
        session.composition()?.candidates.contains(where: { $0.text == "你好" }) == true,
        schema
      )
    }

    XCTAssertFalse(session.selectSchema("unknown_schema"))
    XCTAssertEqual(session.status()?.schemaId, "double_pinyin_jiajia")
    session.clearComposition()
    typeText("nihd", into: session)
    XCTAssertEqual(
      session.composition()?.candidates.contains(where: { $0.text == "你好" }),
      true,
      "a rejected schema must leave the previous custom table active"
    )
  }

  func testRuntimePreferenceSyncAppliesCJKPunctuationOnlyAfterSuccess() throws {
    let original = OwlKeyboardPreferences.cjkPunctToggle
    defer { OwlKeyboardPreferences.cjkPunctToggle = original }

    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    OwlKeyboardPreferences.cjkPunctToggle = true
    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertTrue(session.option(.asciiPunct))

    OwlKeyboardPreferences.cjkPunctToggle = false
    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertFalse(session.option(.asciiPunct))
  }

  func testCtrlShift3PersistsCJKPunctToggleAndSurvivesPreferenceSync() throws {
    let original = OwlKeyboardPreferences.cjkPunctToggle
    defer { OwlKeyboardPreferences.cjkPunctToggle = original }
    OwlKeyboardPreferences.cjkPunctToggle = false

    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    let chordModifiers = kControlMask.rawValue | kShiftMask.rawValue
    XCTAssertFalse(session.option(.asciiPunct))
    XCTAssertTrue(session.process(keycode: UInt32(XK_3), modifiers: chordModifiers))
    XCTAssertTrue(session.option(.asciiPunct))
    XCTAssertTrue(OwlKeyboardPreferences.cjkPunctToggle)

    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertTrue(session.option(.asciiPunct))

    XCTAssertTrue(session.process(keycode: UInt32(XK_numbersign), modifiers: chordModifiers))
    XCTAssertFalse(session.option(.asciiPunct))
    XCTAssertFalse(OwlKeyboardPreferences.cjkPunctToggle)

    XCTAssertTrue(session.syncRuntimePreferences(includeHostPhrases: false))
    XCTAssertFalse(session.option(.asciiPunct))
  }

  func testRustPunctuationMenusMatchRimeOrderAndContinueTyping() throws {
    let originalSlash = OwlKeyboardPreferences.slashSymbolMenu
    let originalAngle = OwlKeyboardPreferences.angleSymbolMenu
    let originalPageSize = OwlKeyboardPreferences.pageSize
    defer {
      OwlKeyboardPreferences.slashSymbolMenu = originalSlash
      OwlKeyboardPreferences.angleSymbolMenu = originalAngle
      OwlKeyboardPreferences.pageSize = originalPageSize
    }
    OwlKeyboardPreferences.slashSymbolMenu = true
    OwlKeyboardPreferences.angleSymbolMenu = true
    OwlKeyboardPreferences.pageSize = 6

    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    let slash = UInt32(UInt8(ascii: "/"))
    XCTAssertTrue(session.process(keycode: slash, modifiers: 0))
    XCTAssertEqual(session.composition()?.preedit, "/")
    XCTAssertEqual(session.composition()?.candidates.map(\.text), ["、", "/", "／", "÷"])
    XCTAssertFalse(session.option(.asciiMode), "the slash menu must not switch to English")

    XCTAssertTrue(session.process(keycode: slash, modifiers: 0))
    XCTAssertEqual(session.composition()?.highlightedIndex, 1)
    XCTAssertTrue(session.process(keycode: UInt32(UInt8(ascii: "2")), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "/")

    let angle = UInt32(UInt8(ascii: "<"))
    XCTAssertTrue(session.process(keycode: angle, modifiers: 0))
    XCTAssertEqual(session.composition()?.candidates.map(\.text), ["《", "〈", "<", "「", "“"])
    XCTAssertTrue(session.process(keycode: UInt32(UInt8(ascii: "a")), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "《")
    XCTAssertEqual(session.composition()?.preedit, "a", "typing continues after the selected symbol")
  }

  func testRustAngleMenuOffKeepsDirectPunctuation() throws {
    let original = OwlKeyboardPreferences.angleSymbolMenu
    defer { OwlKeyboardPreferences.angleSymbolMenu = original }
    OwlKeyboardPreferences.angleSymbolMenu = false

    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    XCTAssertTrue(session.process(keycode: UInt32(UInt8(ascii: "<")), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "《")
    XCTAssertNil(session.composition()?.candidates.first)
  }

  func testDollarPassesThroughWithoutSelectingDigitsOrChangingMode() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    for key in [UInt32(XK_dollar), UInt32(XK_4)] {
      XCTAssertFalse(session.process(keycode: key, modifiers: kShiftMask.rawValue))
      for byte in "2.90 ".utf8 {
        XCTAssertFalse(session.process(keycode: UInt32(byte), modifiers: 0))
      }
      XCTAssertNil(session.takeCommit())
      XCTAssertEqual(session.input(), "")
      XCTAssertFalse(session.option(.asciiMode))
      typeText("rmb", into: session)
      let index = try pageToVisibleCandidate("¥", in: session)
      XCTAssertTrue(session.selectCandidate(index))
      XCTAssertEqual(session.takeCommit(), "¥")
    }
  }

  func testDollarFinishesHighlightedCandidateOnlyOnceThenReturnsToChinese() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    typeText("ni", into: session)
    XCTAssertTrue(session.process(keycode: UInt32(XK_Down), modifiers: 0))
    let composition = try XCTUnwrap(session.composition())
    XCTAssertEqual(composition.highlightedIndex, 1)
    let selected = try XCTUnwrap(composition.commitTextPreview)
    XCTAssertFalse(session.process(keycode: UInt32(XK_dollar), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), selected)
    XCTAssertEqual(session.lastCommittedInput(), "ni")
    for byte in "$home/bin".utf8 {
      XCTAssertFalse(session.process(keycode: UInt32(byte), modifiers: 0))
    }
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "")
    XCTAssertTrue(session.process(keycode: UInt32(XK_comma), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "，")
    typeText("nihao ", into: session)
    XCTAssertEqual(session.takeCommit(), "你好")
    XCTAssertFalse(session.option(.asciiMode))
  }

  func testDollarHonorsASCIIPunctuationAndDisabledShiftSwitch() throws {
    let savedShift = OwlKeyboardPreferences.shiftSwitchCJK
    defer { OwlKeyboardPreferences.shiftSwitchCJK = savedShift }
    OwlKeyboardPreferences.shiftSwitchCJK = false
    let engine = try makeSharedSupportSeedEngine()
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }
    session.setOption(.asciiPunct, true)
    XCTAssertFalse(session.process(keycode: UInt32(XK_dollar), modifiers: 0))
    XCTAssertFalse(session.process(keycode: UInt32(XK_Shift_R), modifiers: kShiftMask.rawValue))
    XCTAssertFalse(session.process(keycode: UInt32(XK_Shift_R), modifiers: kReleaseMask.rawValue))
    XCTAssertFalse(session.process(keycode: UInt32(XK_a), modifiers: 0))
    XCTAssertFalse(session.process(keycode: UInt32(XK_comma), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    typeText("ni", into: session)
    XCTAssertEqual(session.input(), "ni")
    XCTAssertFalse(session.option(.asciiMode))
  }

  func testUpstreamGenerationKeepsJournalUnderMsimeUserAndResourcesUntouched() throws {
    let seedDir = Self.resolveSharedSupportSeedDir()
    let resourcesDir = seedDir.appendingPathComponent("msime")
    let pinyinURL = resourcesDir.appendingPathComponent("msime-pinyin.db")
    guard FileManager.default.fileExists(atPath: pinyinURL.path) else {
      throw XCTSkip("msime-pinyin.db not generated yet at \(pinyinURL.path)")
    }
    let userDir = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-rust-roots-test-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: userDir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: userDir) }
    let resourcesBefore = try Data(contentsOf: pinyinURL)

    let engine = OwlRustEngine(sharedSupportURL: seedDir, userDataURL: userDir)
    let session = engine.createSession()
    defer { session.destroy() }

    XCTAssertTrue(session.isValid)
    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
    XCTAssertNotNil(session.takeCommit())
    XCTAssertTrue(FileManager.default.fileExists(
      atPath: userDir.appendingPathComponent("msime-user/msime_user.db").path
    ))
    XCTAssertFalse(FileManager.default.fileExists(
      atPath: userDir.appendingPathComponent("msime_user.db").path
    ))
    let generationsURL = userDir.appendingPathComponent(
      "msime-user/dictionaries", isDirectory: true
    )
    let generationURLs = try FileManager.default.contentsOfDirectory(
      at: generationsURL, includingPropertiesForKeys: nil
    )
    let generationURL = try XCTUnwrap(generationURLs.first)
    XCTAssertEqual(generationURLs.count, 1)
    XCTAssertTrue(
      generationURL.lastPathComponent.hasPrefix("bundled-")
        || generationURL.lastPathComponent.hasPrefix("seed-")
    )
    XCTAssertTrue(FileManager.default.fileExists(
      atPath: generationURL.appendingPathComponent(".ready").path
    ))
    XCTAssertTrue(FileManager.default.fileExists(
      atPath: generationURL.appendingPathComponent("msime-pinyin.db").path
    ))
    XCTAssertEqual(try Data(contentsOf: pinyinURL), resourcesBefore)
  }

  @MainActor
  func testColdStartAndJournalReplayKeepUserStateAcrossSessions() async throws {
    let seedDir = Self.resolveSharedSupportSeedDir()
    let seedResources = seedDir.appendingPathComponent("msime", isDirectory: true)
    let pinyinURL = seedResources.appendingPathComponent("msime-pinyin.db")
    let englishURL = seedResources.appendingPathComponent("msime-english.db")
    guard FileManager.default.fileExists(atPath: pinyinURL.path),
          FileManager.default.fileExists(atPath: englishURL.path) else {
      throw XCTSkip("Rust seed dictionaries are not generated at \(seedResources.path)")
    }

    let userRoot = URL(
      fileURLWithPath: "/private/tmp/owl-rust-generation-lifecycle-\(UUID().uuidString)",
      isDirectory: true
    )
    try FileManager.default.createDirectory(
      at: userRoot, withIntermediateDirectories: true
    )
    defer { removeResourceTestTree(userRoot) }

    let protectedFiles: [String: Data] = [
      "owltype/settings.json": Data(#"{"skin":"deepred","pageSize":7}"#.utf8),
      "owltype/skins/deepred.json": Data(##"{"accent":"#8f1d22"}"##.utf8),
      "notes/personal.txt": Data("not dictionary state\n".utf8),
    ]
    for (relativePath, data) in protectedFiles {
      let url = userRoot.appendingPathComponent(relativePath)
      try FileManager.default.createDirectory(
        at: url.deletingLastPathComponent(), withIntermediateDirectories: true
      )
      try data.write(to: url)
    }

    let defaults = OwlDefaults.standard
    let learningKey = "OwlKeyboardWubiUserDictLearning"
    let savedLearning = defaults.object(forKey: learningKey)
    defaults.set(true, forKey: learningKey)
    defer {
      if let savedLearning { defaults.set(savedLearning, forKey: learningKey) }
      else { defaults.removeObject(forKey: learningKey) }
    }

    let environment = OwlRustResourceEnvironment.production(
      userRoot: userRoot,
      sharedSupportURL: seedDir
    )
    let generation = try environment.activeGeneration()
    let engineA = OwlRustEngine(
      sharedSupportURL: seedDir,
      userDataURL: userRoot,
      activeGenerationProvider: { generation }
    )
    let sessionA = engineA.createSession()
    XCTAssertTrue(sessionA.isValid)
    XCTAssertTrue(sessionA.selectSchema("wubi86_jidian"))
    typeText("gggg", into: sessionA)
    XCTAssertTrue(sessionA.selectCandidate(1))
    XCTAssertEqual(sessionA.takeCommit(), "五一")
    sessionA.destroy()

    let engineB = OwlRustEngine(
      sharedSupportURL: seedDir,
      userDataURL: userRoot,
      activeGenerationProvider: { generation }
    )
    let sessionB = engineB.createSession()
    XCTAssertTrue(sessionB.isValid)
    XCTAssertTrue(sessionB.selectSchema("wubi86_jidian"))
    typeText("gggg", into: sessionB)
    XCTAssertEqual(sessionB.composition()?.candidates.first?.text, "五一")
    sessionB.destroy()

    for (relativePath, expected) in protectedFiles {
      XCTAssertEqual(
        try Data(contentsOf: userRoot.appendingPathComponent(relativePath)),
        expected,
        "bundled resource session must not rewrite \(relativePath)"
      )
    }
  }

  func testQuanpinTypingProducesPreeditAndCandidatesAndSpaceCommits() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    XCTAssertTrue(session.isValid)

    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }

    XCTAssertEqual(session.input(), "nihao")
    let comp = try XCTUnwrap(session.composition())
    XCTAssertFalse(comp.preedit.isEmpty)
    XCTAssertFalse(comp.candidates.isEmpty)
    XCTAssertTrue(comp.candidates.contains(where: { $0.text == "你好" }))
    XCTAssertEqual(comp.commitTextPreview, comp.candidates.first?.text)

    // Space commits the highlighted candidate.
    XCTAssertTrue(session.process(keycode: UInt32(XK_space), modifiers: 0))
    let committed = try XCTUnwrap(session.takeCommit())
    XCTAssertEqual(committed, "你好")
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "")
    XCTAssertEqual(session.composition()?.preedit, "")
  }

  func testCandidateSelectionByDigitAndSelectCandidateMethod() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let comp = try XCTUnwrap(session.composition())
    guard comp.candidates.count >= 2 else {
      XCTFail("Expected at least 2 candidates for nihao")
      return
    }
    let secondText = comp.candidates[1].text

    // Press '2' to select the 2nd visible candidate (0-based index 1).
    XCTAssertTrue(session.process(keycode: UInt32(XK_2), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), secondText)

    // Type again and use selectCandidate(_:) directly (mouse click path).
    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let comp2 = try XCTUnwrap(session.composition())
    let firstText = try XCTUnwrap(comp2.candidates.first?.text)
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), firstText)
  }

  func testBackspaceReturnAndEscapeHandling() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "ni".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertEqual(session.input(), "ni")

    // Backspace shrinks raw input to "n".
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.input(), "n")

    // Return commits raw input "n".
    XCTAssertTrue(session.process(keycode: UInt32(XK_Return), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "n")
    XCTAssertEqual(session.input(), "")

    // Escape clears active composition without committing.
    for scalar in "hao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertEqual(session.input(), "hao")
    XCTAssertTrue(session.process(keycode: UInt32(XK_Escape), modifiers: 0))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "")
  }

  func testPaginationAndHighlightNavigation() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "shi".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let page0 = try XCTUnwrap(session.composition())
    XCTAssertEqual(page0.pageNo, 0)
    XCTAssertEqual(page0.highlightedIndex, 0)

    // The pinned host consumes paging while composition is active even when
    // already at a boundary; passing it through would scroll the host document.
    XCTAssertTrue(session.process(keycode: UInt32(XK_Page_Up), modifiers: 0))
    XCTAssertEqual(session.composition()?.pageNo, 0)
    XCTAssertEqual(session.composition()?.candidates.map(\.text), page0.candidates.map(\.text))

    // Down arrow moves highlight within current page.
    XCTAssertTrue(session.process(keycode: UInt32(XK_Down), modifiers: 0))
    let afterDown = try XCTUnwrap(session.composition())
    XCTAssertEqual(afterDown.highlightedIndex, 1)

    // Page down advances page when more candidates exist.
    if !page0.isLastPage {
      XCTAssertTrue(session.changePage(up: false))
      let page1 = try XCTUnwrap(session.composition())
      XCTAssertEqual(page1.pageNo, 1)
      XCTAssertTrue(session.changePage(up: true))
      let backTo0 = try XCTUnwrap(session.composition())
      XCTAssertEqual(backTo0.pageNo, 0)
    }
    while session.composition()?.isLastPage == false {
      XCTAssertTrue(session.changePage(up: false))
    }
    let lastPage = try XCTUnwrap(session.composition())
    XCTAssertTrue(session.process(keycode: UInt32(XK_Page_Down), modifiers: 0))
    XCTAssertEqual(session.composition()?.pageNo, lastPage.pageNo)
    XCTAssertEqual(session.composition()?.candidates.map(\.text), lastPage.candidates.map(\.text))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "shi")
  }

  func testShiftToggleSwitchesASCIIModeAndCommitsInFlightComposition() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    XCTAssertFalse(session.option(.asciiMode))
    for scalar in "ni".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }

    // Press and release Shift_L without intervening key -> commits raw input and enters ASCII mode.
    _ = session.process(keycode: UInt32(XK_Shift_L), modifiers: kShiftMask.rawValue)
    _ = session.process(keycode: UInt32(XK_Shift_L), modifiers: kReleaseMask.rawValue)
    XCTAssertTrue(session.option(.asciiMode))
    XCTAssertEqual(session.takeCommit(), "ni")

    // In ASCII mode, typing letters is not consumed by the IME.
    XCTAssertFalse(session.process(keycode: UInt32(XK_a), modifiers: 0))
  }

  func testCapsLockUsesClassifiedPreFlipLockStateAndCommitsInFlightComposition() throws {
    let engine = try makeSharedSupportSeedEngine()
    let originalShiftSwitch = OwlKeyboardPreferences.shiftSwitchCJK
    let originalGoodOldCapsLock = OwlKeyboardPreferences.goodOldCapsLock
    defer {
      OwlKeyboardPreferences.shiftSwitchCJK = originalShiftSwitch
      OwlKeyboardPreferences.goodOldCapsLock = originalGoodOldCapsLock
    }

    OwlKeyboardPreferences.shiftSwitchCJK = true
    let transition = try classifiedCapsLockTransition(physicalLockBefore: false)
    XCTAssertEqual(transition.modifiers & kLockMask.rawValue, 0,
                   "Caps Lock must reach the session with the pre-flip lock state")

    for (goodOldCapsLock, expectedHandled) in [(false, true), (true, false)] {
      OwlKeyboardPreferences.goodOldCapsLock = goodOldCapsLock
      let session = engine.createSession()
      defer { session.destroy() }
      typeText("ni", into: session)

      XCTAssertEqual(
        session.process(keycode: transition.keycode, modifiers: transition.modifiers),
        expectedHandled
      )
      XCTAssertTrue(session.option(.asciiMode))
      XCTAssertEqual(session.takeCommit(), "ni")
    }
  }

  func testGoodOldCapsLockFalseAlignsModeToEachPhysicalDirection() throws {
    let engine = try makeSharedSupportSeedEngine()
    let originalShiftSwitch = OwlKeyboardPreferences.shiftSwitchCJK
    let originalGoodOldCapsLock = OwlKeyboardPreferences.goodOldCapsLock
    defer {
      OwlKeyboardPreferences.shiftSwitchCJK = originalShiftSwitch
      OwlKeyboardPreferences.goodOldCapsLock = originalGoodOldCapsLock
    }
    OwlKeyboardPreferences.shiftSwitchCJK = true
    OwlKeyboardPreferences.goodOldCapsLock = false

    for (physicalLockBefore, initialASCII, expectedASCII) in [
      (false, false, true),
      (true, true, false)
    ] {
      let session = engine.createSession()
      defer { session.destroy() }
      session.setOption(.asciiMode, initialASCII)
      let transition = try classifiedCapsLockTransition(physicalLockBefore: physicalLockBefore)

      XCTAssertEqual(
        (transition.modifiers & kLockMask.rawValue) != 0,
        physicalLockBefore
      )
      XCTAssertTrue(session.process(keycode: transition.keycode, modifiers: transition.modifiers))
      XCTAssertEqual(session.option(.asciiMode), expectedASCII)
    }
  }

  func testGoodOldCapsLockTrueAlignsAndKeepsASCIISetByOtherInput() throws {
    let engine = try makeSharedSupportSeedEngine()
    let originalShiftSwitch = OwlKeyboardPreferences.shiftSwitchCJK
    let originalGoodOldCapsLock = OwlKeyboardPreferences.goodOldCapsLock
    defer {
      OwlKeyboardPreferences.shiftSwitchCJK = originalShiftSwitch
      OwlKeyboardPreferences.goodOldCapsLock = originalGoodOldCapsLock
    }
    OwlKeyboardPreferences.shiftSwitchCJK = true
    OwlKeyboardPreferences.goodOldCapsLock = true

    let aligned = engine.createSession()
    defer { aligned.destroy() }
    let turnOn = try classifiedCapsLockTransition(physicalLockBefore: false)
    let turnOff = try classifiedCapsLockTransition(physicalLockBefore: true)
    XCTAssertFalse(aligned.process(keycode: turnOn.keycode, modifiers: turnOn.modifiers))
    XCTAssertTrue(aligned.option(.asciiMode))
    XCTAssertFalse(aligned.process(keycode: turnOff.keycode, modifiers: turnOff.modifiers))
    XCTAssertFalse(aligned.option(.asciiMode))

    let switchedByOtherInput = engine.createSession()
    defer { switchedByOtherInput.destroy() }
    switchedByOtherInput.setOption(.asciiMode, true)
    XCTAssertFalse(
      switchedByOtherInput.process(keycode: turnOn.keycode, modifiers: turnOn.modifiers),
      "The first Caps Lock press must not blindly reverse ASCII entered by Shift/defaults"
    )
    XCTAssertTrue(switchedByOtherInput.option(.asciiMode))
  }

  func testCapsLockedLettersFollowGoodOldCapsLockForHostAndIME() throws {
    let engine = try makeSharedSupportSeedEngine()
    let originalShiftSwitch = OwlKeyboardPreferences.shiftSwitchCJK
    let originalGoodOldCapsLock = OwlKeyboardPreferences.goodOldCapsLock
    defer {
      OwlKeyboardPreferences.shiftSwitchCJK = originalShiftSwitch
      OwlKeyboardPreferences.goodOldCapsLock = originalGoodOldCapsLock
    }
    OwlKeyboardPreferences.shiftSwitchCJK = true
    let nsEvent = NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: [.capsLock],
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: "A",
      charactersIgnoringModifiers: "a",
      isARepeat: false,
      keyCode: 0
    )!
    let event = OwlKeyEvent(event: nsEvent, lastModifiers: [.capsLock])
    guard case let .keyDown(keycode, modifiers) = OwlUserActionClassifier.classify(event) else {
      return XCTFail("Expected classified Caps Locked A keyDown")
    }
    XCTAssertEqual(keycode, "A".unicodeScalars.first!.value)
    XCTAssertEqual(modifiers & kLockMask.rawValue, kLockMask.rawValue)

    OwlKeyboardPreferences.goodOldCapsLock = false
    let imeSession = engine.createSession()
    defer { imeSession.destroy() }
    imeSession.setOption(.asciiMode, false)
    XCTAssertTrue(imeSession.process(keycode: keycode, modifiers: modifiers))
    XCTAssertEqual(imeSession.takeCommit(), "a")

    OwlKeyboardPreferences.goodOldCapsLock = true
    let hostSession = engine.createSession()
    defer { hostSession.destroy() }
    hostSession.setOption(.asciiMode, false)
    XCTAssertFalse(hostSession.process(keycode: keycode, modifiers: modifiers))
    XCTAssertNil(hostSession.takeCommit())
  }

  func testCapsLockDoesNotOverrideShiftSwitchWhenMasterPreferenceIsOff() throws {
    let engine = try makeSharedSupportSeedEngine()
    let originalShiftSwitch = OwlKeyboardPreferences.shiftSwitchCJK
    defer { OwlKeyboardPreferences.shiftSwitchCJK = originalShiftSwitch }
    OwlKeyboardPreferences.shiftSwitchCJK = false

    let session = engine.createSession()
    defer { session.destroy() }
    typeText("ni", into: session)
    let transition = try classifiedCapsLockTransition(physicalLockBefore: false)

    XCTAssertFalse(session.process(keycode: transition.keycode, modifiers: transition.modifiers))
    XCTAssertFalse(session.option(.asciiMode))
    XCTAssertNil(session.takeCommit())
    XCTAssertEqual(session.input(), "ni")
  }

  func testCancelReturnsEmptyContextToClearHostMarkedText() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    XCTAssertTrue(session.process(keycode: UInt32(XK_Escape), modifiers: 0))
    let cleared = try XCTUnwrap(session.composition(), "The IMK renderer needs an empty context to clear marked text")
    XCTAssertEqual(cleared.preedit, "")
    XCTAssertTrue(cleared.candidates.isEmpty)
    XCTAssertNil(session.takeCommit())
    XCTAssertTrue(session.process(keycode: "n".unicodeScalars.first!.value, modifiers: 0))
    XCTAssertTrue(session.process(keycode: UInt32(XK_BackSpace), modifiers: 0))
    XCTAssertEqual(session.composition()?.preedit, "")
    XCTAssertTrue(session.composition()?.candidates.isEmpty == true)
  }

  func testKeypadDigitSelectsVisibleCandidate() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let expected = try XCTUnwrap(session.composition()?.candidates.first?.text)
    XCTAssertTrue(session.process(keycode: UInt32(XK_KP_1), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), expected)
  }

  func testUnicodeModeRoutesDigitsHexAndKeypadBeforeCandidateSelection() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    XCTAssertTrue(session.process(keycode: asciiKeycode("U"), modifiers: kShiftMask.rawValue))
    XCTAssertEqual(session.input(), "U")
    XCTAssertTrue(session.process(keycode: asciiKeycode("+"), modifiers: kShiftMask.rawValue))
    XCTAssertTrue(session.process(keycode: asciiKeycode("4"), modifiers: 0))
    XCTAssertTrue(session.process(keycode: asciiKeycode("E"), modifiers: kShiftMask.rawValue))
    XCTAssertTrue(session.process(keycode: asciiKeycode("2"), modifiers: 0))
    XCTAssertTrue(session.process(keycode: asciiKeycode("D"), modifiers: kShiftMask.rawValue))
    XCTAssertEqual(session.input(), "U+4E2D")
    let plusHex = try XCTUnwrap(session.composition())
    let middleIndex = try XCTUnwrap(plusHex.candidates.firstIndex { $0.text == "中" })
    XCTAssertTrue(session.selectCandidate(middleIndex))
    XCTAssertEqual(session.takeCommit(), "中")

    XCTAssertTrue(session.process(keycode: asciiKeycode("U"), modifiers: kShiftMask.rawValue))
    for keycode in [UInt32(XK_KP_0), UInt32(XK_KP_0), UInt32(XK_KP_4), UInt32(XK_KP_1)] {
      XCTAssertTrue(session.process(keycode: keycode, modifiers: 0))
    }
    XCTAssertEqual(session.input(), "U0041")
    let keypadHex = try XCTUnwrap(session.composition())
    let aIndex = try XCTUnwrap(keypadHex.candidates.firstIndex { $0.text == "A" })
    XCTAssertTrue(session.selectCandidate(aIndex))
    XCTAssertEqual(session.takeCommit(), "A")
  }

  func testTraditionalUnicodeModePreservesNullScalar() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    session.setOption(.traditional, true)
    XCTAssertTrue(session.process(keycode: asciiKeycode("U"), modifiers: kShiftMask.rawValue))
    typeText("0000", into: session)
    let composition = try XCTUnwrap(session.composition())
    XCTAssertEqual(composition.candidates.first?.text, "\0")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "\0")
  }

  func testKaomojiModeReadsPinnedLicensedCatalogAndCommitsVisibleRow() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    XCTAssertTrue(session.process(keycode: asciiKeycode("M"), modifiers: kShiftMask.rawValue))
    typeText("kiss", into: session)
    let composition = try XCTUnwrap(session.composition())
    // First matching row in the hash-pinned upstream kaomoji table (sort_order 0).
    XCTAssertEqual(composition.candidates.first?.text, "!(*￣(￣　*)")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "!(*￣(￣　*)")
    XCTAssertTrue(session.process(keycode: asciiKeycode("S"), modifiers: kShiftMask.rawValue))
    typeText("sum", into: session)
    XCTAssertEqual(session.composition()?.candidates.first?.text, "∑")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), "∑")
  }

  func testShiftTForwardingKeepsDigitSelectionForVisibleCandidate() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    XCTAssertTrue(session.process(keycode: asciiKeycode("T"), modifiers: kShiftMask.rawValue))
    typeText("rq", into: session)
    let composition = try XCTUnwrap(session.composition())
    XCTAssertEqual(composition.preedit, "Trq")
    let visibleFirst = try XCTUnwrap(composition.candidates.first)

    XCTAssertTrue(session.process(keycode: UInt32(XK_1), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), visibleFirst.text)
  }

  func testShiftVUsesUpstreamDisabledExpressionDefault() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    XCTAssertTrue(session.process(keycode: asciiKeycode("V"), modifiers: kShiftMask.rawValue))
    XCTAssertEqual(session.input(), "V")
    // Keep the native default: these keys may use ordinary selection/punctuation routes,
    // but must not activate expression spelling and offer the calculated result.
    _ = session.process(keycode: UInt32(XK_KP_1), modifiers: 0)
    _ = session.process(keycode: asciiKeycode("+"), modifiers: kShiftMask.rawValue)
    _ = session.process(keycode: UInt32(XK_KP_2), modifiers: 0)
    XCTAssertNotEqual(session.composition()?.preedit, "V1+2")
    XCTAssertFalse(session.composition()?.candidates.contains { $0.text == "3" } == true)
    _ = session.takeCommit()
    session.clearComposition()
    typeText("ni", into: session)
    XCTAssertFalse(try XCTUnwrap(session.composition()).candidates.isEmpty)
  }

  func testTraditionalOutputMatchesVisibleAndPeekedCandidatesAndCanBeDisabled() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    for scalar in "zhongguo".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let simplified = try XCTUnwrap(session.composition())
    let index = try XCTUnwrap(simplified.candidates.firstIndex { $0.text == "中国" })
    session.setOption(.traditional, true)
    let traditional = try XCTUnwrap(session.composition())
    XCTAssertEqual(traditional.candidates[index].text, "中國")
    XCTAssertEqual(session.peekCandidates(from: index, count: 1).first?.text, "中國")
    let token = OwlCandidateToken(sessionID: session.sessionID, generation: session.generation,
                                  candidateID: index, isAbsolute: false)
    XCTAssertTrue(session.selectCandidate(token))
    XCTAssertEqual(session.takeCommit(), "中國")
    session.setOption(.traditional, false)
    for scalar in "zhongguo".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let restored = try XCTUnwrap(session.composition())
    let restoredIndex = try XCTUnwrap(restored.candidates.firstIndex { $0.text == "中国" })
    XCTAssertTrue(session.selectCandidate(restoredIndex))
    XCTAssertEqual(session.takeCommit(), "中国")
  }

  // Literal oracle: pinned upstream client-base/chinese_conversion.rs s2t fixtures.
  // ICU Hans-Hant emits 裡面; OpenCC standard emits 裏面.
  func testPhraseAwareTraditionalOutputKeepsSelectionIdentity() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    typeText("limian", into: session)
    let simplified = try XCTUnwrap(session.composition())
    let index = try XCTUnwrap(simplified.candidates.firstIndex { $0.text == "里面" })
    let generation = session.generation
    session.setOption(.traditional, true)
    let traditional = try XCTUnwrap(session.composition())
    XCTAssertEqual(traditional.candidates[index].text, "裏面")
    XCTAssertEqual(session.peekCandidates(from: index, count: 1).first?.text, "裏面")
    XCTAssertEqual(session.generation, generation)
    let token = OwlCandidateToken(sessionID: session.sessionID, generation: generation,
                                  candidateID: index, isAbsolute: false)
    XCTAssertTrue(session.selectCandidate(token))
    XCTAssertEqual(session.takeCommit(), "裏面")
    session.setOption(.traditional, false)
    typeText("limian", into: session)
    XCTAssertTrue(session.selectCandidate(index))
    XCTAssertEqual(session.takeCommit(), "里面")
  }

  func testTokenBasedSelectionPeekCandidatesAndStaleGenerationRejection() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "shi".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let comp = try XCTUnwrap(session.composition())
    let gen = session.generation
    XCTAssertGreaterThan(gen, 0)

    // Peek candidates beyond the first page without changing the session's current page.
    let peeked = session.peekCandidates(from: comp.pageSize, count: comp.pageSize)
    XCTAssertFalse(peeked.isEmpty)
    XCTAssertEqual(session.composition()?.pageNo, 0)

    // Stale generation token must be rejected without committing.
    let staleToken = OwlCandidateToken(
      sessionID: session.sessionID,
      generation: gen + 777,
      candidateID: 0,
      isAbsolute: false
    )
    XCTAssertFalse(session.selectCandidate(staleToken))
    XCTAssertNil(session.takeCommit())

    // Wrong sessionID token must be rejected.
    let wrongSessionToken = OwlCandidateToken(
      sessionID: session.sessionID + 99,
      generation: session.generation,
      candidateID: 0,
      isAbsolute: false
    )
    XCTAssertFalse(session.selectCandidate(wrongSessionToken))
    XCTAssertNil(session.takeCommit())

    // Valid absolute token selects candidate from peeked page directly.
    let absTargetText = peeked[0].text
    let absToken = OwlCandidateToken(
      sessionID: session.sessionID,
      generation: session.generation,
      candidateID: comp.pageSize,
      isAbsolute: true
    )
    XCTAssertTrue(session.selectCandidate(absToken))
    XCTAssertEqual(session.takeCommit(), absTargetText)
  }

  func testPinnedWordsReorderingAndCaretOffsets() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    for scalar in "shijie".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let initialComp = try XCTUnwrap(session.composition())
    guard initialComp.candidates.count >= 2 else {
      XCTFail("Expected at least 2 candidates for shijie")
      return
    }
    // Verify raw_input caretPos vs preedit cursorPos ("shijie" = 6 bytes, "shi'jie" = 7 bytes).
    XCTAssertEqual(session.caretPos(), 6)
    XCTAssertEqual(initialComp.cursorPos, initialComp.preedit.utf8.count)
    let targetWord = initialComp.candidates[1].text
    XCTAssertNotNil(
      OwlPinnedWords.target(
        schema: "rime_ice",
        input: session.input() ?? "",
        composition: initialComp,
        candidate: targetWord,
        traditional: false,
        caret: session.caretPos()
      )
    )

    // Pin the second candidate to the top and replay "shijie".
    session.setProperty(name: OwlPinnedWords.property, value: "shijie\t0\t\(targetWord)")
    session.clearComposition()
    for scalar in "shijie".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    let pinnedComp = try XCTUnwrap(session.composition())
    XCTAssertEqual(pinnedComp.candidates.first?.text, targetWord)
    XCTAssertEqual(pinnedComp.candidates.first?.comment, "置顶")
    XCTAssertTrue(session.selectCandidate(0))
    XCTAssertEqual(session.takeCommit(), targetWord)
  }

  func testTraditionalPinUsesCertifiedSourceBeforeHostConversion() throws {
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }

    session.setOption(.traditional, true)
    typeText("shi", into: session)
    let initial = try XCTUnwrap(session.composition())
    let initialIndex = try XCTUnwrap(initial.candidates.firstIndex { $0.text == "時" })
    XCTAssertGreaterThan(initialIndex, 0)

    let packed = "shi\t1\t時"
    let sources = OwlPinnedWords.traditionalSources(engineValue: packed)
    XCTAssertEqual(sources, [
      OwlTraditionalPinSource(code: "shi", text: "時", source: "时")
    ])
    session.setProperty(name: OwlPinnedWords.property, value: packed)
    session.clearComposition()
    typeText("shi", into: session)

    let pinned = try XCTUnwrap(session.composition())
    XCTAssertEqual(pinned.candidates.first?.text, "時")
    XCTAssertEqual(pinned.candidates.first?.comment, "置顶")
  }

  func testTraditionalPinSourcesRejectLossyFoundationRoundTrips() {
    let packed = "fa\t1\t髮\nfa\t1\t發\ntoufa\t1\t頭髮\nshi\t1\t時"
    XCTAssertEqual(
      OwlPinnedWords.traditionalSources(engineValue: packed).map(\.text),
      ["發", "頭髮", "時"]
    )
  }

  func testPunctuationAndCaretNavigation() throws {
    // 逗号句号翻页 defaults on (水杉, #315); this test covers the comma-commits path.
    let savedCommaPaging = OwlKeyboardPreferences.pageCommaPeriod
    OwlKeyboardPreferences.pageCommaPeriod = false
    defer { OwlKeyboardPreferences.pageCommaPeriod = savedCommaPaging }
    let engine = try makeSharedSupportSeedEngine()
    let session = engine.createSession()
    defer { session.destroy() }
    session.setOption(.asciiPunct, false)

    for scalar in "nihao".unicodeScalars {
      XCTAssertTrue(session.process(keycode: scalar.value, modifiers: 0))
    }
    // Move caret to Home (0) and back to End (5).
    XCTAssertTrue(session.process(keycode: UInt32(XK_Home), modifiers: 0))
    XCTAssertEqual(session.caretPos(), 0)
    XCTAssertEqual(session.composition()?.cursorPos, 0)

    XCTAssertTrue(session.process(keycode: UInt32(XK_End), modifiers: 0))
    XCTAssertEqual(session.caretPos(), 5)
    XCTAssertEqual(session.composition()?.cursorPos, 6)

    // Comma in Chinese punctuation mode commits highlighted candidate + "，".
    XCTAssertTrue(session.process(keycode: UInt32(XK_comma), modifiers: 0))
    XCTAssertEqual(session.takeCommit(), "你好，")
  }

  func testStateLabelReturnsNilForInternalAndUnknownOptions() {
    let session = OwlRustSession(sessionID: 1)
    let suppressed = ["soft_cursor", "simplification", "linear", "vertical", "_linear", "_vertical", "unknown_option"]
    for option in suppressed {
      for state in [false, true] {
        for abbreviated in [false, true] {
          XCTAssertNil(
            session.stateLabel(option: option, state: state, abbreviated: abbreviated),
            "expected nil label for \(option) state=\(state) abbreviated=\(abbreviated)"
          )
        }
      }
    }

    let expected: [(name: String, on: String, off: String)] = [
      ("ascii_mode", "英", "中"),
      ("ascii_punct", ".，", "。，"),
      ("full_shape", "全", "半"),
      ("traditional", "繁", "简"),
      ("emoji", "😄", "👍"),
    ]
    for entry in expected {
      for abbreviated in [false, true] {
        XCTAssertEqual(session.stateLabel(option: entry.name, state: true, abbreviated: abbreviated), entry.on)
        XCTAssertEqual(session.stateLabel(option: entry.name, state: false, abbreviated: abbreviated), entry.off)
      }
    }
  }

  func testSetOptionSuppressesUnsetFalseAndEmitsOnceOnRealToggle() {
    let engine = OwlRustEngine(sharedSupportURL: nil, userDataURL: nil)
    var notifications: [(sessionID: UInt64, type: String, value: String?)] = []
    engine.setNotificationHandler { sessionID, type, value in
      notifications.append((sessionID, type, value))
    }
    let session = OwlRustSession(sessionID: 7, handle: nil, ownerEngine: engine)

    session.setOption(.fullShape, false)
    XCTAssertTrue(notifications.isEmpty, "writing false to an unset option must not notify")

    session.setOption(.traditional, true, notify: false)
    XCTAssertTrue(session.option(.traditional))
    XCTAssertTrue(notifications.isEmpty, "notify: false must suppress option notifications")

    session.setOption(.traditional, false, notify: false)
    XCTAssertFalse(session.option(.traditional))
    XCTAssertTrue(notifications.isEmpty, "notify: false must suppress option notifications on reset")

    session.setOption(.fullShape, true)
    XCTAssertEqual(notifications.count, 1)
    XCTAssertEqual(notifications.first?.sessionID, 7)
    XCTAssertEqual(notifications.first?.type, "option")
    XCTAssertEqual(notifications.first?.value, "full_shape")

    session.setOption(.fullShape, true)
    XCTAssertEqual(notifications.count, 1, "repeating the same option value must not notify again")

    session.setOption(.fullShape, false)
    XCTAssertEqual(notifications.count, 2)
    XCTAssertEqual(notifications.last?.type, "option")
    XCTAssertEqual(notifications.last?.value, "!full_shape")
  }

  func testStartMaintenanceEmitsNoNotifications() {
    let engine = OwlRustEngine(sharedSupportURL: nil, userDataURL: nil)
    var notifications: [(type: String, value: String?)] = []
    engine.setNotificationHandler { _, type, value in
      notifications.append((type, value))
    }

    XCTAssertTrue(engine.startMaintenance(fullCheck: false))
    XCTAssertTrue(notifications.isEmpty, "startMaintenance must emit no notifications, got \(notifications)")
  }
}

final class OwlPreparedEngineFixture {
  private let lock = NSLock()
  private var template: (root: URL, canonicalResources: URL, contentID: String)?

  func makeEngine(sharedSupportURL: URL, userDataURL: URL) throws -> OwlRustEngine {
    try lock.withLock {
      let resources = sharedSupportURL.appendingPathComponent("msime", isDirectory: true)
      let canonicalResources = resources.standardizedFileURL.resolvingSymlinksInPath()
      let contentID = "seed-\(try OwlRustEngine.contentDigest(of: canonicalResources))"
      let generation = OwlRustResourceGeneration(
        resourcesURL: resources, contentID: contentID
      )
      let preparedRoot: URL
      if let template, template.canonicalResources == canonicalResources, template.contentID == contentID {
        preparedRoot = template.root
      } else {
        if let template {
          try FileManager.default.removeItem(at: template.root)
          self.template = nil
        }
        preparedRoot = try prepare(sharedSupport: sharedSupportURL, generation: generation)
        template = (preparedRoot, canonicalResources, contentID)
      }
      let source = dictionaryDirectory(root: preparedRoot, generation: generation)
      let destination = dictionaryDirectory(root: userDataURL, generation: generation)
      try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(),
                                              withIntermediateDirectories: true)
      if clonefile(source.path, destination.path, 0) != 0 {
        try FileManager.default.copyItem(at: source, to: destination)
      }
      return OwlRustEngine(sharedSupportURL: sharedSupportURL, userDataURL: userDataURL,
                           activeGenerationProvider: { generation })
    }
  }

  func remove() throws {
    try lock.withLock {
      if let template { try FileManager.default.removeItem(at: template.root) }
      template = nil
    }
  }

  private func prepare(sharedSupport: URL, generation: OwlRustResourceGeneration) throws -> URL {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-fixture-\(UUID())")
    let engine = OwlRustEngine(sharedSupportURL: sharedSupport, userDataURL: root,
                               activeGenerationProvider: { generation })
    let session = engine.createSession()
    let valid = session.isValid
    session.destroy()
    do {
      _ = try XCTUnwrap(valid ? root : nil, "Could not prepare the production dictionary fixture")
      // Clone only the ready dictionaries. Each test owns its journal, cache, and sessions.
      return root
    } catch {
      try? FileManager.default.removeItem(at: root)
      throw error
    }
  }

  private func dictionaryDirectory(root: URL, generation: OwlRustResourceGeneration) -> URL {
    root.appendingPathComponent("msime-user/dictionaries/\(generation.contentID)", isDirectory: true)
  }
}
