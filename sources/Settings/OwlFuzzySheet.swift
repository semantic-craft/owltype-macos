import AppKit

final class OwlFuzzySheet: OwlSettingsPageView {
  init(keyboard: OwlKeyboardSettings, done: @escaping () -> Void) {
    super.init()
    func pair(_ title: String, _ key: OwlFuzzyPair) -> NSView {
      OwlForm.toggle(title, read: { keyboard.fuzzy(key) }, OwlAccessibilityID.Keyboard.fuzzyPair(key.rawValue), action: { keyboard.setFuzzy(key, $0) })
    }
    displayCards([
      OwlForm.row([OwlForm.label("模糊拼音"), OwlForm.button("完成", OwlAccessibilityID.Keyboard.fuzzyDone) { [weak self] in
        self?.dismissSheet()
        done()
      }]),
      OwlForm.card("声母", [
        pair("zh = z（翘舌）", .zhz),
        pair("ch = c（翘舌）", .chc),
        pair("sh = s（翘舌）", .shs),
        pair("n = l", .nl),
        pair("r = l", .rl),
        pair("f = h", .fh)
      ]),
      OwlForm.card("韵母", [
        pair("an = ang", .anang),
        pair("en = eng", .eneng),
        pair("in = ing", .ining)
      ])
    ])
  }
}
