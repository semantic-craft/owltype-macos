import AppKit

/// Rust owns retry budgets and consumes each callback token once. Panel callbacks and
/// cancellable AI tasks keep their own clocks and decide how to handle a timeout.
struct OwlFocusRestoration {
  enum Action: String, Decodable {
    case restore, wait, dispatch, missing, focusNotRestored, ignore
  }

  private struct Effect: Decodable {
    let action: Action
    let token: UInt64
  }

  private let session: OwlAppSession
  private let effect: Effect
  var action: Action { effect.action }

  init(session: OwlAppSession = try! OwlAppSession("focus"), host: Bool = true, target: Bool = true,
       pending: Bool, maxPolls: Int = 40) {
    self.session = session
    effect = session.call("begin", ["host": host, "target": target, "pending": pending, "maxPolls": max(0, maxPolls)])
  }

  private init(session: OwlAppSession, effect: Effect) {
    self.session = session
    self.effect = effect
  }

  @MainActor
  func waitForActivation(interval: UInt64, isPending: () -> Bool,
                         isTerminated: () -> Bool, isRestored: () -> Bool) async -> Action {
    var step = self
    repeat {
      step = step.poll(isPending: { !Task.isCancelled && isPending() },
        isTerminated: isTerminated, isRestored: isRestored)
      if step.action == .wait { try? await Task.sleep(nanoseconds: interval) }
    } while step.action == .wait
    return step.action
  }

  func poll(isPending: () -> Bool, isTerminated: () -> Bool = { false },
            isRestored: () -> Bool, isReady: () -> Bool = { true }) -> Self {
    let pending = isPending()
    let terminated = pending && isTerminated()
    let restored = pending && !terminated && isRestored()
    let ready = restored && isReady()
    // Read pending again after native calls which may reenter and cancel the write.
    let next: Effect = session.call("poll", ["token": effect.token, "pending": isPending(),
      "terminated": terminated, "restored": restored, "ready": ready])
    return Self(session: session, effect: next)
  }
}

/// Application restoration is necessary but not sufficient: the delivery adapter separately
/// validates the original field. No automatic clipboard fallback, key events or repeat delivery.
final class OwlPanelInsertionBroker {
  struct FocusTarget {
    let restore: () -> Void
    let isRestored: () -> Bool
  }
  typealias Capture = () -> FocusTarget?
  private let captureFrontmost: Capture
  private let pasteboardWrite: (String) -> Bool
  private let schedule: (TimeInterval, @escaping () -> Void) -> Void
  private var target: FocusTarget?
  private var core = try! OwlAppSession("focus")

  init(
    captureFrontmost: @escaping Capture = {
      guard let app = NSWorkspace.shared.frontmostApplication,
            app.processIdentifier != ProcessInfo.processInfo.processIdentifier else { return nil }
      return FocusTarget(restore: {
        guard !app.isTerminated else { return }
        app.activate(options: [])
      }, isRestored: { !app.isTerminated && app.isActive })
    },
    pasteboardWrite: @escaping (String) -> Bool = { text in
      NSPasteboard.general.clearContents()
      return NSPasteboard.general.setString(text, forType: .string)
    },
    schedule: @escaping (TimeInterval, @escaping () -> Void) -> Void = { delay, action in
      DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: action)
    }
  ) {
    self.captureFrontmost = captureFrontmost
    self.pasteboardWrite = pasteboardWrite
    self.schedule = schedule
  }

  func capture() { let _: Bool = core.call("capture"); target = captureFrontmost() }

  func transferCapture() -> OwlPanelInsertionBroker {
    let next = OwlPanelInsertionBroker(captureFrontmost: captureFrontmost,
      pasteboardWrite: pasteboardWrite, schedule: schedule)
    next.target = target
    next.core = core
    core = try! OwlAppSession("focus")
    target = nil
    return next
  }

  func restoreFocus() {
    let captured = target
    target = nil
    let restore: Bool = core.call("restore", ["target": captured != nil])
    if restore { captured?.restore() }
  }

  func drop() { target = nil; let _: Bool = core.call("drop") }

  /// Only the explicit Copy Result action calls this method, after context has been frozen.
  func copyResult(_ result: OwlTemplateInvocation.Result) -> Bool { pasteboardWrite(result.text) }

  func restoreAndDeliver(_ result: OwlTemplateInvocation.Result,
                         host: OwlTemplateInvocation.HostDelivery?,
                         isHostReady: @escaping () -> Bool = { true },
                         isPending: @escaping () -> Bool,
                         completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    let captured = target
    target = nil
    let effect = OwlFocusRestoration(session: core, host: host != nil, target: captured != nil, pending: isPending())
    execute(effect, target: captured, result: result, host: host,
      isHostReady: isHostReady, isPending: isPending, completion: completion)
  }

  private func execute(_ effect: OwlFocusRestoration, target: FocusTarget?, result: OwlTemplateInvocation.Result,
                       host: OwlTemplateInvocation.HostDelivery?, isHostReady: @escaping () -> Bool,
                       isPending: @escaping () -> Bool, completion: @escaping (OwlTemplateDeliveryOutcome) -> Void) {
    let poll = { [self] in
      let next = effect.poll(isPending: isPending, isRestored: { target?.isRestored() == true }, isReady: isHostReady)
      execute(next, target: target, result: result, host: host,
        isHostReady: isHostReady, isPending: isPending, completion: completion)
    }
    switch effect.action {
    case .restore: target?.restore(); poll()
    case .wait: schedule(0.025, poll)
    case .dispatch: host?(result, completion)
    case .missing: completion(.notAttempted(.missingHost))
    case .focusNotRestored: completion(.notAttempted(.focusNotRestored))
    case .ignore: break
    }
  }
}
