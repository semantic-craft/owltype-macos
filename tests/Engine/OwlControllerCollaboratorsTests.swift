import AppKit
import XCTest
@testable import Owltype

@MainActor
final class OwlControllerCollaboratorsTests: XCTestCase {
  func testSupersedingActionAndTeardownCancelCloudWork() async {
    let coordinator = OwlCandidateEnrichmentCoordinator(session: { nil })
    for action in [ { coordinator.runCloud {} }, { coordinator.onKeyAction() }, { coordinator.onTeardown() } ] {
      let observed = expectation(description: "superseded work observes cancellation")
      coordinator.runCloud {
        XCTAssertTrue(Task.isCancelled)
        observed.fulfill()
      }
      // The main actor cannot start the queued operation until this test yields.
      action()
      await fulfillment(of: [observed], timeout: 2)
    }
  }

  func testSettledJobDrainsWithoutRefreshAfterSelection() {
    let previous = OwlExperimentalPreferences.settledRerankEnabled
    OwlExperimentalPreferences.settledRerankEnabled = true
    defer { OwlExperimentalPreferences.settledRerankEnabled = previous }
    let session = FakeEngineSession(sessionID: 8, isValid: true, input: "ni", settledRerankReady: true)
    session.settledRerankStartResult = .init(token: 42, current: true, moved: false, error: nil)
    session.settledRerankPollResults = [.init(pending: false, current: true, moved: true, error: nil)]
    let coordinator = OwlCandidateEnrichmentCoordinator(session: { session }, refreshEngine: { XCTFail("stale") })
    var now: UInt64 = 0
    coordinator.settledRerankNow = { now }
    coordinator.armSettledRerankAfterInput()
    now = 150_000_000
    coordinator.settledRerankDebounceFired()
    coordinator.onKeyAction()
    coordinator.settledRerankPollFired()
    XCTAssertEqual(session.settledRerankPolls.map { $0.token }, [42])
    XCTAssertEqual(session.settledRerankPolls.map { $0.accept }, [false])
    XCTAssertFalse(coordinator.isPolling)
  }

  func testAIAndLocalTokensCannotAliasAndClearingDropsSelection() throws {
    let session = FakeEngineSession(sessionID: 1, generation: 2, isValid: true, input: "ni")
    let coordinator = OwlCandidateEnrichmentCoordinator(session: { session })
    let ticket = OwlAICandidateTicket(sessionID: 1, generation: 2, rawInput: "ni", actionEpoch: 0)
    coordinator.receive(ticket: ticket, candidates: ["你好"])
    let params = OwlPanelCompositionParams(preedit: "ni", cursor: 2, selStart: 0, selEnd: 2,
      candidates: ["你", "尼"], comments: [], labels: [], highlighted: 0, page: 0, lastPage: true, pageSize: 2)
    let models = coordinator.compose(params, sessionID: 1, generation: 2, input: "ni")
    let token = try XCTUnwrap(models.last?.token)
    XCTAssertNotEqual(token, OwlCandidateToken(sessionID: 1, generation: 2, candidateID: 1))
    XCTAssertEqual(coordinator.aiText(for: token), "你好")
    coordinator.onCompositionCleared()
    coordinator.receive(ticket: ticket, candidates: ["过期"])
    XCTAssertNil(coordinator.aiText(for: token))
    XCTAssertEqual(coordinator.compose(params, sessionID: 1, generation: 2, input: "ni").map(\.text), ["你", "尼"])
  }

  func testJevAndAIShareShortcutsWithoutChangingEngineIndices() throws {
    let session = FakeEngineSession(sessionID: 8, generation: 2, input: "ni")
    let coordinator = OwlCandidateEnrichmentCoordinator(session: { session })
    let ticket = OwlAICandidateTicket(sessionID: 8, generation: 2, rawInput: "ni", actionEpoch: 0)
    let local = ["你", "尼", "泥"]
    coordinator.receive(ticket: ticket, candidates: ["你好"], elevatedIndex: 1, local: local)
    let params = OwlPanelCompositionParams(preedit: "ni", cursor: 2, selStart: 0, selEnd: 2,
      candidates: local, comments: [], labels: [], highlighted: 0, page: 0, lastPage: true, pageSize: 3)
    _ = coordinator.compose(params, sessionID: 8, generation: 2, input: "ni")
    XCTAssertEqual(coordinator.selection(keycode: UInt32(XK_space), modifiers: 0)?.candidateID, 1)
    XCTAssertEqual(coordinator.selection(keycode: UInt32(XK_KP_2), modifiers: 0)?.candidateID, 0)
    let token = try XCTUnwrap(coordinator.selection(keycode: UInt32(XK_3), modifiers: 0))
    XCTAssertEqual(coordinator.aiText(for: token), "你好")
    session.scriptedInput = "nin"
    XCTAssertNil(coordinator.selection(keycode: UInt32(XK_3), modifiers: 0))
    XCTAssertNil(coordinator.aiText(for: token))
    XCTAssertNil(coordinator.selection(keycode: UInt32(XK_space), modifiers: 0))
  }

  func testTypedCloserIsNotDuplicatedAndBackspacePreservesSuffix() {
    let punctuation = OwlHostPunctuationCoordinator()
    XCTAssertEqual(punctuation.prepareCommit("（", pairing: true), "（")
    XCTAssertTrue(punctuation.deletesInsidePair(UInt32(XK_BackSpace), inFragment: true))
    XCTAssertFalse(punctuation.deletesInsidePair(UInt32(XK_BackSpace), inFragment: false))
    XCTAssertEqual(punctuation.markedText("abc"), "abc）")
    punctuation.trackNativePunctuationKey(41, modifiers: 0)
    XCTAssertEqual(punctuation.prepareCommit("）", pairing: true), "）")
    XCTAssertNil(punctuation.takeClosing())
    XCTAssertTrue(punctuation.matchesClosing("）"))
    punctuation.onFocusLost()
    XCTAssertFalse(punctuation.matchesClosing("）"))
  }

  func testOnlyPunctuationKeyOpensCandidateTailAndLiveSettingChangeFinishesPair() {
    let punctuation = OwlHostPunctuationCoordinator()
    XCTAssertEqual(punctuation.prepareCommit("词（", pairing: true), "词（")
    XCTAssertFalse(punctuation.hasPendingClosing)
    punctuation.trackNativePunctuationKey(40, modifiers: 0)
    XCTAssertEqual(punctuation.prepareCommit("词（", pairing: true), "词（")
    punctuation.endKey()
    XCTAssertEqual(punctuation.prepareCommit("内容", pairing: false), "内容）")
    XCTAssertFalse(punctuation.hasPendingClosing)
  }
}

/// Opt-in, process-local presentation boundary for focused controller tests. Run in a
/// dedicated test host without visibility tests. Do not change NSWindow or fake isVisible.
class OwlControllerTestCase: XCTestCase {
  private static let suppressFloatingPanels: Void = {
    let selector = #selector(NSWindow.orderFrontRegardless)
    let suppress: @convention(block) (NSWindow) -> Void = { _ in }
    let installed = class_addMethod(OwlFloatingPanel.self, selector, imp_implementationWithBlock(suppress), "v@:")
    precondition(installed)
    print("Owltype headless floating panel presentation disabled")
  }()

  override class func setUp() {
    super.setUp()
    if ProcessInfo.processInfo.environment["OWL_HEADLESS_CONTROLLER_TESTS"] == "1" {
      _ = suppressFloatingPanels
    }
  }
}
