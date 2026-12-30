//
//  OwlKeyboardSettings.swift
//  法墨输入法 (Owltype) — unified injectable keyboard, fuzzy, emoji & local rerank settings
//
//  Single deep module consolidating keyboard switches, input method / scheme selection,
//  fuzzy pinyin toggles, candidate emoji, local rerank toggles, and hot-path caching behind
//  one injectable `UserDefaults` seam and one write-through lock.
//
//  Keys and stored values are user data: never rename a key or alter how a value is stored.
//

import Foundation
import Observation
import os

// MARK: - Input method & scheme value types

enum OwlInputMethod: String, CaseIterable, Sendable, Encodable {
  case pinyin
  case doublePinyin
  case wubi

  var displayName: String {
    switch self {
    case .pinyin: return "拼音输入"
    case .doublePinyin: return "双拼输入"
    case .wubi: return "五笔输入"
    }
  }
}

enum OwlWubiScheme: String, CaseIterable, Sendable, Encodable {
  case jidian86
  case pinyinMix
  case jidian98
  case pinyinMix98

  var displayName: String {
    switch self {
    case .jidian86: return "86 版五笔"
    case .pinyinMix: return "86 版五笔拼音混输"
    case .jidian98: return "98 版五笔"
    case .pinyinMix98: return "98 版五笔拼音混输"
    }
  }
}

enum OwlWubiCandidateMode: String, CaseIterable, Sendable, Encodable {
  case normal
  case singleFirst
  case singleOnly

  var displayName: String {
    switch self {
    case .normal: return "默认"
    case .singleFirst: return "单字优先"
    case .singleOnly: return "纯单字"
    }
  }
}

enum OwlDoublePinyin: String, CaseIterable, Sendable, Encodable {
  case flypy
  case mspy
  case shoudao
  case ziranma
  case sogou
  case abc
  case ziguang
  case jiajia

  var displayName: String {
    switch self {
    case .flypy: return "小鹤双拼"
    case .mspy: return "微软双拼"
    case .shoudao: return "手心双拼"
    case .ziranma: return "自然码双拼"
    case .sogou: return "搜狗双拼"
    case .abc: return "智能ABC双拼"
    case .ziguang: return "紫光双拼"
    case .jiajia: return "拼音加加双拼"
    }
  }
}

// MARK: - Keyboard switch catalog

/// One boolean switch on the 键盘输入 / 快捷键设置 pages. Metadata (UserDefaults key, default,
/// application target, idle requirement, reapply policy) is decoded once from Rust's catalog.
enum OwlKeyboardSwitch: Int, CaseIterable, Sendable {
  case wubiAutoCommitUnique
  case wubiFifthCodeTopCommit
  case wubiCodeHint
  case wubiZWildcard
  case wubiAutoClear
  case wubiZReverseLookup
  case wubiEnglishChannel
  case wubiUserDictLearning
  case quickPhraseCandidates
  case cjkPunctToggle
  case shiftSwitchCJK
  case goodOldCapsLock
  case pageMinusEquals
  case pageBrackets
  case pageCommaPeriod
  case select23Semicolon
  case slashSymbolMenu
  case angleSymbolMenu
  case traditionalOutput
  case defaultAsciiMode
  case defaultFullShape
  case autoPairBrackets
  case smartPunctuation
  case smartPunctuationRepeat
  case smartPunctuationSpace
  case cjkEnglishSpacing
  case cjkNumberSpacing

  enum Application: Equatable, Sendable {
    case engineOption(String)
    case sessionOption(EngineOption)
    case host
  }

  struct Metadata: Sendable {
    let key: String
    let defaultValue: Bool
    let application: Application
    let reappliesConfiguration: Bool
    let requiresIdle: Bool
  }

  private static let metadataByID: [String: OwlKeyboardCore.KeyboardSwitch] = Dictionary(
    uniqueKeysWithValues: OwlKeyboardCore.keyboardCatalog.switches.map { ($0.id, $0) }
  )

  private static let rows: [Metadata] = allCases.map(\.makeRow)

  /// Engine-option switches in catalog order. The Rust session keeps one last-applied slot
  /// per entry so per-keystroke sync allocates nothing and hashes no strings.
  static let engineOptions: [(name: String, toggle: OwlKeyboardSwitch, requiresIdle: Bool)] =
    allCases.compactMap { toggle in
      guard case .engineOption(let name) = toggle.row.application else { return nil }
      return (name, toggle, toggle.row.requiresIdle)
    }

  var row: Metadata { Self.rows[rawValue] }
  var key: String { row.key }
  var defaultValue: Bool { row.defaultValue }

  private var makeRow: Metadata {
    guard let metadata = Self.metadataByID[String(describing: self)] else {
      preconditionFailure("Missing keyboard catalog entry for \(self)")
    }
    let application: Application
    switch metadata.application {
    case "engine": application = .engineOption(metadata.option)
    case "session": application = .sessionOption(EngineOption(rawValue: metadata.option)!)
    default: application = .host
    }
    return Metadata(
      key: metadata.key,
      defaultValue: metadata.defaultValue,
      application: application,
      reappliesConfiguration: metadata.reappliesConfiguration,
      requiresIdle: metadata.requiresIdle
    )
  }
}

// MARK: - Fuzzy pinyin

enum OwlFuzzyPair: String, CaseIterable, Sendable {
  case zhz
  case chc
  case shs
  // swiftlint:disable identifier_name
  case nl
  case rl
  case fh
  // swiftlint:enable identifier_name
  case anang
  case eneng
  case ining

  private static let defaultsByKey: [String: Bool] = Dictionary(
    uniqueKeysWithValues: OwlKeyboardCore.keyboardCatalog.fuzzy.map { ($0.key, $0.defaultValue) }
  )

  var key: String {
    switch self {
    case .zhz: return "OwlFuzzyZhZ"
    case .chc: return "OwlFuzzyChC"
    case .shs: return "OwlFuzzyShS"
    case .nl: return "OwlFuzzyNL"
    case .rl: return "OwlFuzzyRL"
    case .fh: return "OwlFuzzyFH"
    case .anang: return "OwlFuzzyAnAng"
    case .eneng: return "OwlFuzzyEnEng"
    case .ining: return "OwlFuzzyInIng"
    }
  }

  var defaultValue: Bool { Self.defaultsByKey[key] ?? false }
}

/// Plain, `Sendable` snapshot of the nine 模糊拼音 toggles.
struct OwlFuzzySnapshot: Sendable, Equatable, Encodable {
  let zhz: Bool
  let chc: Bool
  let shs: Bool
  // swiftlint:disable identifier_name
  let nl: Bool
  let rl: Bool
  let fh: Bool
  // swiftlint:enable identifier_name
  let anang: Bool
  let eneng: Bool
  let ining: Bool

  /// Values in UI order expected by Rust's `keyboard_fuzzy_mask`.
  var orderedValues: [Bool] {
    [zhz, chc, shs, nl, rl, fh, anang, eneng, ining]
  }

  var enabledCount: Int {
    orderedValues.lazy.filter { $0 }.count
  }

  subscript(_ pair: OwlFuzzyPair) -> Bool {
    switch pair {
    case .zhz: return zhz
    case .chc: return chc
    case .shs: return shs
    case .nl: return nl
    case .rl: return rl
    case .fh: return fh
    case .anang: return anang
    case .eneng: return eneng
    case .ining: return ining
    }
  }
}

enum OwlKeyboardCore {
  struct KeyboardSwitch: Decodable {
    let id: String
    let key: String
    let defaultValue: Bool
    let application: String
    let option: String
    let requiresIdle: Bool
    let reappliesConfiguration: Bool
  }
  struct FuzzySwitch: Decodable {
    let key: String
    let defaultValue: Bool
  }
  struct SchemaConfiguration: Decodable {
    let id: String
    let name: String
    let inputMode: String
    let wubiProfile: String
    let pinyinScheme: String
    let traditional: Bool
    let customProfile: [String: [[String]]]?
  }
  struct KeyboardCatalog: Decodable {
    let idleSettings: Set<String>
    let auxiliaryDefaults: [String: Bool]
    let switches: [KeyboardSwitch]
    let fuzzy: [FuzzySwitch]
    let schemas: [SchemaConfiguration]
  }
  static let keyboardCatalog: KeyboardCatalog = OwlAppCore.required(["operation": "keyboard_catalog"] as OwlFields)

  struct EffectiveKeyboard: Decodable, Sendable {
    let inputMethod: String
    let wubiScheme: String
    let doublePinyin: String
    let candidateMode: String
    let pageSize: Int
    let preferredSchemaID: String
  }

  static func resolveEffectiveKeyboard(
    inputMethod: String?,
    wubiScheme: String?,
    doublePinyin: String?,
    candidateMode: String?,
    pageSize: Int
  ) -> EffectiveKeyboard {
    OwlAppCore.required(["operation": "keyboard_effective",
      "raw": [
        "inputMethod": inputMethod,
        "wubiScheme": wubiScheme,
        "doublePinyin": doublePinyin,
        "candidateMode": candidateMode,
        "pageSize": pageSize
      ] as OwlFields
    ] as OwlFields)
  }

  static func resolveFuzzyMask(_ snapshot: OwlFuzzySnapshot) -> UInt32 {
    OwlAppCore.required(["operation": "keyboard_fuzzy_mask", "values": snapshot.orderedValues] as OwlFields)
  }

  struct KeyboardSelection: Decodable { let schema: String? }

  struct KeyboardApplication: Decodable {
    let blocked: Bool
    let effects: [String]
  }
}

extension Notification.Name {
  static let owlRerankPreferencesDidChange =
    Notification.Name("OwlExperimentalRerankPreferencesDidChange")
}

// MARK: - Keyboard settings apply plan types

enum OwlKeyboardApplyMode: Sendable, Equatable {
  case config
  case fuzzy
}

enum OwlKeyboardApplyError: LocalizedError, Equatable {
  case recoveryPending

  var errorDescription: String? { "快捷片段恢复尚未完成，请先完成恢复再应用配置。" }
}

/// Observe the injected instance, including direct writes by menu, agent and test code.
/// Notification delivery is synchronous on the writer's thread. Never hold the cache
/// lock while writing defaults or notifying Observation.
final class OwlDefaultsObserver {
  private let token: NSObjectProtocol

  init(_ defaults: UserDefaults, changed: @escaping @Sendable () -> Void) {
    token = NotificationCenter.default.addObserver(
      forName: UserDefaults.didChangeNotification, object: defaults, queue: nil
    ) { _ in changed() }
  }

  deinit { NotificationCenter.default.removeObserver(token) }
}

// MARK: - Unified OwlKeyboardSettings store

/// Injectable `@Observable` store for all keyboard input, fuzzy pinyin, candidate emoji,
/// and local rerank settings. Uses a single write-through lock so the IMK keystroke hot path
/// reads cached values without touching `UserDefaults` or Rust FFI, while staying synchronized
/// with external `UserDefaults` mutations and AppKit settings views.
@Observable
final class OwlKeyboardSettings: @unchecked Sendable {
  @TaskLocal static var live = OwlKeyboardSettings(defaults: OwlDefaults.standard)

  static let inputMethodKey = "OwlKeyboardInputMethod"
  static let wubiSchemeKey = "OwlKeyboardWubiScheme"
  static let doublePinyinKey = "OwlKeyboardDoublePinyin"
  static let wubiCandidateModeKey = "OwlKeyboardWubiCandidateMode"
  static let pageSizeKey = "OwlKeyboardPageSize"
  static let appEnglishBundleIDsKey = "OwlKeyboardAppEnglishBundleIDs"
  static let candidateEmojiKey = "OwlEmojiInCandidates"
  static let keyboardRerankKey = "OwlExperimentalKeyboardRerankEnabled"
  static let settledRerankKey = "OwlExperimentalSettledRerankEnabled"

  private struct Cache: Sendable {
    var generation: UInt64 = 0
    var switches = [Bool?](repeating: nil, count: OwlKeyboardSwitch.allCases.count)
    var effective: OwlKeyboardCore.EffectiveKeyboard?
    var snapshot: OwlFuzzySnapshot?
    var fuzzy: (snapshot: OwlFuzzySnapshot, mask: UInt32)?
  }

  private let cache = OSAllocatedUnfairLock(initialState: Cache())
  private let defaults: UserDefaults
  @ObservationIgnored private var observer: OwlDefaultsObserver?

  init(defaults: UserDefaults) {
    self.defaults = defaults
    observer = OwlDefaultsObserver(defaults) { [weak self] in
      guard let self else { return }
      self.cache.withLock { $0 = Cache(generation: $0.generation &+ 1) }
      self.withMutation(keyPath: \.defaults) {}
    }
  }

  var generation: UInt64 { cache.withLock { $0.generation } }

  // MARK: - Input method, schemes & page size

  var inputMethod: OwlInputMethod {
    get {
      access(keyPath: \.defaults)
      return OwlInputMethod(rawValue: effectiveKeyboard().inputMethod)!
    }
    set {
      defaults.set(newValue.rawValue, forKey: Self.inputMethodKey)
    }
  }

  var wubiScheme: OwlWubiScheme {
    get {
      access(keyPath: \.defaults)
      return OwlWubiScheme(rawValue: effectiveKeyboard().wubiScheme)!
    }
    set {
      defaults.set(newValue.rawValue, forKey: Self.wubiSchemeKey)
    }
  }

  var doublePinyin: OwlDoublePinyin {
    get {
      access(keyPath: \.defaults)
      return OwlDoublePinyin(rawValue: effectiveKeyboard().doublePinyin)!
    }
    set {
      defaults.set(newValue.rawValue, forKey: Self.doublePinyinKey)
    }
  }

  var wubiCandidateMode: OwlWubiCandidateMode {
    get {
      access(keyPath: \.defaults)
      return OwlWubiCandidateMode(rawValue: effectiveKeyboard().candidateMode)!
    }
    set {
      defaults.set(newValue.rawValue, forKey: Self.wubiCandidateModeKey)
    }
  }

  var pageSize: Int {
    get {
      access(keyPath: \.defaults)
      return effectiveKeyboard().pageSize
    }
    set {
      let clamped: Int = OwlAppCore.required(["operation": "keyboard_page_size_write", "value": newValue] as OwlFields)
      defaults.set(clamped, forKey: Self.pageSizeKey)
    }
  }

  var preferredSchemaID: String {
    access(keyPath: \.defaults)
    return effectiveKeyboard().preferredSchemaID
  }

  var appEnglishBundleIDs: [String] {
    get {
      access(keyPath: \.defaults)
      return defaults.stringArray(forKey: Self.appEnglishBundleIDsKey) ?? []
    }
    set {
      let normalized = Self.normalizedAppEnglishBundleIDs(from: newValue.joined(separator: "\n"))
      defaults.set(normalized, forKey: Self.appEnglishBundleIDsKey)
    }
  }

  func setAppEnglishBundleIDs(rawText: String) {
    let normalized = Self.normalizedAppEnglishBundleIDs(from: rawText)
    defaults.set(normalized, forKey: Self.appEnglishBundleIDsKey)
  }

  static func normalizedAppEnglishBundleIDs(from raw: String) -> [String] {
    OwlAppCore.required(["operation": "keyboard_bundle_ids", "raw": raw] as OwlFields)
  }

  @discardableResult
  func selectInputMethod(
    _ method: OwlInputMethod,
    applyConfig: () -> Void = {},
    onSelectSchema: (String) -> Void = { _ in }
  ) -> String? {
    inputMethod = method
    return applyKeyboardSelection("inputMethod", applyConfig: applyConfig, onSelectSchema: onSelectSchema)
  }

  @discardableResult
  func selectDoublePinyin(
    _ scheme: OwlDoublePinyin,
    applyConfig: () -> Void = {},
    onSelectSchema: (String) -> Void = { _ in }
  ) -> String? {
    doublePinyin = scheme
    return applyKeyboardSelection("doublePinyin", applyConfig: applyConfig, onSelectSchema: onSelectSchema)
  }

  @discardableResult
  func selectWubiScheme(
    _ scheme: OwlWubiScheme,
    applyConfig: () -> Void = {},
    onSelectSchema: (String) -> Void = { _ in }
  ) -> String? {
    wubiScheme = scheme
    return applyKeyboardSelection("wubiScheme", applyConfig: applyConfig, onSelectSchema: onSelectSchema)
  }

  func applyOnboardingScheme(_ schemaID: String) {
    let writes: [String: String] = OwlAppCore.required(["operation": "keyboard_onboarding", "schema": schemaID] as OwlFields)
    for (key, value) in writes { defaults.set(value, forKey: key) }
  }

  private func applyKeyboardSelection(
    _ changed: String,
    applyConfig: () -> Void,
    onSelectSchema: (String) -> Void
  ) -> String? {
    let effective = effectiveKeyboard()
    let plan: OwlKeyboardCore.KeyboardSelection = OwlAppCore.required(["operation": "keyboard_selection",
      "changed": changed,
      "raw": [
        "inputMethod": effective.inputMethod,
        "doublePinyin": effective.doublePinyin,
        "wubiScheme": effective.wubiScheme
      ]
    ] as OwlFields)
    if let schema = plan.schema {
      onSelectSchema(schema)
      applyConfig()
    }
    return plan.schema
  }

  // MARK: - Catalog boolean switches

  func load(_ toggle: OwlKeyboardSwitch) -> Bool {
    access(keyPath: \.defaults)
    return cache.withLock { state in
      if let value = state.switches[toggle.rawValue] { return value }
      let value = bool(toggle.key, fallback: toggle.defaultValue)
      state.switches[toggle.rawValue] = value
      return value
    }
  }

  private func bool(_ key: String, fallback: Bool) -> Bool {
    defaults.object(forKey: key) == nil ? fallback : defaults.bool(forKey: key)
  }

  func set(_ toggle: OwlKeyboardSwitch, _ value: Bool) {
    defaults.set(value, forKey: toggle.key)
    // Warm the invalidated slot from storage, so a racing writer wins.
    _ = load(toggle)
  }

  subscript(_ toggle: OwlKeyboardSwitch) -> Bool {
    get { load(toggle) }
    set { set(toggle, newValue) }
  }

  // Hot-path and ergonomic typed switch accessors.
  var wubiAutoCommitUnique: Bool { get { load(.wubiAutoCommitUnique) } set { set(.wubiAutoCommitUnique, newValue) } }
  var wubiFifthCodeTopCommit: Bool { get { load(.wubiFifthCodeTopCommit) } set { set(.wubiFifthCodeTopCommit, newValue) } }
  var wubiCodeHint: Bool { get { load(.wubiCodeHint) } set { set(.wubiCodeHint, newValue) } }
  var wubiZWildcard: Bool { get { load(.wubiZWildcard) } set { set(.wubiZWildcard, newValue) } }
  var wubiAutoClear: Bool { get { load(.wubiAutoClear) } set { set(.wubiAutoClear, newValue) } }
  var wubiZReverseLookup: Bool { get { load(.wubiZReverseLookup) } set { set(.wubiZReverseLookup, newValue) } }
  var wubiEnglishChannel: Bool { get { load(.wubiEnglishChannel) } set { set(.wubiEnglishChannel, newValue) } }
  var wubiUserDictLearning: Bool { get { load(.wubiUserDictLearning) } set { set(.wubiUserDictLearning, newValue) } }
  var quickPhraseCandidates: Bool { get { load(.quickPhraseCandidates) } set { set(.quickPhraseCandidates, newValue) } }
  var cjkPunctToggle: Bool { get { load(.cjkPunctToggle) } set { set(.cjkPunctToggle, newValue) } }
  var shiftSwitchCJK: Bool { get { load(.shiftSwitchCJK) } set { set(.shiftSwitchCJK, newValue) } }
  var goodOldCapsLock: Bool { get { load(.goodOldCapsLock) } set { set(.goodOldCapsLock, newValue) } }
  var pageMinusEquals: Bool { get { load(.pageMinusEquals) } set { set(.pageMinusEquals, newValue) } }
  var pageBrackets: Bool { get { load(.pageBrackets) } set { set(.pageBrackets, newValue) } }
  var pageCommaPeriod: Bool { get { load(.pageCommaPeriod) } set { set(.pageCommaPeriod, newValue) } }
  var select23Semicolon: Bool { get { load(.select23Semicolon) } set { set(.select23Semicolon, newValue) } }
  var slashSymbolMenu: Bool { get { load(.slashSymbolMenu) } set { set(.slashSymbolMenu, newValue) } }
  var angleSymbolMenu: Bool { get { load(.angleSymbolMenu) } set { set(.angleSymbolMenu, newValue) } }
  var traditionalOutput: Bool { get { load(.traditionalOutput) } set { set(.traditionalOutput, newValue) } }
  var defaultAsciiMode: Bool { get { load(.defaultAsciiMode) } set { set(.defaultAsciiMode, newValue) } }
  var defaultFullShape: Bool { get { load(.defaultFullShape) } set { set(.defaultFullShape, newValue) } }
  var autoPairBrackets: Bool { get { load(.autoPairBrackets) } set { set(.autoPairBrackets, newValue) } }
  var smartPunctuation: Bool { get { load(.smartPunctuation) } set { set(.smartPunctuation, newValue) } }
  var smartPunctuationRepeat: Bool { get { load(.smartPunctuationRepeat) } set { set(.smartPunctuationRepeat, newValue) } }
  var smartPunctuationSpace: Bool { get { load(.smartPunctuationSpace) } set { set(.smartPunctuationSpace, newValue) } }
  var cjkEnglishSpacing: Bool { get { load(.cjkEnglishSpacing) } set { set(.cjkEnglishSpacing, newValue) } }
  var cjkNumberSpacing: Bool { get { load(.cjkNumberSpacing) } set { set(.cjkNumberSpacing, newValue) } }

  /// One UI switch backed by the two legacy spacing keys.
  var cjkAlnumSpacing: Bool {
    get { cjkEnglishSpacing || cjkNumberSpacing }
    set {
      set(.cjkEnglishSpacing, newValue)
      set(.cjkNumberSpacing, newValue)
    }
  }

  // MARK: - Fuzzy pinyin

  func fuzzy(_ pair: OwlFuzzyPair) -> Bool {
    fuzzySnapshot[pair]
  }

  func setFuzzy(_ pair: OwlFuzzyPair, _ value: Bool) {
    defaults.set(value, forKey: pair.key)
  }

  @discardableResult
  func toggleFuzzy(_ pair: OwlFuzzyPair) -> Bool {
    let next = !fuzzy(pair)
    setFuzzy(pair, next)
    return next
  }

  var fuzzySnapshot: OwlFuzzySnapshot {
    access(keyPath: \.defaults)
    return cache.withLock { state in
      if let snapshot = state.snapshot { return snapshot }
      func value(_ pair: OwlFuzzyPair) -> Bool { bool(pair.key, fallback: pair.defaultValue) }
      let snapshot = OwlFuzzySnapshot(
        zhz: value(.zhz), chc: value(.chc), shs: value(.shs),
        nl: value(.nl), rl: value(.rl), fh: value(.fh),
        anang: value(.anang), eneng: value(.eneng), ining: value(.ining)
      )
      state.snapshot = snapshot
      return snapshot
    }
  }

  var fuzzyMask: UInt32 {
    fuzzyMask(for: fuzzySnapshot)
  }

  func fuzzyMask(for snapshot: OwlFuzzySnapshot) -> UInt32 {
    let cached = cache.withLock { state -> UInt32? in
      guard let entry = state.fuzzy, entry.snapshot == snapshot else { return nil }
      return entry.mask
    }
    if let cached { return cached }

    let mask = OwlKeyboardCore.resolveFuzzyMask(snapshot)
    cache.withLock { $0.fuzzy = (snapshot, mask) }
    return mask
  }

  // MARK: - Candidate emoji & local rerank

  var candidateEmojiEnabled: Bool {
    get {
      access(keyPath: \.defaults)
      return auxiliaryBool(forKey: Self.candidateEmojiKey)
    }
    set {
      defaults.set(newValue, forKey: Self.candidateEmojiKey)
    }
  }

  var keyboardRerankEnabled: Bool {
    get {
      access(keyPath: \.defaults)
      return auxiliaryBool(forKey: Self.keyboardRerankKey)
    }
    set { setRerank(newValue, key: Self.keyboardRerankKey) }
  }

  var settledRerankEnabled: Bool {
    get {
      access(keyPath: \.defaults)
      return auxiliaryBool(forKey: Self.settledRerankKey)
    }
    set { setRerank(newValue, key: Self.settledRerankKey) }
  }

  private func setRerank(_ enabled: Bool, key: String) {
    defaults.set(enabled, forKey: key)
    guard defaults === OwlDefaults.standard else { return }
    NotificationCenter.default.post(name: .owlRerankPreferencesDidChange, object: nil)
  }

  func rerankEnabled(for kind: OwlRerankModelKind) -> Bool {
    switch kind {
    case .keyboard: return keyboardRerankEnabled
    case .settled: return settledRerankEnabled
    }
  }

  // MARK: - Private helpers

  private func auxiliaryBool(forKey key: String) -> Bool {
    (defaults.object(forKey: key) as? Bool) ?? OwlKeyboardCore.keyboardCatalog.auxiliaryDefaults[key]!
  }

  private func effectiveKeyboard() -> OwlKeyboardCore.EffectiveKeyboard {
    cache.withLock { state in
      if let value = state.effective { return value }
      let value = OwlKeyboardCore.resolveEffectiveKeyboard(
        inputMethod: defaults.string(forKey: Self.inputMethodKey),
        wubiScheme: defaults.string(forKey: Self.wubiSchemeKey),
        doublePinyin: defaults.string(forKey: Self.doublePinyinKey),
        candidateMode: defaults.string(forKey: Self.wubiCandidateModeKey),
        pageSize: defaults.integer(forKey: Self.pageSizeKey)
      )
      state.effective = value
      return value
    }
  }
}

// Existing session and agent callers share the very same live instance.
// swiftlint:disable identifier_name
var OwlKeyboardPreferences: OwlKeyboardSettings { .live }
var OwlEmojiPreferences: OwlKeyboardSettings { .live }
var OwlFuzzyPreferences: OwlKeyboardSettings { .live }
// swiftlint:enable identifier_name
typealias OwlKeyboardSettingsCatalog = OwlKeyboardSettings
enum OwlKeyboardSettingsApplication { typealias Mode = OwlKeyboardApplyMode }

extension OwlFuzzySnapshot {
  static func current() -> Self { OwlKeyboardSettings.live.fuzzySnapshot }
}

extension OwlKeyboardSettings {
  // swiftlint:disable identifier_name
  var zhz: Bool { get { fuzzy(.zhz) } set { setFuzzy(.zhz, newValue) } }
  var chc: Bool { get { fuzzy(.chc) } set { setFuzzy(.chc, newValue) } }
  var shs: Bool { get { fuzzy(.shs) } set { setFuzzy(.shs, newValue) } }
  var nl: Bool { get { fuzzy(.nl) } set { setFuzzy(.nl, newValue) } }
  var rl: Bool { get { fuzzy(.rl) } set { setFuzzy(.rl, newValue) } }
  var fh: Bool { get { fuzzy(.fh) } set { setFuzzy(.fh, newValue) } }
  var anang: Bool { get { fuzzy(.anang) } set { setFuzzy(.anang, newValue) } }
  var eneng: Bool { get { fuzzy(.eneng) } set { setFuzzy(.eneng, newValue) } }
  var ining: Bool { get { fuzzy(.ining) } set { setFuzzy(.ining, newValue) } }
  // swiftlint:enable identifier_name
}

enum OwlExperimentalPreferences {
  static var selectionPolishPromptVariant: String? {
    get { OwlAISettingsStore.live.selectionPolishPromptVariant }
    set { OwlAISettingsStore.live.selectionPolishPromptVariant = newValue }
  }

  static var keyboardRerankEnabled: Bool {
    get { OwlKeyboardSettings.live.keyboardRerankEnabled }
    set { OwlKeyboardSettings.live.keyboardRerankEnabled = newValue }
  }

  static var settledRerankEnabled: Bool {
    get { OwlKeyboardSettings.live.settledRerankEnabled }
    set { OwlKeyboardSettings.live.settledRerankEnabled = newValue }
  }

  static func rerankEnabled(for kind: OwlRerankModelKind) -> Bool {
    OwlKeyboardSettings.live.rerankEnabled(for: kind)
  }
}

// MARK: - Commit transform

enum OwlCommitTransform {
  static func apply(
    to text: String,
    previous previousCharacter: Character? = nil,
    settings: OwlKeyboardSettings = .live
  ) -> String {
    let cjkAlnumSpacing = settings.cjkAlnumSpacing
    return apply(
      to: text,
      cjkEnglishSpacing: cjkAlnumSpacing,
      cjkNumberSpacing: cjkAlnumSpacing,
      previous: previousCharacter
    )
  }

  static func apply(
    to text: String,
    cjkEnglishSpacing: Bool,
    cjkNumberSpacing: Bool,
    previous previousCharacter: Character? = nil
  ) -> String {
    OwlAppCore.required(.pure, "commit_transform_apply", [
      "text": text,
      "cjk_english_spacing": cjkEnglishSpacing,
      "cjk_number_spacing": cjkNumberSpacing,
      "previous": previousCharacter.map(String.init)
    ])
  }
}
