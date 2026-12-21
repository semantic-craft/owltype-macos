import AppKit

/// The Rust parser owns the token stack. A host reset invalidates it on the next event.
struct OwlDollarFragment {
  var isActive = false
  mutating func reset() { isActive = false }
}

struct OwlKeyResult: Decodable {
  let handled: Bool
  let armed: Bool
  let fragment: Bool
  let literal: Bool
  let resumed: Bool
  let ascii: Bool?
  let punct: Bool?
  let slash: Bool
  let frame: OwlRustSnapshotDTO?
}

extension OwlMsimeKeyEvent {
  init(_ event: OwlKeyEvent) {
    self.init()
    event_type = event.type == .flagsChanged ? 12 : 10
    key_code = event.keyCode
    flags = UInt64(event.modifierFlags.rawValue)
    last_flags = UInt64(event.lastModifiers.rawValue)
    characters = event.characters?.unicodeScalars.first?.value ?? UInt32.max
    ignoring = event.charactersIgnoringModifiers?.unicodeScalars.first?.value ?? UInt32.max
  }

  init(replay key: UInt32, modifiers: UInt32) {
    self.init()
    characters = key
    flags = UInt64(modifiers)
  }

  mutating func loadPreferences() {
    let settings = OwlKeyboardSettings.live
    shift_switch = settings.shiftSwitchCJK
    old_caps = settings.goodOldCapsLock
    slash_menu = settings.slashSymbolMenu
    angle_menu = settings.angleSymbolMenu
    select23 = settings.select23Semicolon
    minus_equals = settings.pageMinusEquals
    brackets = settings.pageBrackets
    comma_period = settings.pageCommaPeriod
  }
}
