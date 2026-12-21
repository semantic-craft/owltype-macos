//
//  KeyTranslationTests.swift
//  OwltypeTests — pure input pipeline (task 06-22-pure-input-pipeline-refactor)
//
//    • Parsec #825 — flagsChanged with keyCode 0 (kVK_ANSI_A) must NOT ghost-type 'a'; the real
//      modifier keycode is inferred from the changed flags.
//    • #715 — flagsChanged keyCode availability / modifier-keycode validation.
//    • iTerm2 / non-ASCII — non-letter under shift/caps, or non-ASCII otherwise, falls back to
//      `event.characters`.
//

import AppKit
import Carbon
import XCTest
@testable import Owltype

final class KeyTranslationTests: XCTestCase {

  func testHostLiteralUsesThePhysicalFallbackForNonASCIIInput() {
    let event = keyDown(keyCode: UInt16(kVK_ANSI_A), chars: "ф", ignoring: "ф")
    XCTAssertEqual(event.hostKey?.0, UInt32(XK_a))
  }

  func testHostLiteralMatchesEngineForShiftAndKeypadOperators() {
    let shifted = keyDown(keyCode: UInt16(kVK_ANSI_A), chars: "a", ignoring: "a", modifiers: .shift)
    let divided = keyDown(keyCode: UInt16(kVK_ANSI_KeypadDivide), chars: "/", ignoring: "/")
    for event in [shifted, divided] {
      guard case let .keyDown(key, _) = OwlUserActionClassifier.classify(event) else {
        return XCTFail("missing key")
      }
      XCTAssertEqual(event.hostKey?.0, key)
    }
  }

  func testSlashSwitchUsesRawLayoutAndRespectsModifiersAndMenu() throws {
    let fixture = OwlPreparedEngineFixture()
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer {
      try? fixture.remove()
      try? FileManager.default.removeItem(at: root)
    }
    let engine = try fixture.makeEngine(sharedSupportURL: XCTUnwrap(Bundle.main.sharedSupportURL), userDataURL: root)
    let session = engine.createSession()
    defer { session.destroy() }
    let settings = OwlKeyboardSettings.live
    let previous = settings.slashSymbolMenu
    defer { settings.slashSymbolMenu = previous }

    func check(_ text: String, _ flags: NSEvent.ModifierFlags = [], ascii: Bool = false,
               menu: Bool = false, switches: Bool = false) throws {
      session.clearComposition()
      session.setOption(.asciiMode, ascii)
      settings.slashSymbolMenu = menu
      let event = keyDown(keyCode: UInt16(kVK_ANSI_Slash), chars: text, ignoring: text, modifiers: flags)
      let result = try XCTUnwrap(session.route(.init(event)))
      XCTAssertEqual(result.slash, switches, "text=\(text), flags=\(flags), ascii=\(ascii), menu=\(menu)")
      XCTAssertEqual(session.option(.asciiMode), switches || ascii)
    }
    try check("/", switches: true)
    try check("/", menu: true)
    try check("/", ascii: true)
    try check("/", .control)
    try check("/", .command)
    try check("/", .option)
    try check("/", .capsLock, switches: true)
    try check("a")
  }

  // MARK: - classify: keyDown

  private func keyDown(keyCode: UInt16, chars: String, ignoring: String,
                       modifiers: NSEvent.ModifierFlags = []) -> OwlKeyEvent {
    let event = NSEvent.keyEvent(
      with: .keyDown,
      location: .zero,
      modifierFlags: modifiers,
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      characters: chars,
      charactersIgnoringModifiers: ignoring,
      isARepeat: false,
      keyCode: keyCode
    )!
    return OwlKeyEvent(event: event, lastModifiers: [])
  }

  private func flagsChanged(keyCode: UInt16, flags: CGEventFlags,
                            lastModifiers: NSEvent.ModifierFlags = []) -> OwlKeyEvent {
    let cgEvent = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(keyCode), keyDown: true)!
    cgEvent.type = .flagsChanged
    cgEvent.flags = flags
    return OwlKeyEvent(event: NSEvent(cgEvent: cgEvent)!, lastModifiers: lastModifiers)
  }

  func testClassifyPlainLetterKeyDown() {
    let action = OwlUserActionClassifier.classify(keyDown(keyCode: UInt16(kVK_ANSI_A), chars: "a", ignoring: "a"))
    XCTAssertEqual(action, .keyDown(engineKeycode: UInt32(XK_a), engineModifiers: 0))
  }

  func testClassifyShiftLetterKeyDownProducesUppercaseKeysym() {
    let action = OwlUserActionClassifier.classify(
      keyDown(keyCode: UInt16(kVK_ANSI_A), chars: "A", ignoring: "a", modifiers: .shift))
    XCTAssertEqual(action, .keyDown(engineKeycode: "A".unicodeScalars.first!.value, engineModifiers: kShiftMask.rawValue))
  }

  func testClassifyShiftAndCapsLockCancelToLowercase() {
    let action = OwlUserActionClassifier.classify(
      keyDown(keyCode: UInt16(kVK_ANSI_A), chars: "A", ignoring: "a", modifiers: [.shift, .capsLock]))
    XCTAssertEqual(action, .keyDown(
      engineKeycode: UInt32(XK_a),
      engineModifiers: kShiftMask.rawValue | kLockMask.rawValue))
  }

  func testClassifyShiftNonLetterFallsBackToCharacters() {
    let action = OwlUserActionClassifier.classify(
      keyDown(keyCode: UInt16(kVK_ANSI_1), chars: "!", ignoring: "1", modifiers: .shift))
    XCTAssertEqual(action, .keyDown(
      engineKeycode: "!".unicodeScalars.first!.value,
      engineModifiers: kShiftMask.rawValue))
  }

  func testClassifyCommandKeyDownIsPassthrough() {
    // Command+X hotkeys are passed to the app (handled stays false).
    let action = OwlUserActionClassifier.classify(
      keyDown(keyCode: UInt16(kVK_ANSI_C), chars: "c", ignoring: "c", modifiers: .command))
    XCTAssertEqual(action, .commandPassthrough)
  }

  func testClassifyKeyDownNoCharsIsIgnored() {
    let action = OwlUserActionClassifier.classify(keyDown(keyCode: 9999, chars: "", ignoring: ""))
    XCTAssertEqual(action, .ignored)
  }

  func testClassifyKeyDownVoidSymbolStillFedToEngine() {
    // Behaviour-equivalence guard: the old `handle()` guard was `if engineKeycode != 0`, and
    // VoidSymbol is 0x00ff_ffff (NON-zero), so an unmapped keyCode + non-ASCII char produced a
    // VoidSymbol keycode that WAS fed to the engine (with no modifiers). The classifier must do the
    // same — `.ignored` here would be a behaviour change. (Only an actual 0 keycode is dropped.)
    let action = OwlUserActionClassifier.classify(keyDown(keyCode: 9999, chars: "中", ignoring: "中"))
    XCTAssertEqual(action, .keyDown(engineKeycode: 0x00ff_ffff, engineModifiers: 0))
  }

  func testClassifyKeyDownSpace() {
    let action = OwlUserActionClassifier.classify(
      keyDown(keyCode: UInt16(kVK_Space), chars: " ", ignoring: " "))
    XCTAssertEqual(action, .keyDown(engineKeycode: UInt32(XK_space), engineModifiers: 0))
  }

  // MARK: - classify: flagsChanged

  func testClassifyFlagsUnchanged() {
    let event = flagsChanged(keyCode: UInt16(kVK_Shift), flags: .maskShift, lastModifiers: .shift)
    XCTAssertEqual(OwlUserActionClassifier.classify(event), .flagsUnchanged)
  }

  func testClassifyShiftPress() {
    // shift goes from off → on; real shift keyCode.
    let event = flagsChanged(keyCode: UInt16(kVK_Shift), flags: .maskShift, lastModifiers: [])
    let action = OwlUserActionClassifier.classify(event)
    XCTAssertEqual(action, .flagsChanged(
      capsLockRevert: nil,
      events: [(keycode: UInt32(XK_Shift_L), modifiers: kShiftMask.rawValue)],
      updateLastModifiers: .shift,
      handled: false))
  }

  func testClassifyShiftRelease() {
    // shift goes from on → off; release events use kReleaseMask and are processed first.
    let event = flagsChanged(keyCode: UInt16(kVK_Shift), flags: CGEventFlags(rawValue: 0), lastModifiers: .shift)
    let action = OwlUserActionClassifier.classify(event)
    // On release, engineModifiers reflects the NEW (empty) modifiers (0), OR'd with kReleaseMask.
    XCTAssertEqual(action, .flagsChanged(
      capsLockRevert: nil,
      events: [(keycode: UInt32(XK_Shift_L), modifiers: kReleaseMask.rawValue)],
      updateLastModifiers: [],
      handled: false))
  }

  func testClassifyParsecGhostAFixInfersModifierKeycode() {
    // #825: Parsec sends a flagsChanged for a shift PRESS but with keyCode 0 (kVK_ANSI_A). The
    // classifier MUST NOT translate keyCode 0 → 'a' (which would ghost-type 'a'); it infers the
    // real shift keycode from the changed flag instead.
    let event = flagsChanged(keyCode: UInt16(kVK_ANSI_A), flags: .maskShift, lastModifiers: [])
    let action = OwlUserActionClassifier.classify(event)
    // The fed keycode is the SHIFT keysym, never XK_a.
    XCTAssertEqual(action, .flagsChanged(
      capsLockRevert: nil,
      events: [(keycode: UInt32(XK_Shift_L), modifiers: kShiftMask.rawValue)],
      updateLastModifiers: .shift,
      handled: false))
    if case let .flagsChanged(_, events, _, _) = action {
      XCTAssertNotEqual(events.first?.keycode, UInt32(XK_a), "Parsec keyCode-0 must not ghost-type 'a'")
    } else {
      XCTFail("expected flagsChanged")
    }
  }

  func testClassifyFlagsChangedUninferableProducesEmptyEvents() {
    // keyCode is not a real modifier AND no modifier flag changed in a way we can infer → the old
    // code stored lastModifiers, ran engineUpdate, marked handled. Represented as empty events.
    let event = flagsChanged(keyCode: UInt16(kVK_ANSI_A), flags: .maskSecondaryFn, lastModifiers: [])
    let action = OwlUserActionClassifier.classify(event)
    // Couldn't-infer bail: this is the ONE flagsChanged sub-path the original returned handled=true on.
    XCTAssertEqual(action, .flagsChanged(capsLockRevert: nil, events: [], updateLastModifiers: [.function], handled: true))
  }

  func testClassifyCapsLockProducesRevertAndPress() {
    // capsLock turning on: a revert event (kLockMask XOR'd out) precedes, then the normal buffer.
    let event = flagsChanged(keyCode: UInt16(kVK_CapsLock), flags: .maskAlphaShift, lastModifiers: [])
    let action = OwlUserActionClassifier.classify(event)
    guard case let .flagsChanged(capsLockRevert, events, updateLast, _) = action else {
      return XCTFail("expected flagsChanged")
    }
    XCTAssertNotNil(capsLockRevert, "capsLock change must emit a revert event before the buffer")
    // capsLock is not in the [shift, control, option, command] buffer loop → no buffered events.
    XCTAssertTrue(events.isEmpty)
    XCTAssertEqual(updateLast, .capsLock)
    XCTAssertEqual(capsLockRevert?.keycode, UInt32(XK_Caps_Lock))
    // engineModifiers starts as kLockMask (caps on), XOR'd with kLockMask → 0.
    XCTAssertEqual(capsLockRevert?.modifiers, 0)
  }

  // Regression (reviewer-found): the ONLY flagsChanged outcome the original `handle()` returned
  // `true` on was the couldn't-infer bail. The normal modifier press/release path — and a
  // capsLock-only change — left `handled` at its initial `false`, so the host app still receives
  // the modifier event. `events.isEmpty` cannot distinguish these, hence the explicit `handled`.
  func testClassifyFlagsChangedHandledReturnValue() {
    func handled(_ action: OwlUserAction) -> Bool? {
      if case let .flagsChanged(_, _, _, h) = action { return h }
      return nil
    }
    let shiftPress = flagsChanged(keyCode: UInt16(kVK_Shift), flags: .maskShift, lastModifiers: [])
    XCTAssertEqual(handled(OwlUserActionClassifier.classify(shiftPress)), false,
                   "normal modifier press must NOT be swallowed (handled=false)")

    let capsOnly = flagsChanged(keyCode: UInt16(kVK_CapsLock), flags: .maskAlphaShift, lastModifiers: [])
    XCTAssertEqual(handled(OwlUserActionClassifier.classify(capsOnly)), false,
                   "capsLock-only change is the normal path (handled=false) despite empty events")

    let uninferable = flagsChanged(keyCode: UInt16(kVK_ANSI_A), flags: .maskSecondaryFn, lastModifiers: [])
    XCTAssertEqual(handled(OwlUserActionClassifier.classify(uninferable)), true,
                   "the couldn't-infer bail is the one path that returned handled=true")
  }

  func testClassifyOtherEventTypeIgnored() {
    let nsEvent = NSEvent.otherEvent(
      with: .applicationDefined,
      location: .zero,
      modifierFlags: [],
      timestamp: 0,
      windowNumber: 0,
      context: nil,
      subtype: 0,
      data1: 0,
      data2: 0
    )!
    let event = OwlKeyEvent(event: nsEvent, lastModifiers: [])
    XCTAssertEqual(OwlUserActionClassifier.classify(event), .ignored)
  }

  // MARK: - OwlClientAction value type

  func testClientActionInsertTextEquatable() {
    XCTAssertEqual(OwlClientAction.insertText("你好"), .insertText("你好"))
    XCTAssertNotEqual(OwlClientAction.insertText("你好"), .insertText("你"))
  }

  func testClientActionSetMarkedTextEquatable() {
    let a = OwlClientAction.setMarkedText(preedit: "ni", selRange: NSRange(location: 0, length: 2), caretPos: 2)
    let b = OwlClientAction.setMarkedText(preedit: "ni", selRange: NSRange(location: 0, length: 2), caretPos: 2)
    let c = OwlClientAction.setMarkedText(preedit: "ni", selRange: NSRange(location: 0, length: 2), caretPos: 1)
    XCTAssertEqual(a, b)
    XCTAssertNotEqual(a, c)
  }
}
