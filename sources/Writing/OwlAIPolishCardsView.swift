//
//  OwlAIPolishCardsView.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M7 / Issue #397)
//
//  Dual candidate polish view with 4-style switcher bar, word diff badge,
//  macOS keycap badges [1]/[2], skeleton shimmer view, in-place re-generation,
//  and one-key writeback shortcuts ([1]/[2] when not focused, ⌘1/⌘2 globally).
//

import AppKit
import Combine

// MARK: - Text Diff Summary

struct OwlTextDiffSummary: Equatable {
  let deltaCount: Int
  let percentageChange: Double

  init(original: String, candidate: String) {
    self.deltaCount = candidate.count - original.count
    self.percentageChange = original.isEmpty ? 0.0 : Double(deltaCount) / Double(original.count)
  }

  var badgeText: String {
    if deltaCount == 0 {
      return "±0 字"
    } else if deltaCount > 0 {
      return "+\(deltaCount) 字"
    } else {
      let percent = Int(abs(percentageChange) * 100)
      return "\(deltaCount) 字 (-\(percent)%)"
    }
  }

  var badgeColor: NSColor {
    if deltaCount < 0 {
      return .green
    } else if deltaCount > 0 {
      return .blue
    } else {
      return .secondaryLabelColor
    }
  }
}

// MARK: - Polish request lifecycle

@MainActor
final class OwlAIPolishViewModel: ObservableObject {
  @Published var selectedStyle: OwlPolishStyle = .faithful
  @Published var candidates: [String] = []

  func candidate(number: Int) -> String? {
    guard !isLoading, errorMessage == nil, candidates.count >= 2, (1...2).contains(number) else { return nil }
    return candidates[number - 1]
  }
  @Published var isLoading: Bool = false
  @Published var errorMessage: String?

  let originalText: String
  let context: OwlAIInvocationContext
  private let client: OwlAIPolishService
  nonisolated(unsafe) private var activeTask: Task<Void, Never>?

  var generationTask: Task<Void, Never>? { activeTask }

  deinit {
    activeTask?.cancel()
  }
  private var candidateGeneration: UInt64 = 0

  init(
    originalText: String,
    context: OwlAIInvocationContext,
    client: OwlAIPolishService = OwlAIPolishService.shared
  ) {
    self.originalText = originalText
    self.context = context
    self.client = client
  }

  func load() {
    triggerPolish(style: selectedStyle)
  }

  func selectStyle(_ style: OwlPolishStyle) {
    guard style != selectedStyle || candidates.isEmpty else { return }
    selectedStyle = style
    triggerPolish(style: style)
  }

  func triggerPolish(style: OwlPolishStyle) {
    activeTask?.cancel()
    candidateGeneration &+= 1
    let currentGen = candidateGeneration

    isLoading = true
    errorMessage = nil

    activeTask = Task { [weak self] in
      guard let self else { return }
      do {
        try Task.checkCancellation()
        let results = try await self.client.polishSelection(text: self.originalText, style: style)
        try Task.checkCancellation()

        guard currentGen == self.candidateGeneration else { return }
        self.candidates = results
        self.isLoading = false
      } catch is CancellationError {
        // Discard cleanly
      } catch {
        guard currentGen == self.candidateGeneration else { return }
        self.errorMessage = (error as? OwlSelectionPolishError)?.userMessage ?? "润色请求失败"
        self.isLoading = false
      }
    }
  }
}

// MARK: - Polish Cards View

final class OwlAIPolishCardsView: OwlWritingCards {
  private let model: OwlAIPolishViewModel

  init(model: OwlAIPolishViewModel, onChoose: ((String) -> Void)?) {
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
    addSubview(OwlPolishStyleBar(model: model, width: bounds.width, palette: colors))
    if model.isLoading {
      loading("正在生成「\(model.selectedStyle.rawValue)」双候选…", count: 2, horizontal: true)
    } else if model.errorMessage != nil || model.candidates.count < 2 {
      placeholder(model.errorMessage, empty: "暂无润色结果", retry: OwlAccessibilityID.AIWindow.polishRetry, regenerate: OwlAccessibilityID.AIWindow.polishRegenerate, action: model.load)
    } else {
      for index in 1...2 {
        guard let text = model.candidate(number: index) else { continue }
        let diff = OwlTextDiffSummary(original: model.originalText, candidate: text)
        let width = (bounds.width - 10) / 2
        let height = bounds.height - 36
        let card = OwlPanelView()
        place(card, CGFloat(index - 1) * (width + 10), 36, width, height)
        card.decorate(colors.card2, radius: 8)
        card.label("[\(index)]", NSRect(x: 8, y: 10, width: 28, height: 18), color: colors.accent)
        card.label(diff.badgeText, NSRect(x: 36, y: 11, width: width - 75, height: 18), font: .systemFont(ofSize: 10), color: diff.badgeColor)
        card.button("", NSRect(x: width - 34, y: 4, width: 28, height: 26), id: OwlAccessibilityID.AIWindow.polishCardCopy(index), help: "复制候选文本") {
          NSPasteboard.general.clearContents()
          NSPasteboard.general.setString(text, forType: .string)
        }.symbol("doc.on.doc")
        card.textPreview(text, NSRect(x: 6, y: 34, width: width - 12, height: height - 76), font: .owlSerif(size: 13.5)).textColor = colors.ink
        let choose = card.button("\(model.context.primaryActionTitle) [\(index)]", NSRect(x: 8, y: height - 34, width: width - 16, height: 26),
                                 id: OwlAccessibilityID.AIWindow.polishCardChoose(index)) { [weak self] in _ = self?.choose(index) }
        choose.style(colors, primary: true)
        choose.keyEquivalent = String(index)
      }
    }
  }
}
