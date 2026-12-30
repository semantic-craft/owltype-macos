import Foundation

/// Heterogeneous arguments stay Encodable until the single FFI encode. A nil field
/// is an explicit JSON null, including when a snapshot is assembled incrementally.
struct OwlFields: Encodable, ExpressibleByDictionaryLiteral {
  private struct Field: Encodable {
    let value: (any Encodable)?
    func encode(to encoder: Encoder) throws {
      var container = encoder.singleValueContainer()
      if let value { try container.encode(value) } else { try container.encodeNil() }
    }
  }
  private var fields: [String: Field]
  init(dictionaryLiteral elements: (String, (any Encodable)?)...) {
    fields = Dictionary(uniqueKeysWithValues: elements.map { ($0.0, Field(value: $0.1)) })
  }
  subscript(key: String) -> (any Encodable)? {
    get { fields[key]?.value }
    set { fields[key] = Field(value: newValue) }
  }
  func encode(to encoder: Encoder) throws { try fields.encode(to: encoder) }
}

private protocol NilRepresentable {
  static var nilValue: Self { get }
}
extension Optional: NilRepresentable {
  static var nilValue: Self { nil }
}

private struct OwlAppCoreResponse<Value: Decodable>: Decodable {
  enum CodingKeys: String, CodingKey { case isOK = "ok", value, error, committed }
  let isOK: Bool
  let value: Value?
  let error: String?
  let committed: Bool?
}

/// Transport only. Business defaults, validation and decisions live in owl-app-core.
enum OwlAppCore {
  static let abiVersion = owl_app_abi_version()

  static var fastEventMonitors: Bool {
    guard let value = getenv("OWLTYPE_NO_FAST_EVENT_MONITORS") else { return true }
    return strcmp(value, "1") != 0
  }

  // Foundation codecs are Sendable. Configure once, then use only per-call encode/decode state.
  private struct Codecs: Sendable {
    let encoder = JSONEncoder()
    let decoder = JSONDecoder()

    init() {
      encoder.dateEncodingStrategy = .iso8601
      decoder.dateDecodingStrategy = .iso8601
    }
  }

  private static let sharedCodecs = Codecs()

  struct Failure: Error, Equatable {
    let code: String
  }

  enum Domain: String, Encodable {
    case ai = "ai_rule", provider = "provider_rule", template = "template_rule"
    case agent = "agent_rule", userData = "user_data_rule", pure = "pure_rule"
  }

  private struct Rule: Encodable {
    let operation: Domain
    let rule: String
    let args: OwlFields
  }

  static func call<Value: Decodable>(_ domain: Domain, _ rule: String, _ args: OwlFields = [:],
                                     mapError: (String) -> Error = Failure.init) throws -> Value {
    try call(Rule(operation: domain, rule: rule, args: args), mapError: mapError)
  }

  static func required<Value: Decodable>(_ domain: Domain, _ rule: String, _ args: OwlFields = [:]) -> Value {
    required(Rule(operation: domain, rule: rule, args: args))
  }

  static func required<Value: Decodable>(_ request: some Encodable) -> Value {
    do { return try call(request) } catch { preconditionFailure("Incompatible Owltype App core ABI: \(error)") }
  }

  static func call<Value: Decodable>(_ request: some Encodable, version: UInt32 = abiVersion,
                                     onCommit: () -> Void = {}, mapError: (String) -> Error = Failure.init) throws -> Value {
    try exchange(request, onCommit: onCommit, mapError: mapError) { owl_app_call(version, $0, $1) }
  }

  static func exchange<Value: Decodable>(
    _ request: some Encodable, onCommit: () -> Void = {}, mapError: (String) -> Error = Failure.init,
    send: (UnsafePointer<UInt8>?, Int) -> UnsafeMutablePointer<CChar>?
  ) throws -> Value {
    let codecs = fastEventMonitors ? sharedCodecs : Codecs()
    let bytes = try codecs.encoder.encode(request)
    let response = bytes.withUnsafeBytes { send($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    guard let response else { throw Failure(code: "missing_response") }
    defer { owl_msime_string_free(response) }
    let data = Data(bytes: response, count: strlen(response))
    let decoded = try codecs.decoder.decode(OwlAppCoreResponse<Value>.self, from: data)
    if decoded.committed == true { onCommit() }
    guard decoded.isOK else { throw mapError(decoded.error ?? "invalid_response") }
    if let value = decoded.value { return value }
    if let optional = Value.self as? NilRepresentable.Type { return optional.nilValue as! Value }
    throw mapError(decoded.error ?? "invalid_response")
  }
}

/// Rust-native storage adapter. Standard storage operations execute directly in Rust via
/// `FilesystemHost` guarded by `msime-path-trust` without re-entrant C callbacks.
final class OwlStorageHost {
  private struct ItemsReply: Decodable { let removedItems: [String]? }
  let dataDir: URL
  let checkpointItems: [String]
  let checkpoint: (String) throws -> Void
  let onCommit: ((URL) -> Void)?
  let mapError: (String) -> Error
  private(set) var errors: [String: Error] = [:]
  init(dataDir: URL,
       checkpointItems: [String] = [],
       checkpoint: @escaping (String) throws -> Void = { _ in },
       onCommit: ((URL) -> Void)? = nil,
       mapError: @escaping (String) -> Error = { OwlAppCore.Failure(code: $0) }) {
    self.dataDir = dataDir
    self.checkpointItems = checkpointItems
    self.checkpoint = checkpoint
    self.onCommit = onCommit
    self.mapError = mapError
  }
  private static let lock = NSRecursiveLock()
  static func exclusively<T>(_ action: () throws -> T) rethrows -> T {
    lock.lock(); defer { lock.unlock() }; return try action()
  }
  func call<Value: Decodable>(_ operation: String, _ args: OwlFields = [:]) throws -> Value {
    try Self.exclusively {
      var failCheckpoint: String?
      errors.removeAll()
      let items: [String]
      if operation == "user_reset" {
        items = (try? OwlStorageHost(dataDir: dataDir).call("user_reset_items") as ItemsReply)?.removedItems ?? []
      } else {
        items = checkpointItems
      }
      for item in items {
        do { try checkpoint(item) } catch {
          failCheckpoint = item
          errors["checkpoint_failed"] = error
          break
        }
      }
      let request: OwlFields = [
        "operation": "storage", "data_dir": dataDir.path, "storage_op": operation,
        "args": args, "fail_checkpoint": failCheckpoint
      ]
      return try OwlAppCore.call(request, onCommit: { onCommit?(dataDir) }, mapError: { errors[$0] ?? mapError($0) })
    }
  }
}

/// Owned Rust state; used only on the native owner thread, never across callbacks concurrently.
final class OwlAppSession {
  private let handle: OpaquePointer

  convenience init(_ kind: String, args: OwlFields = [:]) throws {
    try self.init(kind, initial: args)
  }

  init(_ kind: String, initial: some Encodable) throws {
    var pointer: OpaquePointer?
    do {
      let request: OwlFields = ["kind": kind, "args": initial]
      let _: Bool = try OwlAppCore.exchange(request) { bytes, count in
        var response: UnsafeMutablePointer<CChar>?
        pointer = owl_app_session_new(OwlAppCore.abiVersion, bytes, count, &response)
        return response
      }
    } catch {
      owl_app_session_free(pointer)
      throw error
    }
    guard let pointer else { throw OwlAppCore.Failure(code: "invalid_session") }
    handle = pointer
  }

  deinit { owl_app_session_free(handle) }

  func call<T: Decodable>(_ event: String, _ args: OwlFields = [:]) -> T {
    call(event, input: args)
  }

  func call<T: Decodable>(_ event: String, input: some Encodable) -> T {
    do { return try request(event, input: input) } catch { preconditionFailure("Incompatible Owltype session ABI") }
  }

  func request<T: Decodable>(_ event: String, _ args: OwlFields = [:]) throws -> T {
    try request(event, input: args)
  }

  private func request<T: Decodable>(_ event: String, input: some Encodable) throws -> T {
    let request: OwlFields = ["event": event, "args": input]
    return try OwlAppCore.exchange(request) {
      owl_app_session_call(handle, $0, $1)
    }
  }
}
