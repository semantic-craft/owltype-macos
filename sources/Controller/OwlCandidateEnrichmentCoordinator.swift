import Foundation

struct OwlPanelCompositionParams {
  let preedit: String
  let cursor: Int
  let selStart: Int
  let selEnd: Int
  let candidates: [String]
  let comments: [String]
  let labels: [String]
  let highlighted: Int
  let page: Int
  let lastPage: Bool
  let pageSize: Int
}

/// Session-local state. Only the controller reads IMK context and presents the result.
final class OwlCandidateEnrichmentCoordinator {
  private let session: () -> OwlRustSession?
  private let refreshEngine: () -> Void
  private let refreshPanel: (OwlPanelCompositionParams) -> Void
  private let isSecureInputGated: () -> Bool
  private let precedingText: () -> String?
  private var engineSession: OwlRustSession? { session() }
  private var cloudTask: Task<Void, Never>?

  init(session: @escaping () -> OwlRustSession?,
       refreshEngine: @escaping () -> Void = {},
       refreshPanel: @escaping (OwlPanelCompositionParams) -> Void = { _ in },
       isSecureInputGated: @escaping () -> Bool = { true },
       precedingText: @escaping () -> String? = { nil }) {
    self.session = session
    self.refreshEngine = refreshEngine
    self.refreshPanel = refreshPanel
    self.isSecureInputGated = isSecureInputGated
    self.precedingText = precedingText
  }

  private var settledRerankDebounceTimer: Timer?
  private var settledRerankPollTimer: Timer?
  private var settledRerankJob: (token: UInt64, ticket: OwlSettledRerankTicket, actionEpoch: UInt64)?
  private var settledRerankActionEpoch: UInt64 = 0
  var settledRerankNow: () -> UInt64 = { DispatchTime.now().uptimeNanoseconds }
  private var settledRerankLastInputAt: UInt64?
  private var settledRerankWaitingForDrain = false
  private var applyingSettledRerank = false

  private var aiCandidateDebounceTimer: Timer?
  private(set) var aiCandidateActionEpoch: UInt64 = 0
  private var activeAICandidates: [String] = []
  private var activeAICandidateTicket: OwlAICandidateTicket?
  private(set) var activeAICandidateSlot: Int?
  private var activeJevRerankIndex: Int?
  private var activeJevRerankTicket: OwlAICandidateTicket?
  private var activeJevLocalCandidates: [String] = []
  private var lastPanelComposition: OwlPanelCompositionParams?
  var aiCandidateService: OwlAICandidateService?
  private(set) var lastComposedCandidates: [CandidateViewModel] = []

  var hasScheduledRerank: Bool { settledRerankDebounceTimer != nil }
  var isPolling: Bool { settledRerankJob != nil }
  var hasScheduledAI: Bool { aiCandidateDebounceTimer != nil }
  var hasSelection: Bool { activeAICandidateSlot != nil || activeJevRerankIndex != nil }
  private var currentHighlightedCandidateIndex: Int { lastPanelComposition?.highlighted ?? 0 }

  func runCloud(_ operation: @escaping @MainActor () async -> Void) {
    cloudTask?.cancel()
    cloudTask = Task { @MainActor in await operation() }
  }

  // Keep polling an invalidated job to drain the engine worker, but reject its result.
  func onKeyAction(editing: Bool = false) {
    invalidateSettledRerankForAction()
    invalidateAICandidateForAction()
    if editing { clearJev() }
  }

  func afterInput(_ key: UInt32) {
    if shouldArmSettledRerank(after: key) { armSettledRerankAfterInput() }
    armAICandidateAfterInput()
  }

  func onCompositionCleared() {
    onKeyAction(editing: true)
    activeAICandidates = []
    activeAICandidateTicket = nil
    activeAICandidateSlot = nil
    lastComposedCandidates = []
    lastPanelComposition = nil
  }

  func onTeardown() {
    onCompositionCleared()
    resetSettledRerankRuntime()
  }

  deinit { onTeardown() }

  private func clearJev() {
    activeJevRerankIndex = nil
    activeJevRerankTicket = nil
    activeJevLocalCandidates = []
  }

  // MARK: - Settled reranking

  private func shouldArmSettledRerank(after keycode: UInt32) -> Bool {
    if keycode >= UInt32(XK_a) && keycode <= UInt32(XK_z) {
      return true
    }
    if keycode == UInt32(XK_BackSpace) || keycode == UInt32(XK_Delete) {
      return true
    }
    return keycode == UInt32(XK_apostrophe) && !OwlKeyboardPreferences.select23Semicolon
  }

  func armSettledRerankAfterInput() {
    guard !applyingSettledRerank,
          OwlExperimentalPreferences.settledRerankEnabled,
          let engineSession, engineSession.isValid,
          let input = engineSession.input(), !input.isEmpty else {
      return
    }
    settledRerankLastInputAt = settledRerankNow()
    scheduleSettledRerankDebounce(after: OwlSettledRerankTiming.debounce)
  }

  private func scheduleSettledRerankDebounce(after interval: TimeInterval) {
    settledRerankDebounceTimer?.invalidate()
    let timer = Timer(timeInterval: interval, repeats: false) { [weak self] _ in
      self?.settledRerankDebounceFired()
    }
    settledRerankDebounceTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  /// A new key, selection, page turn, schema switch, or focus change invalidates the pause
  /// window. An already-running job is deliberately left alive so poll can return its model.
  func invalidateSettledRerankForAction() {
    // A host action need not mutate the engine (for example, a boundary-page key).
    // Match the native host epoch so its earlier scoring can only return the model.
    settledRerankActionEpoch &+= 1
    settledRerankDebounceTimer?.invalidate()
    settledRerankDebounceTimer = nil
    settledRerankWaitingForDrain = false
  }

  func rerankPreferencesDidChange() {
    invalidateSettledRerankForAction()
    settledRerankLastInputAt = nil
    guard let engineSession, engineSession.isValid else { return }
    engineSession.syncRerankPreferences()
    if !applyingSettledRerank,
       OwlExperimentalPreferences.settledRerankEnabled,
       let input = engineSession.input(), !input.isEmpty {
      armSettledRerankAfterInput()
    }
  }

  private func resetSettledRerankRuntime() {
    settledRerankDebounceTimer?.invalidate()
    settledRerankPollTimer?.invalidate()
    settledRerankDebounceTimer = nil
    settledRerankPollTimer = nil
    settledRerankJob = nil
    settledRerankLastInputAt = nil
    settledRerankWaitingForDrain = false
  }

  func settledRerankDebounceFired() {
    settledRerankDebounceTimer?.invalidate()
    settledRerankDebounceTimer = nil
    guard !applyingSettledRerank else { return }
    guard let engineSession, engineSession.isValid,
          OwlExperimentalPreferences.settledRerankEnabled else {
      return
    }

    // The model loads on the FFI worker. Querying here runs after the pause is already over and
    // lets a slow first load become ready without putting file IO on a keystroke.
    engineSession.syncRerankPreferences()
    guard let input = engineSession.input(), !input.isEmpty else { return }
    if engineSession.settledRerankLoading {
      scheduleSettledRerankDebounce(after: OwlSettledRerankTiming.modelLoadPollInterval)
      return
    }
    guard engineSession.settledRerankReady else { return }
    if settledRerankJob != nil {
      settledRerankWaitingForDrain = true
      return
    }
    startSettledRerankIfDue(session: engineSession, input: input)
  }

  private func startSettledRerankIfDue(session: OwlRustSession, input: String) {
    guard !applyingSettledRerank,
          session.isValid,
          session.settledRerankReady,
          !input.isEmpty,
          let lastInput = settledRerankLastInputAt else {
      return
    }
    let now = settledRerankNow()
    let debounceNanos = UInt64(OwlSettledRerankTiming.debounce * 1_000_000_000)
    guard now &- lastInput >= debounceNanos else {
      let remaining = Double(debounceNanos - (now &- lastInput)) / 1_000_000_000
      scheduleSettledRerankDebounce(after: remaining)
      return
    }

    let ticket = OwlSettledRerankTicket(
      sessionID: session.sessionID,
      generation: session.generation,
      rawInput: input,
      configurationEpoch: session.rerankConfigurationEpoch
    )
    let started = session.startSettledRerank()
    if let token = started.token {
      settledRerankJob = (token: token, ticket: ticket, actionEpoch: settledRerankActionEpoch)
      settledRerankWaitingForDrain = false
      startSettledRerankPolling()
      return
    }
    if let error = started.error {
      OwlLiveInputTrace.write { "settled rerank did not start: \(error)" }
    }
    // A synchronous result may refresh the snapshot and advance generation before it returns.
    // Its current bit already vouches for the accepted result, so compare only stable identity.
    if started.current, started.moved,
       ticket.sessionID == session.sessionID,
       ticket.rawInput == (session.input() ?? ""),
       ticket.configurationEpoch == session.rerankConfigurationEpoch {
      applySettledRerankRefresh()
    }
  }

  private func startSettledRerankPolling() {
    settledRerankPollTimer?.invalidate()
    let timer = Timer(timeInterval: OwlSettledRerankTiming.pollInterval, repeats: true) { [weak self] _ in
      self?.settledRerankPollFired()
    }
    settledRerankPollTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  func settledRerankPollFired() {
    guard let job = settledRerankJob else {
      settledRerankPollTimer?.invalidate()
      settledRerankPollTimer = nil
      return
    }
    guard let engineSession, engineSession.isValid else {
      resetSettledRerankRuntime()
      return
    }

    let input = engineSession.input() ?? ""
    let accepts = job.actionEpoch == settledRerankActionEpoch
      && OwlExperimentalPreferences.settledRerankEnabled
      && job.ticket.isCurrent(
        sessionID: engineSession.sessionID,
        generation: engineSession.generation,
        rawInput: input,
        configurationEpoch: engineSession.rerankConfigurationEpoch
      )
    let result = engineSession.pollSettledRerank(token: job.token, accept: accepts)
    if result.pending {
      return
    }

    settledRerankPollTimer?.invalidate()
    settledRerankPollTimer = nil
    settledRerankJob = nil
    if let error = result.error {
      OwlLiveInputTrace.write { "settled rerank finished with an error: \(error)" }
    }
    if accepts, result.current, result.moved {
      applySettledRerankRefresh()
    }

    if settledRerankWaitingForDrain {
      settledRerankWaitingForDrain = false
      if OwlExperimentalPreferences.settledRerankEnabled,
         engineSession.isValid,
         let input = engineSession.input(), !input.isEmpty {
        startSettledRerankIfDue(session: engineSession, input: input)
      }
    }
  }

  private func applySettledRerankRefresh() {
    applyingSettledRerank = true
    defer { applyingSettledRerank = false }
    refreshEngine()
  }

  // MARK: - AI Candidate Association (#392)

  static let aiCandidateDebounceInterval: TimeInterval = 0.12

  // Re-evaluate at fire time as the session, options or secure input may have changed.
  private struct CandidateInput {
    let session: OwlRustSession
    let input: String
    let generate: Bool
    let rerank: Bool
  }

  private func eligibleInput() -> CandidateInput? {
    guard let engineSession, engineSession.isValid,
          let input = engineSession.input(), !input.isEmpty else { return nil }
    let english = engineSession.option(.asciiMode)
    let generate = english ? OwlAICandidatePreferences.aiEnglishCandidateEnabled : OwlAICandidatePreferences.aiAssociationEnabled
    let rerank = !english && OwlAICandidatePreferences.jevDiscriminativeRerankEnabled
    guard generate || rerank, !isSecureInputGated() else { return nil }
    return CandidateInput(session: engineSession, input: input, generate: generate, rerank: rerank)
  }

  func armAICandidateAfterInput() {
    guard eligibleInput() != nil else { return }
    aiCandidateDebounceTimer?.invalidate()
    let timer = Timer(timeInterval: Self.aiCandidateDebounceInterval, repeats: false) { [weak self] _ in
      self?.aiCandidateDebounceFired()
    }
    aiCandidateDebounceTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func invalidateAICandidateForAction() {
    aiCandidateActionEpoch &+= 1
    aiCandidateDebounceTimer?.invalidate()
    aiCandidateDebounceTimer = nil
    cloudTask?.cancel()
    cloudTask = nil
  }

  func aiCandidateDebounceFired() {
    aiCandidateDebounceTimer?.invalidate()
    aiCandidateDebounceTimer = nil
    guard let request = eligibleInput() else { return }
    let engineSession = request.session
    let input = request.input
    let aiAssociationEnabled = request.generate
    let jevRerankEnabled = request.rerank
    let ticket = OwlAICandidateTicket(
      sessionID: engineSession.sessionID,
      generation: engineSession.generation,
      rawInput: input,
      actionEpoch: aiCandidateActionEpoch
    )

    let preContext = precedingText()
    let service = self.aiCandidateService ?? OwlAICandidateService.shared

    var localCandidates: [String] = []
    if jevRerankEnabled {
      let peeked = engineSession.peekCandidates(from: 0, count: 32).map(\.text)
      if !peeked.isEmpty {
        localCandidates = peeked
      } else if let params = lastPanelComposition {
        localCandidates = params.candidates
      }
    }

    let pinyin = lastPanelComposition?.preedit ?? input

    runCloud { [weak self] in
      guard !Task.isCancelled else { return }
      var aiCandidates: [String] = []
      var rerankedIndex: Int?

      if aiAssociationEnabled {
        aiCandidates = await service.generateCandidates(ticket: ticket, preContext: preContext)
      }

      guard !Task.isCancelled else { return }
      if jevRerankEnabled, localCandidates.count >= 2 {
        rerankedIndex = await service.rerankCandidates(
          preContext: preContext,
          pinyin: pinyin,
          localCandidates: localCandidates
        )
      }

      guard !Task.isCancelled else { return }
      self?.receive(ticket: ticket, candidates: aiCandidates, elevatedIndex: rerankedIndex, local: localCandidates)
    }
  }

  private func isCurrent(_ ticket: OwlAICandidateTicket) -> Bool {
    guard let session = engineSession, session.isValid else { return false }
    return session.sessionID == ticket.sessionID && session.generation == ticket.generation
      && (session.input() ?? "") == ticket.rawInput && aiCandidateActionEpoch == ticket.actionEpoch
  }

  func receive(ticket: OwlAICandidateTicket, candidates: [String] = [], elevatedIndex: Int? = nil, local: [String] = []) {
    guard isCurrent(ticket), (lastPanelComposition?.page ?? 0) == 0, currentHighlightedCandidateIndex == 0 else { return }
    if !candidates.isEmpty {
      activeAICandidates = candidates
      activeAICandidateTicket = ticket
    }
    if let elevatedIndex, elevatedIndex > 0 {
      activeJevRerankIndex = elevatedIndex
      activeJevRerankTicket = ticket
      activeJevLocalCandidates = local
    }
    if let params = lastPanelComposition, !candidates.isEmpty || (elevatedIndex ?? 0) > 0 {
      refreshPanel(params)
    }
  }

  func compose(_ params: OwlPanelCompositionParams, sessionID currentSessionID: UInt64,
               generation currentGen: UInt64, input: String) -> [CandidateViewModel] {
    lastPanelComposition = params
    let candidates = params.candidates
    let comments = params.comments
    let labels = params.labels
    let page = params.page
    let pageSize = params.pageSize
    var engineModels: [CandidateViewModel] = candidates.indices.map { i in
      let text = candidates[i]
      let rawComment = i < comments.count ? comments[i] : nil
      return CandidateViewModel(
        id: i,
        label: i < labels.count ? labels[i] : "",
        text: text,
        comment: rawComment,
        token: OwlCandidateToken(
          sessionID: currentSessionID,
          generation: currentGen,
          candidateID: i,
          isAbsolute: false
        )
      )
    }

    OwlAICandidateLayout.applyJevRerank(
      into: &engineModels,
      elevatedIndex: activeJevRerankIndex,
      ticket: activeJevRerankTicket,
      currentSessionID: currentSessionID,
      currentGen: currentGen,
      rawInput: input,
      page: page,
      labels: labels,
      allLocalCandidates: activeJevLocalCandidates
    )

    activeAICandidateSlot = OwlAICandidateLayout.applyAICandidate(
      into: &engineModels,
      activeAICandidates: activeAICandidates,
      activeAICandidateTicket: activeAICandidateTicket,
      currentSessionID: currentSessionID,
      currentGen: currentGen,
      rawInput: input,
      page: page,
      pageSize: pageSize,
      labels: labels
    )
    lastComposedCandidates = engineModels
    return engineModels
  }

  func token(at index: Int) -> OwlCandidateToken? {
    guard lastComposedCandidates.indices.contains(index) else { return nil }
    return lastComposedCandidates[index].token
  }

  func aiText(for token: OwlCandidateToken) -> String? {
    guard token.source == .ai, let slot = activeAICandidateSlot,
          self.token(at: slot) == token, let session = engineSession, session.isValid,
          token.sessionID == session.sessionID, token.generation == session.generation,
          activeAICandidateTicket?.rawInput == session.input() else { return nil }
    return activeAICandidates.first
  }

  func selection(keycode: UInt32, modifiers: UInt32) -> OwlCandidateToken? {
    if shouldInterceptForAICandidate(keycode: keycode, modifiers: modifiers), let slot = activeAICandidateSlot {
      // An expired shortcut must fall through to ordinary key processing.
      guard let token = token(at: slot), aiText(for: token) != nil else { return nil }
      return token
    }
    guard let slot = shouldInterceptForJevRerank(keycode: keycode, modifiers: modifiers) else { return nil }
    return token(at: slot)
  }

  func shouldInterceptForAICandidate(keycode: UInt32, modifiers: UInt32) -> Bool {
    guard let slotIndex = activeAICandidateSlot, !activeAICandidates.isEmpty else { return false }
    let blocked = kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue
    guard (modifiers & blocked) == 0 else { return false }

    let numberKey = UInt32(XK_1) + UInt32(slotIndex)
    let keypadKey = UInt32(XK_KP_1) + UInt32(slotIndex)
    if keycode == numberKey || keycode == keypadKey {
      return true
    }

    if currentHighlightedCandidateIndex == slotIndex {
      if keycode == UInt32(XK_space) || keycode == UInt32(XK_Return) || keycode == UInt32(XK_KP_Enter) {
        return true
      }
    }

    return false
  }

  func shouldInterceptForJevRerank(keycode: UInt32, modifiers: UInt32) -> Int? {
    guard activeJevRerankIndex != nil, !lastComposedCandidates.isEmpty else { return nil }
    guard let ticket = activeJevRerankTicket, isCurrent(ticket) else { return nil }
    let blocked = kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue
    guard (modifiers & blocked) == 0 else { return nil }

    // Space / Enter with currentHighlightedCandidateIndex
    if keycode == UInt32(XK_space) || keycode == UInt32(XK_Return) || keycode == UInt32(XK_KP_Enter) {
      if currentHighlightedCandidateIndex >= 0 && currentHighlightedCandidateIndex < lastComposedCandidates.count {
        return currentHighlightedCandidateIndex
      }
    }

    let numberKeyCodes: [UInt32] = [XK_1, XK_2, XK_3, XK_4, XK_5, XK_6, XK_7, XK_8, XK_9].map { UInt32($0) }
    let keypadKeyCodes: [UInt32] = [XK_KP_1, XK_KP_2, XK_KP_3, XK_KP_4, XK_KP_5, XK_KP_6, XK_KP_7, XK_KP_8, XK_KP_9].map { UInt32($0) }
    for (i, code) in numberKeyCodes.enumerated() where keycode == code && i < lastComposedCandidates.count {
      return i
    }
    for (i, code) in keypadKeyCodes.enumerated() where keycode == code && i < lastComposedCandidates.count {
      return i
    }

    return nil
  }
}

/// Shared predicate for "this error is a cancellation" so the cloud service and the
/// selection-polish handler both swallow a superseded request the SAME way (B8). A cancelled
/// request must be SILENT: the `isCurrent` staleness gate does NOT suppress it (a newer same-lane
/// action can supersede on a still-current snapshot), so without this a cancelled fetch would
/// surface a spurious error toast.
enum OwlLaneCancellation {
  static func isCancellation(_ error: Error) -> Bool {
    if error is CancellationError { return true }
    if (error as? URLError)?.code == .cancelled { return true }
    if Task.isCancelled { return true }
    return false
  }
}
