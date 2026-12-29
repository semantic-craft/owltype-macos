import AppKit

final class OwlPolishStyleBar: OwlPanelView {
  init(model: OwlAIPolishViewModel, width: CGFloat, palette: OwlNativePalette) {
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: 28))
    let styles = OwlPolishStyle.allCases
    let cell = width / CGFloat(styles.count)
    for (index, style) in styles.enumerated() {
      let selected = style == model.selectedStyle
      let control = button(style.title, NSRect(x: CGFloat(index) * cell, y: 0, width: cell - 4, height: 26),
                           id: OwlAccessibilityID.AIWindow.polishStyle(styleKey(style)), value: selected ? "selected" : "unselected") {
        if model.selectedStyle != style { model.selectStyle(style) }
      }
      control.symbol(style.iconName)
      control.font = .systemFont(ofSize: 11)
      control.style(palette, primary: selected)
      control.toolTip = style.subtitle
      control.isEnabled = !model.isLoading
    }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  private func styleKey(_ style: OwlPolishStyle) -> String {
    switch style {
    case .faithful: return "faithful"
    case .conciseWritten: return "conciseWritten"
    case .properBusiness: return "properBusiness"
    case .spokenToWritten: return "spokenToWritten"
    }
  }
}

/// The two writing modes share loading, failure, and numeric shortcut behavior.
class OwlWritingCards: OwlPanelView {
  var onChoose: ((String) -> Void)?
  private var renderedSize: NSSize = .zero

  override func layout() {
    super.layout()
    if renderedSize != bounds.size {
      renderedSize = bounds.size
      refreshColors()
    }
  }

  func choose(_ index: Int) -> Bool { false }

  func loading(_ message: String, count: Int, horizontal: Bool) {
    let width = bounds.width
    let height = max(60, bounds.height - 74)
    for index in 0..<count {
      let card = OwlPanelView()
      let step = (horizontal ? width : height) / CGFloat(count)
      place(card, horizontal ? CGFloat(index) * step : 0, horizontal ? 38 : 38 + CGFloat(index) * step,
            horizontal ? step - 6 : width, horizontal ? height : step - 4)
      card.decorate(palette.card2, radius: 7)
      card.label("[\(index + 1)]", NSRect(x: 8, y: 7, width: 26, height: 18), color: palette.accent)
      let bar = NSView()
      bar.decorate(palette.ink3.withAlphaComponent(0.25), radius: 4)
      card.place(bar, 40, 10, card.bounds.width - 56, 9)
      if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 0.4
        pulse.toValue = 1
        pulse.autoreverses = true
        pulse.duration = 0.9
        pulse.repeatCount = .infinity
        bar.layer?.add(pulse, forKey: "pulse")
      }
    }
    label(message, NSRect(x: 0, y: bounds.height - 24, width: width, height: 20), color: palette.ink2).alignment = .center
  }

  func placeholder(_ error: String?, empty: String, retry: String, regenerate: String, action: @escaping () -> Void) {
    let field = label(error ?? empty, NSRect(x: 0, y: 46, width: bounds.width, height: 50), color: error == nil ? palette.ink3 : .systemRed)
    field.alignment = .center
    field.lineBreakMode = .byWordWrapping
    field.maximumNumberOfLines = 3
    button(error == nil ? "重新生成" : "重试", NSRect(x: bounds.midX - 48, y: 98, width: 96, height: 28),
           id: error == nil ? regenerate : retry, action: action).style(palette)
  }
}
