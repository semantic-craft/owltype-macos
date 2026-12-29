import AppKit

extension OwlKeyboardPage {
  var wubiLookupRows: [NSView] {
    [
      setting("候选显示五笔编码提示", .wubiCodeHint, OwlAccessibilityID.Keyboard.wubiCodeHint),
      setting("z 通配", .wubiZWildcard, OwlAccessibilityID.Keyboard.wubiZWildcard),
      setting("z 临时拼音反查", .wubiZReverseLookup, OwlAccessibilityID.Keyboard.wubiZReverseLookup)
    ]
  }
}
