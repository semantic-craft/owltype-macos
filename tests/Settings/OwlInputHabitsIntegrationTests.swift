import AppKit
import InputMethodKit
import XCTest
@testable import Owltype

/// Exercises production controller → Rust engine → native text storage without registering an IME.
/// The IMK IPC transport and TIS source detection are the only substituted boundaries.
final class OwlInputHabitsIntegrationTests: OwlControllerTestCase {
  private static let preparedSeed = OwlPreparedEngineFixture()

  override static func tearDown() {
    XCTAssertNoThrow(try preparedSeed.remove())
    super.tearDown()
  }

  @MainActor
  func testInputNotificationsPostedFromWorkerWaitForMain() throws {
    let runtime = NSApp.owlAppDelegate.runtime
    let previousEngine = runtime.engine
    runtime.engine = FakeInputEngine()
    defer { runtime.engine = previousEngine }
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.currentApp = ""
    let center = NotificationCenter.default
    let asciiToggle = Notification.Name("OwlSetASCIIModeNotification")
    let epoch = controller.automaticEpoch
    let posted = DispatchSemaphore(value: 0)
    DispatchQueue.global().async {
      // These notifications both flush pending automatic expansion.
      center.post(name: OwlAutomaticExpansionRuntime.willChange, object: OwlAutomaticExpansionRuntime.shared)
      center.post(name: asciiToggle, object: true)
      posted.signal()
    }
    guard posted.wait(timeout: .now() + 2) == .success else { return XCTFail("worker could not finish posting") }
    XCTAssertEqual(controller.automaticEpoch, epoch, "the worker must not mutate the controller")
    let drained = expectation(description: "main queue handled both notifications")
    DispatchQueue.main.async { drained.fulfill() }
    wait(for: [drained], timeout: 2)
    XCTAssertEqual(controller.automaticEpoch, epoch + 2)
    center.post(name: OwlAutomaticExpansionRuntime.willChange, object: OwlAutomaticExpansionRuntime.shared)
    center.post(name: asciiToggle, object: false)
    XCTAssertEqual(controller.automaticEpoch, epoch + 4, "main thread posts must still be synchronous")
  }

  @MainActor
  func testNativeApplicationChordsFinishCompositionBeforePassthrough() throws {
    for flags: NSEvent.ModifierFlags in [.command, .control, .option] {
      let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-finish-chord-\(UUID())")
      defer { try? FileManager.default.removeItem(at: root) }
      let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                    userDataURL: root)
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      controller.engineSession = engine.createSession()
      let client = HabitsTextClient()
      client.appID = "com.apple.TextEdit"
      controller.client = client
      defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
      controller.engineSession?.setOption(.asciiMode, false)
      try type("ni", into: controller, client: client)
      XCTAssertFalse(controller.handle(try key("c", code: 8, flags: flags), client: client))
      XCTAssertEqual(client.text.string, "你", "application receives its chord only after native FinishComposition")
      XCTAssertEqual(controller.engineSession?.input(), "")
      XCTAssertFalse(client.text.hasMarkedText())
      // The input method's own segment-editing chord must keep ownership.
      try type("nihao", into: controller, client: client)
      XCTAssertTrue(controller.handle(try key("\u{f702}", code: 123, flags: .control), client: client))
      XCTAssertEqual(controller.engineSession?.input(), "nihao")
      XCTAssertTrue(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testDollarFragmentsReturnToChinese() throws {
    try withDollarSession { controller, client in
      for (keys, expected) in [
        ("$2,jixu ", "$2，继续"),
        ("$29.90,jixu ", "$29.90，继续"),
        ("$foo_bar  jixu ", "$foo_bar  继续"),
        ("$HOME/bin nihao ", "$HOME/bin 你好"),
        ("yong$demo-task,jianchayixia ", "用$demo-task，检查一下"),
        ("${HOME}jixu ", "${HOME}继续"),
        ("$(echo $(pwd))nihao ", "$(echo $(pwd))你好"),
        ("$x\u{7f}demo,jixu ", "$demo，继续"),
        ("$x\u{7f}\u{7f}nihao ", "你好"),
        ("$$", "$$")
      ] {
        clear(client)
        try typeWithHost(keys, into: controller, client: client)
        XCTAssertEqual(client.text.string, expected, keys)
        XCTAssertFalse(client.text.hasMarkedText(), keys)
        XCTAssertEqual(controller.engineSession?.option(.asciiMode), false, keys)
        XCTAssertNil(OwlAppInputMemory.shared.modes[client.appID], keys)
      }
    }
  }

  @MainActor
  func testDollarFinishesTheDisplayedRerankedCandidate() throws {
    try withDollarSession { controller, client in
      let session = try XCTUnwrap(controller.engineSession)
      try type("nihao", into: controller, client: client)
      let candidates = try XCTUnwrap(session.composition()).candidates.map(\.text)
      let second = try XCTUnwrap(candidates.dropFirst().first)
      XCTAssertNotEqual(candidates.first, second)
      let ticket = OwlAICandidateTicket(sessionID: session.sessionID,
        generation: session.generation, rawInput: "nihao", actionEpoch: controller.enrichment.aiCandidateActionEpoch)
      controller.enrichment.receive(ticket: ticket, elevatedIndex: 1, local: candidates)
      controller.engineUpdate()
      XCTAssertEqual(controller.enrichment.lastComposedCandidates.first?.text, second)
      try typeWithHost("$2,jixu ", into: controller, client: client)
      XCTAssertEqual(client.text.string, second + "$2，继续")
      XCTAssertFalse(client.text.hasMarkedText())
    }
  }

  @MainActor
  func testDollarInsideAnAutomaticPair() throws {
    let previous = OwlKeyboardPreferences.autoPairBrackets
    OwlKeyboardPreferences.autoPairBrackets = true
    defer { OwlKeyboardPreferences.autoPairBrackets = previous }
    for app in ["com.apple.TextEdit", "com.openai.codex"] {
      try withDollarSession { controller, client in
        client.appID = app
        client.exposesText = app == "com.apple.TextEdit"
        try typeWithHost("($demo", into: controller, client: client)
        XCTAssertEqual(client.text.string, "（$demo）", app)
        XCTAssertEqual(client.text.selectedRange().location, 6, app)
        try typeWithHost("\u{7f}o),nihao ", into: controller, client: client)
        XCTAssertEqual(client.text.string, "（$demo），你好", app)
        XCTAssertFalse(client.text.hasMarkedText())
        clear(client)
        try typeWithHost("($2,nihao ", into: controller, client: client)
        XCTAssertEqual(client.text.string, "（$2），你好", app)
        clear(client)
        try typeWithHost("($(echo 2)", into: controller, client: client)
        controller.commitComposition(client)
        XCTAssertEqual(client.text.string, "（$(echo 2)）", app)
        XCTAssertFalse(client.text.hasMarkedText())
        clear(client)
        try typeWithHost("($(echo 2)),nihao ", into: controller, client: client)
        XCTAssertEqual(client.text.string, "（$(echo 2)），你好", app)
        XCTAssertFalse(client.text.hasMarkedText())
      }
    }
  }

  @MainActor
  func testDollarStaysInURLModeWhenPeriodsAreNotPagingKeys() throws {
    let previous = OwlKeyboardPreferences.pageCommaPeriod
    OwlKeyboardPreferences.pageCommaPeriod = false
    defer { OwlKeyboardPreferences.pageCommaPeriod = previous }
    try withDollarSession { controller, client in
      var prefix = ""
      for character in "www.example.com$2" {
        try typeWithHost(String(character), into: controller, client: client)
        prefix.append(character)
        XCTAssertEqual(controller.engineSession?.input(), prefix, "Host has \(client.text.string)")
      }
      XCTAssertTrue(client.text.hasMarkedText())
      try type(" ", into: controller, client: client)
      XCTAssertEqual(client.text.string, prefix)
    }
  }

  @MainActor
  func testDollarRespectsLocalSpellingAndPunctuationCorrection() throws {
    try withDollarSession { controller, client in
      try typeWithHost("U0041$2,nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "A$2，你好")
      clear(client)
      let previous = OwlKeyboardPreferences.smartPunctuationSpace
      OwlKeyboardPreferences.smartPunctuationSpace = true
      defer { OwlKeyboardPreferences.smartPunctuationSpace = previous }
      client.appID = "com.apple.TextEdit"
      try typeWithHost("$demo, ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "$demo,")
    }
  }

  @MainActor
  func testDollarFollowsKeyboardLayoutAndNotCandidateText() throws {
    try withDollarSession { controller, client in
      XCTAssertFalse(controller.handle(try key("4", code: 21, flags: .shift), client: client))
      try type("nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "你好")
      clear(client)
      XCTAssertFalse(controller.handle(try key("$", code: 18), client: client))
      client.text.insertText("$", replacementRange: client.text.selectedRange())
      try typeWithHost("name,nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "$name，你好")
      clear(client)
      try type("meiyuan", into: controller, client: client)
      let index = try XCTUnwrap(controller.engineSession?.composition()?.candidates.firstIndex { $0.text == "$" })
      XCTAssertTrue(controller.selectCandidate(index))
      try type("nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "$你好")
      XCTAssertEqual(controller.engineSession?.option(.asciiMode), false)
      XCTAssertNil(OwlAppInputMemory.shared.modes[client.appID])
    }
  }

  @MainActor
  func testDollarFragmentsAcrossInputSchemes() throws {
    let restore = useWubiPreferences()
    let saved = OwlDefaults.standard.object(forKey: "OwlKeyboardDoublePinyin")
    defer {
      restore()
      OwlDefaults.standard.set(saved, forKey: "OwlKeyboardDoublePinyin")
    }
    OwlKeyboardPreferences.doublePinyin = .flypy
    let cases: [(OwlInputMethod, OwlWubiScheme, String, String)] = [
      (.wubi, .jidian86, "go$2,go ", "来$2，来"),
      (.wubi, .jidian98, "gu$2,gu ", "来$2，来"),
      (.doublePinyin, .jidian86, "nihc$2,nihc ", "你好$2，你好")
    ]
    try withDollarSession { controller, client in
      for (method, wubi, keys, expected) in cases {
        OwlKeyboardPreferences.inputMethod = method
        OwlKeyboardPreferences.wubiScheme = wubi
        clear(client)
        try typeWithHost(keys, into: controller, client: client)
        XCTAssertEqual(controller.engineSession?.status()?.schemaId, OwlKeyboardPreferences.preferredSchemaID)
        XCTAssertEqual(client.text.string, expected, keys)
        XCTAssertFalse(client.text.hasMarkedText())
      }
    }
  }

  @MainActor
  func testDollarHonorsExplicitModesAndSecureInput() throws {
    try withDollarSession { controller, client in
      let session = try XCTUnwrap(controller.engineSession)
      session.setOption(.fullShape, true)
      try typeWithHost("$nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "￥你好")
      clear(client)
      session.setOption(.fullShape, false)
      session.setOption(.asciiPunct, true)
      try typeWithHost("$2,nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "$2,你好")
      clear(client)
      controller.privacyStateProvider = { OwlClientPrivacyState(isPasswordLike: true) }
      XCTAssertFalse(controller.handle(try key("$", code: 21, flags: .shift), client: client))
      controller.privacyStateProvider = { OwlClientPrivacyState() }
      try type("nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "你好")
      session.setOption(.asciiMode, true)
      XCTAssertFalse(controller.handle(try key("$", code: 21, flags: .shift), client: client))
      XCTAssertTrue(session.option(.asciiMode))
    }
  }

  @MainActor
  func testDollarShiftChordsAndTaps() throws {
    let previous = OwlKeyboardPreferences.shiftSwitchCJK
    OwlKeyboardPreferences.shiftSwitchCJK = true
    defer { OwlKeyboardPreferences.shiftSwitchCJK = previous }
    try withDollarSession { controller, client in
      for code: UInt16 in [56, 60] {
        clear(client)
        try typeWithHost("$Home", into: controller, client: client, shiftCode: code)
        XCTAssertEqual(client.text.string, "$Home")
        XCTAssertFalse(client.text.hasMarkedText())
        XCTAssertEqual(controller.engineSession?.option(.asciiMode), false)
        _ = controller.handle(try shift(code, down: true), client: client)
        _ = controller.handle(try shift(code, down: false), client: client)
        XCTAssertEqual(controller.engineSession?.option(.asciiMode), false)
        try type("nihao ", into: controller, client: client)
        XCTAssertEqual(client.text.string, "$Home你好")
        XCTAssertFalse(client.text.hasMarkedText())
      }
      _ = controller.handle(try shift(56, down: true), client: client)
      _ = controller.handle(try shift(56, down: false), client: client)
      XCTAssertEqual(controller.engineSession?.option(.asciiMode), true, "A normal Shift tap still toggles English")
    }
  }

  @MainActor
  func testDollarCommandShiftChordLeavesChineseSelected() throws {
    let previous = OwlKeyboardPreferences.shiftSwitchCJK
    OwlKeyboardPreferences.shiftSwitchCJK = true
    defer { OwlKeyboardPreferences.shiftSwitchCJK = previous }
    try withDollarSession { controller, client in
      try typeWithHost("$demo", into: controller, client: client)
      _ = controller.handle(try flagsChanged(55, down: true, flags: .maskCommand), client: client)
      _ = controller.handle(try flagsChanged(56, down: true, flags: [.maskCommand, .maskShift]), client: client)
      XCTAssertFalse(controller.handle(try key("Z", code: 6, flags: [.command, .shift]), client: client))
      _ = controller.handle(try flagsChanged(56, down: false, flags: .maskCommand), client: client)
      _ = controller.handle(try flagsChanged(55, down: false, flags: []), client: client)
      XCTAssertEqual(controller.engineSession?.option(.asciiMode), false)
      XCTAssertNil(OwlAppInputMemory.shared.modes[client.appID])
      try typeWithHost("nihao ", into: controller, client: client)
      XCTAssertEqual(client.text.string, "$demo你好")
    }
  }

  @MainActor
  func testDollarFragmentEndsAtHostCommandsAndClientChanges() throws {
    try withDollarSession { controller, client in
      for event in try [key("\t", code: 48), key("\r", code: 36), key("\u{f702}", code: 123),
                        key("c", code: 8, flags: .command)] {
        clear(client)
        try typeWithHost("$demo", into: controller, client: client)
        XCTAssertFalse(controller.handle(event, client: client), "Host must receive key \(event.keyCode)")
        try type("nihao ", into: controller, client: client)
        XCTAssertEqual(client.text.string, "$demo你好", "After key \(event.keyCode)")
        XCTAssertFalse(client.text.hasMarkedText())
      }
      clear(client)
      try typeWithHost("$demo", into: controller, client: client)
      let other = HabitsTextClient()
      other.appID = client.appID
      try type("nihao ", into: controller, client: other)
      XCTAssertEqual(client.text.string, "$demo")
      XCTAssertEqual(other.text.string, "你好")
      XCTAssertFalse(other.text.hasMarkedText())
      XCTAssertEqual(controller.engineSession?.option(.asciiMode), false)
    }
  }

  @MainActor
  private func withDollarSession(_ body: (OwlInputController, HabitsTextClient) throws -> Void) throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-dollar-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    let client = HabitsTextClient()
    client.appID = "com.owltype.test.dollar.\(UUID())"
    let appID = client.appID
    defer { OwlAppInputMemory.shared.forget(appID) }
    controller.client = client
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    try body(controller, client)
  }

  private func shift(_ code: UInt16, down: Bool) throws -> NSEvent {
    try flagsChanged(code, down: down, flags: down ? .maskShift : [])
  }

  private func flagsChanged(_ code: UInt16, down: Bool, flags: CGEventFlags) throws -> NSEvent {
    let event = try XCTUnwrap(CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down))
    event.type = .flagsChanged
    event.flags = flags
    return try XCTUnwrap(NSEvent(cgEvent: event))
  }

  @MainActor
  private func typeWithHost(_ keys: String, into controller: OwlInputController, client: HabitsTextClient,
                            shiftCode: UInt16 = 56) throws {
    let codes: [Character: UInt16] = ["$": 21, "2": 19, "9": 25, "0": 29, ".": 47, "_": 27,
                                      " ": 49, ",": 43, "/": 44, "-": 27, "\u{7f}": 51,
                                      "{": 33, "}": 30, "(": 25, ")": 29, "H": 4, "O": 31, "M": 46, "E": 14,
                                      "U": 32, "4": 21, "1": 18]
    for character in keys {
      let shifted = character.isUppercase || "${}()_".contains(character)
      if shifted { _ = controller.handle(try shift(shiftCode, down: true), client: client) }
      let event = try key(String(character), code: codes[character] ?? 0, flags: shifted ? .shift : [])
      if !controller.handle(event, client: client) {
        if character == "\u{7f}" {
          client.text.deleteBackward(nil)
        } else {
          client.text.insertText(String(character), replacementRange: client.text.selectedRange())
        }
      }
      if shifted { _ = controller.handle(try shift(shiftCode, down: false), client: client) }
      XCTAssertEqual(controller.engineSession?.option(.asciiMode), false, "After \(character) in \(keys)")
    }
  }

  @MainActor
  func testWubiApplicationChordFinishesCandidateBeforePassthrough() throws {
    let restore = useWubiPreferences()
    defer { restore() }
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-wubi-chord-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    try type("i", into: controller, client: client)
    XCTAssertEqual(controller.engineSession?.status()?.schemaId, "wubi86_jidian")
    XCTAssertEqual(controller.engineSession?.composition()?.candidates.first?.text, "不")
    XCTAssertFalse(controller.handle(try key("c", code: 8, flags: .command), client: client))
    XCTAssertEqual(client.text.string, "不")
    XCTAssertEqual(controller.engineSession?.input(), "")
    XCTAssertFalse(client.text.hasMarkedText())
  }

  @MainActor
  func testWubiFactoryPairingUsesNativeMarkedClosingAndPunctuationTail() throws {
    let restore = useWubiPreferences()
    let defaults = OwlDefaults.standard
    let pairKey = "OwlKeyboardAutoPairBrackets"
    let savedPair = defaults.object(forKey: pairKey)
    defer {
      restore()
      OwlKeyboardPreferences.autoPairBrackets = (savedPair as? NSNumber)?.boolValue ?? OwlKeyboardSwitch.autoPairBrackets.defaultValue
      if let savedPair { defaults.set(savedPair, forKey: pairKey) } else { defaults.removeObject(forKey: pairKey) }
    }
    defaults.removeObject(forKey: pairKey)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-wubi-pair-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    try assertFactoryPairingOff(controller, client: client)
    OwlKeyboardPreferences.autoPairBrackets = true
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（）")
    XCTAssertEqual(client.text.markedRange(), NSRange(location: 1, length: 1))
    try type("i ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "（不）")
    XCTAssertFalse(client.text.hasMarkedText())
    try type("i", into: controller, client: client)
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    // Pinned Host API commits 不（; native InputController holds ） after that punctuation tail.
    XCTAssertEqual(client.text.string, "（不）不（）")
    XCTAssertEqual(client.text.markedRange().length, 1)
    controller.commitComposition(client)
    XCTAssertFalse(client.text.hasMarkedText())
    OwlKeyboardPreferences.autoPairBrackets = false
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（不）不（）（", "explicit stored false keeps pairing off")
  }

  @MainActor
  func testWubiFocusFinishCommitsAndLearnsHighlightedCandidate() throws {
    let restore = useWubiPreferences()
    defer { restore() }
    let defaults = OwlDefaults.standard
    let learningKey = "OwlKeyboardWubiUserDictLearning"
    let saved = defaults.object(forKey: learningKey)
    defer {
      if let saved { defaults.set(saved, forKey: learningKey) } else { defaults.removeObject(forKey: learningKey) }
    }
    defaults.removeObject(forKey: learningKey)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-wubi-focus-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    XCTAssertTrue(engine.selectSchema("wubi86_jidian"))
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    try type("gggg", into: controller, client: client)
    XCTAssertEqual(controller.engineSession?.composition()?.candidates.prefix(2).map(\.text), ["王", "五一"])
    XCTAssertTrue(controller.handle(try key("\u{f701}", code: 125), client: client))
    XCTAssertEqual(controller.engineSession?.composition()?.highlightedIndex, 1)
    controller.commitComposition(client)
    XCTAssertEqual(client.text.string, "五一")
    XCTAssertEqual(controller.engineSession?.input(), "")
    XCTAssertFalse(client.text.hasMarkedText())
    controller.destroySession()
    XCTAssertTrue(engine.finalize())
    let reopened = engine.createSession()
    defer { reopened.destroy() }
    for scalar in "gggg".unicodeScalars {
      XCTAssertTrue(reopened.process(keycode: scalar.value, modifiers: 0))
    }
    // Independent pinned native FinishOnFocusLoss replay promotes 五一 after this one finish.
    XCTAssertEqual(reopened.composition()?.candidates.first?.text, "五一")
  }

  @MainActor
  func testNativePinyinFocusFinishCommitsConvertedText() throws {
    let defaults = OwlDefaults.standard
    let methodKey = "OwlKeyboardInputMethod"
    let saved = defaults.object(forKey: methodKey)
    defer {
      if let saved { defaults.set(saved, forKey: methodKey) } else { defaults.removeObject(forKey: methodKey) }
    }
    OwlKeyboardPreferences.inputMethod = .pinyin
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-pinyin-focus-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    try type("tadefangjian", into: controller, client: client)
    controller.commitComposition(client)
    // Fixed native fresh-state baseline; focus end must not leak the typed Latin letters.
    XCTAssertEqual(client.text.string, "他的房间")
    XCTAssertEqual(controller.engineSession?.input(), "")
    XCTAssertFalse(client.text.hasMarkedText())
  }

  @MainActor
  func testNativePairedPunctuationHoldsClosingAndReopensQuotes() throws {
    let defaults = OwlDefaults.standard
    let pairKey = OwlKeyboardSwitch.autoPairBrackets.key
    let savedPair = defaults.object(forKey: pairKey)
    defer {
      OwlKeyboardPreferences.autoPairBrackets = (savedPair as? NSNumber)?.boolValue ?? OwlKeyboardSwitch.autoPairBrackets.defaultValue
      if let savedPair { defaults.set(savedPair, forKey: pairKey) } else { defaults.removeObject(forKey: pairKey) }
    }
    defaults.removeObject(forKey: pairKey)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-native-pairs-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL),
                                                  userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    try assertFactoryPairingOff(controller, client: client)
    OwlKeyboardPreferences.autoPairBrackets = true
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（）")
    XCTAssertEqual(client.text.markedRange(), NSRange(location: 1, length: 1))
    XCTAssertEqual(client.text.selectedRange(), NSRange(location: 1, length: 0))
    try type("ni", into: controller, client: client)
    XCTAssertTrue(client.text.string.hasSuffix("）"))
    XCTAssertLessThanOrEqual(client.text.selectedRange().location, NSMaxRange(client.text.markedRange()) - 1)
    try type(" ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "（你）")
    XCTAssertFalse(client.text.hasMarkedText())
    client.text.setSelectedRange(NSRange(location: 2, length: 0))
    XCTAssertTrue(controller.handle(try key("）", code: 0), client: client))
    XCTAssertEqual(client.text.string, "（你）", "skip only a closing mark this host owns")
    XCTAssertEqual(client.text.selectedRange().location, 3)
    for _ in 0..<2 {
      XCTAssertTrue(controller.handle(try key("\"", code: 39, flags: .shift), client: client))
      XCTAssertTrue(client.text.string.hasSuffix("“”"), "each fresh paired quote reopens upstream alternation")
      XCTAssertEqual(client.text.markedRange().length, 1)
      try type("hao ", into: controller, client: client)
    }
    XCTAssertEqual(client.text.string, "（你）“好”“好”")
    for _ in 0..<2 {
      XCTAssertTrue(controller.handle(try key("<", code: 43, flags: .shift), client: client))
      XCTAssertTrue(client.text.string.hasSuffix("《》"), "host autoclose must balance the engine nesting state")
      controller.commitComposition(client)
    }
    try type("nihao", into: controller, client: client)
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    XCTAssertTrue(client.text.string.hasSuffix("你好（）"), "punctuation tail after a candidate opens a pair")
    controller.commitComposition(client)
    XCTAssertFalse(client.text.hasMarkedText(), "host composition end must flush the held closing exactly once")
    XCTAssertTrue(client.text.string.hasSuffix("你好（）"))
    let complete = client.text.string
    client.appID = "org.owltype.untrusted-host"
    client.text.setSelectedRange(NSRange(location: complete.utf16.count - 1, length: 0))
    XCTAssertFalse(controller.handle(try key("）", code: 0), client: client),
      "an unverified host must receive the key without a replacement write")
    XCTAssertEqual(client.text.string, complete)
    client.appID = "com.apple.TextEdit"
    client.text.setSelectedRange(NSRange(location: complete.utf16.count, length: 0))
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    try type("ni", into: controller, client: client)
    let nextClient = HabitsTextClient()
    nextClient.appID = "com.apple.TextEdit"
    XCTAssertTrue(controller.handle(try key("h", code: 4), client: nextClient))
    XCTAssertTrue(client.text.string.hasSuffix("（你）"), "old field completes before client replacement")
    XCTAssertFalse(client.text.hasMarkedText())
    XCTAssertFalse(nextClient.text.string.contains("）"), "a closing tail cannot move to another field")
    controller.deactivateServer(nextClient)
  }

  @MainActor
  func testCandidateDeletionUsesPhysicalChordAndRejectsOldMenuToken() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-delete-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    let session = try XCTUnwrap(controller.engineSession)
    XCTAssertTrue(session.selectSchema("rime_ice"))
    for ch in "nihao".unicodeScalars { XCTAssertTrue(session.process(keycode: ch.value, modifiers: 0)) }
    let before = try XCTUnwrap(session.composition())
    let index = try XCTUnwrap(before.candidates.firstIndex { $0.text == "你好像" })
    let token = OwlCandidateToken(sessionID: session.sessionID, generation: session.generation,
                                  candidateID: index)
    session.clearComposition()
    for ch in "nihao".unicodeScalars { XCTAssertTrue(session.process(keycode: ch.value, modifiers: 0)) }
    XCTAssertFalse(controller.removeCandidate(token), "An old context menu cannot delete a new row")
    XCTAssertTrue(session.composition()?.candidates.contains { $0.text == "你好像" } == true)
    let codes: [UInt16] = [18, 19, 20, 21, 23, 22, 26, 28]
    let current = try XCTUnwrap(session.composition()?.candidates.firstIndex { $0.text == "你好像" })
    // Deliberately layout-dependent text: deletion must use the physical key code.
    XCTAssertTrue(controller.handle(try key("$", code: codes[current],
      flags: [.control, .option, .shift]), client: client))
    XCTAssertFalse(session.composition()?.candidates.contains { $0.text == "你好像" } == true)
    XCTAssertNil(session.takeCommit())
    XCTAssertTrue(controller.handle(try key("\u{1b}", code: 53), client: client))
    XCTAssertEqual(client.text.string, "", "Cancel clears only marked text; deletion must not commit the chord")
    controller.destroySession()
    XCTAssertTrue(engine.finalize())
    controller.engineSession = engine.createSession()
    let reopened = try XCTUnwrap(controller.engineSession)
    XCTAssertTrue(reopened.selectSchema("rime_ice"))
    for ch in "nihao".unicodeScalars { XCTAssertTrue(reopened.process(keycode: ch.value, modifiers: 0)) }
    XCTAssertFalse(reopened.composition()?.candidates.contains { $0.text == "你好像" } == true)
    controller.engineUpdate()
    let menuIndex = try XCTUnwrap(reopened.composition()?.candidates.firstIndex { $0.text == "你好好" })
    let menuToken = OwlCandidateToken(sessionID: reopened.sessionID, generation: reopened.generation,
                                      candidateID: menuIndex)
    let menuAction = try XCTUnwrap(NSApp.owlAppDelegate.owlPanel?.onRemove)
    menuAction(menuToken)
    XCTAssertFalse(reopened.composition()?.candidates.contains { $0.text == "你好好" } == true)
  }

  @MainActor
  func testSettledPauseUsesRealModelAndKeepsNativeSelectionAndEditsCurrent() throws {
    let defaults = OwlDefaults.standard
    let saved = defaults.persistentDomain(forName: OwlDefaults.testSuiteName)
    defaults.removePersistentDomain(forName: OwlDefaults.testSuiteName)
    defer {
      defaults.removePersistentDomain(forName: OwlDefaults.testSuiteName)
      if let saved { defaults.setPersistentDomain(saved, forName: OwlDefaults.testSuiteName) }
    }
    OwlKeyboardPreferences.inputMethod = .pinyin
    OwlKeyboardPreferences.pageSize = 6
    OwlExperimentalPreferences.keyboardRerankEnabled = false
    OwlExperimentalPreferences.settledRerankEnabled = true
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    XCTAssertTrue(FileManager.default.fileExists(
      atPath: shared.appendingPathComponent("msime/models/settled-model.bin").path
    ), "the official desktop model must run, not skip")

    for action in ["token", "digit", "backspace", "schema", "focus", "select-before-poll", "page"] {
      let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-settled-host-\(UUID())")
      defer { try? FileManager.default.removeItem(at: root) }
      let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      controller.destroySession()
      let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
      controller.engineSession = session
      let client = HabitsTextClient()
      controller.client = client
      defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
      XCTAssertTrue(session.selectSchema("rime_ice"))
      session.setOption(.asciiMode, false)
      var now: UInt64 = 1_000_000_000
      controller.enrichment.settledRerankNow = { now }
      let readyDeadline = Date().addingTimeInterval(30)
      repeat {
        session.syncRerankPreferences()
        if session.settledRerankReady { break }
        RunLoop.main.run(until: Date().addingTimeInterval(0.001))
      } while Date() < readyDeadline
      XCTAssertTrue(session.settledRerankReady)
      XCTAssertEqual(OwlKeyboardPreferences.pageSize, 6, "isolated model oracle requires native six-row page")
      try type("tamenzaijiaoshi", into: controller, client: client)
      let before = try XCTUnwrap(session.composition())
      XCTAssertEqual(before.candidates.map(\.text),
        ["他们在教师", "他们在教室", "它们在教师", "他们", "它们", "她们"])
      let oldToken = OwlCandidateToken(sessionID: session.sessionID, generation: session.generation,
        candidateID: 0, isAbsolute: false)
      now += 149_999_999
      XCTAssertTrue(controller.enrichment.hasScheduledRerank)
      controller.enrichment.settledRerankDebounceFired()
      XCTAssertFalse(controller.enrichment.isPolling)
      now += 1
      XCTAssertTrue(controller.enrichment.hasScheduledRerank)
      controller.enrichment.settledRerankDebounceFired()
      XCTAssertTrue(controller.enrichment.isPolling, "real model work starts only at the pause: \(action)")

      switch action {
      case "backspace":
        XCTAssertTrue(controller.handle(try key("\u{7f}", code: 51), client: client))
      case "schema":
        XCTAssertEqual(controller.switchLiveSessionSchema(to: "double_pinyin_flypy"), .ok)
      case "focus":
        controller.deactivateServer(client)
      case "select-before-poll":
        XCTAssertTrue(controller.selectCandidate(oldToken))
        XCTAssertEqual(client.text.string, before.candidates[0].text)
      case "page":
        XCTAssertTrue(controller.page(up: false))
        XCTAssertEqual(session.composition()?.pageNo, 1)
      default: break
      }
      let afterAction = try XCTUnwrap(session.composition())
      let actionInput = session.input()
      let actionGeneration = session.generation
      let textAfterAction = client.text.string
      let deadline = Date().addingTimeInterval(30)
      repeat {
        controller.enrichment.settledRerankPollFired()
        if !controller.enrichment.isPolling { break }
        RunLoop.main.run(until: Date().addingTimeInterval(0.001))
      } while Date() < deadline
      XCTAssertFalse(controller.enrichment.isPolling, action)
      let published = try XCTUnwrap(session.composition())
      if action == "token" || action == "digit" {
        XCTAssertEqual(published.candidates.map(\.text),
          ["他们在教室", "他们在教师", "它们在教师", "他们", "它们", "她们"])
        XCTAssertGreaterThan(session.generation, oldToken.generation)
        XCTAssertFalse(controller.selectCandidate(oldToken), "stale visible identities cannot select a new seat")
        if action == "token" {
          let fresh = OwlCandidateToken(sessionID: session.sessionID, generation: session.generation,
            candidateID: 1, isAbsolute: false)
          XCTAssertTrue(controller.selectCandidate(fresh))
        } else {
          XCTAssertTrue(controller.handle(try key("2", code: 19), client: client))
        }
        XCTAssertEqual(client.text.string, published.candidates[1].text)
        XCTAssertFalse(client.text.hasMarkedText())
      } else {
        XCTAssertEqual(session.generation, actionGeneration, action)
        XCTAssertEqual(session.input(), actionInput, action)
        XCTAssertEqual(published.candidates.map(\.text), afterAction.candidates.map(\.text), action)
        XCTAssertEqual(published.pageNo, afterAction.pageNo, action)
        XCTAssertEqual(client.text.string, textAfterAction, action)
      }
    }
  }

  @MainActor
  func testSmartPunctuationUsesHostContextAndRepeatCorrection() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-smart-punct-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    client.text.string = "1"
    client.text.setSelectedRange(NSRange(location: 1, length: 0))
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "1.")
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "1。")
    client.text.string = "1."
    client.text.setSelectedRange(NSRange(location: 0, length: 0))
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "。1.", "A moved caret invalidates replacement ownership")
    let previous = OwlKeyboardPreferences.smartPunctuation
    OwlKeyboardPreferences.smartPunctuation = false
    defer { OwlKeyboardPreferences.smartPunctuation = previous }
    client.text.string = "1"
    client.text.setSelectedRange(NSRange(location: 1, length: 0))
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "1。", "Changing the setting immediately changes actual host output")
  }

  @MainActor
  func testSmartPunctuationSpaceGestureIsOptInAndReversible() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-smart-punct-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    let previous = OwlKeyboardPreferences.smartPunctuationSpace
    OwlKeyboardPreferences.smartPunctuationSpace = true
    defer { OwlKeyboardPreferences.smartPunctuationSpace = previous }
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "。")
    XCTAssertTrue(controller.handle(try key(" ", code: 49), client: client))
    XCTAssertEqual(client.text.string, ".", "The correcting space is swallowed")
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "。")
    controller.punctuation.resetSmart()
    client.text.string = ""
    client.text.setSelectedRange(NSRange(location: 0, length: 0))
    OwlKeyboardPreferences.smartPunctuationSpace = false
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertFalse(controller.handle(try key(" ", code: 49), client: client))
    XCTAssertEqual(client.text.string, "。")
  }

  @MainActor
  func testSmartPunctuationUnreadableHostUsesOnlyOwnedShadow() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-smart-punct-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)
    client.exposesText = false
    var posted = 0
    controller.punctuation.postRewrite = { _, replacement in
      posted += 1
      let range = client.text.selectedRange()
      client.text.insertText(replacement, replacementRange: NSRange(location: range.location - 1, length: 1))
      return true
    }
    XCTAssertFalse(controller.handle(try key("1", code: 18), client: client))
    client.insertText("1", replacementRange: NSRange(location: NSNotFound, length: 0))
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "1.")
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "1。")
    XCTAssertEqual(posted, 1)
    controller.punctuation.resetSmart()
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(posted, 1, "No document text and no owned shadow cannot authorize a rewrite")
  }

  @MainActor
  func testSmartPunctuationSkipsClientIPCForOrdinaryLetters() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-smart-punct-ipc-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.privacyStateProvider = { OwlClientPrivacyState() }
    controller.destroySession()
    controller.engineSession = engine.createSession()
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    controller.engineSession?.setOption(.asciiMode, false)
    controller.engineSession?.setOption(.asciiPunct, false)

    client.selectedRangeCallCount = 0
    client.attributedSubstringCallCount = 0
    for scalar in UnicodeScalar("a").value...UnicodeScalar("z").value {
      let letter = String(UnicodeScalar(scalar)!)
      XCTAssertTrue(controller.handle(try key(letter, code: 0), client: client))
      if scalar % 6 == 0 {
        controller.engineSession?.clearComposition()
        controller.engineUpdate()
      }
    }
    XCTAssertEqual(client.selectedRangeCallCount, 0)
    XCTAssertEqual(client.attributedSubstringCallCount, 0)
    controller.engineSession?.clearComposition()
    controller.engineUpdate()

    client.text.string = "3"
    client.text.setSelectedRange(NSRange(location: 1, length: 0))
    client.selectedRangeCallCount = 0
    client.attributedSubstringCallCount = 0
    XCTAssertTrue(controller.handle(try key(".", code: 47), client: client))
    XCTAssertEqual(client.text.string, "3.")
    XCTAssertGreaterThan(client.selectedRangeCallCount, 0)
    XCTAssertGreaterThan(client.attributedSubstringCallCount, 0)

    client.selectedRangeCallCount = 0
    client.attributedSubstringCallCount = 0
    XCTAssertFalse(controller.handle(try key("1", code: 18), client: client))
    XCTAssertFalse(controller.handle(try key("4", code: 21), client: client))
    XCTAssertEqual(client.selectedRangeCallCount, 0)
    XCTAssertEqual(client.attributedSubstringCallCount, 0)

    client.text.string = "3"
    client.text.setSelectedRange(NSRange(location: 1, length: 0))
    XCTAssertTrue(controller.handle(try key(",", code: 43), client: client))
    XCTAssertEqual(client.text.string, "3,")
    client.text.string = "3"
    client.text.setSelectedRange(NSRange(location: 1, length: 0))
    XCTAssertTrue(controller.handle(try key(":", code: 41), client: client))
    XCTAssertEqual(client.text.string, "3:")
    XCTAssertTrue(controller.handle(try key(":", code: 41), client: client))
    XCTAssertEqual(client.text.string, "3：")
  }

  @MainActor
  func testRerankConfigurationSyncAdvancesEpochOnlyWhenConfigChanges() throws {
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-rerank-sync-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let savedKeyboard = OwlExperimentalPreferences.keyboardRerankEnabled
    let savedSettled = OwlExperimentalPreferences.settledRerankEnabled
    OwlExperimentalPreferences.keyboardRerankEnabled = false
    OwlExperimentalPreferences.settledRerankEnabled = false
    defer {
      OwlExperimentalPreferences.keyboardRerankEnabled = savedKeyboard
      OwlExperimentalPreferences.settledRerankEnabled = savedSettled
    }

    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    let session = try XCTUnwrap(engine.createSession() as? OwlRustSession)
    defer { session.destroy() }

    XCTAssertTrue(session.process(keycode: UInt32(UnicodeScalar("n").value), modifiers: 0))
    let initialEpoch = session.rerankConfigurationEpoch
    XCTAssertEqual(initialEpoch, 1)
    for ch in "ihao" {
      XCTAssertTrue(session.process(keycode: UInt32(ch.unicodeScalars.first!.value), modifiers: 0))
      XCTAssertEqual(session.rerankConfigurationEpoch, initialEpoch)
    }

    OwlExperimentalPreferences.keyboardRerankEnabled = true
    session.syncRerankPreferences()
    XCTAssertEqual(session.rerankConfigurationEpoch, initialEpoch + 1)
    XCTAssertTrue(session.process(keycode: UInt32(UnicodeScalar("a").value), modifiers: 0))
    XCTAssertEqual(session.rerankConfigurationEpoch, initialEpoch + 1)

    OwlExperimentalPreferences.keyboardRerankEnabled = false
    session.syncRerankPreferences()
    XCTAssertEqual(session.rerankConfigurationEpoch, initialEpoch + 2)
  }

  @MainActor
  func testControllerRoundTrip() throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-habits-integration-\(UUID())")
    let shared = try XCTUnwrap(Bundle.main.sharedSupportURL)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let previousUserDir = ProcessInfo.processInfo.environment["OWL_TEST_USER_DIR"]
    setenv("OWL_TEST_USER_DIR", root.path, 1)
    defer {
      if let previousUserDir { setenv("OWL_TEST_USER_DIR", previousUserDir, 1) } else { unsetenv("OWL_TEST_USER_DIR") }
    }
    let engine = try Self.preparedSeed.makeEngine(sharedSupportURL: shared, userDataURL: root)
    engine.setup(
      OwlEngineTraits(
        sharedDataDir: shared,
        userDataDir: root
      )
    )
    defer { engine.cleanupAllSessions(); _ = engine.finalize() }
    XCTAssertTrue(engine.startMaintenance(fullCheck: true))
    engine.joinMaintenance()
    let delegate = NSApp.owlAppDelegate
    let originalEngine = delegate.runtime.engine
    delegate.runtime.engine = engine
    let method = OwlKeyboardPreferences.inputMethod
    OwlKeyboardPreferences.inputMethod = .pinyin
    let initial = OwlKeyboardPreferences.defaultAsciiMode
    OwlKeyboardPreferences.defaultAsciiMode = false
    defer {
      delegate.runtime.engine = originalEngine
      OwlKeyboardPreferences.inputMethod = method
      OwlKeyboardPreferences.defaultAsciiMode = initial
    }
    let client = HabitsTextClient()
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession(); delegate.owlPanel?.hidePanel() }
    XCTAssertTrue(controller.engineSession?.isValid == true)
    XCTAssertEqual(controller.schemaId, "rime_ice")
    controller.client = client
    controller.activateServer(client)
    var complete = false
    client.text.onChange = { _, done, _ in complete = done }
    try type("nihao ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "你好")
    XCTAssertFalse(complete)
    try type(",", into: controller, client: client)
    for (syllable, text) in [("fa", "法"), ("mo", "墨")] {
      try type(syllable, into: controller, client: client)
      var composition = try XCTUnwrap(controller.engineSession?.composition())
      while !composition.candidates.contains(where: { $0.text == text }) && !composition.isLastPage {
        XCTAssertTrue(controller.page(up: false))
        composition = try XCTUnwrap(controller.engineSession?.composition())
      }
      XCTAssertFalse(complete, "Uncommitted candidates cannot finish practice")
      let index = try XCTUnwrap(composition.candidates.firstIndex { $0.text == text })
      XCTAssertTrue(controller.selectCandidate(index))
    }
    XCTAssertEqual(client.text.string, OwlPracticeProof.target)
    XCTAssertTrue(complete, "Real engine commits must complete the native practice field")
    clear(client)
    XCTAssertFalse(complete)

    let pins = OwlPinnedWords.shared
    let pin = OwlPinnedWord(code: "shixing", text: "试行", traditional: false)
    XCTAssertFalse(pins.words.contains(pin))
    defer { pins.remove(pin) }
    try type("shixing", into: controller, client: client)
    XCTAssertNotNil(controller.pinnedTarget(text: pin.text))
    let panel = try XCTUnwrap(delegate.owlPanel)
    XCTAssertTrue(panel.canPin?(pin.text) == true)
    panel.onPin?(pin.text)
    XCTAssertTrue(pins.words.contains(pin))
    XCTAssertEqual(controller.engineSession?.composition()?.candidates.first?.text, pin.text)
    XCTAssertNotEqual(client.text.string, pin.text, "Pinning must not commit")
    try type(" ", into: controller, client: client)
    XCTAssertEqual(client.text.string, pin.text)
    clear(client)
    try type("shixing1", into: controller, client: client)
    XCTAssertEqual(client.text.string, pin.text, "Numeric selection must agree with the visible first row")
    clear(client)
    try type("shixing", into: controller, client: client)
    XCTAssertTrue(controller.handle(try key("P", code: 35, flags: [.control, .shift]), client: client))
    XCTAssertFalse(pins.words.contains(pin), "The hotkey must unpin the highlighted word")
    XCTAssertFalse(
      controller.engineSession?.composition()?.candidates.contains {
        $0.text == pin.text && $0.comment == "置顶"
      } ?? true,
      "Unpinning must remove the candidate annotation even when it otherwise ranks first"
    )
    XCTAssertTrue(controller.handle(try key("\u{1b}", code: 53), client: client))
    XCTAssertEqual(client.text.string, "", "Escape must leave no committed text or keep-alive character")

    try type("lvshi", into: controller, client: client)
    XCTAssertNotNil(controller.pinnedTarget(text: "律师"), "Full pinyin with ü must be pinnable")
    XCTAssertTrue(controller.handle(try key("\u{1b}", code: 53), client: client))

    try type("lue", into: controller, client: client)
    let umlautPin = try XCTUnwrap(controller.pinnedTarget(text: "略"), "Rime's lue → lve display must not disable full-code pinning")
    defer { pins.remove(umlautPin) }
    panel.onPin?("略")
    XCTAssertTrue(pins.words.contains(umlautPin))
    XCTAssertEqual(controller.engineSession?.input(), "lue", "Normalization must not change the actual code")
    try type("1", into: controller, client: client)
    XCTAssertEqual(client.text.string, "略")
    clear(client)

    let memory = OwlAppInputMemory.shared
    let enabled = memory.enabled
    memory.enabled = true
    let other = HabitsTextClient()
    other.appID = "com.owltype.test.habits.other"
    defer { memory.forget(client.appID); memory.forget(other.appID); memory.enabled = enabled }
    XCTAssertNil(memory.modes[client.appID], "Initial mode must not create a choice")
    controller.engineSession?.setOption(.asciiMode, true)
    controller.engineUpdate()
    XCTAssertEqual(memory.modes[client.appID], true)
    for _ in 0..<20 {
      controller.deactivateServer(client)
      controller.activateServer(other)
      XCTAssertFalse(controller.engineSession?.option(.asciiMode) ?? true)
      controller.deactivateServer(other)
      controller.activateServer(client)
      XCTAssertTrue(controller.engineSession?.option(.asciiMode) == true)
    }
    XCTAssertFalse(controller.handle(try key("a", code: 0), client: client), "English passes through to the host")
    // A second window of the same app changes the remembered mode. The old controller must
    // neither overwrite that choice on deactivation nor resurrect its stale mode on return.
    let second = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { second.destroySession() }
    second.activateServer(client)
    let statusPanel = OwlInputStatusPanel.shared
    XCTAssertTrue(statusPanel.isVisible)
    let currentStatusView = statusPanel.contentView
    statusPanel.refresh(controller)
    statusPanel.deactivate(controller)
    XCTAssertTrue(statusPanel.isVisible, "Old sessions cannot hide the active status bar")
    XCTAssertTrue(statusPanel.contentView === currentStatusView, "Old sessions cannot repaint the active status bar")
    XCTAssertTrue(second.engineSession?.option(.asciiMode) == true)
    second.engineSession?.setOption(.asciiMode, false)
    second.engineUpdate()
    second.deactivateServer(client)
    XCTAssertFalse(statusPanel.isVisible)
    controller.deactivateServer(client)
    XCTAssertEqual(memory.modes[client.appID], false)
    controller.activateServer(client)
    XCTAssertFalse(controller.engineSession?.option(.asciiMode) ?? true)
    controller.engineSession?.setOption(.asciiMode, true)
    controller.engineUpdate()
    memory.enabled = false
    controller.deactivateServer(client)
    controller.activateServer(client)
    XCTAssertFalse(controller.engineSession?.option(.asciiMode) ?? true)
    XCTAssertEqual(memory.modes[client.appID], true, "Disabling memory must retain the stored choice")
    memory.enabled = true
    controller.deactivateServer(client)
    controller.activateServer(client)
    XCTAssertTrue(controller.engineSession?.option(.asciiMode) == true)
    memory.forget(client.appID)
    controller.deactivateServer(client)
    controller.activateServer(client)
    XCTAssertFalse(controller.engineSession?.option(.asciiMode) ?? true, "Forget restores the initial mode")
    try type("nihao ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "你好")

    // Exercise the complete settings production path, including live and background controllers.
    clear(client)
    try type("nihao", into: controller, client: client)
    let previousPageSize = OwlKeyboardPreferences.pageSize
    defer { OwlKeyboardPreferences.pageSize = previousPageSize }
    let previousSession = try XCTUnwrap(controller.engineSession)
    OwlKeyboardPreferences.pageSize = 3
    let applied = try delegate.runtime.applyKeyboardSettings(.config)
    XCTAssertTrue(applied.succeeded)
    XCTAssertTrue(previousSession.isValid, "A composing session remains live until idle")
    XCTAssertTrue(controller.engineSession === previousSession)
    XCTAssertEqual(controller.engineSession?.input(), "nihao", "Applying settings retains in-flight composition")
    try type(" ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "你好", "The original composition must still commit normally")
    XCTAssertFalse(delegate.runtime.applyPendingLiveSessionRefreshIfIdle(), "No refresh stays queued after commit")
    XCTAssertFalse(previousSession.isValid, "The idle boundary replaces the old session")
    XCTAssertEqual(controller.engineSession?.composition()?.pageSize, 3, "The refreshed engine reads saved settings")
    XCTAssertFalse(second.engineSession?.isValid == true, "Background sessions wait for their next activation")

    // The settings scheme picker must preserve the same composition, not select the new
    // schema before the configuration's idle refresh has a chance to defer.
    clear(client)
    try type("nihao", into: controller, client: client)
    let selectionSession = try XCTUnwrap(controller.engineSession)
    OwlKeyboardSettings.live.selectInputMethod(.doublePinyin, applyConfig: {
      do { _ = try delegate.runtime.applyKeyboardSettings(.config) }
      catch { XCTFail("Applying settings failed: \(error)") }
    }, onSelectSchema: { delegate.selectSettingsSchema($0) })
    XCTAssertEqual(selectionSession.input(), "nihao", "Changing the scheme must preserve the active composition")
    XCTAssertEqual(selectionSession.status()?.schemaId, "rime_ice")
    try type(" ", into: controller, client: client)
    XCTAssertEqual(client.text.string, "你好")
    XCTAssertFalse(delegate.runtime.applyPendingLiveSessionRefreshIfIdle())
    XCTAssertEqual(controller.engineSession?.status()?.schemaId, OwlKeyboardPreferences.preferredSchemaID)
  }

  @MainActor
  private func useWubiPreferences() -> () -> Void {
    let defaults = OwlDefaults.standard
    let keys = ["OwlKeyboardInputMethod", "OwlKeyboardWubiScheme"]
    let saved = keys.map { defaults.object(forKey: $0) }
    OwlKeyboardPreferences.inputMethod = .wubi
    OwlKeyboardPreferences.wubiScheme = .jidian86
    return {
      for (key, value) in zip(keys, saved) {
        if let value { defaults.set(value, forKey: key) } else { defaults.removeObject(forKey: key) }
      }
    }
  }

  @MainActor
  private func assertFactoryPairingOff(_ controller: OwlInputController, client: HabitsTextClient) throws {
    XCTAssertFalse(OwlKeyboardPreferences.autoPairBrackets)
    XCTAssertTrue(controller.handle(try key("(", code: 25, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（")
    XCTAssertFalse(client.text.hasMarkedText())
    XCTAssertTrue(controller.handle(try key("\"", code: 39, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（“")
    XCTAssertFalse(client.text.hasMarkedText())
    XCTAssertTrue(controller.handle(try key("\"", code: 39, flags: .shift), client: client))
    XCTAssertEqual(client.text.string, "（“”", "unpaired quotes retain normal engine alternation")
    XCTAssertFalse(client.text.hasMarkedText())
    clear(client)
  }

  private func clear(_ client: HabitsTextClient) {
    client.text.string = ""
    client.text.didChangeText()
  }

  private func key(_ text: String, code: UInt16, flags: NSEvent.ModifierFlags = []) throws -> NSEvent {
    try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
      windowNumber: 0, context: nil, characters: text, charactersIgnoringModifiers: text,
      isARepeat: false, keyCode: code))
  }

  @MainActor
  func testSessionLifecycleEmitsNoOptionNotificationsWhileInteractiveTogglesEmitOnce() throws {
    let engine = NotificationProbingEngine()
    var notifications: [(type: String, value: String?)] = []
    engine.setNotificationHandler { _, type, value in
      notifications.append((type, value))
    }

    let delegate = NSApp.owlAppDelegate
    let savedEngine = delegate.runtime.engine
    let savedMethod = OwlKeyboardPreferences.inputMethod
    let savedAscii = OwlKeyboardPreferences.defaultAsciiMode
    let savedFullShape = OwlKeyboardPreferences.defaultFullShape
    let savedTraditional = OwlKeyboardPreferences.traditionalOutput
    let savedEmoji = OwlEmojiPreferences.candidateEmojiEnabled
    delegate.runtime.engine = engine
    OwlKeyboardPreferences.inputMethod = .pinyin
    OwlKeyboardPreferences.defaultAsciiMode = true
    OwlKeyboardPreferences.defaultFullShape = true
    OwlKeyboardPreferences.traditionalOutput = true
    OwlEmojiPreferences.candidateEmojiEnabled = true
    defer {
      delegate.runtime.engine = savedEngine
      OwlKeyboardPreferences.inputMethod = savedMethod
      OwlKeyboardPreferences.defaultAsciiMode = savedAscii
      OwlKeyboardPreferences.defaultFullShape = savedFullShape
      OwlKeyboardPreferences.traditionalOutput = savedTraditional
      OwlEmojiPreferences.candidateEmojiEnabled = savedEmoji
    }

    let client = HabitsTextClient()
    client.appID = "com.owltype.test.notify.\(UUID().uuidString)"
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession(); delegate.owlPanel?.hidePanel() }
    controller.client = client
    controller.activateServer(client)
    controller.engineUpdate()

    let styleFlags = delegate.runtime.styleFlags
    controller.engineSession?.setOption(.linear, !styleFlags.linear, notify: false)
    controller.engineSession?.setOption(.vertical, !styleFlags.vertical, notify: false)
    _ = controller.processKey(UInt32(XK_a), modifiers: 0)
    XCTAssertEqual(controller.engineSession?.option(.linear), styleFlags.linear)
    XCTAssertEqual(controller.engineSession?.option(.vertical), styleFlags.vertical)

    XCTAssertTrue(
      notifications.isEmpty,
      "createSession, activateServer, initial engineUpdate, and layout sync must emit no notifications, got \(notifications)"
    )

    controller.toggleASCIIModeFromMenu()
    XCTAssertEqual(notifications.count, 1)
    XCTAssertEqual(notifications.first?.type, "option")
    XCTAssertEqual(notifications.first?.value, "!ascii_mode")

    notifications.removeAll()
    controller.toggleTraditionalInputFromMenu()
    XCTAssertEqual(notifications.count, 1)
    XCTAssertEqual(notifications.first?.type, "option")
    XCTAssertEqual(notifications.first?.value, "!traditional")

    notifications.removeAll()
    controller.toggleTraditionalInputFromMenu()
    XCTAssertEqual(notifications.count, 1)
    XCTAssertEqual(notifications.first?.type, "option")
    XCTAssertEqual(notifications.first?.value, "traditional")
  }

  @MainActor
  private func type(_ text: String, into controller: OwlInputController, client: HabitsTextClient) throws {
    for character in text {
      XCTAssertTrue(controller.handle(try key(String(character), code: character == " " ? 49 : 0), client: client))
    }
  }
}

/// A native text view behind the IMK client protocol; shared by the fake-driven controller tests.
final class HabitsTextClient: NSObject, IMKTextInput {
  let text = OwlPracticeTextView(frame: NSRect(x: 0, y: 0, width: 500, height: 100))
  var appID = "com.owltype.test.habits"
  var exposesText = true
  override init() { super.init(); text.sourceIsOwl = { true } }
  func insertText(_ string: Any!, replacementRange: NSRange) { text.insertText(string as Any, replacementRange: replacementRange) }
  func setMarkedText(_ string: Any!, selectionRange: NSRange, replacementRange: NSRange) {
    text.setMarkedText(string as Any, selectedRange: selectionRange, replacementRange: replacementRange)
  }
  var selectedRangeCallCount = 0
  var attributedSubstringCallCount = 0
  func selectedRange() -> NSRange {
    selectedRangeCallCount += 1
    return exposesText ? text.selectedRange() : NSRange(location: NSNotFound, length: 0)
  }
  func markedRange() -> NSRange { text.markedRange() }
  func attributedSubstring(from range: NSRange) -> NSAttributedString! {
    attributedSubstringCallCount += 1
    guard exposesText, range.location != NSNotFound, NSMaxRange(range) <= text.string.utf16.count else { return nil }
    return text.textStorage?.attributedSubstring(from: range)
  }
  func length() -> Int { text.string.utf16.count }
  func characterIndex(for point: NSPoint, tracking mappingMode: IMKLocationToOffsetMappingMode,
                      inMarkedRange: UnsafeMutablePointer<ObjCBool>!) -> Int { 0 }
  func attributes(forCharacterIndex index: Int, lineHeightRectangle lineRect: UnsafeMutablePointer<NSRect>!) -> [AnyHashable: Any]! {
    lineRect?.pointee = NSRect(x: 100, y: 200, width: 1, height: 20)
    return [:]
  }
  func validAttributesForMarkedText() -> [Any]! { [] }
  func overrideKeyboard(withKeyboardNamed name: String!) {}
  func selectMode(_ modeIdentifier: String!) {}
  func supportsUnicode() -> Bool { true }
  func bundleIdentifier() -> String! { appID }
  func windowLevel() -> CGWindowLevel { 0 }
  func supportsProperty(_ property: TSMDocumentPropertyTag) -> Bool { false }
  func uniqueClientIdentifierString() -> String! { appID }
  func string(from range: NSRange, actualRange: NSRangePointer!) -> String! {
    actualRange?.pointee = range
    return (text.string as NSString).substring(with: range)
  }
  func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer!) -> NSRect {
    actualRange?.pointee = range
    return NSRect(x: 100, y: 200, width: 1, height: 20)
  }
}

private final class NotificationProbingSession: OwlRustSession {
  private var valid = true
  private var schemaID = "rime_ice"

  override var isValid: Bool { valid }

  override func selectSchema(_ id: String) -> Bool {
    schemaID = id
    return true
  }

  override func status() -> EngineStatus? {
    guard valid else { return nil }
    return EngineStatus(
      schemaId: schemaID,
      isASCIIMode: option(.asciiMode),
      isASCIIPunct: option(.asciiPunct),
      isFullShape: option(.fullShape)
    )
  }

  override func destroy() {
    valid = false
    super.destroy()
  }
}

private final class NotificationProbingEngine: OwlRustEngine {
  private var nextID: UInt64 = 1

  init() {
    super.init(sharedSupportURL: nil, userDataURL: nil)
  }

  override func createSession() -> OwlRustSession {
    let id = nextID
    nextID += 1
    return NotificationProbingSession(sessionID: id, handle: nil, ownerEngine: self)
  }
}
