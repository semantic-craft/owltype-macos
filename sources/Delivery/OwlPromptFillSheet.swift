//
//  OwlPromptFillSheet.swift
//  法墨输入法 (Owltype) — 提示词填空 sheet（R4）
//
//  Non-activating parameter UI. The shared invocation owns the selected entry, original host,
//  substitution and single terminal outcome; this sheet owns only field editing and window life.
//  Enter confirms text insertion; cancel / Esc / close never synthesize host key events.
//  Main-thread only, matching the IMK controller. Real-host focus behavior needs device acceptance.
//

import AppKit
import Combine

/// 填空 sheet 的视图模型：保序变量名 + 各自当前值。`@Published values` 驱动文本框双向绑定。
final class OwlPromptFillModel: ObservableObject {
  let title: String
  let variables: [String]
  @Published var values: [String: String]

  let invocation: OwlTemplateInvocation

  @Published private(set) var copyStatus: String?
  private var observation: AnyCancellable?

  init(invocation: OwlTemplateInvocation) {
    switch invocation.content {
    case .plainText: title = "快捷片段"
    case .template(let entry): title = entry.title
    }
    self.invocation = invocation
    variables = invocation.variables
    values = invocation.initialValues
    observation = invocation.changes.sink { [weak self] in self?.objectWillChange.send() }
  }

  subscript(key: String) -> String? {
    get { values[key] }
    set { values[key] = newValue }
  }

  var fields: [(parameter: OwlTemplateEngine.Parameter, key: String)] {
    parameters.map { ($0, invocation.valueKey(for: $0)) }
  }

  func confirm() -> Bool { invocation.confirm(values: values) }

  func cancel(_ reason: OwlTemplateInvocation.Cancellation, restoreFocus: Bool) {
    observation = nil
    invocation.cancel(reason, restoreFocus: restoreFocus)
  }

  var isEditing: Bool { invocation.state == .awaitingConfirmation }
  func copyResult() {
    copyStatus = invocation.copyResult() ? "已复制结果。" : "复制失败，结果仍保留。请重试复制。"
  }

  var evaluation: OwlTemplateEngine.Evaluation { invocation.evaluate(values: values) }
  var filledBody: String { invocation.retainedResult?.text ?? evaluation.previewText }
  var canConfirm: Bool { isEditing && evaluation.readyText != nil }
  var parameters: [OwlTemplateEngine.Parameter] { invocation.parsed.parameters }

  func continueWithEmptyClipboard() {
    guard evaluation.needsEmptyClipboardDecision else { return }
    objectWillChange.send()
    invocation.continueWithEmptyClipboard()
  }
}

final class OwlPromptFillSheet: NSWindowController {
  /// 单实例复用（azooKey 生命周期）。主线程 only（控制器从主线程经 `MainActor.assumeIsolated` 调），
  /// 故非原子 static 安全。
  @MainActor static let shared = OwlPromptFillSheet()

  /// 强引用 view model，让它与窗口同寿；每次 `present` 重建。
  private var model: OwlPromptFillModel?
  private var completionObservation: AnyCancellable?
  private let showsWindows: Bool

  init(showsWindows: Bool = true) {
    self.showsWindows = showsWindows
    let panel = NSPanel(
      contentRect: NSRect(x: 0, y: 0, width: 440, height: 280),
      styleMask: [.titled, .closable, .nonactivatingPanel],
      backing: .buffered,
      defer: false
    )
    panel.title = NSLocalizedString("填写模板参数", comment: "Owltype prompt fill-in sheet title")
    panel.isReleasedWhenClosed = false
    panel.isFloatingPanel = true
    panel.level = .floating
    panel.hidesOnDeactivate = false
    // 只在文本框需要时短暂成为 key window，不在应用层抢占宿主。
    panel.becomesKeyOnlyIfNeeded = true
    panel.minSize = NSSize(width: 420, height: 200)
    panel.center()
    super.init(window: panel)
    panel.delegate = self
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("init(coder:) has not been implemented")
  }

  /// Retain every invocation during bounded restoration, including direct no-parameter calls.
  /// A new invocation cancels pending work before its callback can present an obsolete result.
  func begin(invocation: OwlTemplateInvocation) {
    dismissForNewInvocation()
    model = OwlPromptFillModel(invocation: invocation)
    completionObservation = invocation.stateChanges.sink { [weak self, weak invocation] state in
      guard let self, let invocation, self.model?.invocation === invocation,
            case .completed(_, let outcome) = state, outcome.finishesPresentation else { return }
      self.finish(restoreFocus: false)
      self.window?.orderOut(nil)
    }
    invocation.start { [weak self] invocation in self?.present(invocation: invocation) }
  }

  func dismissForNewInvocation() {
    finish(reason: .replaced, restoreFocus: false)
    window?.orderOut(nil)
  }

  private func present(invocation: OwlTemplateInvocation) {
    guard let model, model.invocation === invocation else { return }
    let root = OwlPromptFillView(
      model: model,
      onInsert: { [weak self] in self?.confirm() },
      onCancel: { [weak self] in self?.cancel() }
    )
    window?.title = model.isEditing ? "结果预览" : "结果已保留"
    window?.contentView = root
    sizeWindow(forVariableCount: model.variables.count)
    window?.center()
    guard showsWindows else { return }
    if invocation.outcome?.keepsHostFocus == true {
      // Show a retained result without stealing the restored host's key status. The user can
      // explicitly click this panel to inspect/copy. Never call showWindow/makeKey here.
      window?.orderFrontRegardless()
    } else {
      if let window { invocation.notePresentationTransition(window: window, active: true) }
      showWindow(nil)
      window?.makeKeyAndOrderFront(nil)
      root.focusFirstField()
      if let window { invocation.notePresentationTransition(window: window, active: false) }
    }
  }

  private func confirm() {
    guard let model, model.canConfirm else { return }
    window?.orderOut(nil) // release the parameter field BEFORE restoring the host
    guard model.confirm() else {
      present(invocation: model.invocation)
      return
    }
  }

  private func cancel() {
    finish(restoreFocus: true)
    window?.close()
  }

  private func finish(reason: OwlTemplateInvocation.Cancellation = .user, restoreFocus: Bool) {
    let previous = model
    model = nil
    completionObservation = nil
    // NSWindow is reused and otherwise keeps its hosting view (and the entire result) alive.
    window?.contentView = nil
    previous?.cancel(reason, restoreFocus: restoreFocus)
  }

  private func sizeWindow(forVariableCount count: Int) {
    let rows = max(count, 1)
    let height = min(CGFloat(rows) * 86 + 330, 760)
    window?.setContentSize(NSSize(width: 580, height: height))
  }
}

extension OwlPromptFillSheet: NSWindowDelegate {
  /// 红灯关窗 = 取消（若不是已经 confirm/cancel 收尾过）。
  func windowWillClose(_ notification: Notification) {
    finish(reason: .windowClosed, restoreFocus: true)
  }
}

// MARK: - View

private final class OwlPromptFillView: OwlPanelView, NSTextFieldDelegate, NSTextViewDelegate {
  private let model: OwlPromptFillModel
  private let onInsert: () -> Void
  private let onCancel: () -> Void
  private var multiline = Set<String>()
  private var inputs: [String: NSView] = [:]
  private var hints: [String: NSTextField] = [:]
  private let output = OwlPanelView()
  private let form = OwlPanelView()
  private var formScroll: NSScrollView?
  private var firstKey: String?

  init(model: OwlPromptFillModel, onInsert: @escaping () -> Void, onCancel: @escaping () -> Void) {
    self.model = model
    self.onInsert = onInsert
    self.onCancel = onCancel
    super.init(frame: .zero)
    measure(580, min(CGFloat(max(model.variables.count, 1)) * 86 + 330, 760))
    refreshColors()
    observe(model.objectWillChange) { [weak self] _ in self?.updatePreview() }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func refreshColors() {
    clearContent()
    decorate(palette.card)
    label(model.title, NSRect(x: 18, y: 14, width: 544, height: 21), font: .systemFont(ofSize: 15, weight: .semibold), color: palette.ink)
    let hint = model.isEditing ? "单行 ↩ 插入；多行 ↩ 换行、⌘↩ 插入。请先核对预览。" : "本次不会再次尝试插入；可明确复制完整结果。"
    label(hint, NSRect(x: 18, y: 39, width: 544, height: 18), color: palette.ink2)
    var top: CGFloat = 62
    if model.isEditing && !model.parameters.isEmpty {
      let height = measuredSize.height - 330
      formScroll = scroll(form, NSRect(x: 18, y: top, width: 544, height: height))
      buildFields()
      top += height + 4
    }
    place(output, 18, top, 544, measuredSize.height - top - 14)
    updatePreview()
  }

  func focusFirstField() {
    let key = model.fields.first { model.evaluation.missingKeys.contains($0.parameter.key) }?.key
    focus(key ?? firstKey)
  }

  private func focus(_ key: String?) {
    guard let key, let field = inputs[key] else { return }
    window?.makeFirstResponder(field)
    field.scrollToVisible(field.bounds)
  }

  private func buildFields() {
    let offset = formScroll?.contentView.bounds.origin ?? .zero
    form.clearContent()
    inputs = [:]
    hints = [:]
    var y: CGFloat = 0
    for (parameter, key) in model.fields {
      if firstKey == nil { firstKey = key }
      let name = parameter.name + (parameter.isRequired ? " · 必填" : " · 可选")
      form.label(name, NSRect(x: 0, y: y + 4, width: 290, height: 18), color: palette.ink)
      if !parameter.isRequired {
        form.button("本次留空", NSRect(x: 296, y: y, width: 76, height: 23)) { [weak self] in self?.replace(key, with: "") }
      }
      if let value = parameter.defaultValue {
        form.button("恢复默认", NSRect(x: 376, y: y, width: 76, height: 23)) { [weak self] in self?.replace(key, with: value) }
      }
      let value = model[key]
      let field: NSView
      let rect = NSRect(x: 1, y: y + 27, width: 526, height: 26)
      if !parameter.options.isEmpty {
        let popup = NSPopUpButton(frame: rect, pullsDown: false)
        let choices: [String?] = [nil] + (parameter.isRequired ? [] : [""]) + parameter.options
        for (index, choice) in choices.enumerated() {
          let title = choice.map { $0.isEmpty ? "本次留空" : $0 } ?? "请选择"
          popup.menu?.addItem(OwlPanelMenuItem(title) { [weak self] in self?.model[key] = choice })
          if choice == value { popup.selectItem(at: index) }
        }
        form.addSubview(popup)
        field = popup
      } else if multiline.contains(key) || value?.contains("\n") == true {
        multiline.insert(key)
        let editor = form.textPreview(value ?? "", NSRect(x: 1, y: y + 27, width: 526, height: 80))
        editor.drawsBackground = true
        editor.isEditable = true
        editor.isRichText = false
        editor.delegate = self
        field = editor
        y += 54
      } else {
        let input = NSTextField(frame: rect)
        input.bezelStyle = .roundedBezel
        input.placeholderString = parameter.name
        input.stringValue = value ?? ""
        input.delegate = self
        input.target = self
        input.action = #selector(submit)
        form.addSubview(input)
        field = input
        form.button("多行输入", NSRect(x: 456, y: y, width: 76, height: 23)) { [weak self] in
          self?.multiline.insert(key)
          self?.buildFields()
          self?.focus(key)
        }
      }
      field.setAccessibilityIdentifier(OwlAccessibilityID.PromptFill.parameterField(key))
      field.setAccessibilityLabel(name)
      inputs[key] = field
      let message = parameter.isRequired ? "此参数尚未完成。" : "尚未填写；可选择本次留空。"
      hints[key] = form.label(message, NSRect(x: 0, y: y + 57, width: 520, height: 18), color: palette.ink3)
      y += 82
    }
    form.setFrameSize(NSSize(width: 528, height: y))
    form.scroll(offset)
    updateHints()
  }

  private func replace(_ key: String, with value: String) {
    model[key] = value
    buildFields()
    focus(key)
  }

  @objc private func submit() {
    if model.canConfirm { onInsert() }
  }

  func controlTextDidChange(_ obj: Notification) {
    guard let control = obj.object as? NSTextField, let key = inputs.first(where: { $0.value === control })?.key else { return }
    model[key] = control.stringValue
  }

  func textDidChange(_ notification: Notification) {
    guard let editor = notification.object as? NSTextView, let key = inputs.first(where: { $0.value === editor })?.key else { return }
    model[key] = editor.string
  }

  private func updateHints() {
    let missing = model.evaluation.missingKeys
    for (parameter, key) in model.fields {
      hints[key]?.isHidden = !missing.contains(parameter.key)
    }
  }

  private func updatePreview() {
    updateHints()
    output.clearContent()
    let evaluation = model.evaluation
    let bottom = output.bounds.height - 30
    let document = OwlPanelView()
    var y: CGFloat = 0
    if model.isEditing && evaluation.needsEmptyClipboardDecision {
      let group = OwlPanelView()
      group.setAccessibilityElement(true)
      group.setAccessibilityRole(.group)
      group.setAccessibilityIdentifier(OwlAccessibilityID.PromptFill.missingClipboard)
      document.place(group, 0, y, 528, 50)
      group.label("本次没有可用剪贴板文本", NSRect(x: 0, y: 0, width: 350, height: 20), color: .systemOrange)
      group.label("可取消，复制材料后重新调用；或本次按空文本继续。", NSRect(x: 0, y: 22, width: 359, height: 20))
      group.button("本次按空文本继续", NSRect(x: 370, y: 8, width: 150, height: 28), id: OwlAccessibilityID.PromptFill.continueEmptyClipboard) { [model] in
        model.continueWithEmptyClipboard()
      }.style(palette)
      y += 50
    }
    func line(_ text: String, id: String? = nil, color: NSColor = .secondaryLabelColor) {
      let field = document.label(text, NSRect(x: 0, y: y, width: 526, height: 20), color: color, id: id)
      field.lineBreakMode = .byWordWrapping
      field.maximumNumberOfLines = 0
      field.frame.size.height = ceil(field.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: 526, height: 10000)).height ?? 20)
      y += field.frame.height + 5
    }
    if let failure = model.invocation.preparationFailure, model.isEditing { line(failure.message, id: OwlAccessibilityID.PromptFill.preservationOutcome) }
    if let offset = model.invocation.retainedResult?.cursorOffset ?? evaluation.cursorOffset {
      line(OwlTemplateCursorPlacement.positionDescription(text: model.filledBody, offset: offset), id: OwlAccessibilityID.PromptFill.cursorPreview)
    }
    if let outcome = model.invocation.outcome { line(outcome.message, id: OwlAccessibilityID.PromptFill.deliveryOutcome) }
    line("展开结果预览")
    let height = min(220, max(100, bottom - y - (evaluation.diagnostics.isEmpty ? 34 : 90)))
    document.textPreview(model.filledBody, NSRect(x: 0, y: y, width: 526, height: height), id: OwlAccessibilityID.PromptFill.resultPreview)
    y += height + 8
    if model.isEditing {
      for diagnostic in evaluation.diagnostics {
        line(diagnostic.location(in: model.invocation.content.body) + "：" + diagnostic.message, color: diagnostic.severity == .error ? .systemRed : .systemOrange)
      }
      if !evaluation.missingKeys.isEmpty { line("请完成必填参数；可选参数也可明确选择本次留空。") }
    }
    document.measure(528, y)
    output.scroll(document, NSRect(x: 0, y: 0, width: 544, height: bottom - 4))
    if let status = model.copyStatus { output.label(status, NSRect(x: 0, y: bottom + 5, width: 300, height: 22), id: OwlAccessibilityID.PromptFill.copyStatus) }
    let cancel = output.button(model.isEditing ? "取消" : "关闭", NSRect(x: 310, y: bottom, width: 68, height: 28), id: OwlAccessibilityID.PromptFill.cancel, action: onCancel)
    cancel.keyEquivalent = "\u{1b}"
    cancel.keyEquivalentModifierMask = []
    let rect = NSRect(x: 390, y: bottom, width: 152, height: 28)
    if model.invocation.outcome != nil {
      output.button("复制结果", rect, id: OwlAccessibilityID.PromptFill.copyResult) { [model] in model.copyResult() }.style(palette, primary: true)
    } else {
      let confirm = output.button(model.invocation.preparationFailure == nil ? "插入" : "保留结果供复制", rect, id: OwlAccessibilityID.PromptFill.confirm, action: onInsert)
      confirm.style(palette, primary: true)
      confirm.keyEquivalent = "\r"
      confirm.keyEquivalentModifierMask = .command
      confirm.isEnabled = model.canConfirm
    }
  }
}
