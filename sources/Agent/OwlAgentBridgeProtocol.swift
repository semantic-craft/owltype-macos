//
//  OwlAgentBridgeProtocol.swift
//  Owltype
//
//  The Owl Agent Bridge messages (rust/shared/contracts/agent-bridge): JSON-RPC 2.0, one JSON
//  object per line, between owltype-mcp and OwlAgentBridge. owl-agent-mcp's `bridge` module has
//  the same types; both decode the contract samples.
//
//  `decodeStrict` re-encodes what it decoded and requires the same JSON back, so an unknown field
//  (one that might carry input text) is an error rather than silently dropped.
//

import Foundation

enum OwlAgentBridgeProtocol {
  static let protocolVersion = 1
  static let contractVersion = 2
  static let maxLineBytes = 1 << 20

  enum ContractError: Error, Equatable {
    case unknownFields
    case unsupportedJSONRPC
    case unknownMethod(String)
    case invalidParams(String)
  }

  enum Method: String, CaseIterable, Sendable {
    case hello
    case owltypeStatus = "owltype_status"
    case templatesList = "templates_list"
    case templateGet = "template_get"
    case templateRender = "template_render"
    case deliverText = "deliver_text"
    case owltypeSnapshot = "owltype_snapshot"
    case owltypeQuery = "owltype_query"
    case owltypeAct = "owltype_act"
  }

  enum RequestID: Codable, Hashable, Sendable {
    case number(UInt64)
    case text(String)

    init(from decoder: Decoder) throws {
      let container = try decoder.singleValueContainer()
      if let number = try? container.decode(UInt64.self) { self = .number(number) } else { self = .text(try container.decode(String.self)) }
    }

    func encode(to encoder: Encoder) throws {
      var container = encoder.singleValueContainer()
      switch self {
      case .number(let number): try container.encode(number)
      case .text(let text): try container.encode(text)
      }
    }
  }

  struct Request: Codable, Equatable, Sendable {
    var jsonrpc = "2.0"
    var id: RequestID
    var method: String
    var params: OwlJSONValue?

    func call() throws -> Call {
      guard jsonrpc == "2.0" else { throw ContractError.unsupportedJSONRPC }
      guard let method = Method(rawValue: method) else { throw ContractError.unknownMethod(self.method) }
      switch method {
      case .hello: return .hello(try decodeValidated(HelloParams.self, invalidField: \.invalidField))
      case .owltypeStatus, .templatesList:
        if let params, params != .object([:]) { throw ContractError.invalidParams("params") }
        return method == .owltypeStatus ? .owltypeStatus : .templatesList
      case .templateGet: return .templateGet(try decodeRequired(TemplateRef.self))
      case .templateRender: return .templateRender(try decodeRequired(RenderParams.self))
      case .deliverText: return .deliverText(try decodeValidated(DeliverParams.self, invalidField: \.invalidField))
      case .owltypeSnapshot: return .owltypeSnapshot(try decodeSnapshot())
      case .owltypeQuery: return .owltypeQuery(try decodeValidated(QueryParams.self, invalidField: \.invalidField))
      case .owltypeAct: return .owltypeAct(try decodeValidated(ActParams.self, invalidField: \.invalidField))
      }
    }

    private func decodeRequired<T: Codable>(_ type: T.Type) throws -> T {
      guard let params else { throw ContractError.invalidParams("params") }
      do { return try OwlAgentBridgeProtocol.decodeStrict(type, from: params) } catch { throw ContractError.invalidParams("params") }
    }

    private func decodeValidated<T: Codable>(_ type: T.Type, invalidField: (T) -> String?) throws -> T {
      let decoded = try decodeRequired(type)
      if let field = invalidField(decoded) { throw ContractError.invalidParams(field) }
      return decoded
    }

    private func decodeSnapshot() throws -> SnapshotParams {
      let decoded = try params.map { value -> SnapshotParams in
        do { return try OwlAgentBridgeProtocol.decodeStrict(SnapshotParams.self, from: value) } catch { throw ContractError.invalidParams("params") }
      } ?? SnapshotParams(sections: nil)
      if let field = decoded.invalidField { throw ContractError.invalidParams(field) }
      return decoded
    }
  }

  enum Call: Equatable, Sendable {
    case hello(HelloParams)
    case owltypeStatus
    case templatesList
    case templateGet(TemplateRef)
    case templateRender(RenderParams)
    case deliverText(DeliverParams)
    case owltypeSnapshot(SnapshotParams)
    case owltypeQuery(QueryParams)
    case owltypeAct(ActParams)

    var method: Method {
      switch self {
      case .hello: return .hello
      case .owltypeStatus: return .owltypeStatus
      case .templatesList: return .templatesList
      case .templateGet: return .templateGet
      case .templateRender: return .templateRender
      case .deliverText: return .deliverText
      case .owltypeSnapshot: return .owltypeSnapshot
      case .owltypeQuery: return .owltypeQuery
      case .owltypeAct: return .owltypeAct
      }
    }
  }

  struct Component: Codable, Equatable, Sendable {
    var name: String
    var version: String
  }

  struct HelloParams: Codable, Equatable, Sendable {
    var protocolVersion: Int
    var helper: Component
    var agentClient: Component?

    var invalidField: String? {
      let helperArg: [String: Any] = ["name": helper.name, "version": helper.version]
      let clientArg: Any = agentClient.map { ["name": $0.name, "version": $0.version] } ?? NSNull()
      let result: FieldValidationResult = OwlAppCore.required([
        "operation": "agent_rule", "rule": "hello_validate_params",
        "args": ["helper": helperArg, "agentClient": clientArg]
      ])
      return result.invalidField
    }
  }

  struct AppBuild: Codable, Equatable, Sendable {
    var version: String
    var build: String
  }

  struct HelloResult: Codable, Equatable, Sendable {
    var protocolVersion: Int
    var app: AppBuild
  }

  /// Redacted App state. It never carries composing, committed, clipboard or host text.
  enum InputMode: String, Codable, Sendable { case chinese, english }

  struct InputSchema: Codable, Equatable, Sendable {
    var id: String
    var name: String
  }

  struct Status: Codable, Equatable, Sendable {
    var appVersion: String
    var appBuild: String
    var resourceGeneration: String
    var inputSchema: InputSchema
    var inputMode: InputMode
    var exposedTemplateCount: Int
  }

  struct Parameter: Codable, Equatable, Sendable {
    var key: String
    var name: String
    var isRequired: Bool
    var defaultValue: String?
    var options: [String]
  }

  enum Requirement: String, Codable, Sendable { case clipboard, date }

  struct TemplateSummary: Codable, Equatable, Sendable {
    var id: String
    var title: String
    var parameters: [Parameter]
    var requirements: [Requirement]
  }

  struct TemplateList: Codable, Equatable, Sendable { var templates: [TemplateSummary] }

  struct TemplateRef: Codable, Equatable, Sendable { var id: String }

  struct Template: Codable, Equatable, Sendable {
    var id: String
    var title: String
    var body: String
    var parameters: [Parameter]
    var requirements: [Requirement]
  }

  struct TemplateDetail: Codable, Equatable, Sendable { var template: Template }

  struct RenderParams: Codable, Equatable, Sendable {
    var id: String
    var arguments: [String: String]?
  }

  /// A preview only; nothing is written to any field. `cursorOffset` counts UTF-16 code units.
  enum Severity: String, Codable, Sendable { case warning, error }

  struct Diagnostic: Codable, Equatable, Sendable {
    var severity: Severity
    var message: String
  }

  struct Render: Codable, Equatable, Sendable {
    var previewText: String
    var cursorOffset: Int?
    var missingKeys: [String]
    var diagnostics: [Diagnostic]
  }

  /// `requestId` is the caller's idempotency key: resubmitting it, also after a reconnect, never
  /// writes twice.
  struct DeliverParams: Codable, Equatable, Sendable {
    var requestId: String
    var text: String
    var timeoutMs: Int?

    var invalidField: String? {
      struct ValidationResult: Decodable {
        let valid: Bool
        let invalidField: String?

        enum CodingKeys: String, CodingKey {
          case valid
          case invalidField = "invalid_field"
        }
      }
      let args: [String: Any] = [
        "request_id": requestId,
        "text": text,
        "timeout_ms": timeoutMs as Any? ?? NSNull()
      ]
      let result: ValidationResult = OwlAppCore.required([
        "operation": "agent_rule",
        "rule": "delivery_validate_params",
        "args": args
      ])
      return result.invalidField
    }
  }

  enum TargetChangedReason: String, Codable, CaseIterable, Sendable, Error {
    case focusChanged = "focus_changed"
    case targetQuit = "target_quit"
    case secureInput = "secure_input"
    case noTarget = "no_target"
    case unverifiableTarget = "unverifiable_target"
  }

  /// The closed set of `deliver_text` outcomes.
  enum DeliverStatus: Equatable, Sendable {
    case delivered(verified: Bool)
    case cancelled
    case targetChanged(TargetChangedReason)
    case expired

    var name: String {
      switch self {
      case .delivered: return "delivered"
      case .cancelled: return "cancelled"
      case .targetChanged: return "target_changed"
      case .expired: return "expired"
      }
    }
  }

  struct DeliverResult: Codable, Equatable, Sendable {
    // swiftlint:disable:next nesting
    private enum CodingKeys: String, CodingKey { case requestId, status, verified, reason, replayed }
    var requestId: String
    var status: DeliverStatus
    var replayed: Bool

    init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      requestId = try container.decode(String.self, forKey: .requestId)
      replayed = try container.decode(Bool.self, forKey: .replayed)
      switch try container.decode(String.self, forKey: .status) {
      case "delivered": status = .delivered(verified: try container.decode(Bool.self, forKey: .verified))
      case "cancelled": status = .cancelled
      case "target_changed": status = .targetChanged(try container.decode(TargetChangedReason.self, forKey: .reason))
      case "expired": status = .expired
      case let other:
        throw DecodingError.dataCorruptedError(forKey: .status, in: container, debugDescription: "unknown status \(other)")
      }
    }

    func encode(to encoder: Encoder) throws {
      var container = encoder.container(keyedBy: CodingKeys.self)
      try container.encode(requestId, forKey: .requestId)
      try container.encode(status.name, forKey: .status)
      switch status {
      case .delivered(let verified): try container.encode(verified, forKey: .verified)
      case .targetChanged(let reason): try container.encode(reason, forKey: .reason)
      case .cancelled, .expired: break
      }
      try container.encode(replayed, forKey: .replayed)
    }
  }

  enum ErrorCode: Int, Codable, CaseIterable, Sendable {
    case parseError = -32700
    case invalidRequest = -32600
    case methodNotFound = -32601
    case invalidParams = -32602
    case internalError = -32603
    case unsupportedProtocolVersion = -32001
    case helloRequired = -32002
    case agentAccessDisabled = -32003
    case templateNotFound = -32004
    case deliveryBusy = -32005
    case capabilityDisabled = -32006

    var name: String {
      switch self {
      case .parseError: return "parse_error"
      case .invalidRequest: return "invalid_request"
      case .methodNotFound: return "method_not_found"
      case .invalidParams: return "invalid_params"
      case .internalError: return "internal_error"
      case .unsupportedProtocolVersion: return "unsupported_protocol_version"
      case .helloRequired: return "hello_required"
      case .agentAccessDisabled: return "agent_access_disabled"
      case .templateNotFound: return "template_not_found"
      case .deliveryBusy: return "delivery_busy"
      case .capabilityDisabled: return "capability_disabled"
      }
    }
  }

  struct ErrorData: Codable, Equatable, Sendable {
    var field: String?
    var supportedProtocolVersions: [Int]?
  }

  struct ErrorObject: Codable, Equatable, Sendable, Error {
    var code: ErrorCode
    var message: String
    var data: ErrorData?
  }

  struct Success: Codable, Equatable, Sendable {
    var jsonrpc = "2.0"
    var id: RequestID
    var result: OwlJSONValue
  }

  struct Failure: Codable, Equatable, Sendable {
    // swiftlint:disable:next nesting
    private enum CodingKeys: String, CodingKey { case jsonrpc, id, error }
    var jsonrpc = "2.0"
    var id: RequestID?
    var error: ErrorObject

    init(id: RequestID?, error: ErrorObject) {
      self.id = id
      self.error = error
    }

    init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      jsonrpc = try container.decode(String.self, forKey: .jsonrpc)
      id = try container.decodeIfPresent(RequestID.self, forKey: .id)
      error = try container.decode(ErrorObject.self, forKey: .error)
    }

    /// JSON-RPC requires `id`, as null when the request's id could not be read.
    func encode(to encoder: Encoder) throws {
      var container = encoder.container(keyedBy: CodingKeys.self)
      try container.encode(jsonrpc, forKey: .jsonrpc)
      if let id { try container.encode(id, forKey: .id) } else { try container.encodeNil(forKey: .id) }
      try container.encode(error, forKey: .error)
    }
  }

  enum Response: Equatable, Sendable {
    case success(Success)
    case failure(Failure)

    var value: OwlJSONValue {
      switch self {
      case .success(let success): return OwlJSONValue(encoding: success)
      case .failure(let failure): return OwlJSONValue(encoding: failure)
      }
    }
  }

  static func decodeStrict<T: Codable>(_ type: T.Type, from value: OwlJSONValue) throws -> T {
    let decoded = try JSONDecoder().decode(T.self, from: value.data)
    guard OwlJSONValue(encoding: decoded) == value else { throw ContractError.unknownFields }
    return decoded
  }

  static func decodeRequest(from value: OwlJSONValue) throws -> Request {
    guard case .object(let obj) = value else { throw ContractError.unknownFields }
    let allowed: Set<String> = ["jsonrpc", "id", "method", "params"]
    guard Set(obj.keys).isSubset(of: allowed),
          obj["jsonrpc"] == .string("2.0"),
          let idValue = obj["id"],
          case .string(let methodName)? = obj["method"] else {
      throw ContractError.unknownFields
    }
    let requestID = try decodeStrict(RequestID.self, from: idValue)
    return Request(jsonrpc: "2.0", id: requestID, method: methodName, params: obj["params"])
  }
}

/// Any JSON value, compared structurally. Distinguishes integral `.number` from floating `.float`.
enum OwlJSONValue: Codable, Equatable, Sendable {
  case null
  case bool(Bool)
  case number(Double)
  case float(Double)
  case string(String)
  case array([OwlJSONValue])
  case object([String: OwlJSONValue])

  init(from decoder: Decoder) throws {
    let container = try decoder.singleValueContainer()
    if container.decodeNil() {
      self = .null
    } else if let value = try? container.decode(Bool.self) {
      self = .bool(value)
    } else if let value = try? container.decode(Double.self) {
      self = .number(value)
    } else if let value = try? container.decode(String.self) {
      self = .string(value)
    } else if let value = try? container.decode([OwlJSONValue].self) {
      self = .array(value)
    } else {
      self = .object(try container.decode([String: OwlJSONValue].self))
    }
  }

  static func decodeJSON(from data: Data) throws -> OwlJSONValue {
    let raw = try JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)
    return try fromFoundation(raw)
  }

  private static func fromFoundation(_ raw: Any) throws -> OwlJSONValue {
    if raw is NSNull { return .null }
    if let number = raw as? NSNumber {
      if CFGetTypeID(number) == CFBooleanGetTypeID() { return .bool(number.boolValue) }
      return CFNumberIsFloatType(number) ? .float(number.doubleValue) : .number(number.doubleValue)
    }
    if let text = raw as? String { return .string(text) }
    if let items = raw as? [Any] { return .array(try items.map(fromFoundation)) }
    if let map = raw as? [String: Any] { return .object(try map.mapValues(fromFoundation)) }
    throw DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: "unsupported JSON value"))
  }

  func encode(to encoder: Encoder) throws {
    var container = encoder.singleValueContainer()
    switch self {
    case .null: try container.encodeNil()
    case .bool(let value): try container.encode(value)
    case .number(let value):
      if value.rounded() == value, abs(value) < 9.0e15 { try container.encode(Int64(value)) } else { try container.encode(value) }
    case .float(let value): try container.encode(value)
    case .string(let value): try container.encode(value)
    case .array(let value): try container.encode(value)
    case .object(let value): try container.encode(value)
    }
  }

  /// Encodes a bridge type; bridge types always encode.
  init<T: Encodable>(encoding value: T) {
    let data = (try? JSONEncoder().encode(value)) ?? Data("null".utf8)
    self = (try? Self.decodeJSON(from: data)) ?? .null
  }

  /// One line of the wire format: compact JSON, no trailing newline.
  var data: Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return (try? encoder.encode(self)) ?? Data("null".utf8)
  }

  subscript(key: String) -> OwlJSONValue? {
    if case .object(let object) = self { return object[key] }
    return nil
  }

  var foundationValue: Any {
    switch self {
    case .null: return NSNull()
    case .bool(let flag): return flag
    case .number(let num):
      if num.rounded() == num, abs(num) < 9.0e15 { return Int64(num) }
      return num
    case .float(let num): return ["$float": num]
    case .string(let text): return text
    case .array(let items): return items.map(\.foundationValue)
    case .object(let map): return map.mapValues(\.foundationValue)
    }
  }
}

extension OwlAgentBridgeProtocol {
  private struct FieldValidationResult: Decodable {
    let valid: Bool
    let invalidField: String?
    // swiftlint:disable:next nesting
    enum CodingKeys: String, CodingKey { case valid; case invalidField = "invalid_field" }
  }

  enum SnapshotSection: String, Codable, CaseIterable, Sendable {
    case status, keyboard
    case templatesSummary = "templates_summary"
    case pins, providers, diagnostics, agent
  }

  struct SnapshotParams: Codable, Equatable, Sendable {
    var sections: [SnapshotSection]?
    var invalidField: String? {
      let result: FieldValidationResult = OwlAppCore.required([
        "operation": "agent_rule", "rule": "snapshot_resolve_sections",
        "args": ["sections": sections?.map(\.rawValue) as Any? ?? NSNull()]
      ])
      return result.invalidField
    }
  }

  struct SnapshotStatus: Codable, Equatable, Sendable {
    var appVersion, appBuild, resourceGeneration: String
    var inputSchema: InputSchema
    var inputMode: InputMode
    var exposedTemplateCount: Int
    var isSecureInputEnabled: Bool
  }

  struct SnapshotKeyboard: Codable, Equatable, Sendable {
    var inputMethod, doublePinyinScheme, wubiScheme: String
    var pageSize: Int
    var fuzzyPinyinEnabled: Bool
    var fuzzyMask: UInt32
    var keyboardRerankEnabled, settledRerankEnabled: Bool
    var appEnglishBundleIDs: [String]
    var rememberAppMode: Bool
  }

  struct SnapshotTemplatesSummary: Codable, Equatable, Sendable {
    var exposedCount, totalCount, pendingReviewCount: Int
  }

  struct PinnedWord: Codable, Equatable, Sendable {
    var code, text: String
    var traditional: Bool
  }

  struct SnapshotPins: Codable, Equatable, Sendable {
    var count: Int
    var revision: UInt64
    var truncated: Bool
    var items: [PinnedWord]
  }

  struct ProviderProfileSummary: Codable, Equatable, Sendable {
    var id, name, endpointHost, model: String
    var isDefault: Bool
    var verifiedAt: String?
  }

  struct SnapshotProviders: Codable, Equatable, Sendable {
    var cloudEnabled, voiceInputEnabled, selectionMenuEnabled: Bool
    var profiles: [ProviderProfileSummary]
  }

  struct SnapshotDiagnostics: Codable, Equatable, Sendable {
    var tisStatus: String
    var currentInputSourceId: String?
    var isOwltypeSelected: Bool
  }

  struct SnapshotAgent: Codable, Equatable, Sendable {
    var accessEnabled, allowConfigWrite: Bool
    var protocolVersion, contractVersion, callLogCount: Int
  }

  struct SnapshotResult: Codable, Equatable, Sendable {
    // swiftlint:disable:next nesting
    enum CodingKeys: String, CodingKey {
      case sections, status, keyboard, pins, providers, diagnostics, agent
      case templatesSummary = "templates_summary"
    }
    var sections: [SnapshotSection]
    var status: SnapshotStatus?
    var keyboard: SnapshotKeyboard?
    var templatesSummary: SnapshotTemplatesSummary?
    var pins: SnapshotPins?
    var providers: SnapshotProviders?
    var diagnostics: SnapshotDiagnostics?
    var agent: SnapshotAgent?
  }

  enum QueryDomain: String, Codable, CaseIterable, Sendable {
    case templates, pins
    case keyboardCatalog = "keyboard_catalog"
    case callLog = "call_log"
    case tisDiagnostics = "tis_diagnostics"
    case hostCapability = "host_capability"
  }

  struct QueryParams: Codable, Equatable, Sendable {
    var domain: QueryDomain
    var limit: Int?
    var query: String?
    var invalidField: String? {
      let result: FieldValidationResult = OwlAppCore.required([
        "operation": "agent_rule", "rule": "query_validate_params",
        "args": ["domain": domain.rawValue, "limit": limit as Any? ?? NSNull(), "query": query as Any? ?? NSNull()]
      ])
      return result.invalidField
    }
  }

  enum KeyboardOptionValueType: String, Codable, Sendable { case boolean, integer; case enumeration = "enum" }
  enum KeyboardOptionCategory: String, Codable, Sendable { case selection, experimental, habit, fuzzy; case toggle = "switch" }

  struct KeyboardOptionSpec: Codable, Equatable, Sendable {
    var key: String
    var valueType: KeyboardOptionValueType
    var category: KeyboardOptionCategory
    var allowedValues: [String]?
    var min, max: Int?
  }

  struct CallLogEntry: Codable, Equatable, Sendable {
    // swiftlint:disable:next identifier_name
    var at, client: String
    var peerProcess: String?
    var method, outcome: String
  }

  struct TisLayerResult: Codable, Equatable, Sendable {
    var layer: ActivationLayer
    // swiftlint:disable:next identifier_name
    var ok: Bool?
    var code: String?
    var detail: String
  }

  struct TisDiagnosticsQueryPayload: Equatable, Sendable {
    var tisStatus: String
    var currentInputSourceId: String?
    var isOwltypeSelected, installed, bundleIdMatches, dataRootExists: Bool
    var firstFailingLayer: ActivationLayer?
    var userMessage: String?
    var actionable: String
    var layers: [TisLayerResult]
  }

  struct HostCapabilityQueryPayload: Equatable, Sendable {
    var bundleId: String?
    var isSecureInput, allowsSelectedRange, allowsSurroundingText, allowsReplacementRange: Bool
    var selectedRangeReason, surroundingTextReason, replacementRangeReason: String
  }

  enum QueryResult: Codable, Equatable, Sendable {
    case templates(totalCount: Int, truncated: Bool, templates: [TemplateSummary])
    case pins(totalCount: Int, truncated: Bool, revision: UInt64, pins: [PinnedWord])
    case keyboardCatalog(totalCount: Int, truncated: Bool, options: [KeyboardOptionSpec], schemas: [InputSchema])
    case callLog(totalCount: Int, truncated: Bool, entries: [CallLogEntry])
    case tisDiagnostics(TisDiagnosticsQueryPayload)
    case hostCapability(HostCapabilityQueryPayload)

    // swiftlint:disable:next nesting
    private enum CodingKeys: String, CodingKey {
      case domain, totalCount, truncated, templates, revision, pins, options, schemas, entries
      case tisStatus, currentInputSourceId, isOwltypeSelected, installed, bundleIdMatches
      case dataRootExists, firstFailingLayer, userMessage, actionable, layers
      case bundleId, isSecureInput, allowsSelectedRange, allowsSurroundingText, allowsReplacementRange
      case selectedRangeReason, surroundingTextReason, replacementRangeReason
    }

    init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      switch try container.decode(QueryDomain.self, forKey: .domain) {
      case .templates:
        self = .templates(totalCount: try container.decode(Int.self, forKey: .totalCount), truncated: try container.decode(Bool.self, forKey: .truncated),
                          templates: try container.decode([TemplateSummary].self, forKey: .templates))
      case .pins:
        self = .pins(totalCount: try container.decode(Int.self, forKey: .totalCount), truncated: try container.decode(Bool.self, forKey: .truncated),
                     revision: try container.decode(UInt64.self, forKey: .revision), pins: try container.decode([PinnedWord].self, forKey: .pins))
      case .keyboardCatalog:
        self = .keyboardCatalog(totalCount: try container.decode(Int.self, forKey: .totalCount), truncated: try container.decode(Bool.self, forKey: .truncated),
                                options: try container.decode([KeyboardOptionSpec].self, forKey: .options), schemas: try container.decode([InputSchema].self, forKey: .schemas))
      case .callLog:
        self = .callLog(totalCount: try container.decode(Int.self, forKey: .totalCount), truncated: try container.decode(Bool.self, forKey: .truncated),
                        entries: try container.decode([CallLogEntry].self, forKey: .entries))
      case .tisDiagnostics:
        self = .tisDiagnostics(TisDiagnosticsQueryPayload(
          tisStatus: try container.decode(String.self, forKey: .tisStatus), currentInputSourceId: try container.decodeIfPresent(String.self, forKey: .currentInputSourceId),
          isOwltypeSelected: try container.decode(Bool.self, forKey: .isOwltypeSelected), installed: try container.decode(Bool.self, forKey: .installed),
          bundleIdMatches: try container.decode(Bool.self, forKey: .bundleIdMatches), dataRootExists: try container.decode(Bool.self, forKey: .dataRootExists),
          firstFailingLayer: try container.decodeIfPresent(ActivationLayer.self, forKey: .firstFailingLayer), userMessage: try container.decodeIfPresent(String.self, forKey: .userMessage),
          actionable: try container.decode(String.self, forKey: .actionable), layers: try container.decode([TisLayerResult].self, forKey: .layers)))
      case .hostCapability:
        self = .hostCapability(HostCapabilityQueryPayload(
          bundleId: try container.decodeIfPresent(String.self, forKey: .bundleId), isSecureInput: try container.decode(Bool.self, forKey: .isSecureInput),
          allowsSelectedRange: try container.decode(Bool.self, forKey: .allowsSelectedRange), allowsSurroundingText: try container.decode(Bool.self, forKey: .allowsSurroundingText),
          allowsReplacementRange: try container.decode(Bool.self, forKey: .allowsReplacementRange), selectedRangeReason: try container.decode(String.self, forKey: .selectedRangeReason),
          surroundingTextReason: try container.decode(String.self, forKey: .surroundingTextReason), replacementRangeReason: try container.decode(String.self, forKey: .replacementRangeReason)))
      }
    }

    func encode(to encoder: Encoder) throws {
      var container = encoder.container(keyedBy: CodingKeys.self)
      switch self {
      case .templates(let totalCount, let truncated, let templates):
        try container.encode(QueryDomain.templates, forKey: .domain); try container.encode(totalCount, forKey: .totalCount)
        try container.encode(truncated, forKey: .truncated); try container.encode(templates, forKey: .templates)
      case .pins(let totalCount, let truncated, let revision, let pins):
        try container.encode(QueryDomain.pins, forKey: .domain); try container.encode(totalCount, forKey: .totalCount)
        try container.encode(truncated, forKey: .truncated); try container.encode(revision, forKey: .revision); try container.encode(pins, forKey: .pins)
      case .keyboardCatalog(let totalCount, let truncated, let options, let schemas):
        try container.encode(QueryDomain.keyboardCatalog, forKey: .domain); try container.encode(totalCount, forKey: .totalCount)
        try container.encode(truncated, forKey: .truncated); try container.encode(options, forKey: .options); try container.encode(schemas, forKey: .schemas)
      case .callLog(let totalCount, let truncated, let entries):
        try container.encode(QueryDomain.callLog, forKey: .domain); try container.encode(totalCount, forKey: .totalCount)
        try container.encode(truncated, forKey: .truncated); try container.encode(entries, forKey: .entries)
      case .tisDiagnostics(let payload):
        try container.encode(QueryDomain.tisDiagnostics, forKey: .domain); try container.encode(payload.tisStatus, forKey: .tisStatus)
        try container.encodeIfPresent(payload.currentInputSourceId, forKey: .currentInputSourceId); try container.encode(payload.isOwltypeSelected, forKey: .isOwltypeSelected)
        try container.encode(payload.installed, forKey: .installed); try container.encode(payload.bundleIdMatches, forKey: .bundleIdMatches)
        try container.encode(payload.dataRootExists, forKey: .dataRootExists); try container.encodeIfPresent(payload.firstFailingLayer, forKey: .firstFailingLayer)
        try container.encodeIfPresent(payload.userMessage, forKey: .userMessage); try container.encode(payload.actionable, forKey: .actionable)
        try container.encode(payload.layers, forKey: .layers)
      case .hostCapability(let payload):
        try container.encode(QueryDomain.hostCapability, forKey: .domain); try container.encodeIfPresent(payload.bundleId, forKey: .bundleId)
        try container.encode(payload.isSecureInput, forKey: .isSecureInput); try container.encode(payload.allowsSelectedRange, forKey: .allowsSelectedRange)
        try container.encode(payload.allowsSurroundingText, forKey: .allowsSurroundingText); try container.encode(payload.allowsReplacementRange, forKey: .allowsReplacementRange)
        try container.encode(payload.selectedRangeReason, forKey: .selectedRangeReason); try container.encode(payload.surroundingTextReason, forKey: .surroundingTextReason)
        try container.encode(payload.replacementRangeReason, forKey: .replacementRangeReason)
      }
    }
  }

  enum ActAction: String, Codable, CaseIterable, Sendable {
    case setInputMode = "set_input_mode"
    case setKeyboardOption = "set_keyboard_option"
    case setAppEnglish = "set_app_english"
    case pinWord = "pin_word"
    case unpinWord = "unpin_word"
    case redeployEngine = "redeploy_engine"
  }

  struct ActParams: Codable, Equatable, Sendable {
    var action: ActAction
    var params: [String: OwlJSONValue]?
    var invalidField: String? {
      let result: FieldValidationResult = OwlAppCore.required([
        "operation": "agent_rule", "rule": "act_validate_params",
        "args": ["action": action.rawValue, "params": params?.mapValues(\.foundationValue) as Any? ?? NSNull()]
      ])
      return result.invalidField
    }
  }

  struct ActResult: Codable, Equatable, Sendable {
    var action: ActAction
    var applied: Bool
    var detail: String?
  }
}
