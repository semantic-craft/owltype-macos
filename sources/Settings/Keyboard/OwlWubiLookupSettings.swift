import AppKit

extension OwlKeyboardPage {
  var wubiLookupRows: [NSView] {
    let reverse = setting("z 临时拼音反查", .wubiZReverseLookup, OwlAccessibilityID.Keyboard.wubiZReverseLookup) { [keyboard] in
      !keyboard[.wubiZWildcard]
    }
    reverseLookup = reverse
    return [
      setting("候选显示五笔编码提示", .wubiCodeHint, OwlAccessibilityID.Keyboard.wubiCodeHint),
      OwlForm.note("开启后在五笔候选旁显示剩余编码或全码。关闭后仅在拼音反查、混输和通配查字时显示编码。"),
      setting("z 通配", .wubiZWildcard, OwlAccessibilityID.Keyboard.wubiZWildcard),
      OwlForm.note("用 z 代替不确定的码位。开启时暂停临时拼音反查。"),
      reverse,
      OwlForm.note("关闭通配且未开启拼音混输时，按 z 加拼音查字。反查词条保留五笔编码注释。")
    ]
  }
}
