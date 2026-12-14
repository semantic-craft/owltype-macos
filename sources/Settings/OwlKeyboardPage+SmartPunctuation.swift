import SwiftUI

extension OwlKeyboardPage {
  @ViewBuilder
  var smartPunctuationRows: some View {
        SettingsToggleRow(
          title: "智能标点",
          isOn: state.keyboardSmartPunctuation,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuation,
          onToggle: { toggle(.smartPunctuation) }
        )
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(
          title: "重复标点改为中文",
          isOn: state.keyboardSmartPunctuationRepeat,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuationRepeat,
          onToggle: { toggle(.smartPunctuationRepeat) }
        )
        SettingsCardDivider(palette: palette)
        SettingsToggleRow(
          title: "标点后空格改为英文",
          isOn: state.keyboardSmartPunctuationSpace,
          palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.smartPunctuationSpace,
          onToggle: { toggle(.smartPunctuationSpace) }
        )
        SettingsCardDivider(palette: palette)
  }
}
