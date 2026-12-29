import AppKit

extension OwlKeyboardPage {
  var wubiCommitRows: [NSView] {
    [
      setting("四码唯一候选自动上屏", .wubiAutoCommitUnique, OwlAccessibilityID.Keyboard.wubiAutoCommitUnique),
      setting("第五码将首选上屏", .wubiFifthCodeTopCommit, OwlAccessibilityID.Keyboard.wubiFifthCodeTopCommit)
    ]
  }
}
