//
//  OwlQuickSendHotKey.swift
//  法墨输入法 (Owltype) — 全局唤起热键（快捷短语面板 PR3 + 划词菜单召唤）
//
//  Both 快捷短语面板 and 划词菜单 use the SAME shape: a user-RECORDED combo inside a restricted range
//  (`OwlRecordedHotKey` + `OwlHotKeySlot` + the shared recorder below), default OFF — a global
//  hotkey shouldn't claim a key uninvited. 快捷短语面板 used to ship three Space-based presets with
//  ⌃⇧Space as the default; those rawValues are outside the recordable range and deliberately have
//  no legacy decode, so upgrading migrates them to 未设置 (product decision 2026-07-19).
//
//  ⚠️ NO Carbon `RegisterEventHotKey` here — that layer was the #118 root cause and must never
//  come back. In this IMK process, Carbon registration returns noErr and the window server then
//  CONSUMES the combo system-wide, but `kEventHotKeyPressed` is never dispatched to the in-process
//  handler (verified on real machines against both GetApplicationEventTarget and
//  GetEventDispatcherTarget, with persisted register/fire logging). Net effect: the hotkey does
//  nothing AND the combo is stolen from every app — including our own IMK-path matcher below.
//
//  The working design: both features only matter while 法墨 is the ACTIVE input source (panel needs
//  `activatedInputController`, 划词召唤 no-ops otherwise) — and in that state every keyDown already
//  flows through `OwlInputController.handle()`. `OwlHotKeyMatcher` matches the combos there;
//  no registration, no extra permissions, no reapply choreography (combos are read live).
//

import AppKit
import Carbon
import Combine
import os

/// Hotkey slots share the recorder and conflict checks. Quick-send defaults to Control Shift S,
/// AI writing panel defaults to Control Shift K, and candidate pinning defaults to Control Shift P
/// only when unclaimed; selection menu defaults off.
enum OwlHotKeySlot: CaseIterable, Sendable {
  case quickSendPanel
  case aiWritingPanel
  case selectionMenu
  /// Local to a live pinyin candidate menu; never intercepted by the global event tap.
  case pinCandidate

  // 任意提问的直达热键槽（askAnything / "OwlAskAnythingHotKey"）已退役（产品决策 2026-07-26）：
  // 任意提问是划词技能的兜底，必须带着选区从划词菜单点进（同日删掉了状态栏那个空选区入口）；
  // 旧偏好键成死数据，不迁移不解码。

  /// UserDefaults key (unchanged from the preset era — the stored values changed, not the keys).
  var defaultsKey: String {
    switch self {
    case .quickSendPanel: return "OwlQuickSendPanelHotKey"
    case .aiWritingPanel: return "OwlAIWritingHotKey"
    case .selectionMenu: return "OwlSelectionMenuHotKey"
    case .pinCandidate: return "OwlPinCandidateHotKey"
    }
  }

  var accessibilityKey: String {
    switch self {
    case .quickSendPanel: return "quickSendPanel"
    case .aiWritingPanel: return "aiWritingPanel"
    case .selectionMenu: return "selectionMenu"
    case .pinCandidate: return "pinCandidate"
    }
  }

  /// Feature name used in the recorder's labels/accessibility strings. Lives here (NOT in a
  /// `settings-` source file) so it stays invisible to `OwlSettingsCoverageTests`.
  var displayName: String {
    switch self {
    case .quickSendPanel: return "快捷片段"
    case .aiWritingPanel: return "AI 写作面板"
    // 2026-07-26 工具箱重设计：case 名与 defaultsKey 不动（存量组合照常解码），只换用户可见名。
    case .selectionMenu: return "划词工具箱"
    case .pinCandidate: return "置顶当前候选"
    }
  }

  /// Stored rawValues from retired preset enums that must keep decoding. 快捷短语面板's Space-based
  /// presets ("ctrlShiftSpace"…) are deliberately ABSENT: they're outside the recordable range, so
  /// an upgrade migrates them to 未设置 rather than showing a combo the user could never re-record.
  var legacyPresets: [String: (keyCode: UInt32, modifiers: UInt32)] {
    switch self {
    case .quickSendPanel, .aiWritingPanel, .pinCandidate:
      return [:]
    case .selectionMenu:
      return [
        "ctrlShiftA": (UInt32(kVK_ANSI_A), UInt32(controlKey | shiftKey)),
        "cmdShiftA": (UInt32(kVK_ANSI_A), UInt32(cmdKey | shiftKey)),
        "optShiftA": (UInt32(kVK_ANSI_A), UInt32(optionKey | shiftKey))
      ]
    }
  }

  /// The other slots — used to reject recording a combo that's already taken (the tap/IMK matchers
  /// check in a fixed order, so a duplicate would silently dead-end whichever loses the race).
  var counterparts: [OwlHotKeySlot] {
    OwlHotKeySlot.allCases.filter { $0 != self }
  }

  private var defaultFallback: OwlRecordedHotKey? {
    switch self {
    case .quickSendPanel:
      return OwlRecordedHotKey(keyCode: UInt32(kVK_ANSI_S), modifiers: UInt32(controlKey | shiftKey))
    case .aiWritingPanel:
      return OwlRecordedHotKey(keyCode: UInt32(kVK_ANSI_K), modifiers: UInt32(controlKey | shiftKey))
    case .pinCandidate:
      return OwlRecordedHotKey(keyCode: UInt32(kVK_ANSI_P), modifiers: UInt32(controlKey | shiftKey))
    case .selectionMenu:
      return nil
    }
  }

  /// Explicitly persisted combo only (never consults default fallbacks, avoiding cross-slot recursion).
  private var stored: OwlRecordedHotKey? {
    guard let raw = OwlDefaults.standard.string(forKey: defaultsKey) else { return nil }
    return OwlRecordedHotKey.decode(raw, legacyPresets: legacyPresets)
  }

  /// Persisted combo; `nil` = off. Quick-send and pinning have unclaimed-combination fallbacks.
  var current: OwlRecordedHotKey? {
    get {
      if let raw = OwlDefaults.standard.string(forKey: defaultsKey) {
        return OwlRecordedHotKey.decode(raw, legacyPresets: legacyPresets)
      }
      guard let proposed = defaultFallback else { return nil }
      return counterparts.contains(where: { $0.stored == proposed }) ? nil : proposed
    }
    nonmutating set {
      OwlDefaults.standard.set(newValue.map(OwlRecordedHotKey.encode) ?? "off", forKey: defaultsKey)
    }
  }
}

/// A user-RECORDED summon combo (both slots were fixed presets before). Defaults to off; the user
/// records one via 快捷键设置. For 划词工具箱, pressing it opens the toolbox for the current
/// selection — PARALLEL to the 启用划词工具箱 master toggle (which governs the 双击 ⌥ gesture
/// only, 2026-07-26 重设计): the summon needs Accessibility trust + a usable selection, not the
/// toggle; drops are logged, never silent.
///
/// Recording range is restricted to avoid shadowing app shortcuts or plain typing: the main key
/// must be a letter A–Z and the modifiers must include AT LEAST TWO of ⌃⌥⇧⌘ (single-modifier
/// combos like ⌘A collide with app shortcuts; ⇧A alone is just typing). The validating `init?`
/// is the only constructor, so out-of-range combos are unrepresentable.
struct OwlRecordedHotKey: Equatable, Sendable {
  let keyCode: UInt32
  let modifiers: UInt32

  /// Recordable main keys: Carbon ANSI letter keyCodes → display letter (`NSEvent.keyCode` uses
  /// the same numbering).
  static let letterKeyCodes: [UInt32: String] = [
    UInt32(kVK_ANSI_A): "A", UInt32(kVK_ANSI_B): "B", UInt32(kVK_ANSI_C): "C",
    UInt32(kVK_ANSI_D): "D", UInt32(kVK_ANSI_E): "E", UInt32(kVK_ANSI_F): "F",
    UInt32(kVK_ANSI_G): "G", UInt32(kVK_ANSI_H): "H", UInt32(kVK_ANSI_I): "I",
    UInt32(kVK_ANSI_J): "J", UInt32(kVK_ANSI_K): "K", UInt32(kVK_ANSI_L): "L",
    UInt32(kVK_ANSI_M): "M", UInt32(kVK_ANSI_N): "N", UInt32(kVK_ANSI_O): "O",
    UInt32(kVK_ANSI_P): "P", UInt32(kVK_ANSI_Q): "Q", UInt32(kVK_ANSI_R): "R",
    UInt32(kVK_ANSI_S): "S", UInt32(kVK_ANSI_T): "T", UInt32(kVK_ANSI_U): "U",
    UInt32(kVK_ANSI_V): "V", UInt32(kVK_ANSI_W): "W", UInt32(kVK_ANSI_X): "X",
    UInt32(kVK_ANSI_Y): "Y", UInt32(kVK_ANSI_Z): "Z"
  ]

  /// `nil` when the combo is outside the recordable range (non-letter key, unknown modifier bits,
  /// or fewer than two modifiers).
  init?(keyCode: UInt32, modifiers: UInt32) {
    let valid: Bool = OwlAppCore.required(.pure, "hotkey_validate", ["key_code": keyCode, "modifiers": modifiers])
    guard valid else { return nil }
    self.keyCode = keyCode
    self.modifiers = modifiers
  }

  /// Build from a key press seen by the recorder. Maps only ⌃⌥⇧⌘ (caps lock / fn are ignored,
  /// not rejected — Carbon ignores them too); `nil` when out of range.
  static func fromRecordedEvent(keyCode: UInt16, flags: NSEvent.ModifierFlags) -> OwlRecordedHotKey? {
    var modifiers: UInt32 = 0
    if flags.contains(.control) { modifiers |= UInt32(controlKey) }
    if flags.contains(.option) { modifiers |= UInt32(optionKey) }
    if flags.contains(.shift) { modifiers |= UInt32(shiftKey) }
    if flags.contains(.command) { modifiers |= UInt32(cmdKey) }
    return OwlRecordedHotKey(keyCode: UInt32(keyCode), modifiers: modifiers)
  }

  /// "⌃⌥⇧⌘A"-style display label (standard macOS modifier order).
  var label: String {
    var text = ""
    if modifiers & UInt32(controlKey) != 0 { text += "⌃" }
    if modifiers & UInt32(optionKey) != 0 { text += "⌥" }
    if modifiers & UInt32(shiftKey) != 0 { text += "⇧" }
    if modifiers & UInt32(cmdKey) != 0 { text += "⌘" }
    return text + (Self.letterKeyCodes[keyCode] ?? "?")
  }

  /// Carbon-style keyCode + modifier mask, consumed by `OwlHotKeyMatcher` on the IMK path.
  var carbonCombo: (keyCode: UInt32, modifiers: UInt32) { (keyCode, modifiers) }

  /// Encoded as "ctrl+shift+A"-style tokens; a slot's legacy preset rawValues also decode.
  static func encode(_ combo: OwlRecordedHotKey) -> String {
    OwlAppCore.required(.pure, "hotkey_encode", ["key_code": combo.keyCode, "modifiers": combo.modifiers])
  }

  static func decode(_ raw: String,
                     legacyPresets: [String: (keyCode: UInt32, modifiers: UInt32)]) -> OwlRecordedHotKey? {
    var legacy: [String: [UInt32]] = [:]
    for (name, preset) in legacyPresets {
      legacy[name] = [preset.keyCode, preset.modifiers]
    }
    let wire: HotKeyDecodeWireResult? = OwlAppCore.required(.pure, "hotkey_decode", ["raw": raw, "legacy_presets": legacy])
    guard let wire else { return nil }
    return OwlRecordedHotKey(keyCode: wire.keyCode, modifiers: wire.modifiers)
  }
}

private struct HotKeyDecodeWireResult: Decodable {
  let keyCode: UInt32
  let modifiers: UInt32

  enum CodingKeys: String, CodingKey {
    case keyCode = "key_code"
    case modifiers
  }
}

/// Match an IMK-delivered keyDown against a Carbon-style (keyCode, modifiers) combo — the ONLY
/// hotkey path (#118; see file header for why Carbon registration is banned). Exact ⌃⌥⇧⌘ set
/// equality: extra held modifiers do NOT match.
enum OwlHotKeyMatcher {
  /// Persisted (`.notice`) observability for hotkey matches — #118 root lesson: silent failure
  /// modes here ship unnoticed. Query on a real machine with:
  ///   /usr/bin/log show --last 10m --predicate 'subsystem == "im.owltype.inputmethod.Owltype" && category == "hotkey"'
  static let log = Logger(subsystem: "im.owltype.inputmethod.Owltype", category: "hotkey")

  static func matches(_ combo: (keyCode: UInt32, modifiers: UInt32),
                      keyCode: UInt16, flags: NSEvent.ModifierFlags) -> Bool {
    OwlAppCore.required(.pure, "hotkey_matches", [
      "combo_key_code": combo.keyCode,
      "combo_modifiers": combo.modifiers,
      "key_code": keyCode,
      "flags": flags.rawValue
    ])
  }
}

/// Session-level CGEventTap hotkey listener — the CROSS-HOST path. The IMK matcher only sees keys
/// the host forwards to the input method; Chromium/Electron hosts consume modified letter keys as
/// accelerators BEFORE the IME (real machine: Hyper+J's keyDown never reached `handle()` in an
/// Electron host while TextEdit delivered it fine). The tap intercepts before app dispatch, so it
/// works in every host — at the cost of Accessibility permission, which the 划词 feature already
/// holds (the AX budget was reserved for exactly this). Without AX the tap silently stays off and
/// the IMK matcher remains the fallback for cooperative hosts; with the tap active, matched combos
/// are consumed at session level and never reach the IME, so the two paths cannot double-fire.
///
/// Consumption rule: a matched combo is consumed ONLY while 法墨 is the current input source
/// (per-match check, not per-keystroke) — with another IME active it passes through untouched
/// instead of being stolen system-wide (the retired Carbon registration's sin, #118).
///
/// ⚠️ The tap runs on its OWN thread, never the main run loop (2026-10-29 system-wide typing
/// freeze). A head-inserted `.defaultTap` holds every keyDown in the login session until its
/// callback returns, whatever the input source: on the main run loop, a 600 ms main-thread stall
/// delayed every keystroke by up to 594 ms, and a 1.2 s stall made WindowServer disable the tap
/// and drop 6 of 8 keystrokes. The callback reads snapshots published by the defaults observer
/// and the main-thread input source observer.
final class OwlHotKeyEventTap: NSObject {
  struct Shared {
    var suppressed = false
    private(set) var owltypeIsCurrent = false
    var enableTap: (@Sendable (Bool) -> Void)?

    mutating func refresh(_ current: Bool) {
      owltypeIsCurrent = current
      applyActivation()
    }

    func applyActivation() {
      enableTap?(owltypeIsCurrent || !OwlAppCore.fastEventMonitors)
    }
  }

  private static let shared = OSAllocatedUnfairLock(initialState: Shared())

  /// While the settings recorder is capturing, the tap must pass EVERYTHING through — otherwise
  /// re-recording the currently-bound combo would be consumed here and never reach the recorder's
  /// local monitor. Written on main, read on the tap thread.
  static var isSuppressed: Bool {
    get { shared.withLock { $0.suppressed } }
    set { shared.withLock { $0.suppressed = newValue } }
  }

  /// Re-read the current input source (TIS, main thread) into the flag the tap thread reads.
  static func refreshCurrentInputSource() {
    let current = OwlInstaller.currentInputSourceID()?.hasPrefix(OwlInstaller.inputSourcePrefix) == true
    shared.withLock { $0.refresh(current) }
  }

  /// The slot a keyDown triggers, or `nil` to pass it through. Pure, so the consume rule is testable
  /// without a live tap: suppression, current-source check, ⌃⌥⌘ pre-filter, then fixed slot precedence.
  static func slotToConsume(keyCode: UInt16, flags: NSEvent.ModifierFlags, suppressed: Bool,
                            owltypeIsCurrent: Bool,
                            combo: (OwlHotKeySlot) -> (keyCode: UInt32, modifiers: UInt32)?) -> OwlHotKeySlot? {
    // Fast pre-filter: exit before any defaults read or matcher call when suppressed, when Owltype
    // is not the current input source, or when no non-shift modifier is held.
    guard !suppressed, owltypeIsCurrent, !flags.isDisjoint(with: [.control, .option, .command]) else { return nil }
    // Fixed precedence (allCases order): 快捷片段 → AI 写作面板 → 划词工具箱. The recorder rejects
    // duplicates, so at most one slot matches; the order only keeps a stale duplicate deterministic.
    return OwlHotKeySlot.allCases.filter { $0 != .pinCandidate }.first { slot in
      combo(slot).map { OwlHotKeyMatcher.matches($0, keyCode: keyCode, flags: flags) } ?? false
    }
  }

  /// Keep the recorder's fallback/duplicate rules and the AI master toggle in one lookup.
  static func activeCombo(
    for slot: OwlHotKeySlot,
    aiWritingEnabled: Bool = OwlAIWritingSettings.isEnabled
  ) -> (keyCode: UInt32, modifiers: UInt32)? {
    if slot == .aiWritingPanel, !aiWritingEnabled { return nil }
    return slot.current?.carbonCombo
  }

  typealias Combo = (keyCode: UInt32, modifiers: UInt32)

  final class Combos {
    private let snapshot = OSAllocatedUnfairLock(initialState: [OwlHotKeySlot: Combo]())
    private let observer: OwlDefaultsObserver

    init() {
      let refresh: @Sendable () -> Void = { [snapshot] in
        let enabled = OwlAIWritingSettings.isEnabled
        var combos: [OwlHotKeySlot: Combo] = [:]
        for slot in OwlHotKeySlot.allCases where slot != .pinCandidate {
          combos[slot] = OwlHotKeyEventTap.activeCombo(for: slot, aiWritingEnabled: enabled)
        }
        snapshot.withLock { [combos] in $0 = combos }
      }
      observer = OwlDefaultsObserver(OwlDefaults.standard, changed: refresh)
      refresh()
    }

    func match(keyCode: UInt16, flags: NSEvent.ModifierFlags, suppressed: Bool, current: Bool) -> OwlHotKeySlot? {
      let cached = OwlAppCore.fastEventMonitors ? snapshot.withLock { $0 } : nil
      return OwlHotKeyEventTap.slotToConsume(keyCode: keyCode, flags: flags, suppressed: suppressed, owltypeIsCurrent: current) {
        if let cached { return cached[$0] }
        return OwlHotKeyEventTap.activeCombo(for: $0)
      }
    }
  }

  static func shouldDispatch(slot: OwlHotKeySlot, isAutoRepeat: Bool) -> Bool {
    slot != .aiWritingPanel || !isAutoRepeat
  }

  /// The port and the tap thread's run loop, shared between main (start/stop) and the tap thread.
  private struct Installed {
    var port: CFMachPort?
    var runLoop: CFRunLoop?
  }

  private let installed = OSAllocatedUnfairLock(uncheckedState: Installed())
  private let combos = Combos()
  private var observesInputSource = false
  private let onQuickSend: () -> Void
  private let onAIWriting: () -> Void
  private let onSelectionSummon: () -> Void

  init(onQuickSend: @escaping () -> Void, onAIWriting: @escaping () -> Void, onSelectionSummon: @escaping () -> Void) {
    self.onQuickSend = onQuickSend
    self.onAIWriting = onAIWriting
    self.onSelectionSummon = onSelectionSummon
    super.init()
  }

  /// Install the tap when possible. Safe to call repeatedly; no-op when installed or AX untrusted.
  func startIfPossible() {
    guard installed.withLock({ $0.port == nil }) else { return }
    let axState = OwlAccessibilitySettings.currentState()
    guard axState == .granted else {
      OwlHotKeyMatcher.log.notice(
        "event tap not installed: accessibility state=\(axState.rawValue, privacy: .public) (IMK fallback)"
      )
      return
    }
    let mask = CGEventMask(1 << CGEventType.keyDown.rawValue)
    let context = Unmanaged.passUnretained(self).toOpaque()
    guard let created = CGEvent.tapCreate(
      tap: .cgSessionEventTap,
      place: .headInsertEventTap,
      options: .defaultTap,
      eventsOfInterest: mask,
      callback: { _, type, event, userData -> Unmanaged<CGEvent>? in
        guard let userData else { return Unmanaged.passUnretained(event) }
        let instance = Unmanaged<OwlHotKeyEventTap>.fromOpaque(userData).takeUnretainedValue()
        return instance.handle(type: type, event: event)
      },
      userInfo: context
    ) else {
      OwlHotKeyMatcher.log.notice("event tap unavailable: tapCreate failed despite AX trust")
      return
    }
    observeInputSource()
    let ready = DispatchSemaphore(value: 0)
    let thread = Thread { [installed] in
      let runLoop = CFRunLoopGetCurrent()
      let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, created, 0)
      CFRunLoopAddSource(runLoop, source, .commonModes)
      installed.withLock { $0 = Installed(port: created, runLoop: runLoop) }
      Self.shared.withLock { state in
        state.enableTap = { enabled in
          if let port = installed.withLockUnchecked({ $0.port }) { CGEvent.tapEnable(tap: port, enable: enabled) }
        }
        state.applyActivation()
      }
      ready.signal()
      CFRunLoopRun()
    }
    thread.name = "im.owltype.hotkey-tap"
    thread.qualityOfService = .userInteractive
    thread.start()
    ready.wait()
    OwlHotKeyMatcher.log.notice("event tap installed on its own thread")
  }

  func stop() {
    Self.shared.withLock { $0.enableTap = nil }
    let (port, runLoop) = installed.withLock { state -> (CFMachPort?, CFRunLoop?) in
      defer { state = Installed() }
      return (state.port, state.runLoop)
    }
    if let port {
      CGEvent.tapEnable(tap: port, enable: false)
      CFMachPortInvalidate(port)
    }
    if let runLoop { CFRunLoopStop(runLoop) }
    if observesInputSource { DistributedNotificationCenter.default().removeObserver(self) }
    observesInputSource = false
  }

  /// Keep `owltypeIsCurrent` fresh. `.deliverImmediately`: this accessory app is almost never
  /// active, and a suspended center would hold the change until it is.
  private func observeInputSource() {
    Self.refreshCurrentInputSource()
    guard !observesInputSource else { return }
    observesInputSource = true
    DistributedNotificationCenter.default().addObserver(
      self, selector: #selector(inputSourceChanged(_:)),
      name: .init(kTISNotifySelectedKeyboardInputSourceChanged as String), object: nil,
      suspensionBehavior: .deliverImmediately)
  }

  @objc private func inputSourceChanged(_: Notification) {
    Self.refreshCurrentInputSource()
  }

  /// Runs on the tap thread.
  private func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
    // The system disables a slow tap; re-enable, log it (the 2026-10-29 freeze left no trace
    // because this branch was silent), and pass the event on.
    if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
      OwlHotKeyMatcher.log.notice("event tap activation refreshed after \(type == .tapDisabledByTimeout ? "timeout" : "user input", privacy: .public)")
      Self.shared.withLock { $0.applyActivation() }
      return Unmanaged.passUnretained(event)
    }
    guard type == .keyDown else { return Unmanaged.passUnretained(event) }
    let keyCode = UInt16(event.getIntegerValueField(.keyboardEventKeycode))
    let flags = nsFlags(event.flags)
    let (suppressed, owltypeIsCurrent) = Self.shared.withLock { ($0.suppressed, $0.owltypeIsCurrent) }
    guard let matched = combos.match(keyCode: keyCode, flags: flags, suppressed: suppressed, current: owltypeIsCurrent)
    else { return Unmanaged.passUnretained(event) }

    let isAutoRepeat = event.getIntegerValueField(.keyboardEventAutorepeat) != 0
    guard Self.shouldDispatch(slot: matched, isAutoRepeat: isAutoRepeat) else { return nil }

    OwlHotKeyMatcher.log.notice("tap fired: \(String(describing: matched), privacy: .public)")
    DispatchQueue.main.async { [weak self] in
      switch matched {
      case .quickSendPanel: self?.onQuickSend()
      case .aiWritingPanel: self?.onAIWriting()
      case .selectionMenu: self?.onSelectionSummon()
      case .pinCandidate: break // excluded above; handled only by IMK with live candidates
      }
    }
    return nil // consume — the host never sees a combo we acted on
  }

  private func nsFlags(_ flags: CGEventFlags) -> NSEvent.ModifierFlags {
    var out: NSEvent.ModifierFlags = []
    if flags.contains(.maskControl) { out.insert(.control) }
    if flags.contains(.maskAlternate) { out.insert(.option) }
    if flags.contains(.maskShift) { out.insert(.shift) }
    if flags.contains(.maskCommand) { out.insert(.command) }
    return out
  }
}

final class OwlHotKeyRecorder: OwlPanelView {
  private let slot: OwlHotKeySlot
  private var combo: OwlRecordedHotKey?
  private var isRecording = false
  private var hint: Hint?
  private var keyMonitor: Any?
  private var accessibilityState = OwlAccessibilitySettings.currentState()
  var colors: OwlNativePalette { didSet { render() } }

  private enum Hint: Equatable {
    case outOfRange
    case taken(by: String)
  }

  init(slot: OwlHotKeySlot, palette: OwlNativePalette) {
    self.slot = slot
    colors = palette
    combo = slot.current
    super.init(frame: NSRect(x: 0, y: 0, width: 400, height: 42))
    NotificationCenter.default.addObserver(self, selector: #selector(reload), name: NSApplication.didBecomeActiveNotification, object: nil)
    render()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override var isHidden: Bool {
    didSet { if isHidden { stopRecording() } }
  }

  override func viewWillMove(toWindow newWindow: NSWindow?) {
    if newWindow == nil { stopRecording() }
    super.viewWillMove(toWindow: newWindow)
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window != nil { reload() }
  }

  @objc private func reload() {
    combo = slot.current
    accessibilityState = OwlAccessibilitySettings.currentState()
    render()
  }

  override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: measuredSize.height) }

  private func render() {
    clearContent()
    let width = bounds.width
    let title = slot == .pinCandidate ? "置顶 / 取消置顶" : "唤起热键"
    label(title, NSRect(x: 0, y: 11, width: 130, height: 22), font: .systemFont(ofSize: 14), color: colors.ink)
    if combo != nil, !isRecording {
      let clear = button("清除", NSRect(x: width - 188, y: 5, width: 44, height: 32),
                         id: OwlAccessibilityID.Shortcuts.hotKeyClear(slot.accessibilityKey),
                         help: "清除\(slot.displayName)快捷键") { [weak self] in self?.clear() }
      clear.autoresizingMask = [.minXMargin]
      clear.contentTintColor = colors.ink3
    }
    let record = button(isRecording ? "请按下快捷键…" : combo?.label ?? "点击录制", NSRect(x: width - 136, y: 5, width: 136, height: 32),
                        id: OwlAccessibilityID.Shortcuts.hotKeyRecorder(slot.accessibilityKey), value: isRecording ? "recording" : combo?.label ?? "unset",
                        help: isRecording ? "正在录制\(slot.displayName)快捷键，Esc 取消" : "录制\(slot.displayName)快捷键") { [weak self] in self?.toggleRecording() }
    record.autoresizingMask = [.minXMargin]
    record.contentTintColor = colors.onAccent
    record.decorate(isRecording ? colors.accentDeep : colors.accent, radius: 8)
    let permission = slot == .selectionMenu && combo != nil ? selectionPermissionHintText : ""
    let message = isRecording ? recordingHintText : permission
    if !message.isEmpty {
      let note = label(message, NSRect(x: 0, y: 43, width: width, height: 50), color: colors.ink3)
      note.autoresizingMask = [.width]
      note.lineBreakMode = .byWordWrapping
      note.maximumNumberOfLines = 3
    }
    measure(width, message.isEmpty ? 42 : 94)
    invalidateIntrinsicContentSize()
  }

  private var selectionPermissionHintText: String {
    switch accessibilityState {
    case .granted:
      return ""
    case .needsRestart:
      return "权限已开启，请在「划词工具箱 → 辅助功能权限」点击重启生效（或注销重登）刷新事件通道"
    case .limited:
      return "当前权限范围受限（划词工具箱 → 辅助功能权限），升级为「覆盖系统保护」后热键才能跨应用读取选中文字"
    case .denied:
      return "需辅助功能权限（划词工具箱 → 辅助功能授权），热键才能读取选中文字"
    }
  }

  private var recordingHintText: String {
    switch hint {
    case .outOfRange:
      return "该组合不可用：需 ⌃⌥⇧⌘ 中至少两个修饰键 + 一个字母（Esc 取消）"
    case .taken(let owner):
      return "该组合已用于\(owner)，请换一个（Esc 取消）"
    case nil:
      return "按 ⌃⌥⇧⌘ 中至少两个修饰键 + 一个字母（Esc 取消）"
    }
  }

  private func toggleRecording() {
    if isRecording { stopRecording() } else { startRecording() }
  }

  private func startRecording() {
    defer { render() }
    isRecording = true
    hint = nil
    OwlHotKeyEventTap.isSuppressed = true // let the recorder see combos the tap would consume
    keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
      self?.handleKeyDown(event)
      return nil // consume every key press while recording
    }
  }

  func setAvailable(_ enabled: Bool) {
    if !enabled { stopRecording() }
    isHidden = !enabled
  }

  func stopRecording() {
    guard isRecording else { return }
    defer { render() }
    if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
    keyMonitor = nil
    isRecording = false
    hint = nil
    OwlHotKeyEventTap.isSuppressed = false
  }

  private func handleKeyDown(_ event: NSEvent) {
    defer { render() }
    if event.keyCode == UInt16(kVK_Escape) {
      stopRecording()
      return
    }
    guard let recorded = OwlRecordedHotKey.fromRecordedEvent(
      keyCode: event.keyCode, flags: event.modifierFlags)
    else {
      hint = .outOfRange
      return
    }
    // All slots share one range, so a duplicate is representable — and the matchers check in a
    // fixed order, which would silently dead-end the losing feature. Reject, keep listening.
    if let taken = slot.counterparts.first(where: { $0.current == recorded }) {
      hint = .taken(by: taken.displayName)
      return
    }
    combo = recorded
    slot.current = recorded
    OwlHotKeyMatcher.log.notice(
      "\(String(describing: self.slot), privacy: .public) combo recorded: \(recorded.label, privacy: .public)")
    stopRecording()
  }

  private func clear() {
    defer { render() }
    combo = nil
    slot.current = nil
    OwlHotKeyMatcher.log.notice("\(String(describing: self.slot), privacy: .public) combo cleared")
  }
}
