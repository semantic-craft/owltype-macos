//
//  OwlQuickReplyView.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M7 / Issue #397)
//
//  Quick reply view with 5 template switcher chips, 3 candidate reply cards,
//  subtitles ("精炼直接", "专业周全", "积极推进"), keycap badges [1]/[2]/[3],
//  shimmer skeleton view, in-place re-generation, and one-key writeback shortcuts.
//

import AppKit
import Combine

// MARK: - View Model

@MainActor
final class OwlQuickReplyViewModel: ObservableObject {
  @Published var selectedTemplate: OwlReplyTemplate = .agree
  @Published var candidates: [String] = []

  func candidate(number: Int) -> String? {
    guard !isLoading, errorMessage == nil, candidates.count >= 3, (1...3).contains(number) else { return nil }
    return candidates[number - 1]
  }
  @Published var isLoading: Bool = false
  @Published var errorMessage: String?

  let contextText: String
  let invocationContext: OwlAIInvocationContext
  private let generator: OwlAIPolishService
  nonisolated(unsafe) private var activeTask: Task<Void, Never>?

  var generationTask: Task<Void, Never>? { activeTask }

  deinit {
    activeTask?.cancel()
  }
  private var generationEpoch: UInt64 = 0

  init(
    contextText: String,
    invocationContext: OwlAIInvocationContext,
    generator: OwlAIPolishService = OwlAIPolishService.shared
  ) {
    self.contextText = contextText
    self.invocationContext = invocationContext
    self.generator = generator
  }

  func load() {
    triggerGenerate(template: selectedTemplate)
  }

  func selectTemplate(_ template: OwlReplyTemplate) {
    guard template != selectedTemplate || candidates.isEmpty else { return }
    selectedTemplate = template
    triggerGenerate(template: template)
  }

  func triggerGenerate(template: OwlReplyTemplate) {
    activeTask?.cancel()
    generationEpoch &+= 1
    let currentEpoch = generationEpoch

    isLoading = true
    errorMessage = nil

    activeTask = Task { [weak self] in
      guard let self else { return }
      do {
        try Task.checkCancellation()
        let results = try await self.generator.generateReplies(contextText: self.contextText, template: template)
        try Task.checkCancellation()

        guard currentEpoch == self.generationEpoch else { return }
        self.candidates = results
        self.isLoading = false
      } catch is CancellationError {
        // Discard cleanly
      } catch {
        guard currentEpoch == self.generationEpoch else { return }
        switch error {
        case OwlSelectionPolishError.selectionTooLong:
          self.errorMessage = "回复上下文过长，请缩短至 \(OwlSelectionPolish.maxSelectionLength) 字以内。"
        case let polishError as OwlSelectionPolishError:
          self.errorMessage = polishError.userMessage
        default:
          self.errorMessage = error.localizedDescription
        }
        self.isLoading = false
      }
    }
  }
}

// MARK: - Quick reply cards

final class OwlQuickReplyView: OwlWritingCards {
  private let model: OwlQuickReplyViewModel

  init(model: OwlQuickReplyViewModel, onChoose: ((String) -> Void)?) {
    self.model = model
    super.init(frame: .zero)
    self.onChoose = onChoose
    observe(model.objectWillChange) { $0.refreshColors() }
    if model.candidates.isEmpty && !model.isLoading { model.load() }
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func choose(_ index: Int) -> Bool {
    guard let text = model.candidate(number: index) else { return false }
    onChoose?(text)
    return true
  }

  override func refreshColors() {
    guard bounds.width > 0 else { return }
    clearContent()
    let colors = palette
    let cell = bounds.width / CGFloat(OwlReplyTemplate.allCases.count)
    for (index, template) in OwlReplyTemplate.allCases.enumerated() {
      let selected = template == model.selectedTemplate
      let control = button(template.title, NSRect(x: CGFloat(index) * cell, y: 0, width: cell - 3, height: 26),
                           id: OwlAccessibilityID.AIWindow.quickReplyTemplate(templateKey(template)), value: selected ? "selected" : "unselected") { [model] in
        if template != model.selectedTemplate { model.selectTemplate(template) }
      }
      control.style(colors, primary: selected)
      control.font = .systemFont(ofSize: 11)
      if cell >= 90 { control.symbol(template.iconName) }
      control.toolTip = template.subtitle
      control.isEnabled = !model.isLoading
    }
    if model.isLoading {
      loading("正在生成「\(model.selectedTemplate.rawValue)」回复候选…", count: 3, horizontal: false)
    } else if model.errorMessage != nil || model.candidates.count < 3 {
      placeholder(model.errorMessage, empty: "暂无回复候选", retry: OwlAccessibilityID.AIWindow.quickReplyRetry, regenerate: OwlAccessibilityID.AIWindow.quickReplyRegenerate, action: model.load)
    } else {
      let perspectives = model.selectedTemplate.candidatePerspectives
      let titles = [perspectives.first, perspectives.second, perspectives.third]
      let height = (bounds.height - 36) / 3
      for index in 1...3 {
        guard let text = model.candidate(number: index) else { continue }
        let card = OwlPanelView()
        let width = bounds.width
        place(card, 0, 36 + CGFloat(index - 1) * height, width, height - 5)
        card.decorate(colors.card2, radius: 7)
        card.label("[\(index)] \(titles[index - 1])", NSRect(x: 5, y: 10, width: 80, height: 24), font: .systemFont(ofSize: 10), color: colors.accent)
        card.textPreview(text, NSRect(x: 86, y: 6, width: width - 206, height: height - 17), font: .owlSerif(size: 13)).textColor = colors.ink
        let choose = card.button("\(model.invocationContext.primaryActionTitle) [\(index)]",
                                 NSRect(x: width - 114, y: (height - 31) / 2, width: 106, height: 26),
                                 id: OwlAccessibilityID.AIWindow.quickReplyChoose(index)) { [weak self] in _ = self?.choose(index) }
        choose.font = .systemFont(ofSize: 11)
        choose.style(colors, primary: true)
        choose.keyEquivalent = String(index)
      }
    }
  }

  private func templateKey(_ template: OwlReplyTemplate) -> String {
    switch template {
    case .agree: return "agree"
    case .decline: return "decline"
    case .inquiry: return "inquiry"
    case .gratitude: return "gratitude"
    case .followUp: return "followUp"
    }
  }
}
