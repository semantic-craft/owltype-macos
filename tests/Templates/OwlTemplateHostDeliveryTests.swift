import XCTest
import ApplicationServices
@testable import Owltype

@MainActor
final class OwlTemplateHostDeliveryTests: OwlControllerTestCase {
  func testInvocationPreparationRunsOnlyForEditablePresentationAndFinishesOnce() {
    var prepares = 0; var finishes = 0; var writes = 0
    var entry = OwlTemplateEntry(title: "参数", body: "{argument name=x}{cursor}尾")
    entry.bodyType = .template
    let invocation = OwlTemplateInvocation(content: .template(entry), broker: OwlPanelInsertionBroker(),
      deliver: { _ in writes += 1; return .confirmed },
      preparePresentation: { prepares += 1; return .originalAttemptedUnverified }, onFinish: { finishes += 1 })
    invocation.start { _ in }
    invocation.start { _ in XCTFail("twice") }
    XCTAssertEqual(prepares, 1)
    XCTAssertTrue(invocation.confirm(values: ["n:x": "值"]))
    XCTAssertEqual(invocation.outcome, .originalPreservationUnverified)
    XCTAssertEqual(invocation.retainedResult, .init(text: "值尾", cursorOffset: 1))
    XCTAssertEqual(writes, 0); XCTAssertEqual(prepares, 1); XCTAssertEqual(finishes, 1)
    invocation.cancel()
    XCTAssertEqual(finishes, 1)
  }

  // #331: after a template window the host field came back through a new IMK controller, while
  // delivery still compared against the old controller's client and timed out as focusNotRestored.
  func testDeliveryRebindsToTheSessionActivatedForTheSameApplication() throws {
    let old = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    let new = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { old.destroySession(); new.destroySession() }
    let captured = HabitsTextClient(); captured.appID = "com.apple.TextEdit"
    let returned = HabitsTextClient(); returned.appID = "com.apple.TextEdit"
    old.client = captured
    XCTAssertNil(OwlTemplateHostDelivery.rebindTarget(controller: old, client: captured, activated: new,
      bundleID: "com.apple.TextEdit"), "a captured session that is still live is kept")
    old.client = nil
    new.client = returned
    XCTAssertTrue(OwlTemplateHostDelivery.rebindTarget(controller: old, client: captured, activated: new,
      bundleID: "com.apple.TextEdit") === new)
    XCTAssertTrue(OwlTemplateHostDelivery.rebindTarget(controller: nil, client: nil, activated: new,
      bundleID: "com.apple.TextEdit") === new, "a released capture still finds the returned field")
    XCTAssertNil(OwlTemplateHostDelivery.rebindTarget(controller: old, client: captured, activated: new,
      bundleID: "com.google.Chrome"), "never another application's session")
    new.client = nil
    XCTAssertNil(OwlTemplateHostDelivery.rebindTarget(controller: old, client: captured, activated: new,
      bundleID: "com.apple.TextEdit"), "never a deactivated session")
  }

  /// 2026-10-29 live (candidate dfbf8d6, TextEdit): candidate and automatic invocations refused with
  /// unverifiableTarget because the field was read inside the key event, while the host could not answer.
  func testFieldUnreadableDuringKeyEventIsReadAfterIt() {
    var reads = [nil, "field"] as [String?]
    var scheduled: [() -> Void] = []
    var stored: [String] = []
    OwlTemplateHostDelivery.captureOutsideKeyEvent({ reads.removeFirst() }, schedule: { scheduled.append($0) }) {
      stored.append($0)
    }
    XCTAssertEqual(stored, [], "nothing captured while the host is blocked")
    XCTAssertEqual(scheduled.count, 1)
    scheduled.removeFirst()()
    XCTAssertEqual(stored, ["field"])

    var direct: [String] = []
    OwlTemplateHostDelivery.captureOutsideKeyEvent({ "field" }, schedule: { _ in XCTFail("a readable field is not read twice") }) {
      direct.append($0)
    }
    XCTAssertEqual(direct, ["field"])

    var keyEventReads = 0
    OwlTemplateHostDelivery.captureOutsideKeyEvent({ keyEventReads += 1; return "field" },
      deferRead: true, schedule: { scheduled.append($0) }, store: { _ in })
    XCTAssertEqual(keyEventReads, 0, "ordinary key handling never probes AX synchronously")
    scheduled.removeFirst()()
    XCTAssertEqual(keyEventReads, 1)
  }

  func testFieldCaptureRejectsGenerationChangesDuringRead() throws {
    let app = try runningHost()
    let field = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
    for generation in [\OwlInputController.hostEventGeneration, \OwlInputController.templateHostGeneration] {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      defer { controller.destroySession() }
      let delivery = OwlTemplateHostDelivery(controller: controller, client: nil, boundApplication: app,
        environment: .init(hostApp: .init(bundleIdentifier: "com.google.Chrome"),
          focusedField: { _ in
            controller[keyPath: generation] &+= 1
            return field
          }, privacy: { OwlClientPrivacyState() },
          paste: { _ in XCTFail("Do not write after a reentrant field change"); return false }))
      var result: OwlTemplateDeliveryOutcome?
      delivery.deliver(.init(text: "snippet")) { result = $0 }
      XCTAssertEqual(result, .notAttempted(.targetChanged))
    }
  }

  func testActivationRegistryFollowsIMKActivation() throws {
    let first = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    let second = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { first.destroySession(); second.destroySession() }
    let client = HabitsTextClient()
    let runtime = NSApp.owlAppDelegate.runtime
    first.activateServer(client)
    XCTAssertTrue(runtime.activatedInputController === first)
    first.deactivateServer(client)
    second.activateServer(client)
    XCTAssertTrue(runtime.activatedInputController === second)
    first.deactivateServer(client)
    XCTAssertTrue(runtime.activatedInputController === second, "a stale deactivation keeps the live session")
    second.deactivateServer(client)
    XCTAssertNil(runtime.activatedInputController)
  }

  // #331: a template candidate left its code as marked text; the parameter window took focus and
  // TextEdit committed the raw `Kyshx` into the document.
  func testTemplateCandidateClearsHostMarkedTextBeforeAnyWindow() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    controller.destroySession()
    defer { controller.destroySession(); NSApp.owlAppDelegate.owlPanel?.hidePanel() }
    let session = FakeEngineSession(pendingCommit: OwlTemplateStore.candidatePrefix + UUID().uuidString + "]验收")
    controller.engineSession = session
    let client = HabitsTextClient(); client.appID = "com.apple.TextEdit"
    controller.client = client
    controller.show(preedit: "Kyshx", selRange: NSRange(location: 0, length: 0), caretPos: 5)
    XCTAssertTrue(client.text.hasMarkedText())
    controller.consumeCommittedText()
    XCTAssertFalse(client.text.hasMarkedText())
    XCTAssertEqual(client.text.string, "", "the raw code never reaches the document")
  }

  func testLiveDeliveryEntrypointsRefuseUnverifiedHostWithoutWrites() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient(); client.appID = "com.apple.TextEdit"
    let delivery = OwlTemplateHostDelivery(controller: controller, client: client, boundApplication: .current)

    let first = expectation(description: "first deliver")
    delivery.deliver(.init(text: "结果", cursorOffset: 1)) { outcome in
      XCTAssertEqual(outcome, .notAttempted(.missingHost))
      first.fulfill()
    }
    wait(for: [first], timeout: 2)

    let second = expectation(description: "second deliver")
    delivery.deliver(.init(text: "重复")) { outcome in
      XCTAssertEqual(outcome, .notAttempted(.missingHost))
      second.fulfill()
    }
    wait(for: [second], timeout: 2)
    XCTAssertEqual(client.text.string, "")
  }

  func testDelayedNativeHostWaitsForRebindBeforeFallingBackOnce() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    var pasted: [String] = []
    let delivery = OwlTemplateHostDelivery(controller: controller, client: nil, boundApplication: .current,
      environment: .init(hostApp: .init(bundleIdentifier: "com.example.native"),
        privacy: { .init() }, paste: { pasted.append($0); return true }, pasteSettle: { $0() }))
    delivery.endImmediateDelivery()
    for _ in 0..<6 { XCTAssertFalse(delivery.isReadyForDelivery()) }
    XCTAssertTrue(delivery.isReadyForDelivery())
    delivery.deliver(.init(text: "正文")) { XCTAssertEqual($0, .confirmed) }
    delivery.deliver(.init(text: "重复")) { XCTAssertEqual($0, .notAttempted(.targetChanged)) }
    XCTAssertEqual(pasted, ["正文"])
  }

  func testPanelDeliveryToElectronAndWebViewSucceedsViaLosslessPasteFallback() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.microsoft.VSCode"
    var pasted: [String] = []
    let delivery = OwlTemplateHostDelivery(
      controller: controller,
      client: client,
      boundApplication: .current,
      environment: .init(
        hostApp: .init(bundleIdentifier: "com.microsoft.VSCode", isActive: { true }),
        focusedField: { _ in nil },
        privacy: { OwlClientPrivacyState() },
        paste: { pasted.append($0); return true },
        pasteSettle: { $0() }
      )
    )
    delivery.endImmediateDelivery()
    XCTAssertTrue(delivery.isReadyForDelivery(), "Electron/WebView host must be ready immediately without AXTextField")

    let first = expectation(description: "paste fallback confirmed")
    delivery.deliver(.init(text: "Electron 面板片段")) { outcome in
      XCTAssertEqual(outcome, .confirmed)
      first.fulfill()
    }
    wait(for: [first], timeout: 2)
    XCTAssertEqual(pasted, ["Electron 面板片段"])

    let second = expectation(description: "second delivery refused")
    delivery.deliver(.init(text: "重复")) { outcome in
      XCTAssertEqual(outcome, .notAttempted(.targetChanged))
      second.fulfill()
    }
    wait(for: [second], timeout: 2)
    XCTAssertEqual(pasted, ["Electron 面板片段"])

    // When paste event posting fails, retain result via .notAttempted(.missingHost).
    let failingDelivery = OwlTemplateHostDelivery(
      controller: controller,
      client: client,
      boundApplication: .current,
      environment: .init(
        hostApp: .init(bundleIdentifier: "com.google.Chrome", isActive: { true }),
        focusedField: { _ in nil },
        privacy: { OwlClientPrivacyState() },
        paste: { _ in false },
        pasteSettle: { $0() }
      )
    )
    failingDelivery.endImmediateDelivery()
    let failed = expectation(description: "paste failure retains copy sheet")
    failingDelivery.deliver(.init(text: "保留文本")) { outcome in
      XCTAssertEqual(outcome, .notAttempted(.missingHost))
      failed.fulfill()
    }
    wait(for: [failed], timeout: 2)
  }

  func testStrictAgentDeliveryRefusesMissingFieldAndDoesNotConfirmWithoutReadback() throws {
    let app = try runningHost()
    let field = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
    for hasField in [false, true] {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      defer { controller.destroySession() }
      let client = HabitsTextClient()
      client.appID = "com.google.Chrome"
      client.exposesText = false
      controller.client = client
      var pasted: [String] = []
      let delivery = OwlTemplateHostDelivery(controller: controller, client: client,
        boundField: hasField ? field : nil, boundApplication: app,
        environment: .init(hostApp: .init(bundleIdentifier: client.appID),
          focusedField: { _ in hasField ? field : nil }, privacy: { OwlClientPrivacyState() },
          paste: { pasted.append($0); return true }, pasteSettle: { $0() }, strictVerifiedDelivery: true))
      delivery.endImmediateDelivery()
      XCTAssertEqual(delivery.isReadyForDelivery(), hasField)
      var outcome: OwlTemplateDeliveryOutcome?
      delivery.deliver(OwlAgentLiveDeliveryHost.deliveryResult("agent text")) { outcome = $0 }
      XCTAssertEqual(outcome, hasField ? .attemptedUnverified : .notAttempted(.unverifiableTarget))
      XCTAssertEqual(client.text.string, hasField ? "agent text" : "")
      XCTAssertTrue(pasted.isEmpty)
    }
  }

  func testPanelDeliveryStrictlyBlocksSecureInputAndPasswordFields() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.microsoft.VSCode"

    for privacy in [
      OwlClientPrivacyState(isSecureInputEnabled: true),
      OwlClientPrivacyState(isPasswordLike: true)
    ] {
      var pasteCalls = 0
      let delivery = OwlTemplateHostDelivery(
        controller: controller,
        client: client,
        boundApplication: .current,
        environment: .init(
          hostApp: .init(bundleIdentifier: "com.microsoft.VSCode", isActive: { true }),
          focusedField: { _ in nil },
          privacy: { privacy },
          paste: { _ in pasteCalls += 1; return true },
          pasteSettle: { $0() }
        )
      )
      delivery.endImmediateDelivery()
      XCTAssertFalse(delivery.isReadyForDelivery())
      let blocked = expectation(description: "secure input blocked")
      delivery.deliver(.init(text: "秘密")) { outcome in
        XCTAssertEqual(outcome, .notAttempted(.secureInput))
        blocked.fulfill()
      }
      wait(for: [blocked], timeout: 2)
      XCTAssertEqual(pasteCalls, 0)
    }
  }

  func testTabbitPanelDeliveryUsesLosslessPasteWithoutIMKInsert() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.tab-browser.Tabbit"
    controller.client = client
    var pasted: [String] = []
    let delivery = OwlTemplateHostDelivery(controller: controller, client: client, boundApplication: .current,
      environment: .init(hostApp: .init(bundleIdentifier: client.appID), privacy: { OwlClientPrivacyState() },
        paste: { pasted.append($0); return true }, pasteSettle: { $0() }))
    delivery.endImmediateDelivery()
    XCTAssertTrue(delivery.isReadyForDelivery())
    let text = "第一行 🦉\n第二行\t끝"
    delivery.deliver(.init(text: text)) { XCTAssertEqual($0, .confirmed) }
    XCTAssertEqual(pasted, [text])
    XCTAssertEqual(client.text.string, "")
  }

  func testPanelDeliveryToNativeAppKitUsesIMKWhenReboundAndConfirmsWithoutCursor() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.apple.TextEdit"
    controller.client = client
    let delivery = OwlTemplateHostDelivery(
      controller: controller,
      client: client,
      boundApplication: .current,
      environment: .init(
        hostApp: .init(bundleIdentifier: "com.apple.TextEdit", isActive: { true }),
        focusedField: { _ in nil },
        privacy: { OwlClientPrivacyState() },
        paste: { _ in XCTFail("Rebound AppKit IMK client must not fall back to paste"); return false },
        pasteSettle: { $0() }
      )
    )
    delivery.endImmediateDelivery()
    XCTAssertTrue(delivery.isReadyForDelivery())

    let done = expectation(description: "AppKit IMK confirmed")
    delivery.deliver(.init(text: "原生插入")) { outcome in
      XCTAssertEqual(outcome, .confirmed)
      done.fulfill()
    }
    wait(for: [done], timeout: 2)
    XCTAssertEqual(client.text.string, "原生插入")
  }

  func testPasteInserterPreservesMultiTypeClipboardAndRespectsChangeCount() throws {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }

    // 1. Multi-type item preservation (string + PNG + custom binary type).
    let customType = NSPasteboard.PasteboardType("org.owltype.test.rich")
    let pngBytes = Data([0x89, 0x50, 0x4E, 0x47])
    let customBytes = Data([1, 2, 3, 4])
    let originalItem = NSPasteboardItem()
    originalItem.setString("原始剪贴板", forType: .string)
    originalItem.setData(pngBytes, forType: .png)
    originalItem.setData(customBytes, forType: customType)
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.writeObjects([originalItem]))

    var pendingRestore: (() -> Void)?
    var seenDuringPaste: String?
    XCTAssertTrue(OwlPasteInserter.paste(
      "注入内容",
      pasteboard: pasteboard,
      preflightPostEvent: { true },
      postKey: {
        seenDuringPaste = pasteboard.string(forType: .string)
        let transient = NSPasteboard.PasteboardType("org.nspasteboard.TransientType")
        XCTAssertEqual(pasteboard.data(forType: transient), Data())
        XCTAssertNotNil(pasteboard.string(forType: .init("im.owltype.transient-paste")))
        XCTAssertEqual(pasteboard.pasteboardItems?.count, 1)
        return true
      },
      scheduleRestore: { pendingRestore = $0 }
    ))
    XCTAssertEqual(seenDuringPaste, "注入内容")
    try XCTUnwrap(pendingRestore)()
    XCTAssertEqual(pasteboard.string(forType: .string), "原始剪贴板")
    XCTAssertEqual(pasteboard.data(forType: .png), pngBytes)
    XCTAssertEqual(pasteboard.data(forType: customType), customBytes)

    // 2. Respects changeCount: newer user copy is NOT overwritten on restore.
    pendingRestore = nil
    XCTAssertTrue(OwlPasteInserter.paste(
      "模板文本",
      pasteboard: pasteboard,
      preflightPostEvent: { true },
      postKey: { true },
      scheduleRestore: { pendingRestore = $0 }
    ))
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("用户新复制", forType: .string))
    try XCTUnwrap(pendingRestore)()
    XCTAssertEqual(pasteboard.string(forType: .string), "用户新复制")

    // 3. Originally empty pasteboard is cleared on restore.
    pasteboard.clearContents()
    pendingRestore = nil
    XCTAssertTrue(OwlPasteInserter.paste(
      "临时文本",
      pasteboard: pasteboard,
      preflightPostEvent: { true },
      postKey: { true },
      scheduleRestore: { pendingRestore = $0 }
    ))
    try XCTUnwrap(pendingRestore)()
    XCTAssertTrue(pasteboard.pasteboardItems?.isEmpty ?? true)

    // 4. Failed Cmd+V post restores previous clipboard immediately.
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("保留原值", forType: .string))
    XCTAssertFalse(OwlPasteInserter.paste(
      "失败文本",
      pasteboard: pasteboard,
      preflightPostEvent: { true },
      postKey: { false },
      scheduleRestore: { _ in XCTFail("Failed postKey must not schedule delayed restore") }
    ))
    XCTAssertEqual(pasteboard.string(forType: .string), "保留原值")
  }
}

extension OwlTemplateHostDeliveryTests {
  func testPasteRestoresOriginalItemsWhenWritingTemporaryItemFails() {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    let customType = NSPasteboard.PasteboardType("org.owltype.test.binary")
    let bytes = Data([1, 2, 3])
    let original = NSPasteboardItem()
    XCTAssertTrue(original.setString("original", forType: .string))
    XCTAssertTrue(original.setData(bytes, forType: customType))
    XCTAssertTrue(pasteboard.writeObjects([original]))

    XCTAssertFalse(OwlPasteInserter.paste("transient", pasteboard: pasteboard, preflightPostEvent: { true },
      postKey: { XCTFail("No paste should be posted after a write failure"); return false },
      writeItem: { board, _ in
        XCTAssertNil(board.string(forType: .string))
        return false
      }))
    XCTAssertEqual(pasteboard.string(forType: .string), "original")
    XCTAssertEqual(pasteboard.data(forType: customType), bytes)
  }

  func testUserVisibleClipboardSkipsActiveTransientPasteAndTracksExternalCopy() throws {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("C", forType: .string))
    var restore: (() -> Void)?
    XCTAssertTrue(OwlPasteInserter.paste("A", pasteboard: pasteboard, preflightPostEvent: { true },
      postKey: { true }, scheduleRestore: { restore = $0 }))
    let finish = try XCTUnwrap(restore)
    defer { finish() }

    XCTAssertEqual(pasteboard.string(forType: .string), "A")
    XCTAssertEqual(OwlPasteInserter.userVisibleString(from: pasteboard), "C")
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("X", forType: .string))
    XCTAssertEqual(OwlPasteInserter.userVisibleString(from: pasteboard), "X")
  }

  func testPanelPasteRejectsChangedReadableFieldAndAllowsAnUnreadableField() throws {
    let app = try runningHost()
    let captured = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
    let different = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)

    for (original, current, expected): (OwlTemplateHostDelivery.Field?, OwlTemplateHostDelivery.Field?, OwlTemplateDeliveryOutcome) in [
      (captured, different, .notAttempted(.targetChanged)), (nil, different, .confirmed), (captured, nil, .confirmed)
    ] {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      defer { controller.destroySession() }
      var pasted: [String] = []
      var capturing = true
      let delivery = OwlTemplateHostDelivery(controller: controller, client: nil, boundField: original, boundApplication: app,
        environment: .init(hostApp: .init(bundleIdentifier: "com.microsoft.VSCode"), focusedField: { _ in capturing ? nil : current },
          privacy: { OwlClientPrivacyState() }, paste: { pasted.append($0); return true }, pasteSettle: { $0() }))
      capturing = false
      delivery.endImmediateDelivery()

      let done = expectation(description: "panel paste outcome")
      delivery.deliver(.init(text: "snippet")) { outcome in
        XCTAssertEqual(outcome, expected)
        done.fulfill()
      }
      wait(for: [done], timeout: 2)
      XCTAssertEqual(pasted, expected == .confirmed ? ["snippet"] : [])
    }
  }

  func testOverlappingPastesRestoreOriginalClipboardOrExternalCopy() throws {
    for externalCopy in [false, true] {
      let pasteboard = NSPasteboard.withUniqueName()
      defer { pasteboard.releaseGlobally() }
      pasteboard.clearContents()
      XCTAssertTrue(pasteboard.setString("C", forType: .string))
      var restores: [() -> Void] = []
      XCTAssertTrue(OwlPasteInserter.paste("A", pasteboard: pasteboard, preflightPostEvent: { true },
        postKey: { true }, scheduleRestore: { restores.append($0) }))
      if externalCopy {
        pasteboard.clearContents()
        XCTAssertTrue(pasteboard.setString("X", forType: .string))
      }
      if !externalCopy {
        XCTAssertFalse(OwlPasteInserter.paste("B", pasteboard: pasteboard, preflightPostEvent: { true }, postKey: {
          XCTFail("An owned in-flight paste must block a second key event")
          return true
        }, scheduleRestore: { restores.append($0) }))
        XCTAssertEqual(restores.count, 1)
        XCTAssertEqual(pasteboard.string(forType: .string), "A")
        try XCTUnwrap(restores.first)()
        XCTAssertEqual(pasteboard.string(forType: .string), "C")
      }
      XCTAssertTrue(OwlPasteInserter.paste("B", pasteboard: pasteboard, preflightPostEvent: { true },
        postKey: { true }, scheduleRestore: { restores.append($0) }))
      XCTAssertEqual(restores.count, 2)
      if externalCopy { try XCTUnwrap(restores.first)() }
      XCTAssertEqual(pasteboard.string(forType: .string), "B")
      try XCTUnwrap(restores.last)()
      XCTAssertEqual(pasteboard.string(forType: .string), externalCopy ? "X" : "C")
    }
  }

  func testDeniedPostEventPreflightLeavesClipboardUntouched() {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("original", forType: .string))
    let originalCount = pasteboard.changeCount
    var posted = 0
    var scheduled = 0
    let didPaste = OwlPasteInserter.paste("snippet", pasteboard: pasteboard, preflightPostEvent: { false }, postKey: {
      posted += 1
      return true
    }, scheduleRestore: { _ in scheduled += 1 })
    XCTAssertFalse(didPaste)
    XCTAssertEqual(posted, 0)
    XCTAssertEqual(scheduled, 0)
    XCTAssertEqual(pasteboard.string(forType: .string), "original")
    XCTAssertEqual(pasteboard.changeCount, originalCount)
  }

  func testPasteRechecksTargetAfterWritingAndRestoresWithoutPosting() {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("original", forType: .string))
    var checked = false
    let didPaste = OwlPasteInserter.paste("snippet", pasteboard: pasteboard, preflightPostEvent: { true },
      canPost: {
        checked = true
        XCTAssertEqual(pasteboard.string(forType: .string), "snippet")
        return false
      }, postKey: {
        XCTFail("Target rejected before posting")
        return true
      }, scheduleRestore: { _ in XCTFail("Restore must be immediate") })
    XCTAssertTrue(checked)
    XCTAssertFalse(didPaste)
    XCTAssertEqual(pasteboard.string(forType: .string), "original")
  }

  func testPasteDoesNotPostOrRestoreWhenClipboardIsSupersededDuringTargetCheck() {
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    pasteboard.clearContents()
    XCTAssertTrue(pasteboard.setString("original", forType: .string))
    XCTAssertFalse(OwlPasteInserter.paste("snippet", pasteboard: pasteboard, preflightPostEvent: { true },
      canPost: {
        pasteboard.clearContents()
        XCTAssertTrue(pasteboard.setString("external", forType: .string))
        return true
      }, postKey: {
        XCTFail("Owltype no longer owns the pasteboard")
        return true
      }, scheduleRestore: { _ in XCTFail("Superseded paste must not schedule restore") }))
    XCTAssertEqual(pasteboard.string(forType: .string), "external")
  }

  func testCommandVChecksPermissionAgainAndPostsBothEventsToCapturedPID() {
    let target: pid_t = 12_345
    var destinations: [pid_t?] = []
    var types: [CGEventType] = []
    let record: (CGEvent, pid_t?) -> Void = { event, pid in
      XCTAssertEqual(event.flags, .maskCommand)
      destinations.append(pid)
      types.append(event.type)
    }
    let postToPID: (CGEvent, pid_t) -> Void = { record($0, $1) }
    let postGlobal: (CGEvent) -> Void = { record($0, nil) }
    XCTAssertFalse(OwlPasteInserter.postCommandV(targetPID: target, preflightPostEvent: { false }, postToPID: postToPID, postGlobal: postGlobal))
    XCTAssertTrue(destinations.isEmpty)
    XCTAssertTrue(OwlPasteInserter.postCommandV(targetPID: target, preflightPostEvent: { true }, postToPID: postToPID, postGlobal: postGlobal))
    XCTAssertEqual(destinations, [target, target])
    XCTAssertTrue(OwlPasteInserter.postCommandV(preflightPostEvent: { true }, postToPID: postToPID, postGlobal: postGlobal))
    XCTAssertEqual(destinations, [target, target, nil, nil])
    XCTAssertEqual(types, [.keyDown, .keyUp, .keyDown, .keyUp])
  }

  func testPanelReadinessKeepsFieldMismatchAfterAXBecomesUnreadable() throws {
    let app = try runningHost()
    let original = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
    let other = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    var reads = 0
    let delivery = OwlTemplateHostDelivery(controller: controller, client: nil, boundField: original, boundApplication: app,
      environment: .init(hostApp: .init(bundleIdentifier: "com.google.Chrome"),
        focusedField: { _ in reads += 1; return reads == 1 ? other : nil },
        privacy: { OwlClientPrivacyState() },
        paste: { _ in XCTFail("Paste must not reach a changed field"); return true }, pasteSettle: { $0() }))
    delivery.endImmediateDelivery()
    var polls: [() -> Void] = []
    let broker = OwlPanelInsertionBroker(captureFrontmost: { .init(restore: {}, isRestored: { true }) },
      schedule: { _, poll in polls.append(poll) })
    broker.capture()

    var readiness: [Bool] = []
    var outcome: OwlTemplateDeliveryOutcome?
    broker.restoreAndDeliver(.init(text: "snippet"), host: { delivery.deliver($0, completion: $1) },
      isHostReady: {
        let ready = delivery.isReadyForDelivery()
        readiness.append(ready)
        return ready
      }, isPending: { true }, completion: { outcome = $0 })
    XCTAssertEqual(readiness, [false])
    try XCTUnwrap(polls.first)()
    XCTAssertEqual(reads, 2)
    XCTAssertEqual(readiness, [false, false])
    var index = 1
    while index < polls.count {
      polls[index]()
      index += 1
    }
    XCTAssertEqual(outcome, .notAttempted(.targetChanged))
  }

  func testInvocationCanBeReplacedDuringPasteSettle() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    var settle: (() -> Void)?
    let delivery = OwlTemplateHostDelivery(controller: controller, client: nil, boundApplication: .current,
      environment: .init(hostApp: .init(bundleIdentifier: "com.google.Chrome"),
        privacy: { OwlClientPrivacyState() },
        paste: { _ in XCTFail("Cancelled invocation must never paste"); return true },
        pasteSettle: { settle = $0 }))
    delivery.endImmediateDelivery()
    let broker = OwlPanelInsertionBroker(captureFrontmost: { .init(restore: {}, isRestored: { true }) })
    broker.capture()
    let invocation = OwlTemplateInvocation(content: .plainText("snippet"), broker: broker, delivery: delivery)
    invocation.start { _ in XCTFail("Immediate snippet must not present a sheet") }

    let callback = try XCTUnwrap(settle)
    XCTAssertEqual(invocation.state, .delivering(.init(text: "snippet")))
    invocation.cancel(.replaced)
    XCTAssertEqual(invocation.state, .cancelled(.replaced))
    callback()
    XCTAssertEqual(invocation.state, .cancelled(.replaced))
  }

  func testPreeditCursorCapturesReadableFieldAfterImmediateDeliveryWithoutReadingElectronAX() throws {
    let app = try runningHost()
    let field = OwlTemplateHostDelivery.Field(element: AXUIElementCreateApplication(app.processIdentifier), isSecure: false)
    for bundleID in ["com.apple.TextEdit", "com.microsoft.VSCode", "com.tab-browser.Tabbit"] {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      defer { controller.destroySession() }
      let client = HabitsTextClient()
      client.appID = bundleID
      client.text.string = "pre"
      client.text.setSelectedRange(NSRange(location: 3, length: 0))
      controller.client = client
      controller.isHandlingKeyEvent = true
      var reads = 0
      var cursorTargets: [NSRange] = []
      let delivery = OwlTemplateHostDelivery(controller: controller, client: client, boundApplication: app,
        environment: .init(hostApp: .init(bundleIdentifier: bundleID), preeditAutomaticValidity: { true },
          focusedField: { _ in reads += 1; return field }, privacy: { OwlClientPrivacyState() },
          cursorMove: { captured, target, _, _ in
            XCTAssertTrue(CFEqual(captured.element, field.element))
            cursorTargets.append(target)
            client.text.setSelectedRange(target)
            return true
          }))
      let done = expectation(description: "preedit delivery with cursor")
      let rangeReadable = bundleID == "com.apple.TextEdit"
      delivery.deliver(.init(text: "left-right", cursorOffset: 4)) { outcome in
        XCTAssertEqual(outcome, rangeReadable ? .confirmedWithCursor(.positioned) : .confirmed)
        done.fulfill()
      }
      XCTAssertEqual(reads, 0)
      XCTAssertEqual(client.text.string, "preleft-right")
      delivery.endImmediateDelivery()
      controller.isHandlingKeyEvent = false
      wait(for: [done], timeout: 2)
      XCTAssertEqual(cursorTargets, rangeReadable ? [NSRange(location: 7, length: 0)] : [])
      if !rangeReadable { XCTAssertEqual(reads, 0) }
    }
  }

  func testTabbitPreeditWithoutCursorNeverSchedulesAXRead() throws {
    let app = try runningHost()
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "com.tab-browser.Tabbit"
    controller.client = client
    controller.isHandlingKeyEvent = true
    var scheduledAXReads = 0
    let delivery = OwlTemplateHostDelivery(controller: controller, client: client, boundApplication: app,
      environment: .init(hostApp: .init(bundleIdentifier: client.appID), preeditAutomaticValidity: { true },
        focusedField: { _ in XCTFail("Tabbit preedit must not read AX"); return nil },
        scheduleFieldCapture: { read in
          scheduledAXReads += 1
          DispatchQueue.main.async { read() }
        },
        privacy: { OwlClientPrivacyState() }))
    delivery.deliver(.init(text: "snippet")) { XCTAssertEqual($0, .confirmed) }
    let settled = expectation(description: "field capture finished")
    delivery.endImmediateDelivery { settled.fulfill() }
    controller.isHandlingKeyEvent = false
    withExtendedLifetime(delivery) {
      wait(for: [settled], timeout: 2)
    }
    XCTAssertEqual(scheduledAXReads, 0)
    XCTAssertEqual(client.text.string, "snippet")
  }

  func testTabbitDelayedPreeditCapturesFieldBeforeAcceptingPaste() throws {
    let app = try runningHost()
    let element = AXUIElementCreateApplication(app.processIdentifier)
    let original = OwlTemplateHostDelivery.Field(element: element, isSecure: false)
    let different = OwlTemplateHostDelivery.Field(element: AXUIElementCreateSystemWide(), isSecure: false)
    let secure = OwlTemplateHostDelivery.Field(element: element, isSecure: true)

    for (next, reason): (OwlTemplateHostDelivery.Field, OwlTemplateDeliveryOutcome.Reason) in [
      (different, .targetChanged), (secure, .secureInput)
    ] {
      let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
      defer { controller.destroySession() }
      let client = HabitsTextClient()
      client.appID = "com.tab-browser.Tabbit"
      controller.client = client
      controller.isHandlingKeyEvent = true
      var current = original
      var reads = 0
      var pasted: [String] = []
      let delivery = OwlTemplateHostDelivery(controller: controller, client: client, boundApplication: app,
        environment: .init(hostApp: .init(bundleIdentifier: client.appID), preeditAutomaticValidity: { true },
          focusedField: { _ in
            XCTAssertFalse(controller.isHandlingKeyEvent)
            reads += 1
            return current
          }, privacy: { OwlClientPrivacyState() }, paste: { pasted.append($0); return true }, pasteSettle: { $0() }))
      XCTAssertEqual(reads, 0)
      let ready = expectation(description: "fill sheet can take focus after field capture")
      delivery.endImmediateDelivery {
        XCTAssertEqual(reads, 1)
        current = next
        ready.fulfill()
      }
      XCTAssertEqual(reads, 0)
      controller.isHandlingKeyEvent = false
      wait(for: [ready], timeout: 2)
      var outcome: OwlTemplateDeliveryOutcome?
      delivery.deliver(.init(text: "snippet")) { outcome = $0 }
      XCTAssertEqual(outcome, .notAttempted(reason))
      XCTAssertTrue(pasted.isEmpty)
      XCTAssertEqual(client.text.string, "")
    }
  }

  private func runningHost() throws -> NSRunningApplication {
    try XCTUnwrap(NSWorkspace.shared.runningApplications.first { $0.processIdentifier != ProcessInfo.processInfo.processIdentifier })
  }
}
