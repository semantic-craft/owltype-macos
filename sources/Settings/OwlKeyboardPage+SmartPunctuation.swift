import SwiftUI

extension OwlKeyboardPage {
  @ViewBuilder
  var smartPunctuationRows: some View {
        SettingsToggleRow(
          title: "智能标点",
          isOn: keyboard.smartPunctuation,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuation,
          onToggle: { toggle(.smartPunctuation) }
        )
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(
          title: "重复标点改为中文",
          isOn: keyboard.smartPunctuationRepeat,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuationRepeat,
          onToggle: { toggle(.smartPunctuationRepeat) }
        )
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(
          title: "标点后空格改为英文",
          isOn: keyboard.smartPunctuationSpace,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuationSpace,
          onToggle: { toggle(.smartPunctuationSpace) }
        )
        SettingsCardDivider(palette: palette)
  }
}
