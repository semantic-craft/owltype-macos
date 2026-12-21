import AppKit
import XCTest
@testable import Owltype

@MainActor
final class OwlDynamicAutomaticTests: XCTestCase {
  private func entry(_ body: String, mode: OwlTemplateEntry.ExpansionMode = .immediate) -> OwlTemplateEntry {
    var entry = OwlTemplateEntry(title: "合成动态自动模板", body: body)
    entry.bodyType = .template
    entry.trigger = ";;dynamic"
    entry.invocationMode = .automatic
    entry.expansionMode = mode
    return entry
  }

  /// Drive the production recognizer, preserving exactly the text that reached its mark branch.
  private func source(_ entry: OwlTemplateEntry, delimiter: String? = nil) throws -> OwlAutomaticExpansionInvocationSource {
    let runtime = try automaticRuntime(entries: [entry])
    let recognizer = OwlAutomaticExpansionRecognizer(runtime: runtime)
    var marked = ""
    var terminal: OwlAutomaticExpansionRecognizer.Step?
    let characters = Array(entry.trigger ?? "").map(String.init) + (delimiter.map { [$0] } ?? [])
    for text in characters {
      let step = recognizer.consume(.text(text))
      switch step {
      case .mark(let text): marked = text
      case .invoke: terminal = step
      default: XCTFail("unexpected recognition result: \(step)")
      }
    }
    XCTAssertFalse(recognizer.isRecognizing)
    let match = try XCTUnwrap(terminal?.source)
    XCTAssertEqual(match.markedText, marked)
    return match
  }

  private func context(_ clipboard: String = "中😀e\u{301}") -> OwlTemplateEngine.FrozenContext {
    .init(clipboard: .text(clipboard), temporal: .init(date: Date(timeIntervalSince1970: 0),
      timeZone: TimeZone(secondsFromGMT: 0)!, locale: Locale(identifier: "en_US_POSIX"),
      calendar: Calendar(identifier: .gregorian)))
  }

  func testImmediateSourcePreservesTerminalCharacterThatWasNeverMarked() throws {
    let source = try source(entry("{clipboard}"))
    XCTAssertEqual(source.originalInput, ";;dynamic")
    XCTAssertEqual(source.markedText, ";;dynami")
    XCTAssertEqual(source.trailingText, "")
  }

  func testAllDelimitersRemainRecoverableEvenWhenSuccessfulResultDropsThem() throws {
    for delimiter in [" ", "\t", "\n", ",", ".", "?", "!", ":", "，", "。", "？", "！", "："] {
      for mode in [OwlTemplateEntry.ExpansionMode.delimiterKeep, .delimiterDrop] {
        let source = try source(entry("{clipboard}", mode: mode), delimiter: delimiter)
        XCTAssertEqual(source.originalInput, ";;dynamic" + delimiter)
        XCTAssertEqual(source.markedText, ";;dynamic")
        XCTAssertEqual(source.trailingText, mode == .delimiterKeep ? delimiter : "")
      }
    }
  }

  func testPendingDynamicTemplatesNeverMatchEvenWithAutomaticFlag() throws {
    var pending = entry("{clipboard}{date}{argument name=purpose}")
    pending.reviewState = .pending
    let runtime = try automaticRuntime(entries: [pending])
    XCTAssertTrue(runtime.index.isEmpty)
    let recognizer = OwlAutomaticExpansionRecognizer(runtime: runtime)
    for text in ";;dynamic" {
      XCTAssertEqual(recognizer.consume(.text(String(text))), .passThrough)
    }
    XCTAssertFalse(recognizer.isRecognizing)
  }

  func testInvalidDynamicPublishDoesNotReplaceWorkingIndex() throws {
    let runtime = OwlAutomaticExpansionRuntime()
    try runtime.publish(entries: [entry("{clipboard}")], enabled: true, disabledBundleIDs: [])
    let revision = runtime.revision
    XCTAssertThrowsError(try runtime.publish(entries: [entry("{date format=}")], enabled: true, disabledBundleIDs: []))
    XCTAssertEqual(runtime.revision, revision)
    XCTAssertTrue(runtime.allows(bundleID: "synthetic.host"))
  }

  func testDynamicTemplatesKeepExactDuplicateAndPrefixConflictRules() throws {
    let short = entry("{clipboard}")
    var longer = entry("{date}")
    longer.trigger = ";;dynamic_more"
    XCTAssertThrowsError(try automaticRuntime(entries: [short, longer]))
    XCTAssertThrowsError(try automaticRuntime(entries: [longer, short]))
    XCTAssertThrowsError(try automaticRuntime(entries: [short, short]))
    var delimited = short
    delimited.expansionMode = .delimiterDrop
    XCTAssertNoThrow(try automaticRuntime(entries: [delimited, longer]))
    XCTAssertNoThrow(try automaticRuntime(entries: [longer, delimited]))
  }

  func testCompleteMatchFreezesOnceAndUsesSameInvocationForPreviewAndConfirmation() throws {
    for mode in [OwlTemplateEntry.ExpansionMode.immediate, .delimiterKeep, .delimiterDrop] {
      let entry = entry("{date format=yyyy-MM-dd}|{clipboard}|{argument name=purpose}|{clipboard}", mode: mode)
      let runtime = try automaticRuntime(entries: [entry])
      let recognizer = OwlAutomaticExpansionRecognizer(runtime: runtime)
      var reads = 0
      var requested: Set<OwlTemplateEngine.Requirement> = []
      var captured = context()
      var invocation: OwlTemplateInvocation?
      var marked = ""
      var delivered: [OwlTemplateInvocation.Result] = []
      var copies = 0
      for text in ";;dynami" {
        guard case .mark(let next) = recognizer.consume(.text(String(text))) else {
          return XCTFail("partial trigger must remain marked")
        }
        marked = next
      }
      XCTAssertNil(invocation)
      XCTAssertEqual(reads, 0)
      var step = recognizer.consume(.text("c"))
      if mode != .immediate {
        guard case .mark(let next) = step else { return XCTFail("delimiter mode must wait") }
        marked = next
        XCTAssertEqual(reads, 0)
        step = recognizer.consume(.text("\n"))
      }
      let source = try XCTUnwrap(step.source)
      XCTAssertEqual(source.markedText, marked)
      invocation = OwlTemplateInvocation(content: .template(source.entry),
        broker: OwlPanelInsertionBroker(pasteboardWrite: { _ in copies += 1; return true }),
        deliver: { delivered.append($0); return .attemptedUnverified }, trailingText: source.trailingText,
        captureContext: { requirements in reads += 1; requested = requirements; return captured })
      let call = try XCTUnwrap(invocation)
      var shown: OwlTemplateInvocation?
      call.start { shown = $0 }
      XCTAssertTrue(shown === call)
      XCTAssertEqual(reads, 1)
      XCTAssertEqual(requested, [.clipboard, .temporal])
      XCTAssertTrue(delivered.isEmpty)
      XCTAssertFalse(call.confirm(values: [:]))
      let values = ["n:purpose": "解释"]
      let evaluation = call.evaluate(values: values)
      XCTAssertEqual(evaluation.previewText, "1970-01-01|中😀e\u{301}|解释|中😀e\u{301}" + source.trailingText)
      captured = context("外部已变更")
      let updatedEvaluation = call.evaluate(values: values)
      XCTAssertEqual(updatedEvaluation.previewText, evaluation.previewText)
      XCTAssertEqual(updatedEvaluation.cursorOffset, evaluation.cursorOffset)
      XCTAssertEqual(updatedEvaluation.missingKeys, evaluation.missingKeys)
      let preview = OwlTemplateInvocation.Result(text: evaluation.previewText, cursorOffset: evaluation.cursorOffset)
      XCTAssertTrue(call.confirm(values: values))
      XCTAssertEqual(delivered, [preview])
      XCTAssertEqual(call.retainedResult, preview)
      XCTAssertEqual(reads, 1)
      XCTAssertEqual(copies, 0)
      XCTAssertFalse(call.confirm(values: values))
      call.cancel()
      XCTAssertEqual(delivered, [preview])
    }
  }

  func testReadyDynamicMatchDoesNotOpenParameterWindowOrReadUnusedContext() throws {
    for body in ["{clipboard}", "{date format=yyyy-MM-dd}", "普通{unknown}示例"] {
      let source = try source(entry(body))
      var requests: [Set<OwlTemplateEngine.Requirement>] = []
      var delivered: [String] = []
      var shown = 0
      let call = OwlTemplateInvocation(content: .template(source.entry), broker: OwlPanelInsertionBroker(),
        deliver: { delivered.append($0.text); return .confirmed }, trailingText: source.trailingText,
        captureContext: { requests.append($0); return self.context() })
      call.start { _ in shown += 1 }
      if body.contains("unknown") {
        XCTAssertEqual(shown, 1, "warnings still require UI and original-input preparation")
        XCTAssertTrue(requests.isEmpty)
        XCTAssertTrue(delivered.isEmpty)
      } else {
        XCTAssertEqual(shown, 0)
        XCTAssertEqual(delivered.count, 1)
        XCTAssertEqual(requests, [body.contains("clipboard") ? [.clipboard] : [.temporal]])
      }
    }
  }

  func testInvocationCannotReviveAfterAppModePolicyOrEntryChange() throws {
    let item = entry("{clipboard}")
    let engine = FakeEngineSession(input: "")
    for change in ["app", "ascii", "schema", "policy", "entry"] {
      let runtime = try automaticRuntime(entries: [item])
      let recognizer = OwlAutomaticExpansionRecognizer(runtime: runtime)
      var step = OwlAutomaticExpansionRecognizer.Step.passThrough
      for char in ";;dynamic" { step = recognizer.consume(.text(String(char))) }
      let match = try XCTUnwrap(step.source)
      func valid(_ app: String = "test.host", schema: String = "rime_ice") -> Bool {
        match.isValid(engine: engine, schema: schema, bundleID: app)
      }
      try runtime.publish(entries: [item, OwlTemplateEntry(title: "other", body: "other")], enabled: true, disabledBundleIDs: [])
      XCTAssertTrue(match.isValid(engine: engine, schema: "rime_ice", bundleID: nil))
      XCTAssertTrue(valid())
      switch change {
      case "app": XCTAssertFalse(valid("another.host"))
      case "ascii":
        engine.setOption(.asciiMode, true)
        XCTAssertFalse(valid())
        engine.setOption(.asciiMode, false)
      case "schema": XCTAssertFalse(valid(schema: "wubi86"))
      case "policy": try runtime.publish(entries: [item], enabled: true, disabledBundleIDs: ["TEST.HOST"])
      default:
        var edited = item
        edited.body = "{date}"
        try runtime.publish(entries: [edited], enabled: true, disabledBundleIDs: [])
      }
      try runtime.publish(entries: [item], enabled: true, disabledBundleIDs: [])
      XCTAssertFalse(valid(), change)
    }
  }

  func testLiveInvocationWithUnverifiedHostDeliveryRetainsResultAndCopiesOnDemand() throws {
    let controller = try XCTUnwrap(OwlInputController(server: nil, delegate: nil, client: nil))
    defer { controller.destroySession() }
    let client = HabitsTextClient()
    client.appID = "test.host"
    controller.client = client
    let engine = FakeEngineSession(input: "", optionState: [.asciiMode: true])
    let match = try source(entry("{argument name=purpose}", mode: .delimiterKeep), delimiter: " ")
    let delivery = OwlTemplateHostDelivery(controller: controller, client: client,
      boundApplication: .current, environment: .init(hostApp: .init(bundleIdentifier: client.appID),
        preeditAutomaticValidity: { match.isValid(engine: engine, schema: "rime_ice", bundleID: client.appID) },
        privacy: { OwlClientPrivacyState() }, paste: { _ in XCTFail("Stale match must not paste"); return false }))
    var copies: [String] = []
    let broker = OwlPanelInsertionBroker(
      captureFrontmost: { nil },
      pasteboardWrite: { copies.append($0); return true },
      schedule: { _, action in action() }
    )
    var presented = 0; var finished = 0
    let call = OwlTemplateInvocation(
      content: .template(match.entry),
      broker: broker,
      delivery: delivery,
      trailingText: match.trailingText,
      onFinish: { finished += 1 },
      captureContext: { _ in self.context() }
    )

    call.start { _ in presented += 1 }
    XCTAssertEqual(presented, 1)
    XCTAssertTrue(call.confirm(values: ["n:purpose": "result"]))
    XCTAssertEqual(call.outcome, .notAttempted(.targetChanged))
    XCTAssertEqual(call.retainedResult, .init(text: "result ", cursorOffset: nil))
    XCTAssertEqual(client.text.string, "")
    XCTAssertTrue(copies.isEmpty)
    XCTAssertTrue(call.copyResult())
    XCTAssertEqual(copies, ["result "])
    XCTAssertEqual(finished, 1)
    call.cancel()
    XCTAssertEqual(finished, 1)
  }

  func testInvocationExternalTransitionBlocksDeliveryWhileVerifiedRoundTripSucceeds() throws {
    for restoreAllowed in [false, true] {
      var writes = 0; var finishes = 0
      let broker = OwlPanelInsertionBroker(
        captureFrontmost: { .init(restore: {}, isRestored: { restoreAllowed }) },
        pasteboardWrite: { _ in true },
        schedule: { _, action in action() }
      )
      let call = OwlTemplateInvocation(
        content: .template(entry("{argument name=purpose}")),
        broker: broker,
        deliver: { _ in writes += 1; return .confirmed },
        isHostReady: { restoreAllowed },
        mayRestoreFocus: { restoreAllowed },
        onFinish: { finishes += 1 },
        captureContext: { _ in self.context() }
      )
      call.start { _ in }
      XCTAssertTrue(call.confirm(values: ["n:purpose": "result"]))
      if restoreAllowed {
        XCTAssertEqual(writes, 1)
        XCTAssertEqual(call.outcome, .confirmed)
      } else {
        XCTAssertEqual(writes, 0)
        XCTAssertEqual(call.outcome, .notAttempted(.targetChanged))
        XCTAssertEqual(call.retainedResult?.text, "result")
      }
      XCTAssertEqual(finishes, 1)
    }
  }
}
