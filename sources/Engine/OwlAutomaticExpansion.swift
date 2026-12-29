import Foundation

/// Controller-local identity and display state only. The shared engine owns every trie path.
final class OwlAutomaticExpansionRecognizer {
  enum Input: Equatable { case text(String), backspace, escape, interrupt }
  enum Step: Equatable {
    case passThrough
    case mark(String)
    case clear
    case restore(String, replaySemicolon: Bool, consumeKey: Bool)
    case invoke(OwlAutomaticExpansionInvocationSource)
  }

  private let runtime: OwlAutomaticExpansionRuntime
  private var owner: UInt { UInt(bitPattern: ObjectIdentifier(self)) }
  private(set) var buffer = ""
  var isRecognizing: Bool { !buffer.isEmpty }

  init(runtime: OwlAutomaticExpansionRuntime = .shared) { self.runtime = runtime }
  deinit { _ = takePending() }

  func takePending() -> String? {
    guard isRecognizing else { return nil }
    buffer = ""
    return runtime.takePending(owner: owner)
  }

  func accepts(_ input: Input) -> Bool {
    if isRecognizing { return true }
    guard case .text(let text) = input else { return false }
    return runtime.acceptsPrefix(text)
  }

  func consume(_ input: Input, bundleID: String?, engine: OwlRustSession, schema: String) -> Step {
    var facts: OwlFields = ["valid": engine.isValid, "input": engine.input()]
    if !isRecognizing, let context = engine.composition() {
      facts["preedit"] = context.preedit
      facts["candidates"] = context.candidates.count
      facts["preview"] = context.commitTextPreview ?? ""
    }
    var args: OwlFields = ["owner": owner, "engine": facts, "bundle": bundleID ?? "",
      "session": engine.sessionID, "ascii": engine.option(.asciiMode), "schema": schema]
    switch input {
    case .text(let text): args["input"] = "text"; args["text"] = text
    case .backspace: args["input"] = "backspace"
    case .escape: args["input"] = "escape"
    case .interrupt: args["input"] = "interrupt"
    }
    let step = runtime.step(args)
    if case .mark(let text) = step { buffer = text } else { buffer = "" }
    return step
  }
}

/// A match stays bound to its original app, engine mode and entry until delivery finishes.
final class OwlAutomaticExpansionInvocationSource: Equatable {
  private let core: OwlAppSession
  private let token: UInt64
  let entry: OwlTemplateEntry
  let originalInput: String
  let markedText: String
  let trailingText: String

  fileprivate init(core: OwlAppSession, token: UInt64, entry: OwlTemplateEntry,
                   originalInput: String, markedText: String, trailingText: String) {
    self.core = core
    self.token = token
    self.entry = entry
    self.originalInput = originalInput
    self.markedText = markedText
    self.trailingText = trailingText
  }

  static func == (lhs: OwlAutomaticExpansionInvocationSource, rhs: OwlAutomaticExpansionInvocationSource) -> Bool { lhs === rhs }

  func isValid(engine: OwlRustSession?, schema: String, bundleID: String?) -> Bool {
    core.call("check_invocation", ["token": token, "live": engine?.isValid == true,
      "session": engine?.sessionID ?? 0, "ascii": engine?.option(.asciiMode) ?? false,
      "schema": schema, "bundle": bundleID])
  }

  deinit { let _: Bool = core.call("release_invocation", ["token": token]) }
}

enum OwlAutomaticExpansionControllerEntry {
  /// The first prefix char belongs to the OLD punctuation mode, before Shift changes ascii_mode.
  static func processModifiers(pending: String, shouldFinish: Bool, finishSemicolon: () -> Void, process: () -> Void) {
    if pending.count == 1 && shouldFinish { finishSemicolon() }
    process()
  }

  static func replaySemicolon(keycode: UInt32, modifiers: UInt32, process: (UInt32, UInt32) -> Bool,
                              update: () -> Void, isCurrent: () -> Bool, insertLiteral: () -> Void) {
    guard isCurrent() else { return }
    let handled = process(keycode, modifiers)
    update()
    if !handled && isCurrent() { insertLiteral() }
  }
}

/// The main thread publishes committed snapshots outside the keystroke path.
final class OwlAutomaticExpansionRuntime {
  static let shared = OwlAutomaticExpansionRuntime()
  static let willChange = Notification.Name("OwlAutomaticExpansionWillChange")
  private(set) var index = OwlAutomaticExpansionIndex.empty
  private(set) var enabled = false
  fileprivate let core = try! OwlAppSession("automaticExpansion")
  private(set) var revision: UInt64 = 0
  private(set) var disabledBundleIDs: Set<String> = []

  private struct WireStep: Decodable {
    let kind: String
    let text: String?
    let replay: Bool?
    let consume: Bool?
    let entry: OwlTemplateEntry?
    let marked: String?
    let original: String?
    let trailing: String?
    let token: UInt64?
  }

  fileprivate func takePending(owner: UInt) -> String? {
    let text: String = core.call("take_pending", ["owner": owner])
    return text.isEmpty ? nil : text
  }

  fileprivate func acceptsPrefix(_ text: String) -> Bool {
    enabled && index.hasPrefix(text)
  }

  fileprivate func step(_ args: OwlFields) -> OwlAutomaticExpansionRecognizer.Step {
    let result: WireStep = core.call("step", args)
    switch result.kind {
    case "mark": return .mark(result.text!)
    case "clear": return .clear
    case "restore": return .restore(result.text!, replaySemicolon: result.replay!, consumeKey: result.consume!)
    case "invoke":
      return .invoke(.init(core: core, token: result.token!, entry: result.entry!,
        originalInput: result.original!, markedText: result.marked!, trailingText: result.trailing!))
    default: return .passThrough
    }
  }

  private struct Snapshot: Decodable {
    let revision: UInt64
    let enabled: Bool
    let disabled: Set<String>
    let prefixes: Set<String>
  }

  func binding(for entry: OwlTemplateEntry) -> [String: String] {
    core.call("entry_binding", ["id": entry.id.uuidString, "entry": entry])
  }
  static let enabledKey = "OwlAutomaticExpansionEnabled"
  static let disabledBundleIDsKey = "OwlAutomaticExpansionDisabledBundleIDs"

  static func isEnabled(in defaults: UserDefaults = OwlDefaults.standard) -> Bool {
    (defaults.object(forKey: enabledKey) as? Bool) ?? true
  }
  private var directory: URL?
  private var defaults: UserDefaults = OwlDefaults.standard
  private var commitObserver: NSObjectProtocol?

  init() {
    commitObserver = NotificationCenter.default.addObserver(forName: OwlTemplateStore.libraryDidCommit,
      object: nil, queue: nil) { [weak self] notification in
      guard let changed = notification.object as? URL else { return }
      // Delayed notifications re-read current committed bytes, never publish a stale value.
      let refresh = { [weak self] in
        guard let self, let directory = self.directory,
              changed.standardizedFileURL == directory else { return }
        try? self.reload(dataDir: directory, defaults: self.defaults)
      }
      if Thread.isMainThread { refresh() } else { DispatchQueue.main.async(execute: refresh) }
    }
  }

  deinit { if let commitObserver { NotificationCenter.default.removeObserver(commitObserver) } }

  /// Startup/settings/successful-transaction path only; ordinary keystrokes never call this.
  func reload(dataDir: URL = OwlApp.userDir, defaults: UserDefaults = OwlDefaults.standard) throws {
    directory = dataDir.standardizedFileURL
    self.defaults = defaults
    do {
      let entries: [OwlTemplateEntry]
      switch OwlTemplateStore.mode(dataDir: dataDir) {
      case .empty: entries = []
      case .unified: entries = try OwlTemplateStore.load(dataDir: dataDir).entries
      case .unavailable(let message): throw OwlTemplateError.invalid(message)
      }
      try publish(entries: entries, enabled: Self.isEnabled(in: defaults),
                  disabledBundleIDs: Set(defaults.stringArray(forKey: Self.disabledBundleIDsKey) ?? []))
    } catch {
      // A pending recovery or unusable library must never leave an older auto-trigger live.
      try? publish(entries: [], enabled: false, disabledBundleIDs: [])
      throw error
    }
  }

  func allows(bundleID: String?) -> Bool {
    core.call("allows", ["bundle": bundleID ?? ""])
  }

  /// Rust validates before swapping the trie. Notify only after both snapshots agree,
  /// so a reentrant reload cannot be overwritten by the outer publication.
  func publish(entries: [OwlTemplateEntry], enabled: Bool, disabledBundleIDs: Set<String>) throws {
    let next: Snapshot
    do {
      next = try core.request("publish", ["entries": entries, "enabled": enabled,
        "disabled": Array(disabledBundleIDs)])
    } catch let error as OwlAppCore.Failure {
      throw OwlAutomaticExpansionIndex.ValidationError(coreCode: error.code) ?? error
    }
    index = OwlAutomaticExpansionIndex(prefixes: next.prefixes)
    self.enabled = next.enabled
    self.disabledBundleIDs = next.disabled
    revision = next.revision
    NotificationCenter.default.post(name: Self.willChange, object: self)
  }
}
