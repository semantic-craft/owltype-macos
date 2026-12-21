import Foundation

/// Native DTO and Foundation service adapter for the Rust template engine.
enum OwlTemplateEngine {
  enum Severity: String, Codable, Equatable { case warning, error }
  struct Diagnostic: Codable, Equatable {
    let severity: Severity
    let range: NSRange
    let message: String
    func location(in body: String) -> String {
      (try? OwlTemplateStore.tryCore("location", ["body": body,
                            "location": range.location])) ?? "位置无法读取"
    }
  }
  enum Requirement: String, Codable, Hashable { case clipboard, temporal }
  enum Clipboard: Equatable { case notRequested, text(String), empty, nonText }
  struct Temporal {
    let date: Date
    let timeZone: TimeZone
    let locale: Locale
    let calendar: Calendar
    let defaultPatterns: [TemporalKind: String]

    init(date: Date, timeZone: TimeZone, locale: Locale, calendar: Calendar) {
      self.date = date
      self.timeZone = timeZone
      self.locale = locale
      var frozenCalendar = calendar
      let firstWeekday = calendar.firstWeekday
      let minimumDays = calendar.minimumDaysInFirstWeek
      frozenCalendar.locale = locale
      frozenCalendar.timeZone = timeZone
      frozenCalendar.firstWeekday = firstWeekday
      frozenCalendar.minimumDaysInFirstWeek = minimumDays
      self.calendar = frozenCalendar
      // Resolve locale styles once, including the user's current hour-cycle preferences.
      var patterns: [TemporalKind: String] = [:]
      for kind in TemporalKind.allCases {
        let formatter = DateFormatter()
        formatter.locale = locale
        formatter.calendar = frozenCalendar
        formatter.timeZone = timeZone
        formatter.dateStyle = kind == .time ? .none : .medium
        formatter.timeStyle = kind == .date ? .none : .short
        patterns[kind] = formatter.dateFormat
      }
      defaultPatterns = patterns
    }
  }
  enum TemporalKind: String, Codable, CaseIterable { case date, time, datetime }
  struct TemporalOffset: Codable, Equatable {
    let component: Calendar.Component
    let value: Int
  }
  struct TemporalField: Codable, Equatable {
    let kind: TemporalKind
    let format: String?
    let offsets: [TemporalOffset]
  }
  /// Captured by the invocation, never by parse/render. #166/#167 supply concrete providers.
  struct FrozenContext {
    var clipboard: Clipboard = .notRequested
    var temporal: Temporal?
  }
  struct Decisions { var allowEmptyClipboard = false }
  enum Kind: Codable, Equatable {
    case literal
    case parameter(String)
    case clipboard
    case temporal(TemporalField)
    case cursor
  }
  struct Token: Codable, Equatable {
    let raw: String
    let range: NSRange
    let kind: Kind
  }
  struct Parameter: Codable, Identifiable, Equatable {
    let key: String
    var name: String
    var isRequired: Bool
    var defaultValue: String?
    var options: [String]
    var legacy: Bool
    var ranges: [NSRange]
    var id: String { key }
  }
  struct Parsed: Codable {
    var tokens: [Token] = []
    var parameters: [Parameter] = []
    var diagnostics: [Diagnostic] = []
    var contextRequirements: Set<Requirement> = []
    var initialValues: [String: String] = [:]
  }

  struct Evaluation: Codable {
    let previewText: String
    let diagnostics: [Diagnostic]
    let missingKeys: [String]
    var needsEmptyClipboardDecision = false
    var cursorOffset: Int?
    var readyText: String? {
      let ready: Bool = (try? OwlTemplateStore.tryCore("ready", ["severities": diagnostics.map { $0.severity.rawValue }, "missing_count": missingKeys.count,
        "needs_empty": needsEmptyClipboardDecision])) ?? false
      return ready ? previewText : nil
    }
  }

  // User-authored payloads can exceed the bounded ABI. Surface a blocked domain result;
  // never use required(), whose precondition is reserved for internal ABI invariants.
  private static let transportMessage = "模板数据超出处理范围或无法读取，请缩短内容后重试。"
  private static func failure(_ range: NSRange = .init(location: 0, length: 0)) -> Diagnostic {
    .init(severity: .error, range: range, message: transportMessage)
  }
  static func parse(_ entry: OwlTemplateEntry) -> Parsed {
    parse(body: entry.body, bodyType: entry.bodyType, syntax: entry.syntax,
          definitions: entry.parameters, pending: entry.isPendingReview)
  }
  static func parse(body: String, bodyType: OwlTemplateEntry.BodyType = .template,
                    syntax: OwlTemplateEntry.Syntax = .standard,
                    definitions: [OwlTemplateParameter] = []) -> Parsed {
    parse(body: body, bodyType: bodyType, syntax: syntax, definitions: definitions, pending: false)
  }
  private static func parse(body: String, bodyType: OwlTemplateEntry.BodyType,
                            syntax: OwlTemplateEntry.Syntax, definitions: [OwlTemplateParameter], pending: Bool) -> Parsed {
    do {
      return try OwlTemplateStore.tryCore("parse", ["body": body,
        "plain": bodyType != .template, "legacy": syntax == .legacyDoubleBraces, "pending": pending,
        "definitions": OwlAppCore.payload(definitions)])
    } catch {
      let range = NSRange(location: 0, length: body.utf16.count)
      return Parsed(tokens: [.init(raw: body, range: range, kind: .literal)], diagnostics: [failure(range)])
    }
  }
  static func render(_ parsed: Parsed, values: [String: String], context: FrozenContext = .init(),
                     decisions: Decisions = .init()) -> Evaluation {
    let facts = contextFacts(parsed, context: context)
    do {
      return try OwlTemplateStore.tryCore("render", ["parsed": OwlAppCore.payload(parsed),
        "values": values, "clipboard": facts["clipboard"]!, "clipboard_text": facts["clipboard_text"]!,
        "allow_empty": decisions.allowEmptyClipboard, "temporal": facts["temporal"]!])
    } catch {
      return Evaluation(previewText: parsed.tokens.map(\.raw).joined(),
        diagnostics: parsed.diagnostics + [failure()], missingKeys: [])
    }
  }
  static func contextFacts(_ parsed: Parsed, context: FrozenContext) -> [String: Any] {
    var facts: [String: Any] = [:]
    if let temporal = context.temporal {
      let fields = parsed.tokens.enumerated().compactMap { index, token -> (String, TemporalField)? in
        guard case .temporal(let field) = token.kind else { return nil }
        return (String(index), field)
      }
      if !fields.isEmpty {
        do { facts = try nativeDates(fields, context: temporal) } catch { for (key, _) in fields { facts[key] = ["error": transportMessage] } }
      }
    }
    let clipboard: String
    var clipboardText: String?
    switch context.clipboard {
    case .notRequested: clipboard = "notRequested"
    case .empty: clipboard = "empty"
    case .nonText: clipboard = "nonText"
    case .text(let text): clipboard = "text"; clipboardText = text
    }
    return ["clipboard": clipboard, "clipboard_text": clipboardText as Any? ?? NSNull(), "temporal": facts]
  }

  private struct DatePart: Decodable { let symbol: String?; let count: Int }
  private struct DatePlan: Decodable {
    let error: String?
    let pattern: String?
    let parts: [DatePart]
  }
  private static func number(_ date: Date?) -> Any {
    guard let value = date?.timeIntervalSinceReferenceDate, value.isFinite else { return NSNull() }
    return value
  }
  /// Execute explicit arithmetic/formatting requests against the frozen native services.
  /// Rust validates dates, selects/validates patterns, and constructs the final week pattern.
  private static func nativeDates(_ fields: [(String, TemporalField)], context: Temporal) throws -> [String: Any] {
    var dates: [Date] = []
    let items: [[String: Any]] = fields.map { _, field in
      var date = context.date
      var steps: [Any] = []
      for offset in field.offsets {
        guard date.timeIntervalSinceReferenceDate.isFinite,
              let next = context.calendar.date(byAdding: offset.component, value: offset.value, to: date, wrappingComponents: false) else { break }
        steps.append(number(next))
        date = next
      }
      dates.append(date)
      return ["field": OwlAppCore.payload(field), "default_pattern": context.defaultPatterns[field.kind] as Any? ?? NSNull(), "dates": steps]
    }
    let plans: [DatePlan] = try OwlTemplateStore.tryCore("date_plans", ["items": items, "date": number(context.date)])
    var facts: [String: Any] = [:]
    var patterns: [[String: Any]] = []
    var indices: [Int] = []
    for (index, plan) in plans.enumerated() {
      if let error = plan.error { facts[fields[index].0] = ["error": error]; continue }
      let values = try weekValues(plan, date: dates[index], context: context)
      patterns.append(["pattern": plan.pattern ?? "", "values": values])
      indices.append(index)
    }
    guard !patterns.isEmpty else { return facts }
    let finals: [DatePlan] = try OwlTemplateStore.tryCore("date_patterns", ["items": patterns])
    let formatter = DateFormatter()
    formatter.locale = context.locale
    formatter.calendar = context.calendar
    formatter.timeZone = context.timeZone
    for (index, final) in zip(indices, finals) {
      let key = fields[index].0
      if let error = final.error { facts[key] = ["error": error]; continue }
      formatter.dateFormat = final.pattern
      facts[key] = ["text": formatter.string(from: dates[index])]
    }
    return facts
  }

  private static func weekValues(_ plan: DatePlan, date: Date, context: Temporal) throws -> [String] {
    var weekValues: [String] = []
    for part in plan.parts {
      let format: Date.FormatString
      switch part.symbol {
      case "Y": format = "\(yearForWeekOfYear: part.count == 2 ? .twoDigits : .padded(part.count))"
      case "w": format = "\(week: part.count == 2 ? .twoDigits : .defaultDigits)"
      case "W": format = "\(week: .weekOfMonth)"
      case "e": format = "\(weekday: part.count == 2 ? .twoDigits : .oneDigit)"
      case "c": format = "\(standaloneWeekday: .oneDigit)"
      default: throw OwlAppCore.Failure(code: "invalid_calendar_request")
      }
      weekValues.append(Date.VerbatimFormatStyle(format: format, locale: context.locale,
        timeZone: context.timeZone, calendar: context.calendar).format(date))
    }
    return weekValues
  }
}

extension OwlTemplateEngine.TemporalOffset {
  private enum CodingKeys: String, CodingKey { case component, value }
  init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    let name = try container.decode(String.self, forKey: .component)
    guard let component = Self.components[name] else { throw OwlAppCore.Failure(code: "invalid_calendar_component") }
    self.component = component
    value = try container.decode(Int.self, forKey: .value)
  }
  func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(Self.components.first { $0.value == component }?.key, forKey: .component)
    try container.encode(value, forKey: .value)
  }
  private static let components: [String: Calendar.Component] = ["minute": .minute, "hour": .hour, "day": .day, "month": .month, "year": .year]
}

extension OwlTemplateEngine.Kind {
  private enum CodingKeys: String, CodingKey { case type, value }
  init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    switch try container.decode(String.self, forKey: .type) {
    case "literal": self = .literal
    case "parameter": self = .parameter(try container.decode(String.self, forKey: .value))
    case "clipboard": self = .clipboard
    case "temporal": self = .temporal(try container.decode(OwlTemplateEngine.TemporalField.self, forKey: .value))
    case "cursor": self = .cursor
    default: throw OwlAppCore.Failure(code: "invalid_template_token")
    }
  }
  func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    let type: String
    switch self {
    case .literal: type = "literal"
    case .parameter(let value): type = "parameter"; try container.encode(value, forKey: .value)
    case .clipboard: type = "clipboard"
    case .temporal(let value): type = "temporal"; try container.encode(value, forKey: .value)
    case .cursor: type = "cursor"
    }
    try container.encode(type, forKey: .type)
  }
}
