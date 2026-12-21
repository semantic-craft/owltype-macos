//
//  OwlDualPolishParser.swift
//  Owltype — AI Writing Auxiliary Subsystem (Milestone M7 / Issue #397)
//
//  A 5-tier cascading resilient parser for dual polish candidates (2 candidates)
//  and quick reply candidates (3 candidates).
//  Tier 1: Exact XML tags (<candidate_1>, <candidate_2>, <candidate_3>, <reply_1>...)
//  Tier 2: Tag variants (<candidate1>, <candidate 1>, markdown code fences)
//  Tier 3: Numbered lists (1. ..., 2. ..., 1、 ...)
//  Tier 4: Paragraph / newline separation
//  Tier 5: Invariant guarantees (strictly 2 for polish, strictly 3 for replies).
//

import Foundation

enum OwlDualPolishParser {

  /// Exact XML, loose XML, numbered lists, then untagged lines.
  private static func candidates(from raw: String, count: Int, ordered: Bool) -> [String] {
    let text = stripMarkdownFences(raw)
    var result = taggedCandidates(in: text, count: count, ordered: ordered)
    if result.count == count { return result }

    for item in extractNumberedList(from: text) where !result.contains(item) {
      result.append(item)
      if result.count == count { return result }
    }
    for line in text.components(separatedBy: "\n") {
      let item = line.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !item.isEmpty, !item.hasPrefix("<"), !item.hasSuffix(">"), !result.contains(item) else { continue }
      result.append(item)
      if result.count == count { break }
    }
    return result
  }

  private static func taggedCandidates(in text: String, count: Int, ordered: Bool) -> [String] {
    var result: [String] = []
    let prefixes = [
      "candidate_", "reply_", "candidate", "candidate ", "candidate-", "reply", "reply ", "reply-"
    ]
    // Polish prefers one exact tag family and only fills the next missing
    // slot from loose tags. Replies collect distinct alternatives across families.
    for prefix in prefixes {
      let exact = prefix.hasSuffix("_")
      if ordered && prefix == "reply_" && !result.isEmpty { continue }
      for index in 1...count {
        if ordered && !exact && index != result.count + 1 { continue }
        guard let item = extractTagContent(from: text, tag: "\(prefix)\(index)") else { continue }
        if !ordered && result.contains(item) { continue }
        result.append(item)
        if result.count == count { return result }
      }
    }
    return result
  }

  static func parse(raw: String, originalText: String) -> [String] {
    let values = candidates(from: raw, count: 2, ordered: true)
    let first = values.first ?? (originalText.isEmpty ? "（未能生成润色候选）" : originalText)
    if values.count == 2 && values[1] != first { return values }
    return [first, originalText.isEmpty ? first : originalText]
  }

  static func parseReplies(raw: String) -> [String] {
    var candidates = candidates(from: raw, count: 3, ordered: false)
    let defaultTemplates = [
      "好的，收到，完全赞同您的安排。",
      "收到，我已了解相关情况，稍后给您详细答复。",
      "感谢您的同步，如需任何协助我随时在此配合推进。"
    ]

    var defaultIdx = 0
    while candidates.count < 3 {
      let fallback = defaultTemplates[defaultIdx % defaultTemplates.count]
      if !candidates.contains(fallback) {
        candidates.append(fallback)
      } else {
        candidates.append("收到回复（选项 \(candidates.count + 1)）。")
      }
      defaultIdx += 1
    }

    return candidates
  }

  // MARK: - Internal Helpers

  static func extractTagContent(from text: String, tag: String) -> String? {
    // Matches <tag>...</tag> case-insensitive, including whitespace and newlines
    let escapedTag = NSRegularExpression.escapedPattern(for: tag)
    let pattern = "(?is)<\(escapedTag)>(.*?)</\(escapedTag)>"
    guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
      return nil
    }
    let nsText = text as NSString
    guard let match = regex.firstMatch(in: text, options: [], range: NSRange(location: 0, length: nsText.length)) else {
      return nil
    }
    let range = match.range(at: 1)
    if range.location != NSNotFound {
      let content = nsText.substring(with: range)
      let trimmed = content.trimmingCharacters(in: .whitespacesAndNewlines)
      return trimmed.isEmpty ? nil : trimmed
    }
    return nil
  }

  static func extractNumberedList(from text: String) -> [String] {
    var items: [String] = []
    // Matches: 1. / 1、 / (1) / 1) at line beginnings
    let pattern = "(?m)^(?:(?:[1-9][0-9]*[\\.\\、\\)])|(?:\\([1-9][0-9]*\\)))\\s*(.+)$"
    guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
      return []
    }
    let nsText = text as NSString
    let matches = regex.matches(in: text, options: [], range: NSRange(location: 0, length: nsText.length))
    for match in matches {
      let range = match.range(at: 1)
      if range.location != NSNotFound {
        let content = nsText.substring(with: range).trimmingCharacters(in: .whitespacesAndNewlines)
        if !content.isEmpty {
          items.append(content)
        }
      }
    }
    return items
  }

  static func stripMarkdownFences(_ text: String) -> String {
    guard text.contains("```") else { return text }

    // Outer envelope fence pattern:
    // Only strip markdown code fences if they wrap the entire envelope
    // (e.g. starts with ```[xml] and ends with ```).
    let envelopePattern = "^\\s*```(?:[a-zA-Z0-9_\\-]+)?\\s*\\r?\\n([\\s\\S]*)\\r?\\n?\\s*```\\s*$"
    if let regex = try? NSRegularExpression(pattern: envelopePattern, options: [.caseInsensitive]) {
      let nsText = text as NSString
      if let match = regex.firstMatch(in: text, options: [], range: NSRange(location: 0, length: nsText.length)) {
        let range = match.range(at: 1)
        if range.location != NSNotFound {
          let inner = nsText.substring(with: range)
          if !inner.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return inner
          }
        }
      }
    }

    // If fences do not wrap the entire envelope, or if raw text contains internal code blocks,
    // do not perform fence stripping that could dismantle internal code fences.
    return text
  }
}
