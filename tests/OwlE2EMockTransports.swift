//
//  OwlE2EMockTransports.swift
//  OwltypeTests — Offline Mock Transports & Test Fixtures for E2E Test Suite
//
//  Provides 100% offline, hermetic mock implementations, protocol definitions,
//  and test harnesses for Lanes A and C with 0 network calls and 0 real API keys.
//

import Foundation
import XCTest
@testable import Owltype

// MARK: - ====================================================================
// MARK: - Lane A: Cloud AI Candidate & Jev Reranking Mocks
// MARK: - ====================================================================

/// Ticket representing a typing session state snapshot for AI candidate generation.
public struct OwlE2EAICandidateTicket: Equatable, Sendable {
  public let sessionID: UInt64
  public let generation: UInt64
  public let rawInput: String
  public let actionEpoch: UInt64

  public init(sessionID: UInt64, generation: UInt64, rawInput: String, actionEpoch: UInt64) {
    self.sessionID = sessionID
    self.generation = generation
    self.rawInput = rawInput
    self.actionEpoch = actionEpoch
  }
}

/// Preferences for Cloud AI candidates.
public final class OwlE2EAICandidatePreferences: @unchecked Sendable {
  private let lock = NSLock()
  private var _aiAssociationEnabled: Bool
  private var _aiEnglishCandidateEnabled: Bool

  public init(aiAssociationEnabled: Bool = true, aiEnglishCandidateEnabled: Bool = false) {
    self._aiAssociationEnabled = aiAssociationEnabled
    self._aiEnglishCandidateEnabled = aiEnglishCandidateEnabled
  }

  public var aiAssociationEnabled: Bool {
    get { lock.lock(); defer { lock.unlock() }; return _aiAssociationEnabled }
    set { lock.lock(); defer { lock.unlock() }; _aiAssociationEnabled = newValue }
  }

  public var aiEnglishCandidateEnabled: Bool {
    get { lock.lock(); defer { lock.unlock() }; return _aiEnglishCandidateEnabled }
    set { lock.lock(); defer { lock.unlock() }; _aiEnglishCandidateEnabled = newValue }
  }
}

/// Provenance of a candidate item in candidate window.
public enum OwlE2ECandidateProvenance: Equatable, Sendable {
  case local
  case ai
}

/// Candidate item representing a slot in the UI.
public struct OwlE2ECandidateItem: Equatable, Sendable {
  public let text: String
  public let provenance: OwlE2ECandidateProvenance
  public let score: Double

  public init(text: String, provenance: OwlE2ECandidateProvenance = .local, score: Double = 0.0) {
    self.text = text
    self.provenance = provenance
    self.score = score
  }
}

/// Service protocol for Cloud AI candidates and Jev reranking.
public protocol OwlE2EAICandidateServiceProtocol: Sendable {
  func generateCandidates(ticket: OwlE2EAICandidateTicket, preContext: String?) async throws -> [String]
  func rerankCandidates(preContext: String?, pinyin: String, localCandidates: [String]) async throws -> Int?
}

/// Thread-safe mock implementation of Cloud AI Candidate & Jev Reranking service.
public final class OwlE2EMockCloudCandidateService: OwlE2EAICandidateServiceProtocol, @unchecked Sendable {
  private let lock = NSLock()
  public var cannedCandidates: [String: [String]] = [:]
  public var defaultCandidates: [String] = ["联想候选词"]
  public var rerankRule: (([String]) -> Int?)?
  public var simulatedDelay: TimeInterval = 0.0
  public var shouldFailNetwork: Bool = false
  public private(set) var recordedTickets: [OwlE2EAICandidateTicket] = []
  public private(set) var recordedPreContexts: [String?] = []
  public private(set) var recordedRerankRequests: [(preContext: String?, pinyin: String, candidates: [String])] = []

  public init() {}

  public func setCandidates(for input: String, candidates: [String]) {
    lock.lock(); defer { lock.unlock() }
    cannedCandidates[input] = candidates
  }

  public func generateCandidates(ticket: OwlE2EAICandidateTicket, preContext: String?) async throws -> [String] {
    if simulatedDelay > 0 {
      try await Task.sleep(nanoseconds: UInt64(simulatedDelay * 1_000_000_000))
    }
    lock.lock()
    defer { lock.unlock() }
    if shouldFailNetwork {
      throw URLError(.notConnectedToInternet)
    }
    recordedTickets.append(ticket)
    recordedPreContexts.append(preContext)
    return cannedCandidates[ticket.rawInput] ?? defaultCandidates
  }

  public func rerankCandidates(preContext: String?, pinyin: String, localCandidates: [String]) async throws -> Int? {
    if simulatedDelay > 0 {
      try await Task.sleep(nanoseconds: UInt64(simulatedDelay * 1_000_000_000))
    }
    lock.lock()
    defer { lock.unlock() }
    if shouldFailNetwork {
      throw URLError(.notConnectedToInternet)
    }
    recordedRerankRequests.append((preContext, pinyin, localCandidates))
    if let rule = rerankRule {
      return rule(localCandidates)
    }
    // Default: find best match or nil
    return localCandidates.indices.first
  }
}

/// Layout simulator for candidate window ensuring slot layout rules and non-jump stability.
public struct OwlE2ECandidateWindowLayoutSimulator {
  public let pageSize: Int

  public init(pageSize: Int = 5) {
    self.pageSize = pageSize
  }

  /// Places 1st AI candidate at slot `pageSize - 1` without moving local candidates `0 ..< (pageSize - 1)`.
  public func layout(localCandidates: [String], aiCandidate: String?) -> [OwlE2ECandidateItem] {
    var items: [OwlE2ECandidateItem] = localCandidates.map { OwlE2ECandidateItem(text: $0, provenance: .local) }
    guard let ai = aiCandidate, !ai.isEmpty else {
      return items
    }

    if items.count < pageSize {
      // If local candidates fewer than pageSize, append AI candidate at end
      items.append(OwlE2ECandidateItem(text: ai, provenance: .ai))
    } else {
      // Slot pageSize - 1 is reserved for 1st AI candidate
      let aiIndex = pageSize - 1
      let localReplaced = items[aiIndex]
      items[aiIndex] = OwlE2ECandidateItem(text: ai, provenance: .ai)
      // Displaced local item is pushed to next position, preserving all previous items exactly
      items.insert(localReplaced, at: aiIndex + 1)
    }
    return items
  }

  /// Simulates discriminative Jev reranking promotion: promotes index to rank 0.
  public func promote(localCandidates: [String], targetIndex: Int) -> [String] {
    guard localCandidates.indices.contains(targetIndex) else { return localCandidates }
    var result = localCandidates
    let item = result.remove(at: targetIndex)
    result.insert(item, at: 0)
    return result
  }
}

/// Secure input detector and gate to enforce 100% network blocking in password fields.
public final class OwlE2ESecureInputGate: @unchecked Sendable {
  private let lock = NSLock()
  private var _isSecure: Bool = false

  public init(isSecure: Bool = false) {
    self._isSecure = isSecure
  }

  public var isSecureInput: Bool {
    get { lock.lock(); defer { lock.unlock() }; return _isSecure }
    set { lock.lock(); defer { lock.unlock() }; _isSecure = newValue }
  }

  public func allowsNetworkRequest() -> Bool {
    return !isSecureInput
  }
}

// MARK: - ====================================================================
// MARK: - Lane C: AI Writing Auxiliary Panel Mocks
// MARK: - ====================================================================

public enum OwlE2EPolishStyle: String, CaseIterable, Sendable {
  case originalFidelity = "原意保真"
  case conciseWritten = "精炼书面"
  case properBusiness = "得体商务"
  case spokenToWritten = "口语转书面"
}

public enum OwlE2EReplyTemplate: String, CaseIterable, Sendable {
  case agree = "认同赞成"
  case decline = "委婉拒绝"
  case inquiry = "进一步询问"
  case gratitude = "感谢致意"
  case followUp = "推进催办"
}

public enum OwlE2EAIInvocationContext: Equatable, Sendable {
  case typing(preedit: String)
  case selection(selectedText: String)
  case standalone
}

public protocol OwlE2ESelectionPolishClientProtocol: Sendable {
  func polishSelection(text: String, style: OwlE2EPolishStyle) async throws -> [String]
}

public protocol OwlE2EReplyGeneratorProtocol: Sendable {
  func generateReplies(contextText: String, template: OwlE2EReplyTemplate) async throws -> [String]
}

/// Mock selection polish client returning exactly 2 candidates per style.
public final class OwlE2EMockSelectionPolishClient: OwlE2ESelectionPolishClientProtocol, @unchecked Sendable {
  private let lock = NSLock()
  public private(set) var recordedRequests: [(text: String, style: OwlE2EPolishStyle)] = []
  public var latency: TimeInterval = 0.0

  public init() {}

  public func polishSelection(text: String, style: OwlE2EPolishStyle) async throws -> [String] {
    if latency > 0 {
      try await Task.sleep(nanoseconds: UInt64(latency * 1_000_000_000))
    }
    lock.lock()
    defer { lock.unlock() }
    recordedRequests.append((text, style))

    switch style {
    case .originalFidelity:
      return ["\(text)（经校准保真版）", "\(text)（清晰原意版）"]
    case .conciseWritten:
      return ["精炼书面候选 1：\(text.prefix(10))", "精炼书面候选 2：\(text.prefix(15))"]
    case .properBusiness:
      return ["尊敬的收件人，关于\(text)，谨此汇报。", "敬启者：针对\(text)事项，特呈此件。"]
    case .spokenToWritten:
      return ["书面表述一：规范化\(text)", "书面表述二：标准化\(text)"]
    }
  }
}

/// Mock reply generator returning exactly 3 candidates per template.
public final class OwlE2EMockReplyGenerator: OwlE2EReplyGeneratorProtocol, @unchecked Sendable {
  private let lock = NSLock()
  public private(set) var recordedRequests: [(contextText: String, template: OwlE2EReplyTemplate)] = []

  public init() {}

  public func generateReplies(contextText: String, template: OwlE2EReplyTemplate) async throws -> [String] {
    lock.lock()
    defer { lock.unlock() }
    recordedRequests.append((contextText, template))

    switch template {
    case .agree:
      return [
        "完全赞同您的观点，我们立即按此推进。",
        "赞同，方案非常周全，我们全力配合。",
        "收到，同意按计划执行。"
      ]
    case .decline:
      return [
        "非常感谢您的提议，但由于当前资源受限，暂无法开展。",
        "抱歉，目前该安排与现有排期冲突，请容我们后续再议。",
        "感谢理解，当前阶段暂不建议启动该项目。"
      ]
    case .inquiry:
      return [
        "请问该方案预期的交付时间节点是怎样的？",
        "可否进一步提供关于该需求的技术细节或背景？",
        "想了解一下相关的预算和人员投入情况。"
      ]
    case .gratitude:
      return [
        "衷心感谢您一直以来的大力支持！",
        "非常感谢您的快速响应与专业解答！",
        "感谢各位团队成员的辛勤付出！"
      ]
    case .followUp:
      return [
        "温馨提醒一下，上述事项目前进展如何？",
        "请教一下该流程的最新状态，如需协助请随时沟通。",
        "为保障下周节点，能否请您协助先行确认该文件？"
      ]
    }
  }
}

/// Simulator for the Floating AI Dialog Panel and Host Focus/Writeback.
public final class OwlE2EAIWritingPanelSimulator: @unchecked Sendable {
  private let lock = NSLock()
  public private(set) var isVisible: Bool = false
  public private(set) var activeContext: OwlE2EAIInvocationContext?
  public private(set) var currentHostText: String = ""
  public private(set) var currentSelectionRange: NSRange = NSRange(location: 0, length: 0)

  public init(initialHostText: String = "") {
    self.currentHostText = initialHostText
  }

  /// Invocations via Shift+K or /ai.
  public func invoke(mode: OwlE2EAIInvocationContext) {
    lock.lock()
    defer { lock.unlock() }
    isVisible = true
    activeContext = mode

    // When invoking during typing, immediately clear preedit in host
    if case .typing(let preedit) = mode {
      if currentHostText.hasSuffix(preedit) {
        currentHostText.removeLast(preedit.count)
      }
    }
  }

  public func dismiss() {
    lock.lock()
    defer { lock.unlock() }
    isVisible = false
    activeContext = nil
  }

  /// Writeback action: "上屏 (↩)" -> inserts text at cursor.
  public func commitToCursor(text: String) {
    lock.lock()
    defer { lock.unlock() }
    currentHostText.append(text)
    isVisible = false
  }

  /// Writeback action: "替换选区 (↩)" -> replaces selection in host.
  public func replaceSelection(with text: String, targetRange: NSRange) {
    lock.lock()
    defer { lock.unlock() }
    let nsString = currentHostText as NSString
    if targetRange.location != NSNotFound && targetRange.location + targetRange.length <= nsString.length {
      currentHostText = nsString.replacingCharacters(in: targetRange, with: text)
    } else {
      currentHostText.append(text)
    }
    isVisible = false
  }
}

// MARK: - ====================================================================
// MARK: - Quality & Hot Path Guardrail Checkers
// MARK: - ====================================================================

public struct OwlE2EHotPathPurityChecker {
  public static func verifyHotPathIsFreeOfAISymbols(rootPath: String) -> (isPure: Bool, violations: [String]) {
    let controllerDir = URL(fileURLWithPath: rootPath).appendingPathComponent("sources/Controller")
    let engineDir = URL(fileURLWithPath: rootPath).appendingPathComponent("sources/Engine")

    let pattern = "\\b(OwlLLMGateway|OwlLLMTransport|OwlURLSessionTransport|" +
      "OwlSelectionPolishClient|OwlStructuredDraftingClient|URLSession|" +
      "OwlAgentBridge[A-Za-z]*|OwlAgentAccess[A-Za-z]*|OwlAgentPeerVerifier)\\b|" +
      "\\b(accept|listen|getpeereid)\\("
    let forbiddenRegex = try! NSRegularExpression(pattern: pattern, options: [])

    var violations: [String] = []
    let fileManager = FileManager.default

    for dir in [controllerDir, engineDir] {
      guard let enumerator = fileManager.enumerator(at: dir, includingPropertiesForKeys: nil) else { continue }
      for case let fileURL as URL in enumerator where fileURL.pathExtension == "swift" {
        guard let content = try? String(contentsOf: fileURL, encoding: .utf8) else { continue }
        let range = NSRange(location: 0, length: (content as NSString).length)
        let matches = forbiddenRegex.matches(in: content, options: [], range: range)
        for match in matches {
          let matchedStr = (content as NSString).substring(with: match.range)
          violations.append("\(fileURL.lastPathComponent): contains '\(matchedStr)'")
        }
      }
    }

    return (violations.isEmpty, violations)
  }
}

extension OwlAICandidatePreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: aiAssociationEnabledKey)
    OwlDefaults.standard.removeObject(forKey: aiEnglishCandidateEnabledKey)
    OwlDefaults.standard.removeObject(forKey: jevDiscriminativeRerankEnabledKey)
  }
}

extension OwlAIWritingSettings {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: enabledKey)
  }
}

extension OwlAskWebSearchSettings {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: key)
  }
}

extension OwlCloudPreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: enabledKey)
    OwlDefaults.standard.removeObject(forKey: modelKey)
    OwlDefaults.standard.removeObject(forKey: endpointKey)
  }
}

extension OwlProviderKeyVerification {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: key)
  }
}

extension OwlRerankRuntimeStatusRegistry {
  func reset() {
    lock.lock()
    statuses.removeAll()
    lock.unlock()
  }
}

extension OwlExperimentalPreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: selectionPolishPromptVariantKey)
    OwlDefaults.standard.removeObject(forKey: keyboardRerankKey)
    OwlDefaults.standard.removeObject(forKey: settledRerankKey)
    OwlRerankRuntimeStatusRegistry.shared.reset()
  }
}

extension OwlSelectionMenuPreferences {
  static func resetForTesting() {
    OwlDefaults.standard.removeObject(forKey: enabledKey)
    OwlDefaults.standard.removeObject(forKey: askEnabledKey)
    OwlDefaults.standard.removeObject(forKey: polishEnabledKey)
    OwlDefaults.standard.removeObject(forKey: sourceVerificationEnabledKey)
    OwlDefaults.standard.removeObject(forKey: researchAssistEnabledKey)
    OwlDefaults.standard.removeObject(forKey: publishFormattingEnabledKey)
    OwlDefaults.standard.removeObject(forKey: translationEnabledKey)
    OwlDefaults.standard.removeObject(forKey: promptOptimizeEnabledKey)
    OwlDefaults.standard.removeObject(forKey: goalBriefEnabledKey)
  }
}
