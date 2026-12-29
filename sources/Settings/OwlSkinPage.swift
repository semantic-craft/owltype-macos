import AppKit

final class OwlSkinPage: OwlSettingsPageView {
  private let host: OwlSettingsHost

  init(host: OwlSettingsHost) {
    self.host = host
    super.init()
    observeSettings { [weak self] in self?.reload() }
  }

  private func reload() {
    let buttons = OwlSkin.allCases.map { skin in
      let button = OwlForm.choice(skin.displayName, skin == host.panel.skin, OwlAccessibilityID.Skin.skinCard(skin.rawValue)) { [weak self] in
        self?.host.editPanel(.skin(skin))
      }
      button.setAccessibilityLabel(skin.displayName)
      button.bezelStyle = .flexiblePush
      button.heightAnchor.constraint(equalToConstant: 52).isActive = true
      button.image = NSImage(size: NSSize(width: 36, height: 28), flipped: false) { rect in
        skin.swatch.setFill()
        NSBezierPath(roundedRect: rect.insetBy(dx: 4, dy: 2), xRadius: 6, yRadius: 6).fill()
        return true
      }
      button.imagePosition = .imageLeading
      return button
    }
    let rows = stride(from: 0, to: buttons.count, by: 2).map {
      OwlForm.row(Array(buttons.dropFirst($0).prefix(2)), equal: true)
    }
    displayCards([OwlForm.card("配色皮肤", rows), OwlForm.card("明暗", [
      OwlForm.segments(host.panel.appearance, options: [("跟随系统", .system), ("亮", .light), ("暗", .dark)],
                       id: OwlAccessibilityID.Skin.appearance,
                       optionID: { OwlAccessibilityID.Skin.appearanceOption($0.rawValue) }, action: { [host] in host.editPanel(.appearance($0)) }),
      OwlForm.note("影响设置窗口和候选窗的明暗显示。")
    ])])
  }
}
