import AppKit

extension OwlKeyboardPage {
  var smartPunctuationRows: [NSView] {
    [
      setting("智能标点", .smartPunctuation, OwlAccessibilityID.Keyboard.smartPunctuation),
      setting("重复标点改为中文", .smartPunctuationRepeat, OwlAccessibilityID.Keyboard.smartPunctuationRepeat),
      setting("标点后空格改为英文", .smartPunctuationSpace, OwlAccessibilityID.Keyboard.smartPunctuationSpace)
    ]
  }
}
