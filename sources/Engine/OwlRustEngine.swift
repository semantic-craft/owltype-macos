//
//  OwlRustEngine.swift
//  Owltype
//
//  Swift adapter conforming to `InputEngine` / `EngineSession` on top of the Metasequoia
//  (`msime`) Rust engine via the narrow C-ABI (`owl_msime_ffi.h`, issue #249).
//

import CryptoKit
import Foundation

// MARK: - Schema Mapping

/// Native adapter for Rust-owned configuration. The catalog is decoded once.
enum OwlRustSchemaMap {
  static func initialASCIIMode(forApp bundleID: String, englishBundleIDs: [String],
                              defaultASCIIMode: Bool) -> Bool {
    OwlAppCore.required(["operation": "initial_ascii_mode", "bundle_id": bundleID,
                         "english_bundle_ids": englishBundleIDs, "default_ascii": defaultASCIIMode] as OwlFields)
  }
  static func isTraditionalSchema(_ id: String) -> Bool { configuration(id).traditional }
  static let supportedSchemas = OwlKeyboardCore.keyboardCatalog.schemas.map { (id: $0.id, name: $0.name) }
  private static let configurations = Dictionary(uniqueKeysWithValues:
    OwlKeyboardCore.keyboardCatalog.schemas.map { ($0.id, $0) })
  static func configuration(_ id: String) -> OwlKeyboardCore.SchemaConfiguration {
    configurations[id] ?? OwlAppCore.required(["operation": "keyboard_schema", "schema": id] as OwlFields)
  }
  static func displayName(for id: String) -> String {
    configurations[id]?.name ?? id
  }
}

// MARK: - Rerank, Traits & Controller Service Ports

enum OwlSettledRerankTiming {
  static let debounce: TimeInterval = 0.15
  static let pollInterval: TimeInterval = 1.0 / 60.0
  static let modelLoadPollInterval: TimeInterval = 0.05
}

struct OwlSettledRerankTicket: Equatable, Sendable {
  let sessionID: UInt64
  let generation: UInt64
  let rawInput: String
  let configurationEpoch: UInt64

  func isCurrent(
    sessionID: UInt64,
    generation: UInt64,
    rawInput: String,
    configurationEpoch: UInt64
  ) -> Bool {
    self.sessionID == sessionID
      && self.generation == generation
      && self.rawInput == rawInput
      && self.configurationEpoch == configurationEpoch
  }
}

struct OwlSettledRerankStartResult: Equatable, Sendable {
  let token: UInt64?
  let current: Bool
  let moved: Bool
  let error: String?

  static let noWork = OwlSettledRerankStartResult(
    token: nil,
    current: true,
    moved: false,
    error: nil
  )
}

struct OwlSettledRerankPollResult: Equatable, Sendable {
  let pending: Bool
  let current: Bool
  let moved: Bool
  let error: String?

  static let doneWithoutChange = OwlSettledRerankPollResult(
    pending: false,
    current: false,
    moved: false,
    error: nil
  )
}

struct OwlEngineTraits {
  let sharedDataDir: URL
  let userDataDir: URL
}

typealias EngineNotificationHandler = (UInt64, String, String?) -> Void

@MainActor
protocol SnapshotReading: AnyObject {
  var current: OwlCompositionSnapshot? { get }
}

extension OwlSnapshotRegistry: SnapshotReading {}

@MainActor
protocol SnapshotEmitting: AnyObject {
  func emitComposing(rawInput: String)
  func emitCleared()
}

extension OwlSnapshotEmitter: SnapshotEmitting {}

// MARK: - OwlRustSession

class OwlRustSession {
  var sessionID: UInt64
  private var handle: OpaquePointer?
  private weak var ownerEngine: OwlRustEngine?
  private var activeSchemaId: String
  private var pendingCommitText: String?
  private var lastCommittedRawInput: String?
  private var latestSnapshot: OwlRustSnapshotDTO?
  private var latestGeneration: UInt64 = 0
  private var caretByteOffset: Int = 0
  private var preeditCaretByteOffset: Int = 0
  private let decoder = JSONDecoder()
  private var keyPreferences = OwlMsimeKeyEvent()
  private var keyGeneration: UInt64?
  private var appliedGeneration: UInt64?
  private var pendingIdleSettings = false
  private var lastAppliedPageSize: Int = 0
  private var lastAppliedASCIIPunct: Bool?
  private var lastAppliedFuzzyMask: UInt32 = 0
  private var lastAppliedWubiCandidateMode: String = ""
  /// One slot per `OwlKeyboardSwitch.engineOptions` entry, in the same order.
  private var lastAppliedEngineOptions = [Bool?](
    repeating: nil, count: OwlKeyboardSwitch.engineOptions.count
  )
  private var lastAppliedHostPhrases: String = ""
  private var lastAppliedRerankConfiguration: OwlRerankConfiguration?
  private var lastRerankStatusRefresh: UInt64 = 0
  private let resourceRoot: URL?
  private(set) var rerankConfigurationEpoch: UInt64 = 0
  private(set) var settledRerankReady = false
  private(set) var settledRerankLoading = false
  private var optionFlags: [EngineOption: Bool] = [
    .linear: true
  ]
  private var properties: [String: String] = [:]
  /// The parser in Rust resets its token stack on the first event after a host interruption.
  private(set) var isInDollarFragment = false

  func interruptDollarFragment() {
    isInDollarFragment = false
  }
  private var shiftKeyArmed = false

  var generation: UInt64 {
    latestGeneration
  }

  private var isTraditionalEnabled: Bool {
    OwlRustSchemaMap.isTraditionalSchema(activeSchemaId) || (optionFlags[.traditional] ?? false)
  }

  private func convertToTraditionalIfNeeded(_ text: String, forCandidateDisplay: Bool = false) -> String {
    guard isTraditionalEnabled, !text.isEmpty else { return text }
    if text.hasPrefix(OwlTemplateStore.candidatePrefix) {
      guard forCandidateDisplay else { return text }
      if let closeBracket = text.firstIndex(of: "]") {
        let nextIdx = text.index(after: closeBracket)
        let prefix = String(text[..<nextIdx])
        let title = String(text[nextIdx...])
        let convertedTitle = OwlPinnedWords.hansToHant(title)
        return prefix + convertedTitle
      }
      return text
    }
    return OwlPinnedWords.hansToHant(text)
  }

  init(
    sessionID: UInt64,
    handle: OpaquePointer? = nil,
    ownerEngine: OwlRustEngine? = nil,
    initialSchemaId: String = "rime_ice",
    resourceRoot: URL? = nil
  ) {
    self.sessionID = sessionID
    self.resourceRoot = resourceRoot
    self.handle = handle
    self.ownerEngine = ownerEngine
    self.activeSchemaId = initialSchemaId
    if handle != nil {
      _ = selectSchema(initialSchemaId)
      refreshSnapshot()
    }
  }

  deinit {
    destroy()
  }

  var isValid: Bool {
    handle != nil
  }

  func disarmShiftTap() { shiftKeyArmed = false }

  func willToggleASCIIMode(on event: OwlKeyEvent) -> Bool {
    shiftKeyArmed && event.lastModifiers.contains(.shift) && !event.modifierFlags.contains(.shift)
  }

  func replayPreservingShiftTap(_ replay: () -> Bool) -> Bool {
    let armed = shiftKeyArmed
    defer { shiftKeyArmed = armed }
    return replay()
  }

  // Programmatic input (pin replay, session restoration) already has a resolved key.
  func process(keycode: UInt32, modifiers: UInt32) -> Bool {
    let resolved = keycode == UInt32(XK_4) && modifiers == kShiftMask.rawValue ? UInt32(XK_dollar) : keycode
    return processEngineKey(keycode: resolved, modifiers: modifiers)
  }

  func processEngineKey(keycode: UInt32, modifiers: UInt32) -> Bool {
    route(.init(replay: keycode, modifiers: modifiers))?.handled ?? false
  }

  private static var cachePreferences: Bool {
    guard let value = getenv("OWLTYPE_NO_HOTPATH_PREF_CACHE") else { return true }
    return strcmp(value, "1") != 0
  }

  private var isIdle: Bool {
    latestSnapshot?.rawInput.isEmpty != false && latestSnapshot?.preedit.isEmpty != false
  }

  private func syncForKey(generation: UInt64) {
    // The same defaults generation may still have work deferred until composition ends.
    if appliedGeneration == generation && !(pendingIdleSettings && isIdle) {
      if let configuration = lastAppliedRerankConfiguration {
        refreshRerankStatus(configuration, forceStatus: false)
      }
      return
    }
    let idle = isIdle
    if syncRuntimePreferences(includeHostPhrases: false) {
      appliedGeneration = generation
      pendingIdleSettings = !idle
    }
  }

  private func loadPreferences(into event: inout OwlMsimeKeyEvent, cached: Bool) {
    let sync = event.event_type != 12 && !option(.asciiMode)
    guard cached else {
      if sync { syncRuntimePreferences(includeHostPhrases: false) }
      event.loadPreferences()
      return
    }

    let generation = OwlKeyboardSettings.live.generation
    if sync { syncForKey(generation: generation) }
    // Never retain the input characters, modifiers or per-event session flags.
    if keyGeneration != generation {
      keyPreferences.loadPreferences()
      keyGeneration = generation
    }
    event.shift_switch = keyPreferences.shift_switch
    event.old_caps = keyPreferences.old_caps
    event.slash_menu = keyPreferences.slash_menu
    event.angle_menu = keyPreferences.angle_menu
    event.select23 = keyPreferences.select23
    event.minus_equals = keyPreferences.minus_equals
    event.brackets = keyPreferences.brackets
    event.comma_period = keyPreferences.comma_period
  }

  func route(_ input: OwlMsimeKeyEvent, onSlash: () -> Void = {}) -> OwlKeyResult? {
    guard let handle else { return nil }
    var event = input
    let cached = Self.cachePreferences
    loadPreferences(into: &event, cached: cached)
    event.ascii = option(.asciiMode)
    event.full_shape = option(.fullShape)
    event.linear = option(.linear)
    event.shuangpin = activeSchemaId.hasPrefix("double_pinyin")
    event.armed = shiftKeyArmed
    event.fragment = isInDollarFragment
    guard let raw = owl_msime_session_key_json(handle, event) else { return nil }
    defer { owl_msime_string_free(raw) }
    guard let result = try? (cached ? decoder : JSONDecoder()).decode(
      OwlKeyResult.self, from: Data(bytes: raw, count: strlen(raw))
    ) else { return nil }
    shiftKeyArmed = result.armed
    isInDollarFragment = result.fragment
    if result.slash { onSlash() }
    if let frame = result.frame { _ = applyActionResponse(frame) }
    if let ascii = result.ascii { recordOption(.asciiMode, ascii, notify: true) }
    if let punct = result.punct {
      OwlKeyboardSettings.live.cjkPunctToggle = punct
      lastAppliedASCIIPunct = punct
      recordOption(.asciiPunct, punct, notify: true)
    }
    return result
  }

  /// Native application chords finish the highlighted conversion before passthrough.
  /// Dedicated IME shortcuts and segment editing are resolved before this boundary.
  @discardableResult
  func finishNativeComposition(onFocusLoss: Bool = false) -> Bool {
    interruptDollarFragment()
    let action = onFocusLoss ? "finish_on_focus_loss" : "finish"
    guard let response = sendAction(["op": action]), response.isOK else { return false }
    _ = applyActionResponse(response)
    return true
  }

  func balanceHostPairedPunctuation() {
    _ = applyActionResponse(sendAction(["op": "balance_pair"]))
  }

  var acceptsHostSmartPunctuation: Bool { latestSnapshot?.localMode == "none" }

  func acceptsDollarFragment(modifiers: UInt32) -> Bool {
    let blocked = kControlMask.rawValue | kAltMask.rawValue | kSuperMask.rawValue | kLockMask.rawValue
    guard modifiers & blocked == 0, !option(.asciiMode), !option(.fullShape),
          let snapshot = latestSnapshot else { return false }
    return snapshot.localMode == "none" || !snapshot.spellingSymbols.contains("$")
  }

  func processHostASCIIPunctuation(_ character: String) -> Bool {
    applyActionResponse(sendAction(["op": "punctuation", "ch": character, "ascii": true]))
  }

  func takeCommit() -> String? {
    defer { pendingCommitText = nil }
    return pendingCommitText
  }

  func lastCommittedInput() -> String? {
    lastCommittedRawInput
  }

  func status() -> EngineStatus? {
    guard handle != nil else { return nil }
    return EngineStatus(
      schemaId: activeSchemaId,
      isASCIIMode: optionFlags[.asciiMode] ?? false,
      isASCIIPunct: optionFlags[.asciiPunct] ?? false,
      isFullShape: optionFlags[.fullShape] ?? false
    )
  }

  func composition() -> EngineComposition? {
    guard handle != nil else { return nil }
    if latestSnapshot == nil {
      refreshSnapshot()
    }
    // Like the former Rime seam's valid empty context, a cleared snapshot must reach the renderer:
    // nil only hides the panel and leaves the host's previous marked text in place.
    guard let snap = latestSnapshot else {
      return nil
    }
    let preedit = snap.preedit.isEmpty ? snap.rawInput : snap.preedit
    let utf8Count = preedit.utf8.count
    let candidates = snap.candidates.map {
      EngineCandidate(
        text: convertToTraditionalIfNeeded($0.text, forCandidateDisplay: true),
        comment: $0.comment
      )
    }
    let pageSize = max(1, snap.pageSize)
    let labels = (1...pageSize).map { "\($0)" }
    let highlighted = min(max(0, snap.highlightedIndex), max(0, candidates.count - 1))
    let preview = candidates.indices.contains(highlighted) ? candidates[highlighted].text : preedit
    let effectiveCaret = min(max(0, preeditCaretByteOffset), utf8Count)

    return EngineComposition(
      preedit: preedit,
      selStart: 0,
      selEnd: utf8Count,
      cursorPos: effectiveCaret,
      commitTextPreview: preview,
      candidates: candidates,
      labels: labels,
      pageNo: snap.page,
      pageSize: pageSize,
      isLastPage: !snap.hasMorePages,
      highlightedIndex: highlighted
    )
  }

  func input() -> String? {
    guard handle != nil else { return nil }
    if latestSnapshot == nil {
      refreshSnapshot()
    }
    return latestSnapshot?.rawInput ?? ""
  }

  func caretPos() -> Int {
    caretByteOffset
  }

  func clearComposition() {
    interruptDollarFragment()
    guard handle != nil else { return }
    _ = applyActionResponse(sendAction(["op": "clear"]))
  }

  func selectCandidate(_ index: Int) -> Bool {
    guard handle != nil, index >= 0 else { return false }
    return applyActionResponse(sendAction(["op": "select_visible", "index": index]))
  }

  func selectCandidateAbsolute(_ index: Int) -> Bool {
    guard handle != nil, index >= 0 else { return false }
    return applyActionResponse(sendAction([
      "op": "select_token",
      "index": index,
      "is_absolute": true
    ]))
  }

  func selectCandidate(_ token: OwlCandidateToken) -> Bool {
    guard handle != nil, token.candidateID >= 0 else { return false }
    if token.sessionID != 0 && token.sessionID != sessionID {
      return false
    }
    var payload: [String: Any] = [
      "op": "select_token",
      "index": token.candidateID,
      "is_absolute": token.isAbsolute
    ]
    if token.generation != 0 {
      payload["generation"] = token.generation
    }
    return applyActionResponse(sendAction(payload))
  }

  func removeCandidate(_ token: OwlCandidateToken) -> Bool {
    guard handle != nil, token.candidateID >= 0, !token.isAbsolute,
          token.sessionID == sessionID, token.generation != 0 else { return false }
    return applyActionResponse(sendAction([
      "op": "remove_token", "index": token.candidateID,
      "generation": token.generation, "is_absolute": false
    ]))
  }

  func peekCandidates(from index: Int, count: Int) -> [EngineCandidate] {
    guard handle != nil, count > 0 else { return [] }
    guard let dto = sendAction([
      "op": "peek_candidates",
      "start": max(0, index),
      "count": count
    ]), dto.isOK else {
      return []
    }
    if let gen = dto.generation {
      latestGeneration = gen
    }
    return dto.candidates.map {
      EngineCandidate(
        text: convertToTraditionalIfNeeded($0.text, forCandidateDisplay: true),
        comment: $0.comment
      )
    }
  }

  func changePage(up: Bool) -> Bool {
    guard handle != nil else { return false }
    return applyActionResponse(sendAction(["op": "turn_page", "delta": up ? -1 : 1]))
  }

  func selectSchema(_ id: String) -> Bool {
    interruptDollarFragment()
    guard handle != nil,
          OwlRustSchemaMap.supportedSchemas.contains(where: { $0.id == id }) else {
      return false
    }
    let schema = OwlRustSchemaMap.configuration(id)
    var selection: [String: Any] = ["mode": schema.inputMode, "scheme": schema.pinyinScheme]
    if schema.inputMode == "wubi" { selection["profile"] = schema.wubiProfile }
    if schema.pinyinScheme == "custom" {
      guard let table = schema.customProfile else { return false }
      selection["custom_profile"] = table
    }
    guard applyRuntimePreferences(includeHostPhrases: true, selection: selection) else { return false }
    syncRerankConfiguration()
    activeSchemaId = id
    ownerEngine?.recordSelectedSchema(id)
    return true
  }

  @discardableResult
  func syncRuntimePreferences(includeHostPhrases: Bool) -> Bool {
    guard handle != nil, applyRuntimePreferences(includeHostPhrases: includeHostPhrases) else {
      return false
    }
    syncRerankConfiguration()
    return true
  }

  // Publish the new preference cache only after Rust accepts the entire update.
  private func applyRuntimePreferences(
    includeHostPhrases: Bool, selection: [String: Any]? = nil
  ) -> Bool {
    let settings = OwlKeyboardSettings.live
    let idle = selection != nil || isIdle
    let deferred = OwlKeyboardCore.keyboardCatalog.idleSettings
    let page = idle ? settings.pageSize : lastAppliedPageSize
    let mask = idle || !deferred.contains("fuzzyRules") ? settings.fuzzyMask : lastAppliedFuzzyMask
    let mode = idle || !deferred.contains("wubiCandidateMode")
      ? settings.wubiCandidateMode.rawValue : lastAppliedWubiCandidateMode
    let punct = settings.cjkPunctToggle
    let phrases = includeHostPhrases && idle ? ownerEngine?.loadPackedHostPhrases() ?? lastAppliedHostPhrases : lastAppliedHostPhrases
    var patch = selection ?? [:]
    if page != lastAppliedPageSize { patch["page_size"] = page }
    if mask != lastAppliedFuzzyMask { patch["mask"] = mask }
    if mode != lastAppliedWubiCandidateMode { patch["candidate_mode"] = mode }
    if phrases != lastAppliedHostPhrases { patch["text"] = phrases }
    var options: [String: Bool] = [:]
    var applied = lastAppliedEngineOptions
    for (index, option) in OwlKeyboardSwitch.engineOptions.enumerated() where idle || !option.requiresIdle {
      let value = settings.load(option.toggle)
      if value != applied[index] {
        options[option.name] = value
        applied[index] = value
      }
    }
    if punct != lastAppliedASCIIPunct { options[EngineOption.asciiPunct.rawValue] = punct }
    if !options.isEmpty { patch["options"] = options }
    guard !patch.isEmpty else { return true }
    patch["op"] = "configure"
    guard let frame = sendAction(patch), frame.isOK else { return false }
    lastAppliedPageSize = page
    lastAppliedFuzzyMask = mask
    lastAppliedWubiCandidateMode = mode
    lastAppliedEngineOptions = applied
    lastAppliedASCIIPunct = punct
    optionFlags[.asciiPunct] = punct
    lastAppliedHostPhrases = phrases
    _ = applyActionResponse(frame)
    return true
  }

  func syncRerankPreferences() {
    syncRerankConfiguration(forceStatus: true)
  }

  func startSettledRerank() -> OwlSettledRerankStartResult {
    guard handle != nil, settledRerankReady else { return .noWork }
    let result = callRerankJSON(
      owl_msime_session_start_settled_rerank_json,
      fallback: OwlRustSettledRerankResponseDTO(
        status: "done",
        token: nil,
        current: false,
        moved: false,
        error: "cannot start settled rerank"
      )
    )
    let token = result.status == "pending" ? result.token : nil
    if result.current == true, result.moved == true {
      refreshSnapshot()
    }
    return OwlSettledRerankStartResult(
      token: token,
      current: result.current ?? false,
      moved: result.moved ?? false,
      error: result.error
    )
  }

  func pollSettledRerank(token: UInt64, accept: Bool) -> OwlSettledRerankPollResult {
    guard handle != nil else { return .doneWithoutChange }
    let result = callRerankJSON(
      { ptr in
        owl_msime_session_poll_settled_rerank_json(ptr, token, accept)
      },
      fallback: OwlRustSettledRerankResponseDTO(
        status: "done",
        token: nil,
        current: false,
        moved: false,
        error: "cannot poll settled rerank"
      )
    )
    if result.current == true, result.moved == true {
      refreshSnapshot()
    }
    return OwlSettledRerankPollResult(
      pending: result.status == "pending",
      current: result.current ?? false,
      moved: result.moved ?? false,
      error: result.error
    )
  }

  func option(_ option: EngineOption) -> Bool {
    optionFlags[option] ?? false
  }

  func setOption(_ option: EngineOption, _ value: Bool, notify: Bool = true) {
    if option == .asciiMode || option == .fullShape { interruptDollarFragment() }
    if option != .asciiMode && option != .fullShape {
      _ = sendAction(["op": "set_option", "name": option.rawValue, "value": value])
    }
    recordOption(option, value, notify: notify)
  }

  private func recordOption(_ option: EngineOption, _ value: Bool, notify: Bool) {
    let previous = optionFlags[option] ?? false
    optionFlags[option] = value
    if notify && previous != value {
      ownerEngine?.notifyOptionChanged(sessionID: sessionID, optionName: option.rawValue, value: value)
    }
  }

  func setProperty(name: String, value: String) {
    properties[name] = value
    if name == OwlPinnedWords.property, handle != nil {
      let sources = OwlPinnedWords.traditionalSources(engineValue: value)
      if let dto = sendAction(["op": "set_pinned_words", "text": value, "traditional_sources": sources.map(\.actionPayload)]), dto.isOK {
        latestSnapshot = dto
        latestGeneration = dto.generation ?? latestGeneration
        caretByteOffset = dto.caretPosition ?? dto.rawInput.utf8.count
        preeditCaretByteOffset = dto.preeditCaretByte ?? dto.preedit.utf8.count
      }
    }
  }

  func stateLabel(option name: String, state: Bool, abbreviated: Bool) -> String? {
    _ = abbreviated
    switch name {
    case EngineOption.asciiMode.rawValue:
      return state ? "英" : "中"
    case EngineOption.asciiPunct.rawValue:
      return state ? ".，" : "。，"
    case EngineOption.fullShape.rawValue:
      return state ? "全" : "半"
    case EngineOption.traditional.rawValue:
      return state ? "繁" : "简"
    case EngineOption.emojiSuggestion.rawValue:
      return state ? "😄" : "👍"
    default:
      return nil
    }
  }

  func destroy() {
    interruptDollarFragment()
    if let ptr = handle {
      owl_msime_session_destroy(ptr)
      handle = nil
    }
    ownerEngine?.removeSession(id: sessionID)
  }

  // MARK: - FFI Bridge Helpers

  private func syncRerankConfiguration(forceStatus: Bool = false) {
    guard handle != nil, let ownerEngine else { return }
    let configuration = ownerEngine.rerankConfiguration(resourcesURL: resourceRoot)
    if configuration != lastAppliedRerankConfiguration {
      guard let serialized = configuration.serialized() else { return }
      lastAppliedRerankConfiguration = configuration
      rerankConfigurationEpoch &+= 1
      let status = serialized.withCString { config in
        decodeRerankStatus(owl_msime_session_configure_rerank_json(handle, config))
      }
      applyRerankStatus(status)
      lastRerankStatusRefresh = DispatchTime.now().uptimeNanoseconds
      return
    }

    refreshRerankStatus(configuration, forceStatus: forceStatus)
  }

  private func refreshRerankStatus(_ configuration: OwlRerankConfiguration, forceStatus: Bool) {
    let rerankingEnabled = configuration.keyboard.enabled || configuration.settled.enabled
    guard rerankingEnabled else {
      settledRerankReady = false
      settledRerankLoading = false
      return
    }
    let now = DispatchTime.now().uptimeNanoseconds
    let throttle: UInt64 = 500_000_000
    guard forceStatus || now &- lastRerankStatusRefresh >= throttle else { return }
    lastRerankStatusRefresh = now
    let status = decodeRerankStatus(owl_msime_session_rerank_status_json(handle))
    applyRerankStatus(status)
  }

  private func applyRerankStatus(_ status: OwlRustRerankStatusDTO?) {
    guard let status else {
      settledRerankReady = false
      settledRerankLoading = false
      return
    }
    if let keyboard = status.keyboard {
      OwlRerankRuntimeStatusRegistry.shared.update(
        kind: .keyboard,
        state: keyboard.state,
        error: keyboard.error
      )
    }
    if let settled = status.settled {
      OwlRerankRuntimeStatusRegistry.shared.update(
        kind: .settled,
        state: settled.state,
        error: settled.error
      )
      settledRerankReady = settled.enabled == true
        && settled.state == "ready"
        && settled.attached == true
      settledRerankLoading = settled.enabled == true && settled.state == "loading"
    } else {
      settledRerankReady = false
      settledRerankLoading = false
    }
  }

  private func decodeRerankStatus(_ rawPtr: UnsafeMutablePointer<CChar>?) -> OwlRustRerankStatusDTO? {
    guard let rawPtr else { return nil }
    defer { owl_msime_string_free(rawPtr) }
    let data = Data(String(cString: rawPtr).utf8)
    return try? JSONDecoder().decode(OwlRustRerankStatusDTO.self, from: data)
  }

  private func callRerankJSON(
    _ call: (OpaquePointer) -> UnsafeMutablePointer<CChar>?,
    fallback: OwlRustSettledRerankResponseDTO
  ) -> OwlRustSettledRerankResponseDTO {
    guard let handle, let rawPtr = call(handle) else { return fallback }
    defer { owl_msime_string_free(rawPtr) }
    let data = Data(String(cString: rawPtr).utf8)
    return (try? JSONDecoder().decode(OwlRustSettledRerankResponseDTO.self, from: data))
      ?? fallback
  }

  private func refreshSnapshot() {
    guard let ptr = handle,
          let raw = owl_msime_session_snapshot_json(ptr) else { return }
    defer { owl_msime_string_free(raw) }
    let json = String(cString: raw)
    if let data = json.data(using: .utf8),
       let decoded = try? JSONDecoder().decode(OwlRustSnapshotDTO.self, from: data),
       decoded.isOK {
      latestSnapshot = decoded
      latestGeneration = decoded.generation ?? latestGeneration
      caretByteOffset = decoded.caretPosition ?? decoded.rawInput.utf8.count
      preeditCaretByteOffset = decoded.preeditCaretByte ?? decoded.preedit.utf8.count
    }
  }

  private func sendAction(_ payload: [String: Any]) -> OwlRustSnapshotDTO? {
    guard let ptr = handle,
          let reqData = try? JSONSerialization.data(withJSONObject: payload),
          let reqStr = String(data: reqData, encoding: .utf8) else {
      return nil
    }
    let rawPtr = reqStr.withCString { cStr in
      owl_msime_session_handle_action_json(ptr, cStr)
    }
    guard let rawPtr else { return nil }
    defer { owl_msime_string_free(rawPtr) }
    let respStr = String(cString: rawPtr)
    guard let respData = respStr.data(using: .utf8) else { return nil }
    return try? JSONDecoder().decode(OwlRustSnapshotDTO.self, from: respData)
  }

  private func applyActionResponse(_ dto: OwlRustSnapshotDTO?) -> Bool {
    guard let dto, dto.isOK else { return false }
    let priorRawInput = latestSnapshot?.rawInput
    latestSnapshot = dto
    latestGeneration = dto.generation ?? latestGeneration
    caretByteOffset = dto.caretPosition ?? dto.rawInput.utf8.count
    preeditCaretByteOffset = dto.preeditCaretByte ?? dto.preedit.utf8.count
    if let committed = dto.committedText, !committed.isEmpty {
      if let priorRawInput, !priorRawInput.isEmpty {
        lastCommittedRawInput = priorRawInput
      }
      pendingCommitText = convertToTraditionalIfNeeded(committed, forCandidateDisplay: false)
    }
    return dto.consumed ?? true
  }
}

// MARK: - OwlRustEngine

class OwlRustEngine {
  private var sharedSupportURL: URL?
  private var userDataURL: URL?
  private let activeGenerationProvider: (@Sendable () -> OwlRustResourceGeneration?)?
  private var cachedBundledGeneration: OwlRustResourceGeneration?
  private var selectedSchemaId: String = "rime_ice"
  private var nextSessionID: UInt64 = 1
  private var sessions: [UInt64: OwlRustSession] = [:]
  private var notificationHandler: EngineNotificationHandler?

  init(
    sharedSupportURL: URL? = Bundle.main.sharedSupportURL,
    userDataURL: URL? = OwlApp.userDir,
    activeGenerationProvider: (@Sendable () -> OwlRustResourceGeneration?)? = nil
  ) {
    self.sharedSupportURL = sharedSupportURL
    self.userDataURL = userDataURL
    self.activeGenerationProvider = activeGenerationProvider
  }

  static func makeConfiguredEngine() -> OwlRustEngine {
    return OwlRustEngine()
  }

  func configure(_ traits: OwlEngineTraits, notify: @escaping EngineNotificationHandler) {
    setNotificationHandler(notify)
    setup(traits)
  }

  func setup(_ traits: OwlEngineTraits) {
    sharedSupportURL = traits.sharedDataDir
    userDataURL = traits.userDataDir
    cachedBundledGeneration = nil
  }

  func startMaintenance(fullCheck: Bool) -> Bool {
    _ = fullCheck
    return refreshAllSessionsPreferences(includeHostPhrases: true)
  }

  func joinMaintenance() {}

  func deployConfigFile(_ fileName: String, versionKey: String) -> Bool {
    _ = fileName
    _ = versionKey
    return refreshAllSessionsPreferences(includeHostPhrases: true)
  }

  func refreshHostPhrases() -> Bool {
    refreshAllSessionsPreferences(includeHostPhrases: true)
  }

  func setNotificationHandler(_ handler: @escaping EngineNotificationHandler) {
    notificationHandler = handler
  }

  func cleanupAllSessions() {
    let currentSessions = Array(sessions.values)
    sessions.removeAll()
    for session in currentSessions {
      session.destroy()
    }
  }

  func removeSession(id: UInt64) {
    sessions.removeValue(forKey: id)
  }

  func finalize() -> Bool {
    cleanupAllSessions()
    return owl_msime_engine_finalize()
  }

  func schemaList() -> [(id: String, name: String)] {
    OwlRustSchemaMap.supportedSchemas
  }

  func currentSchema() -> String {
    selectedSchemaId
  }

  func selectSchema(_ id: String) -> Bool {
    guard OwlRustSchemaMap.supportedSchemas.contains(where: { $0.id == id }) else {
      return false
    }
    selectedSchemaId = id
    if let name = OwlRustSchemaMap.supportedSchemas.first(where: { $0.id == id })?.name {
      notifySchemaChanged(schemaId: id, schemaName: name)
    }
    return true
  }

  func version() -> String? {
    "msime-rust-0.1"
  }

  func createSession() -> OwlRustSession {
    let id = nextSessionID
    nextSessionID &+= 1
    let userRoot = userDataURL ?? OwlApp.userDir
    let userDir = userRoot.appendingPathComponent("msime-user", isDirectory: true).path
    let cacheDir = userRoot.appendingPathComponent("msime-cache", isDirectory: true).path
    let pageSize = UInt32(OwlKeyboardSettings.live.pageSize)
    let generation = resolvedSessionGeneration()

    var creationError: UnsafeMutablePointer<CChar>?
    let handle: OpaquePointer?
    if let generation {
      let auxiliaryResources = generation.resourcesURL
      handle = auxiliaryResources.path.withCString { auxiliaryCStr in
        generation.resourcesURL.path.withCString { resourcesCStr in
          userDir.withCString { userCStr in
            cacheDir.withCString { cacheCStr in
              generation.contentID.withCString { contentIDCStr in
                owl_msime_session_create_with_auxiliary_resources(
                  resourcesCStr,
                  auxiliaryCStr,
                  userCStr,
                  cacheCStr,
                  contentIDCStr,
                  pageSize,
                  &creationError
                )
              }
            }
          }
        }
      }
    } else {
      handle = nil
    }
    if let creationError {
      NSLog("OwlRustEngine: session creation failed: %s", creationError)
      owl_msime_string_free(creationError)
    }
    let session = OwlRustSession(
      sessionID: id,
      handle: handle,
      ownerEngine: self,
      initialSchemaId: selectedSchemaId,
      resourceRoot: generation?.resourcesURL
    )
    sessions[id] = session
    return session
  }

  private func resolvedSessionGeneration() -> OwlRustResourceGeneration? {
    if let activeGenerationProvider {
      if let generation = activeGenerationProvider() {
        return generation
      }
    }

    if let cachedBundledGeneration {
      return cachedBundledGeneration
    }
    guard let sharedRoot = sharedSupportURL ?? Bundle.main.sharedSupportURL else {
      NSLog("OwlRustEngine: shared support directory is unavailable")
      return nil
    }
    let environment = OwlRustResourceEnvironment.production(
      userRoot: userDataURL ?? OwlApp.userDir,
      sharedSupportURL: sharedRoot
    )
    try? environment.store.prepareMutableDirectories()
    let resourcesURL = sharedRoot.appendingPathComponent("msime", isDirectory: true)
    do {
      let digest = try Self.contentDigest(of: resourcesURL)
      let generation = OwlRustResourceGeneration(
        resourcesURL: resourcesURL,
        contentID: "seed-\(digest)"
      )
      cachedBundledGeneration = generation
      return generation
    } catch {
      NSLog("OwlRustEngine: cannot identify bundled resources: %@", error.localizedDescription)
      return nil
    }
  }

  static func contentDigest(of directory: URL) throws -> String {
    let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey]
    guard let enumerator = FileManager.default.enumerator(
      at: directory,
      includingPropertiesForKeys: keys,
      options: [.skipsHiddenFiles]
    ) else {
      throw CocoaError(.fileNoSuchFile)
    }
    let rootPrefix = directory.path.hasSuffix("/") ? directory.path : directory.path + "/"
    var files: [(relativePath: String, url: URL)] = []
    for case let fileURL as URL in enumerator {
      let values = try fileURL.resourceValues(forKeys: Set(keys))
      guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
      let relativePath = fileURL.path.hasPrefix(rootPrefix)
        ? String(fileURL.path.dropFirst(rootPrefix.count))
        : fileURL.lastPathComponent
      files.append((relativePath, fileURL))
    }
    guard !files.isEmpty else { throw CocoaError(.fileReadNoSuchFile) }

    var hasher = SHA256()
    let separator = Data([0])
    for file in files.sorted(by: { $0.relativePath < $1.relativePath }) {
      hasher.update(data: Data(file.relativePath.utf8))
      hasher.update(data: separator)
      let handle = try FileHandle(forReadingFrom: file.url)
      defer { try? handle.close() }
      while let chunk = try handle.read(upToCount: 256 * 1024), !chunk.isEmpty {
        hasher.update(data: chunk)
      }
      hasher.update(data: separator)
    }
    return hasher.finalize().map { String(format: "%02x", $0) }.joined()
  }

  func session(for id: UInt64) -> OwlRustSession {
    if let existing = sessions[id] {
      return existing
    }
    return OwlRustSession(
      sessionID: id,
      handle: nil,
      ownerEngine: self,
      initialSchemaId: selectedSchemaId
    )
  }

  fileprivate func recordSelectedSchema(_ id: String) {
    selectedSchemaId = id
  }

  fileprivate func refreshAllSessionsPreferences(includeHostPhrases: Bool) -> Bool {
    var succeeded = true
    for session in sessions.values {
      if !session.syncRuntimePreferences(includeHostPhrases: includeHostPhrases) {
        succeeded = false
      }
    }
    return succeeded
  }

  fileprivate func rerankConfiguration(resourcesURL: URL?) -> OwlRerankConfiguration {
    OwlRerankConfiguration.current(
      sharedSupportURL: sharedSupportURL ?? Bundle.main.sharedSupportURL,
      resourcesURL: resourcesURL
    )
  }

  fileprivate func loadPackedHostPhrases() -> String {
    let userRoot = userDataURL ?? OwlApp.userDir
    var lines: [String] = []
    switch OwlTemplateStore.mode(dataDir: userRoot) {
    case .unified:
      if let library = try? OwlTemplateStore.load(dataDir: userRoot) {
        let projection = OwlTemplateStore.renderCandidateProjection(library)
        if !projection.isEmpty {
          lines.append(projection)
        }
      }
    case .empty:
      break
    case .unavailable:
      return ""
    }
    let userFile = userRoot.appendingPathComponent("custom_phrase.txt")
    if let content = try? String(contentsOf: userFile, encoding: .utf8), !content.isEmpty {
      lines.append(content)
    }
    return lines.joined(separator: "\n")
  }

  fileprivate func notifyOptionChanged(sessionID: UInt64, optionName: String, value: Bool) {
    guard let handler = notificationHandler else { return }
    let payload = value ? optionName : "!\(optionName)"
    handler(sessionID, "option", payload)
  }

  private func notifySchemaChanged(schemaId: String, schemaName: String) {
    guard let handler = notificationHandler else { return }
    let payload = "\(schemaId)/\(schemaName)"
    handler(0, "schema", payload)
  }
}
