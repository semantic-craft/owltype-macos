import AppKit

extension OwlKeyboardPage {
  var appModeRows: [NSView] {
    let memory = host.inputMemory
    let manage = OwlForm.button("管理记忆…", OwlAccessibilityID.Keyboard.manageAppMemory) { [weak self] in
      OwlForm.sheet(OwlHabitsSheet(memory: memory) { [weak self] in self?.reload() }, in: self?.window)
    }
    manage.value = "\(memory.modes.count)"
    return [
      OwlForm.toggle("记住每个应用的中英文状态", memory.enabled, OwlAccessibilityID.Keyboard.rememberAppMode) { memory.enabled = $0 },
      OwlForm.row([OwlForm.note("回到应用时恢复上次选择，没有记录时使用初始状态。"), NSView(), manage])
    ]
  }

  var pinnedWordsCard: NSView {
    let count = OwlPinnedWords.shared.words.count
    return OwlForm.card("候选词置顶", [
      recorder(.pinCandidate),
      OwlForm.note("全拼组字时，置顶当前选中的词，再次按下取消。也可以右键候选词操作。仅影响相同完整拼音和简繁状态。"),
      OwlForm.row([OwlForm.label("已置顶 \(count) 个词", OwlAccessibilityID.Shortcuts.pinnedWordsCount, value: "\(count)"),
        OwlForm.button("管理置顶词…", OwlAccessibilityID.Shortcuts.managePinnedWords) { [weak self] in
          OwlForm.sheet(OwlHabitsSheet(memory: nil) { [weak self] in self?.reload() }, in: self?.window)
        }
      ])
    ])
  }
}

private final class OwlHabitsSheet: OwlSettingsPageView {
  private let memory: OwlAppInputMemory?
  private let done: () -> Void

  init(memory: OwlAppInputMemory?, done: @escaping () -> Void) {
    self.memory = memory
    self.done = done
    super.init()
    reload()
  }

  private func reload() {
    let doneID = memory == nil ? OwlAccessibilityID.Shortcuts.pinnedWordsDone : OwlAccessibilityID.Keyboard.appMemoryDone
    var rows: [NSView] = [OwlForm.button("完成", doneID) { [weak self] in
      self?.dismissSheet()
      self?.done()
    }]
    if let memory {
      rows.append(OwlForm.note("只保存中英文选择，重启后仍保留，不记录输入内容。忘记后下次使用初始状态。"))
      if memory.modes.isEmpty { rows.append(OwlForm.note("还没有记录。")) }
      for app in memory.modes.keys.sorted() {
        rows.append(OwlForm.row([
          OwlForm.column([OwlForm.label(OwlAppEnglishCatalog.displayName(for: app)), OwlForm.note(app)]),
          OwlForm.label(memory.modes[app] == true ? "英文" : "中文"),
          OwlForm.button("忘记", OwlAccessibilityID.Keyboard.appMemoryForget(app)) { [weak self] in
            memory.forget(app)
            self?.reload()
          }
        ]))
      }
    } else {
      let pins = OwlPinnedWords.shared
      if pins.words.isEmpty { rows.append(OwlForm.note("还没有置顶词。输入完整拼音后，右键一个候选试试。")) }
      for word in pins.words {
        rows.append(OwlForm.row([
          OwlForm.label("\(word.text)　\(word.code) · \(word.traditional ? "繁体" : "简体")"),
          OwlForm.button("取消置顶", OwlAccessibilityID.Shortcuts.unpinWord(word.id)) { [weak self] in
            pins.remove(word)
            self?.reload()
          }
        ]))
      }
    }
    displayCards([OwlForm.card(memory == nil ? "置顶词" : "应用状态记忆", rows)])
  }
}
