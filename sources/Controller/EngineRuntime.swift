//
//  EngineRuntime.swift
//  Owltype
//
//  The engine runtime: the one engine, the config cache it serves, and the order in which they
//  start, redeploy, reset and hand fresh resources to live sessions. The delegate keeps only the
//  AppKit wiring; the controller and settings receive this object instead of reaching into
//  `NSApp`. Every sequence here runs off the IMK keystroke hot path except the two reads the
//  controller makes per key (`styleFlags`, `applyPendingLiveSessionRefreshIfIdle`), both of
//  which are a stored-property read or an early return.
//

import AppKit
import os

final class EngineRuntime {
  /// Deploy/reload lifecycle evidence in the unified log. `print` from an IME process goes
  /// nowhere useful, and rime's glog can't record a notification that never reached the
  /// process — this channel is the app-side proof of "reload arrived / deploy succeeded or
  /// failed". Read with:
  ///   log show --predicate 'subsystem == "im.owltype.inputmethod.Owltype" && category == "deploy"' --info
  static let deployLog = Logger(subsystem: "im.owltype.inputmethod.Owltype", category: "deploy")

  /// The single owner of the global engine lifecycle. Controllers obtain their per-composition
  /// session from it. Swappable so tests can inject a fake; replace the engine, never the runtime,
  /// because controllers hold the runtime they were created with.
  var engine: OwlRustEngine
  /// User data root: deploy inputs, the template-migration journal and the Rust user data.
  let userDirectory: URL
  /// Candidate-window LAYOUT flags (linear/vertical/inline*), read live by the IMK path and
  /// updated from `OwlCandidatePanelSettings` on settings load and panel preference edits.
  private(set) var styleFlags = OwlStyleFlags()
  /// The controller IMK activated last and has not deactivated. A host field that regains focus
  /// after a template window may be served by a new controller; delivery re-binds to it.
  weak var activatedInputController: OwlInputController?
  /// Registry of every LIVE controller (one per host-app input session). WEAK members — a
  /// controller registers itself when it creates a session (and on each `showPanel`); dead
  /// controllers drop out automatically, so there is no retain cycle and no manual unregister
  /// bookkeeping. Off the IMK keystroke hot path.
  let liveControllers = NSHashTable<OwlInputController>.weakObjects()

  private struct InactiveSession {
    weak var controller: OwlInputController?
    weak var session: OwlRustSession?
    let deadline: TimeInterval
  }

  private var inactive: [InactiveSession] = []
  private var idleTimer: DispatchSourceTimer?
  var idleNow: () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }

  /// Resource activation changes the generation read by `createSession()`, not an existing
  /// session. These completions are drained at an idle composition boundary so enabling or
  /// rolling back a dict-pack never discards a partially selected phrase.
  private var liveSessionRefreshCompletions: [@MainActor () -> Void] = []
  private var pendingHostPhraseRefresh = false

  init(
    engine: OwlRustEngine = OwlRustEngine.makeConfiguredEngine(),
    userDirectory: URL = OwlApp.userDir
  ) {
    self.engine = engine
    self.userDirectory = userDirectory
  }

  // MARK: - Start, redeploy, stop

  /// Start maintenance and reload the config cache. Returns whether maintenance ran.
  @discardableResult
  func start(fullCheck: Bool) -> Bool {
    let ok = startEngine(fullCheck: fullCheck)
    loadSettings()
    return ok
  }

  /// Full redeploy: stop every session, restart maintenance, reload the config cache. Refuses
  /// (and leaves the engine running) while a session is still live.
  @discardableResult
  func redeploy() -> Bool {
    let trace = OwlLatencyTrace.begin("deploy.full")
    defer { OwlLatencyTrace.end("deploy.full", trace) }
    print("Start maintenance...")
    OwlLatencyTrace.event("deploy.maintenanceStart")
    guard shutdown() else {
      Self.deployLog.error("deploy BLOCKED: Rust engine still has live sessions")
      return false
    }
    let ok = startEngine(fullCheck: true)
    OwlLatencyTrace.event("deploy.restoreSettings")
    loadSettings()
    OwlLatencyTrace.event("deploy.finalUIState")
    return ok
  }

  /// Push updated template/host phrases to live sessions without shutting down the engine,
  /// deferring until active compositions become idle so Rust's engine rebuild cannot drop input.
  @MainActor
  @discardableResult
  func refreshTemplateHostPhrases() -> Bool {
    pendingHostPhraseRefresh = true
    return flushPendingHostPhraseRefreshIfIdle()
  }

  @MainActor
  @discardableResult
  private func flushPendingHostPhraseRefreshIfIdle() -> Bool {
    guard pendingHostPhraseRefresh else { return false }
    guard !liveControllers.allObjects.contains(where: \.hasInFlightComposition) else { return false }
    pendingHostPhraseRefresh = false
    return engine.refreshHostPhrases()
  }

  /// The outcome of work that needs the engine stopped.
  enum StoppedRun<Value> {
    /// A session was still live, so the engine kept running and `body` never ran.
    case blocked
    /// `body` ran with the engine stopped; `restarted` says whether maintenance succeeded after.
    case finished(Result<Value, Error>, restarted: Bool)
  }

  /// Run `body` with the engine stopped, then always restart it and reload the config cache.
  ///
  /// The order is a hard constraint: the Rust SQLite journal is held by the process cache, so
  /// sessions and the cached database must be closed before files can be backed up, deleted or
  /// imported. The engine is restarted whether `body` succeeds or throws — an engine left
  /// finalized means no typing at all, which is worse than any failed reset.
  func whileStopped<Value>(_ body: () throws -> Value) -> StoppedRun<Value> {
    guard shutdown() else { return .blocked }
    let result = Result { try body() }
    let restarted = startEngine(fullCheck: true)
    loadSettings()
    return .finished(result, restarted: restarted)
  }

  /// Finalize the engine. False (and nothing closed in the engine) while a session is still live.
  @discardableResult
  func shutdown() -> Bool {
    OwlLatencyTrace.event("deploy.rimeFinalize")
    return engine.finalize()
  }

  private func startEngine(fullCheck: Bool) -> Bool {
    let trace = OwlLatencyTrace.begin("deploy.startEngine")
    defer { OwlLatencyTrace.end("deploy.startEngine", trace) }
    print("Initializing the Rust input engine...")
    // check for configuration updates
    let maintained = engine.startMaintenance(fullCheck: fullCheck)
    if maintained {
      OwlLatencyTrace.event("deploy.maintenanceStarted")
      return true
    } else {
      print("Owltype: deploy failed during Rime maintenance.")
      Self.deployLog.error("start_maintenance failed (fullCheck=\(fullCheck, privacy: .public)) — installation_update/detect_modifications refused; see the engine log in \(OwlApp.logDir.path, privacy: .public)")
      return false
    }
  }

  // MARK: - Style flags

  func loadSettings() {
    var flags = OwlStyleFlags()
    OwlCandidatePanelSettings.live.applyLayoutPreferences(to: &flags)
    styleFlags = flags
    OwlLiveInputTrace.write {
      "loadSettings styleFlags linear=\(styleFlags.linear) vertical=\(styleFlags.vertical) inlinePreedit=\(styleFlags.inlinePreedit) inlineCandidate=\(styleFlags.inlineCandidate)"
    }
  }

  /// Re-apply candidate-panel orientation and inline-preview preferences after a settings-page edit.
  func applyPanelPreferences() {
    OwlCandidatePanelSettings.live.applyLayoutPreferences(to: &styleFlags)
  }

  // MARK: - Keyboard settings

  /// Execute the Rust-planned keyboard settings activation (`config` deploy or `fuzzy`
  /// maintenance + join) and refresh style flags and idle live sessions.
  @discardableResult
  func applyKeyboardSettings(
    _ mode: OwlKeyboardApplyMode,
    refresh: (() -> Void)? = nil
  ) throws -> KeyboardApplyResult {
    let plan: OwlKeyboardCore.KeyboardApplication = OwlAppCore.required(["operation": "keyboard_application",
      "mode": mode == .config ? "config" : "fuzzy",
      "recovery_pending": false
    ] as OwlFields)
    guard !plan.blocked else {
      throw OwlKeyboardApplyError.recoveryPending
    }
    let traceName: StaticString = mode == .config ? "deploy.fast.config" : "deploy.fast.fuzzy"
    let trace = OwlLatencyTrace.begin(traceName)
    let performance = OwlPerf.mark()
    defer {
      OwlPerf.since(performance, mode == .config ? "fastapply.config" : "fastapply.fuzzy")
      OwlLatencyTrace.end(traceName, trace)
    }
    let onRefresh = refresh ?? {
      self.loadSettings()
      MainActor.assumeIsolated { _ = self.requestLiveSessionRefreshWhenIdle {} }
    }
    var succeeded = true
    for effect in plan.effects {
      switch effect {
      case "deploy":
        succeeded = engine.deployConfigFile("default.yaml", versionKey: "config_version")
      case "maintenance":
        succeeded = engine.startMaintenance(fullCheck: false)
      case "join_if_succeeded":
        if succeeded { engine.joinMaintenance() }
      case "refresh":
        onRefresh()
      default:
        preconditionFailure("Incompatible keyboard application plan")
      }
    }
    return KeyboardApplyResult(succeeded: succeeded)
  }

  struct KeyboardApplyResult { let succeeded: Bool }

  // MARK: - Live sessions

  /// Register a controller as live (idempotent — `NSHashTable` ignores duplicates). Called by
  /// the controller from `createSession` / `showPanel`. Off the IMK keystroke hot path.
  func registerLiveController(_ controller: OwlInputController) {
    liveControllers.add(controller)
  }

  // IMK retains controllers across focus changes. Track the actual session weakly
  // so a stale deadline cannot destroy a replacement created by a config reload.
  func sessionDeactivated(_ controller: OwlInputController) {
    guard idleReclaimEnabled, let session = controller.engineSession else { return }
    inactive.removeAll { $0.controller == nil || $0.controller === controller }
    let now = idleNow()
    inactive.append(InactiveSession(controller: controller, session: session, deadline: now + 300))
    scheduleIdleReclaim(after: inactive[0].deadline - now)
  }

  private var idleReclaimEnabled: Bool {
    ProcessInfo.processInfo.environment["OWLTYPE_NO_IDLE_SESSION_RECLAIM"] != "1"
  }

  private func scheduleIdleReclaim(after delay: TimeInterval) {
    if idleTimer == nil {
      let timer = DispatchSource.makeTimerSource(queue: .main)
      timer.setEventHandler { [weak self] in self?.reclaimIdleSessions() }
      timer.activate()
      idleTimer = timer
    }
    idleTimer?.schedule(deadline: .now() + max(0, delay))
  }

  func reclaimIdleSessions(memoryPressure: Bool = false) {
    guard idleReclaimEnabled else { return }
    let now = idleNow()
    inactive.removeAll {
      $0.session == nil || $0.controller?.engineSession !== $0.session ||
        $0.controller === activatedInputController || $0.controller?.client != nil
    }
    let warm = inactive.last?.controller
    let candidates = memoryPressure ? liveControllers.allObjects : inactive.compactMap {
      $0.deadline <= now && $0.controller !== warm ? $0.controller : nil
    }
    for controller in candidates {
      guard controller !== activatedInputController, controller.client == nil,
            controller.engineSession != nil, !controller.isHandlingKeyEvent,
            !controller.hasInFlightComposition else { continue }
      controller.destroySession()
    }
    inactive.removeAll { $0.controller?.engineSession == nil }
    // Keep the newest handle warm, but let its weights go after the whole
    // input method has been inactive for the TTL.
    let allExpired = inactive.last.map { $0.deadline <= now } ?? false
    if memoryPressure || (activatedInputController == nil && allExpired) {
      owl_msime_release_idle_memory(nil)
    }
    if let next = inactive.first(where: { $0.deadline > now }) {
      scheduleIdleReclaim(after: next.deadline - now)
    } else {
      idleTimer?.cancel()
      idleTimer = nil
    }
  }

  /// Apply a resource-generation switch only when the active composition is idle.
  ///
  /// Replaying `rawInput` cannot reconstruct the Rust session's selected phrase progress
  /// (`phrase_progress`). Therefore a resource switch never tears down a session with live
  /// content: it queues one refresh, and the controller calls this again when a composition
  /// ends. The active generation pointer is already updated, so this is only the live-session
  /// handoff, not another storage transaction.
  @discardableResult
  @MainActor
  func requestLiveSessionRefreshWhenIdle(
    completion: @escaping @MainActor () -> Void
  ) -> Bool {
    liveSessionRefreshCompletions.append(completion)
    return applyPendingLiveSessionRefreshIfIdle()
  }

  /// Drain queued resource refreshes at a safe boundary. Returns true when any live session
  /// still has content and the refresh remains queued. Background sessions normally committed
  /// on `deactivateServer`; checking all live sessions protects a stale lifecycle from
  /// turning the destroy-only background branch into silent content loss.
  @discardableResult
  @MainActor
  func applyPendingLiveSessionRefreshIfIdle() -> Bool {
    let hasSessionRefresh = !liveSessionRefreshCompletions.isEmpty
    let pending = hasSessionRefresh || pendingHostPhraseRefresh
    let composing = pending && liveControllers.allObjects.contains(where: \.hasInFlightComposition)
    switch owl_app_keyboard_refresh(pending ? 1 : 0, composing ? 1 : 0) {
    case 0: return false
    case 1: return true
    case 2: break
    default: preconditionFailure("Incompatible keyboard refresh plan")
    }

    if hasSessionRefresh {
      let completions = liveSessionRefreshCompletions
      liveSessionRefreshCompletions.removeAll()
      reapplyToLiveSession()
      for completion in completions {
        completion()
      }
    }
    _ = flushPendingHostPhraseRefreshIfIdle()
    return pendingHostPhraseRefresh
  }

  /// Re-apply the just-deployed config to EVERY live controller's session so the freshly-built
  /// `build/` actually takes effect (live-session-reload rewrite, 2026-06-22).
  ///
  /// The old implementation only touched `activeInputController` and used `select_schema(sameId)`,
  /// which does NOT force the engine to rebuild the cached `Schema` — so a changed `menu/page_size`
  /// never reached the running session (the 8→5-not-applying bug). The fix forces a real reload
  /// by destroying sessions (the engine stays up — no octagram reload → still sub-second):
  ///
  /// - Background controllers are DESTROYED ONLY. Their `client` is nil after `deactivateServer`,
  ///   so eagerly recreating now would mislabel the app (`UnknownApp<n>`) and drop its per-app
  ///   options. Instead their `handle()` hot path lazily recreates on the next keystroke (with a
  ///   live `client`), reading the new `build/` then.
  /// - The ACTIVE controller is refreshed LAST: destroy + recreate + restore its captured schema
  ///   + replay its in-flight composition, so the panel re-renders immediately under the new
  ///   config (no retype).
  ///
  /// No-op when no controller is live — the next `createSession` reads fresh `build/` anyway. Off
  /// the IMK keystroke hot path.
  func reapplyToLiveSession() {
    OwlLatencyTrace.event("deploy.sessionReapplyStart")
    let active: OwlInputController? = if let activated = activatedInputController, activated.client != nil {
      activated
    } else {
      nil
    }
    // Snapshot first (mutating sessions during iteration; the table is weak so dead ones are
    // already gone). Background and deactivated controllers (destroy-only) first, then the
    // active controller LAST so its recreate + panel render wins.
    let live = liveControllers.allObjects
    for controller in live where controller !== active {
      OwlLatencyTrace.event("deploy.sessionRelease")
      controller.reapplyConfigToLiveSession(replayComposition: false)
    }
    if let active {
      OwlLatencyTrace.event("deploy.sessionRecreate")
      active.reapplyConfigToLiveSession(replayComposition: true)
    }
  }
}

// MARK: - User data operations

extension EngineRuntime {
  /// 「重置用户词典…」：备份并删除 Rust 学习日志与词典代次，随后重新启动引擎。
  /// 返回给「维护与诊断」卡状态行的文案。顺序约束见 `whileStopped(_:)`。
  func resetUserDict(timestamp: String = EngineRuntime.backupTimestamp()) -> String {
    let trace = OwlLatencyTrace.begin("reset.userDict")
    defer { OwlLatencyTrace.end("reset.userDict", trace) }
    Self.deployLog.notice("reset Rust user dictionary requested")
    let run = whileStopped {
      try OwlUserDictReset.run(root: userDirectory, timestamp: timestamp)
    }
    switch run {
    case .blocked:
      Self.deployLog.error(
        "reset user dict BLOCKED: Rust engine still has live sessions; no data deleted"
      )
      return "重置失败：Rust 引擎仍有活动会话，未删除用户词典。请重新打开法墨后再试。"
    case .finished(.success(let outcome), let redeployed):
      Self.deployLog.notice("""
        reset Rust user dictionary cleared \(outcome.removedItems.count, privacy: .public) item(s), \
        redeploy=\(redeployed, privacy: .public)
        """)
      return OwlUserDictReset.statusMessage(outcome: outcome, redeployed: redeployed)
    case .finished(.failure(let error), let redeployed):
      Self.deployLog.error("""
        reset user dict FAILED (restored from backup): \
        \(error.localizedDescription, privacy: .public), redeploy=\(redeployed, privacy: .public)
        """)
      return OwlUserDictReset.failureMessage(error: error, redeployed: redeployed)
    }
  }

  /// 备份目录名用的文件系统安全时间戳。只在用户显式点击时调用，故直接读 `Date()`。
  static func backupTimestamp() -> String {
    let formatter = DateFormatter()
    formatter.dateFormat = "yyyyMMdd-HHmmss"
    return formatter.string(from: Date())
  }
}

extension EngineRuntime {
  func installedSchemas() -> [SchemaItem] {
    engine.schemaList().map { SchemaItem(id: $0.id, name: $0.name) }
  }

  func switchSchema(_ id: String) -> String? {
    let engineSelected = engine.selectSchema(id) // remembered for future sessions
    let active = activeLiveController
    let live = liveControllers.allObjects
    var aggregatedResult: SchemaSwitchResult = .noLiveSession
    func merge(_ outcome: SchemaSwitchResult) {
      switch outcome {
      case .selectFailed:
        if case .selectFailed = aggregatedResult { return }
        aggregatedResult = outcome
      case .ok:
        if case .noLiveSession = aggregatedResult {
          aggregatedResult = .ok
        }
      case .noLiveSession:
        break
      }
    }
    for controller in live where controller !== active {
      merge(controller.switchLiveSessionSchema(to: id))
    }
    if let active {
      merge(active.switchLiveSessionSchema(to: id))
    }
    return OwlSchemaSelectionGate.failedSchemaID(
      requested: id, engineSelected: engineSelected, liveResult: aggregatedResult
    )
  }

  var activeLiveController: OwlInputController? {
    activatedInputController.flatMap { $0.client != nil ? $0 : nil }
  }

  func configureEngine(display: @escaping (String?, String?) -> Void) {
    engine.configure(
      OwlEngineTraits(
        sharedDataDir: URL(
          fileURLWithPath: Bundle.main.sharedSupportPath!,
          isDirectory: true
        ),
        userDataDir: OwlApp.userDir
      )
    ) { [weak self] sessionID, messageType, messageValue in
      self?.notificationHandler(display: display, sessionId: sessionID, messageType: messageType, messageValue: messageValue)
    }
  }

  private func notificationHandler(
    display: (String?, String?) -> Void,
    sessionId: UInt64,
    messageType: String,
    messageValue: String?
  ) {
    if messageType == "option" {
      let state = messageValue?.first != "!"
      let optionName: String?
      if state {
        optionName = messageValue
      } else if let value = messageValue {
        optionName = String(value[value.index(after: value.startIndex)...])
      } else {
        optionName = nil
      }
      if let optionName = optionName {
        // The reported option `name` is an open namespace owned by Rime/the schema, so it
        // stays a String (not a EngineOption). Read its label through the Engine's session
        // wrapper for the engine-supplied session id.
        let session = engine.session(for: sessionId)
        func shortLabel() -> String? {
          session.stateLabel(option: optionName, state: state, abbreviated: true)
        }
        func longLabel() -> String? {
          session.stateLabel(option: optionName, state: state, abbreviated: false)
        }
        // Feature 5: option toggles (中英 / 全半角 / 简繁 …) only toast on 始终 (`.always`);
        // 智能 (`.appropriate`) keeps them quiet, 从不 (`.never`) suppresses everything.
        if OwlCandidatePanelSettings.live.shouldShowNotification(for: .option) {
          display(longLabel(), shortLabel())
        }
      }
      return
    }

    // Feature 5: schema switches toast on 始终 + 智能 (i.e. anything but 从不).
    if messageType == "schema",
       OwlCandidatePanelSettings.live.shouldShowNotification(for: .schema),
       let messageValue,
       let schemaName = try? /^[^\/]*\/(.*)$/.firstMatch(in: messageValue)?.output.1 {
        display(String(schemaName), String(schemaName))
        return
    }
  }
}
