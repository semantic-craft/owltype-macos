import AppKit

struct OwlAIComposerTask: Codable, Equatable {
  /// 任务签标题；也用作提问气泡的前缀，让历史可读。
  let label: String
  /// 逐条显示在任务卡上的澄清问题（空 = 无问题区）。
  let clarifications: [String]
  /// 输入框占位文案，提示该补什么。
  let placeholder: String
  /// 隐藏的指令前缀；`scaffold + 用户输入` 才是真正提交的问题（与 OwlSkillsLiveTests 的拼法一致）。
  let scaffold: String
}

enum OwlAIWritingMode: String, CaseIterable, Identifiable, Sendable {
  case chat = "对话"
  case polish = "双候选润色"
  case quickReply = "快捷回复"

  var id: String { rawValue }

  var iconName: String {
    switch self {
    case .chat: return "bubble.left.and.bubble.right"
    case .polish: return "sparkles"
    case .quickReply: return "bolt.fill"
    }
  }

  var accessibilityKey: String {
    switch self {
    case .chat: return "chat"
    case .polish: return "polish"
    case .quickReply: return "quickReply"
    }
  }
}

final class OwlAIConversationView: OwlPanelView, NSTextFieldDelegate {
  private let model: OwlAIConversationModel
  private let context: OwlAIInvocationContext
  private let toolbox: OwlAIToolboxContext?
  private let onWriteback: ((String) -> Void)?
  private let onCopy: (String) -> Void
  private let onClose: () -> Void
  private var task: OwlAIComposerTask?
  private var mode: OwlAIWritingMode
  private let polish: OwlAIPolishViewModel
  private let reply: OwlQuickReplyViewModel
  private var cards: OwlWritingCards?
  private let question = NSTextField()
  private let header = OwlPanelView()
  private let controls = OwlPanelView()
  private let composer = OwlPanelView()
  private let flow = NSTextView()
  private var transcript: NSScrollView!
  private var send: OwlPanelButton?
  private var route: NSTextField?
  private var lastLayoutSize: NSSize = .zero

  init(model: OwlAIConversationModel, context: OwlAIInvocationContext, initialMode: OwlAIWritingMode,
       initialQuestion: String, initialDisplayQuestion: String?, autoSubmit: Bool,
       initialTask: OwlAIComposerTask?, toolbox: OwlAIToolboxContext?, onWriteback: ((String) -> Void)?,
       onCopy: @escaping (String) -> Void, onClose: @escaping () -> Void) {
    self.model = model
    self.context = context
    self.toolbox = toolbox
    self.onWriteback = onWriteback
    self.onCopy = onCopy
    self.onClose = onClose
    task = initialTask
    mode = initialMode
    let text: String
    switch context {
    case .selection(let snapshot): text = snapshot.text
    case let .typing(_, preedit, _, _, _) where !preedit.isEmpty: text = preedit
    default: text = model.capturedContextSummary
    }
    polish = OwlAIPolishViewModel(originalText: text, context: context)
    reply = OwlQuickReplyViewModel(contextText: text, invocationContext: context)
    super.init(frame: .zero)
    measure(460, 420)
    addSubview(header)
    addSubview(controls)
    addSubview(composer)
    flow.isEditable = false
    flow.isSelectable = true
    flow.isVerticallyResizable = true
    flow.autoresizingMask = [.width]
    flow.textContainer?.widthTracksTextView = true
    flow.drawsBackground = false
    transcript = scroll(flow, NSRect(x: 16, y: 100, width: 428, height: 130))
    question.font = .owlSerif(size: 14)
    question.isBordered = false
    question.drawsBackground = false
    question.lineBreakMode = .byWordWrapping
    question.maximumNumberOfLines = 6
    question.delegate = self
    question.setAccessibilityIdentifier(OwlAccessibilityID.AIWindow.composerInput)
    let initial = initialQuestion.trimmingCharacters(in: .whitespacesAndNewlines)
    if !autoSubmit { question.stringValue = initial }
    model.onStateChange = { [weak self] _ in self?.updateConversation() }
    selectMode(initialMode)
    if autoSubmit && !initial.isEmpty { model.submit(question: initial, displayQuestion: initialDisplayQuestion) }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  private var composerVisible: Bool { mode == .chat && (task != nil || toolbox?.askEnabled != false) }
  private var isStreaming: Bool {
    if case .streaming = model.state { return true }
    return false
  }
  private var answer: String? {
    switch model.state {
    case let .done(text), let .streaming(text): return text.isEmpty ? nil : text
    default: return nil
    }
  }

  private func selectMode(_ mode: OwlAIWritingMode) {
    self.mode = mode
    cards?.removeFromSuperview()
    switch mode {
    case .chat: cards = nil
    case .polish: cards = OwlAIPolishCardsView(model: polish, onChoose: onWriteback)
    case .quickReply: cards = OwlQuickReplyView(model: reply, onChoose: onWriteback)
    }
    if let cards { addSubview(cards) }
    refreshColors()
    focusInput()
  }

  func focusInput() {
    if composerVisible { window?.makeFirstResponder(question) } else { window?.makeFirstResponder(nil) }
  }

  func handle(_ event: NSEvent) -> Bool {
    guard event.type == .keyDown, (question.currentEditor() as? NSTextView)?.hasMarkedText() != true else { return false }
    let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
    if event.keyCode == 53 { onClose(); return true }
    if let cards, modifiers.isEmpty || modifiers == .command, let number = Int(event.charactersIgnoringModifiers ?? "") {
      return cards.choose(number)
    }
    if mode == .chat, [36, 76].contains(event.keyCode), modifiers == .command || (modifiers.isEmpty && question.currentEditor() == nil),
       let answer, let onWriteback {
      onWriteback(answer)
      return true
    }
    return false
  }

  override func layout() {
    super.layout()
    if lastLayoutSize != bounds.size { refreshColors() }
  }

  override func refreshColors() {
    guard transcript != nil, bounds.width > 0 else { return }
    lastLayoutSize = bounds.size
    let colors = palette
    decorate(colors.card)
    let width = bounds.width - 32
    let top = buildHeader(width, colors)
    let bottom = bounds.height - (mode == .chat ? 72 : 42)
    place(controls, 16, bottom, width, bounds.height - bottom)
    transcript.isHidden = mode != .chat
    composer.isHidden = !composerVisible
    if let cards {
      place(cards, 16, top, width, bottom - top - 6)
    } else {
      let height = composerVisible ? buildComposer(width, colors) : 0
      place(composer, 16, bottom - height - 6, width, height)
      place(transcript, 16, top, width, bottom - top - height - 12)
      flow.frame.size.width = width
    }
    updateConversation()
  }

  private func buildHeader(_ width: CGFloat, _ colors: OwlNativePalette) -> CGFloat {
    header.clearContent()
    var top: CGFloat = 48
    header.label("法 墨", NSRect(x: 0, y: 0, width: 80, height: 14), font: .systemFont(ofSize: 10, weight: .bold), color: colors.ink3)
    header.label("AI 对话", NSRect(x: 0, y: 15, width: 83, height: 28), font: .owlSerif(size: 19, weight: .bold), color: colors.accent)
    let cell = min(100, (width - 80) / 3)
    for (index, option) in OwlAIWritingMode.allCases.enumerated() {
      let selected = mode == option
      let rect = NSRect(x: width - cell * CGFloat(3 - index), y: 15, width: cell - 4, height: 26)
      let tab = header.button(option.rawValue, rect, id: OwlAccessibilityID.AIWindow.modeTab(option.accessibilityKey), value: selected ? "selected" : "unselected") { [weak self] in
        self?.selectMode(option)
      }
      tab.style(colors, primary: selected)
      tab.font = .systemFont(ofSize: 11)
      tab.symbol(option.iconName)
    }
    route = header.label("", NSRect(x: 90, y: -2, width: width - 94, height: 15), font: .systemFont(ofSize: 10), id: OwlAccessibilityID.AIWindow.routeSeal)
    route?.alignment = .right
    if !model.capturedContextSummary.isEmpty {
      let quote = header.label(model.capturedContextSummary, NSRect(x: 8, y: top, width: width - 8, height: 30),
                               font: .owlSerif(size: 11), color: colors.ink2)
      quote.maximumNumberOfLines = 2
      quote.lineBreakMode = .byTruncatingMiddle
      let stripe = NSView()
      stripe.decorate(colors.accent)
      header.place(stripe, 0, top, 3, 27)
      top += 36
    }
    if let toolbox, !toolbox.actions.isEmpty {
      let chips = OwlPanelView()
      let columns = max(1, Int(width / 98))
      let cell = floor((width - 10) / CGFloat(columns))
      for (index, skill) in toolbox.actions.enumerated() {
        let rect = NSRect(x: CGFloat(index % columns) * cell, y: CGFloat(index / columns * 30), width: cell - 5, height: 25)
        let control = chips.button(skill.title, rect, id: OwlAccessibilityID.AIWindow.skillChip(skill.rawValue), help: skill.title) { toolbox.onSkill(skill) }
        control.symbol(skill.symbol)
        control.style(colors)
      }
      let rows = (toolbox.actions.count + columns - 1) / columns
      chips.measure(width - 10, CGFloat(rows * 30))
      let height = min(chips.fittingSize.height, bounds.height < 440 ? 30 : 60)
      header.scroll(chips, NSRect(x: 0, y: top, width: width, height: height))
      top += height + 3
    }
    place(header, 16, 27, width, top)
    return top + 27
  }

  private func buildComposer(_ width: CGFloat, _ colors: OwlNativePalette) -> CGFloat {
    composer.subviews.filter { $0 !== question }.forEach { $0.removeFromSuperview() }
    composer.decorate(colors.card2, radius: 9, border: colors.accent.withAlphaComponent(0.4))
    var top: CGFloat = 8
    if let task {
      composer.label(task.label, NSRect(x: 8, y: top, width: width - 46, height: 18), color: colors.accent)
      composer.button("", NSRect(x: width - 32, y: 4, width: 26, height: 22), id: OwlAccessibilityID.AIWindow.composerRemoveTask, help: "移除任务") { [weak self] in
        self?.task = nil
        self?.refreshColors()
      }.symbol("xmark")
      top += 20
      if !task.clarifications.isEmpty {
        let height = min(52, CGFloat(task.clarifications.count * 18))
        let lines = task.clarifications.map { "· " + $0 }.joined(separator: "\n")
        composer.textPreview(lines, NSRect(x: 6, y: top, width: width - 12, height: height), font: .systemFont(ofSize: 11)).textColor = colors.ink2
        top += height + 3
      }
    }
    question.placeholderString = task?.placeholder ?? (model.capturedContextSummary.isEmpty ? "向 AI 提问…" : "对选中文本下指令，或提问…")
    question.textColor = colors.ink
    let height = min(104, max(26, ceil(question.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width - 20, height: 110)).height ?? 26)))
    composer.place(question, 10, top, width - 20, height)
    top += height
    composer.label("⌥⏎ 换行", NSRect(x: 8, y: top + 4, width: 96, height: 16), font: .systemFont(ofSize: 10), color: colors.ink3)
    send = composer.button("送出 ↩", NSRect(x: width - 76, y: top - 2, width: 68, height: 24), id: OwlAccessibilityID.AIWindow.composerSend) { [weak self] in self?.submit() }
    send?.contentTintColor = colors.accent
    return top + 28
  }

  func controlTextDidChange(_ obj: Notification) {
    let height = question.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: question.frame.width, height: 110)).height ?? 26
    if min(104, max(26, ceil(height))) != question.frame.height { refreshColors() }
    updateSend()
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
    if commandSelector == #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:))
      || (commandSelector == #selector(NSResponder.insertNewline(_:)) && NSApp.currentEvent?.modifierFlags.contains(.option) == true) {
      textView.insertNewlineIgnoringFieldEditor(nil)
      return true
    }
    guard commandSelector == #selector(NSResponder.insertNewline(_:)) else { return false }
    submit()
    return true
  }

  private func updateSend() {
    send?.isEnabled = !isStreaming && OwlAIContextAssembler.submission(question.stringValue).accepted
  }

  private func submit() {
    guard !isStreaming else { return }
    let submission = OwlAIContextAssembler.submission(question.stringValue, scaffold: task?.scaffold, label: task?.label)
    guard submission.accepted else { return }
    question.stringValue = ""
    task = nil
    model.submit(question: submission.question, displayQuestion: submission.displayQuestion)
    refreshColors()
  }

  private func updateConversation() {
    let colors = palette
    if let attribution = model.searchAttribution {
      route?.stringValue = "联网 · \(attribution)"
      route?.textColor = colors.accent
    } else {
      switch model.currentReadiness() {
      case .ready: route?.stringValue = "云端"; route?.textColor = colors.accent
      case .missingKey: route?.stringValue = "缺少密钥"; route?.textColor = .systemOrange
      case .unconfigured: route?.stringValue = "未配置"; route?.textColor = colors.ink3
      }
    }
    updateControls(colors)
    guard mode == .chat else { return }
    updateSend()
    updateTranscript(colors)
  }

  private func updateTranscript(_ colors: OwlNativePalette) {
    let text = NSMutableAttributedString()
    func append(_ line: String, question: Bool = false, color: NSColor? = nil) {
      guard !line.isEmpty else { return }
      let style = NSMutableParagraphStyle()
      style.alignment = question ? .right : .left
      style.lineSpacing = 4
      style.paragraphSpacing = 10
      let font = question ? NSFont.systemFont(ofSize: 12.5) : NSFont.owlSerif(size: 14, weight: .regular)
      text.append(NSAttributedString(string: line + "\n", attributes: [
        .font: font, .foregroundColor: color ?? colors.ink, .paragraphStyle: style,
        .backgroundColor: question ? colors.card2 : NSColor.clear
      ]))
    }
    for turn in model.turns {
      append(turn.displayText, question: true)
      append(turn.answer)
    }
    switch model.state {
    case .idle where model.turns.isEmpty:
      append(model.capturedContextSummary.isEmpty ? "问点什么？答案会带上你此刻的上下文。" : "对选中文本下指令：改写、排版、翻译、拟回复…也可以直接提问。", color: colors.ink3)
    case .streaming(let partial):
      append(model.lastDisplayQuestion ?? model.lastQuestion, question: true)
      append(partial.isEmpty ? "正在生成…" : partial)
    case .failed(let message): append(message, color: .systemRed)
    case .unconfigured: append("尚未配置 AI 供应商，请在设置中添加。", color: .systemRed)
    case .done(let answer) where model.turns.isEmpty: append(answer)
    default: break
    }
    flow.textStorage?.setAttributedString(text)
    flow.scrollRangeToVisible(NSRange(location: text.length, length: 0))
  }

  private func updateControls(_ colors: OwlNativePalette) {
    controls.clearContent()
    let width = controls.bounds.width
    var x: CGFloat = 0
    var y: CGFloat = 0
    func control(_ title: String, _ id: String, _ enabled: Bool, primary: Bool = false, action: @escaping () -> Void) {
      let button = controls.button(title, .zero, id: id, action: action)
      button.isEnabled = enabled
      if primary { button.style(colors, primary: true) } else { button.contentTintColor = colors.ink2 }
      let length = ceil(button.intrinsicContentSize.width) + 14
      if x + length > width - 88 { x = 0; y = 30 }
      controls.place(button, x, y, length, 26)
      x += length + 4
    }
    if mode == .chat {
      if let onWriteback {
        control(context.primaryActionTitle, OwlAccessibilityID.AIWindow.writeback, answer != nil, primary: true) { [weak self] in
          if let text = self?.answer { onWriteback(text) }
        }
      }
      control("复制", OwlAccessibilityID.AIWindow.copy, answer != nil) { [weak self] in
        if let text = self?.answer { self?.onCopy(text) }
      }
      control("复制并关闭", OwlAccessibilityID.AIWindow.copyAndClose, answer != nil) { [weak self] in
        guard let self, let text = self.answer else { return }
        self.onCopy(text)
        self.onClose()
      }
      control("重新生成", OwlAccessibilityID.AIWindow.regenerate, !model.lastQuestion.isEmpty && !isStreaming, action: model.regenerate)
      control("停止", OwlAccessibilityID.AIWindow.stop, isStreaming, action: model.stop)
      control("新对话", OwlAccessibilityID.AIWindow.newConversation, !model.turns.isEmpty && !isStreaming) { [weak self] in
        self?.question.stringValue = ""
        self?.model.newConversation()
      }
    }
    controls.button("取消 (Esc)", NSRect(x: width - 84, y: y, width: 84, height: 26), id: OwlAccessibilityID.AIWindow.close, action: onClose)
  }
}
