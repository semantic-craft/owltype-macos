import SwiftUI

struct OwlFuzzySheet: View {
  let keyboard: OwlKeyboardSettings
  let palette: OwlCandidatePalette
  let theme: OwlCandidateTheme
  let reduceTransparency: Bool

  @Environment(\.dismiss) private var dismiss

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      header
      ScrollView {
        VStack(spacing: 16) {
          shengmuCard
          yunmuCard
        }
      }
      footer
    }
    .padding(20)
    .frame(width: 460, height: 520)
    .background(palette.card)
  }

  // MARK: - Header

  private var header: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text("模糊拼音")
        .font(.system(size: 15, weight: .semibold))
        .foregroundStyle(palette.ink)
      Text("开启后这些音将互相模糊匹配（如 zh 与 z 视为相同）。修改即时保存；关闭面板后会立即应用到输入引擎。")
        .font(.system(size: 12))
        .foregroundStyle(palette.ink3)
        .fixedSize(horizontal: false, vertical: true)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  // MARK: - 声母 group (翘舌 + n/l + r/l + f/h)

  private var shengmuCard: some View {
    SettingsCard(
      title: "声母",
      palette: palette,
      theme: theme,
      reduceTransparency: reduceTransparency
    ) {
      VStack(spacing: 0) {
        row("zh = z（翘舌）", isOn: keyboard.fuzzy(.zhz), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("zhz")) {
          keyboard.toggleFuzzy(.zhz)
        }
        SettingsCardDivider(palette: palette)
        row("ch = c（翘舌）", isOn: keyboard.fuzzy(.chc), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("chc")) {
          keyboard.toggleFuzzy(.chc)
        }
        SettingsCardDivider(palette: palette)
        row("sh = s（翘舌）", isOn: keyboard.fuzzy(.shs), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("shs")) {
          keyboard.toggleFuzzy(.shs)
        }
        SettingsCardDivider(palette: palette)
        row("n = l", isOn: keyboard.fuzzy(.nl), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("nl")) {
          keyboard.toggleFuzzy(.nl)
        }
        SettingsCardDivider(palette: palette)
        row("r = l", isOn: keyboard.fuzzy(.rl), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("rl")) {
          keyboard.toggleFuzzy(.rl)
        }
        SettingsCardDivider(palette: palette)
        row("f = h", isOn: keyboard.fuzzy(.fh), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("fh")) {
          keyboard.toggleFuzzy(.fh)
        }
      }
    }
  }

  // MARK: - 韵母 group (an/ang, en/eng, in/ing)

  private var yunmuCard: some View {
    SettingsCard(
      title: "韵母",
      palette: palette,
      theme: theme,
      reduceTransparency: reduceTransparency
    ) {
      VStack(spacing: 0) {
        row("an = ang", isOn: keyboard.fuzzy(.anang), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("anang")) {
          keyboard.toggleFuzzy(.anang)
        }
        SettingsCardDivider(palette: palette)
        row("en = eng", isOn: keyboard.fuzzy(.eneng), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("eneng")) {
          keyboard.toggleFuzzy(.eneng)
        }
        SettingsCardDivider(palette: palette)
        row("in = ing", isOn: keyboard.fuzzy(.ining), accessibilityID: OwlAccessibilityID.Keyboard.fuzzyPair("ining")) {
          keyboard.toggleFuzzy(.ining)
        }
      }
    }
  }

  /// One fuzzy-pair check row. `onToggle` flips the local mirror + persists; the row
  /// reflects `isOn` immediately. No key chips (the pair label carries the meaning).
  private func row(_ title: String, isOn: Bool, accessibilityID: String, onToggle: @escaping () -> Void) -> some View {
    SettingsCheckRow(
      title: title,
      isOn: isOn,
      palette: palette,
      accessibilityID: accessibilityID,
      onToggle: onToggle
    )
  }

  // MARK: - Footer

  private var footer: some View {
    HStack(spacing: 10) {
      Spacer(minLength: 0)
      Button(action: { dismiss() }) {
        Text("完成")
          .font(.system(size: 14, weight: .medium))
          .foregroundStyle(palette.onAccent)
          .padding(.horizontal, 16)
          .padding(.vertical, 8)
          .background {
            RoundedRectangle(cornerRadius: 8, style: .continuous)
              .fill(palette.accent)
          }
      }
      .buttonStyle(.owlPlain)
      .accessibilityLabel("完成")
      .accessibilityIdentifier(OwlAccessibilityID.Keyboard.fuzzyDone)
    }
  }
}
