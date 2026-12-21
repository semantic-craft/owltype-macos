// Raw macOS input for the session. The standalone classifier remains available
// for host-only interception and replay, where no engine mutation is wanted.

import AppKit
import Carbon

/// A de-platformed snapshot of the fields `handle()` reads off an `NSEvent`, so the classifier
/// is pure (mirrors azooKey's `KeyEventCore`). `lastModifiers` is the controller's previously
/// seen modifier state — flagsChanged classification is relative to it.
struct OwlKeyEvent: Equatable {
  let type: EventType
  let keyCode: UInt16
  /// `event.characters` (modifiers applied).
  let characters: String?
  /// `event.charactersIgnoringModifiers`.
  let charactersIgnoringModifiers: String?
  let modifierFlags: NSEvent.ModifierFlags
  /// The controller's `lastModifiers` at the moment this event arrived.
  let lastModifiers: NSEvent.ModifierFlags

  /// Only the two event types `handle()` acts on; everything else is `.other`.
  enum EventType: Equatable {
    case keyDown
    case flagsChanged
    case other
  }

  /// Build from a live `NSEvent` (the only impure read — the fields themselves are values).
  init(event: NSEvent, lastModifiers: NSEvent.ModifierFlags) {
    let type: EventType
    switch event.type {
    case .keyDown: type = .keyDown
    case .flagsChanged: type = .flagsChanged
    default: type = .other
    }
    self.type = type
    self.keyCode = type == .other ? 0 : event.keyCode
    // NSEvent.characters / charactersIgnoringModifiers raise NSInternalInconsistencyException for
    // non-key events (a modifier press is a flagsChanged, not keyDown). Reading them eagerly here
    // threw for EVERY modifier event → IMK swallowed the exception → handle() aborted before the
    // modifier reached the engine → Shift CJK/English toggle (all flagsChanged handling) was silently
    // dead (regression from the pure-pipeline refactor 27b337e). Only keyDown uses these (classify's
    // .keyDown case); leave them nil for flagsChanged/other.
    if type == .keyDown {
      self.characters = event.characters
      self.charactersIgnoringModifiers = event.charactersIgnoringModifiers
    } else {
      self.characters = nil
      self.charactersIgnoringModifiers = nil
    }
    self.modifierFlags = event.modifierFlags
    self.lastModifiers = lastModifiers
  }
}

extension OwlKeyEvent {
  /// Host punctuation, overlay selection and rerank triggers only. The session
  /// always receives the original fields, including the keyboard layout.
  var hostKey: (UInt32, UInt32)? {
    guard let scalar = charactersIgnoringModifiers?.unicodeScalars.first else { return nil }
    // For ambiguous layouts the host must use the same physical fallback as
    // the session, e.g. a Cyrillic letter inside a marked punctuation pair.
    // The extended macOS key range (0x40...) includes the keypad and JIS keys.
    if !scalar.isASCII || characters != charactersIgnoringModifiers
      || Int(keyCode) == kVK_ISO_Section || keyCode >= 0x40 {
      guard case let .keyDown(key, flags) = OwlUserActionClassifier.classify(self) else { return nil }
      return (key, flags)
    }
    var flags: UInt32 = 0
    if modifierFlags.contains(.control) { flags |= kControlMask.rawValue }
    if modifierFlags.contains(.option) { flags |= kAltMask.rawValue }
    if modifierFlags.contains(.shift) { flags |= kShiftMask.rawValue }
    if modifierFlags.contains(.capsLock) { flags |= kLockMask.rawValue }
    switch Int(keyCode) {
    case kVK_Delete: return (UInt32(XK_BackSpace), flags)
    case kVK_Return: return (UInt32(XK_Return), flags)
    case kVK_Space: return (UInt32(XK_space), flags)
    default:
      if (97...122).contains(scalar.value) && modifierFlags.contains(.shift) != modifierFlags.contains(.capsLock) {
        return (scalar.value - 32, flags)
      }
      return (scalar.value, flags)
    }
  }
}

/// Read-only interpretation for host shortcuts and replay. Live session input
/// always carries the original key event.
enum OwlUserAction: Equatable {
  /// A real key press to feed the engine. `engineKeycode == 0` is NOT produced (the classifier drops
  /// it, matching the old `if engineKeycode != 0` guard); a non-zero keycode here is always fed.
  case keyDown(engineKeycode: UInt32, engineModifiers: UInt32)

  /// One or more modifier transitions to feed the engine IN ORDER (release-before-down ordering
  /// already applied). `updateLastModifiers` always becomes the controller's new `lastModifiers`.
  /// `events` may be empty (e.g. capsLock-only revert handled via `capsLockRevert`) — the
  /// controller still runs `engineUpdate` and stores `updateLastModifiers`.
  /// `handled` is the value `handle()` must return: the original code returned `true` ONLY on the
  /// couldn't-infer-keycode early-bail; the normal modifier press/release path left `handled` at
  /// its initial `false` (so the host app still sees the modifier event). `events.isEmpty` cannot
  /// distinguish these — a capsLock-only change is a normal path (false) yet has empty `events`.
  case flagsChanged(capsLockRevert: (keycode: UInt32, modifiers: UInt32)?,
                    events: [(keycode: UInt32, modifiers: UInt32)],
                    updateLastModifiers: NSEvent.ModifierFlags,
                    handled: Bool)

  /// `flagsChanged` where nothing actually changed (`lastModifiers == modifiers`) — old code
  /// returned `handled = true` and did nothing else.
  case flagsUnchanged

  /// A Command-modified `keyDown` (Command+X hotkeys) — old code `break`s, `handled` stays false.
  case commandPassthrough

  /// Nothing to do; `handled` stays false (non-key event, or a keyDown that produced no usable
  /// rime keycode — same as the old fall-through where `keyChars?.first` was nil or engineKeycode 0).
  case ignored

  // Equatable can't be synthesized for the tuple-carrying `flagsChanged` case; provide it.
  static func == (lhs: OwlUserAction, rhs: OwlUserAction) -> Bool {
    switch (lhs, rhs) {
    case let (.keyDown(lk, lm), .keyDown(rk, rm)):
      return lk == rk && lm == rm
    case let (.flagsChanged(lcaps, le, lmod, lh), .flagsChanged(rcaps, re, rmod, rh)):
      let capsEqual: Bool
      switch (lcaps, rcaps) {
      case let (l?, r?): capsEqual = l == r
      case (nil, nil): capsEqual = true
      default: capsEqual = false
      }
      return capsEqual && le.elementsEqual(re, by: ==) && lmod == rmod && lh == rh
    case (.flagsUnchanged, .flagsUnchanged),
         (.commandPassthrough, .commandPassthrough),
         (.ignored, .ignored):
      return true
    default:
      return false
    }
  }
}

/// Standalone classification for the automatic expansion replay buffer.
enum OwlUserActionClassifier {

  /// Classify a de-platformed key event. PURE: no engine, no IMK, no `NSScreen`.
  static func classify(_ event: OwlKeyEvent) -> OwlUserAction {
    let eventType: String
    switch event.type {
    case .keyDown: eventType = "keyDown"
    case .flagsChanged: eventType = "flagsChanged"
    case .other: eventType = "other"
    }
    struct WireAction: Decodable {
      let action: String
      let engineKeycode: UInt32?
      let engineModifiers: UInt32?
      let capsLockRevert: [UInt32]?
      let events: [[UInt32]]?
      let updateLastModifiers: UInt64?
      let handled: Bool?

      enum CodingKeys: String, CodingKey {
        case action, events, handled
        case engineKeycode = "engine_keycode"
        case engineModifiers = "engine_modifiers"
        case capsLockRevert = "caps_lock_revert"
        case updateLastModifiers = "update_last_modifiers"
      }
    }
    let wire: WireAction = OwlAppCore.required([
      "operation": "pure_rule",
      "rule": "user_action_classify",
      "args": [
        "event": [
          "event_type": eventType,
          "key_code": event.keyCode,
          "characters": event.characters as Any? ?? NSNull(),
          "characters_ignoring_modifiers": event.charactersIgnoringModifiers as Any? ?? NSNull(),
          "modifier_flags": event.modifierFlags.rawValue,
          "last_modifiers": event.lastModifiers.rawValue
        ]
      ]
    ])
    switch wire.action {
    case "key_down":
      return .keyDown(engineKeycode: wire.engineKeycode ?? 0, engineModifiers: wire.engineModifiers ?? 0)
    case "flags_changed":
      let revert: (UInt32, UInt32)? = wire.capsLockRevert.flatMap { $0.count >= 2 ? ($0[0], $0[1]) : nil }
      let evs = (wire.events ?? []).compactMap { $0.count >= 2 ? ($0[0], $0[1]) : nil }
      return .flagsChanged(
        capsLockRevert: revert,
        events: evs,
        updateLastModifiers: NSEvent.ModifierFlags(rawValue: UInt(wire.updateLastModifiers ?? 0)),
        handled: wire.handled ?? false
      )
    case "flags_unchanged":
      return .flagsUnchanged
    case "command_passthrough":
      return .commandPassthrough
    default:
      return .ignored
    }
  }
}
