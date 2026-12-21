//
//  OwlAgentAccess.swift
//  Owltype
//
//  Agent access (#208): the switch, off by default, and the service behind OwlAgentBridge. The
//  bridge listens only while the switch is on; turning it off closes the socket and every open
//  connection. Started from Main.swift, never from the controller or engine.
//

import AppKit
import Foundation

enum OwlAgentAccessPreferences {
  static let enabledKey = "OwlAgentAccessEnabled"
  static let allowConfigWriteKey = "OwlAgentAllowConfigWrite"

  static func isEnabled(_ defaults: UserDefaults = OwlDefaults.standard) -> Bool { defaults.bool(forKey: enabledKey) }

  static func setEnabled(_ enabled: Bool, _ defaults: UserDefaults = OwlDefaults.standard) { defaults.set(enabled, forKey: enabledKey) }

  static func isConfigWriteAllowed(_ defaults: UserDefaults = OwlDefaults.standard) -> Bool {
    defaults.bool(forKey: allowConfigWriteKey)
  }

  static func setConfigWriteAllowed(_ allowed: Bool, _ defaults: UserDefaults = OwlDefaults.standard) {
    defaults.set(allowed, forKey: allowConfigWriteKey)
  }
}

/// The redacted state `owltype_status` reports, gathered on the main thread.
struct OwlAgentInputSnapshot: Equatable {
  var schemaID: String
  var asciiMode: Bool
}

struct OwlAgentKeyboardSnapshot: Equatable {
  var inputMethod, doublePinyinScheme, wubiScheme: String
  var pageSize: Int
  var fuzzyMask: UInt32
  var keyboardRerankEnabled, settledRerankEnabled: Bool
  var appEnglishBundleIDs: [String]
  var rememberAppMode: Bool
}

struct OwlAgentPinsSnapshot: Equatable {
  var revision: UInt64
  var items: [OwlAgentBridgeProtocol.PinnedWord]
}

struct OwlAgentProviderMetadata: Equatable {
  var id, name, endpoint, model: String
  var isDefault: Bool
  var verifiedAt: Date?
}

struct OwlAgentProvidersSnapshot: Equatable {
  var cloudEnabled, voiceInputEnabled, selectionMenuEnabled: Bool
  var profiles: [OwlAgentProviderMetadata]
}

struct OwlAgentHostCapabilityFact: Equatable {
  var bundleID: String?
  var isSecureInput, linksElectronFramework: Bool
}

struct OwlAgentKeyboardOptionWrite: Equatable {
  var key, category: String
  var boolValue: Bool?
  var intValue: Int?
  var stringValue: String?
  var reappliesConfiguration: Bool
}

struct OwlAgentActionOutcome: Equatable {
  var applied: Bool
  var detail: String?
}

final class OwlAgentAccess: NSObject, OwlAgentBridgeService {
  typealias Wire = OwlAgentBridgeProtocol

  static let shared = OwlAgentAccess(callLog: .shared)

  let defaults: UserDefaults
  private let bundle: Bundle
  /// Every answered call, redacted, for 设置 → Agent 接入.
  let callLog: OwlAgentCallLog
  /// Reads the input state; called on the main thread.
  var inputSnapshot: @MainActor () -> OwlAgentInputSnapshot = {
    let controller = (NSApp?.delegate as? OwlApplicationDelegate)?.runtime.activatedInputController
    let schema = controller.map(\.schemaId).flatMap { $0.isEmpty ? nil : $0 } ?? OwlKeyboardPreferences.preferredSchemaID
    return OwlAgentInputSnapshot(schemaID: schema, asciiMode: controller?.engineSession?.option(.asciiMode) ?? false)
  }
  var isSecureInputEnabled: @MainActor () -> Bool = { OwlClientPrivacyState.current().isSecureInputEnabled }
  var keyboardSnapshot: @MainActor () -> OwlAgentKeyboardSnapshot = {
    let fuzzyMask = OwlAppCore.fuzzyMask(OwlFuzzySnapshot.current())
    return OwlAgentKeyboardSnapshot(
      inputMethod: OwlKeyboardPreferences.inputMethod.rawValue,
      doublePinyinScheme: OwlKeyboardPreferences.doublePinyin.rawValue,
      wubiScheme: OwlKeyboardPreferences.wubiScheme.rawValue,
      pageSize: OwlKeyboardPreferences.pageSize,
      fuzzyMask: fuzzyMask,
      keyboardRerankEnabled: OwlExperimentalPreferences.keyboardRerankEnabled,
      settledRerankEnabled: OwlExperimentalPreferences.settledRerankEnabled,
      appEnglishBundleIDs: OwlKeyboardPreferences.appEnglishBundleIDs,
      rememberAppMode: OwlAppInputMemory.shared.enabled
    )
  }
  var pinsSnapshot: @MainActor () -> OwlAgentPinsSnapshot = {
    let store = OwlPinnedWords.shared
    let items = store.words.map { Wire.PinnedWord(code: $0.code, text: $0.text, traditional: $0.traditional) }
    return OwlAgentPinsSnapshot(revision: store.revision, items: items)
  }
  var providerMetadataSnapshot: () -> OwlAgentProvidersSnapshot = {
    let profiles = OwlProviderProfileStore.shared.profiles().map { profile in
      OwlAgentProviderMetadata(
        id: profile.id, name: profile.displayName, endpoint: profile.endpoint.absoluteString,
        model: profile.model, isDefault: profile.isDefault,
        verifiedAt: OwlProviderKeyVerification.verifiedAt(secretName: profile.secretName)
      )
    }
    return OwlAgentProvidersSnapshot(
      cloudEnabled: OwlCloudPreferences.isEnabled,
      voiceInputEnabled: false,
      selectionMenuEnabled: OwlSelectionMenuPreferences.isEnabled,
      profiles: profiles
    )
  }
  var tisDiagnosticsReport: @MainActor () -> OwlTISReport = { OwlTISDiagnostics.buildReport() }
  var hostCapabilityFact: @MainActor () -> OwlAgentHostCapabilityFact = {
    let app = NSWorkspace.shared.frontmostApplication
    let linksElectron = app.map {
      OwlElectronHostDetector.shared.linksElectron(bundleURL: $0.bundleURL, cacheKey: $0.bundleIdentifier)
    } ?? false
    return OwlAgentHostCapabilityFact(
      bundleID: app?.bundleIdentifier,
      isSecureInput: OwlClientPrivacyState.current().isSecureInputEnabled,
      linksElectronFramework: linksElectron
    )
  }
  var applyInputMode: @MainActor (Bool) -> OwlAgentActionOutcome = { OwlAgentAccess.liveApplyInputMode($0) }
  var applyKeyboardOption: @MainActor (OwlAgentKeyboardOptionWrite) -> Bool = { OwlAgentAccess.liveApplyKeyboardOption($0) }
  var applyAppEnglish: @MainActor (String, Bool) -> Bool = { OwlAgentAccess.liveApplyAppEnglish(bundleID: $0, enabled: $1) }
  var applyPinWord: @MainActor (String, String, Bool, Bool) -> OwlAgentActionOutcome = {
    OwlAgentAccess.liveApplyPinWord(code: $0, text: $1, traditional: $2, pin: $3)
  }
  var redeployEngine: @MainActor () -> Bool = {
    guard let delegate = NSApp?.delegate as? OwlApplicationDelegate else { return false }
    return delegate.runtime.redeploy()
  }
  /// The active dictionary resource generation; called on the bridge queue.
  var resourceGeneration: () -> String = {
    (try? OwlRustResourceEnvironment.production().activeGeneration().contentID) ?? "bundled"
  }
  /// The template library, read on the bridge queue; a library not yet migrated reads as empty.
  var loadLibrary: () throws -> OwlTemplateLibrary = {
    OwlTemplateStore.mode() == .unified ? try OwlTemplateStore.load() : OwlTemplateLibrary()
  }
  /// Made on first use, on the main thread; tests supply their own.
  var makeDeliveryCoordinator: @MainActor () -> OwlAgentDeliveryCoordinator = {
    let host = OwlAgentLiveDeliveryHost()
    let coordinator = OwlAgentDeliveryCoordinator(host: host, preview: { OwlAgentDeliveryPanel() })
    host.observe(for: coordinator)  // the coordinator keeps the host
    return coordinator
  }
  @MainActor private lazy var deliveryCoordinator = makeDeliveryCoordinator()
  private(set) var bridge: OwlAgentBridge?
  private var isFollowing = false
  private var makeBridge: (OwlAgentAccess) -> OwlAgentBridge = {
    OwlAgentBridge(verifier: OwlAgentPeerVerifier(), service: $0)
  }

  init(defaults: UserDefaults = OwlDefaults.standard, bundle: Bundle = .main, callLog: OwlAgentCallLog = OwlAgentCallLog(fileURL: nil)) {
    self.defaults = defaults
    self.bundle = bundle
    self.callLog = callLog
    super.init()
  }

  deinit {
    if isFollowing {
      defaults.removeObserver(self, forKeyPath: OwlAgentAccessPreferences.enabledKey)
    }
    bridge?.stop()
  }

  /// Follows the switch from now on; `bridgeFactory` replaces the production socket in tests.
  func start(bridgeFactory: ((OwlAgentAccess) -> OwlAgentBridge)? = nil) {
    if let bridgeFactory { makeBridge = bridgeFactory }
    if isFollowing {
      apply()
      return
    }
    isFollowing = true
    defaults.addObserver(self, forKeyPath: OwlAgentAccessPreferences.enabledKey, options: [.new], context: nil)
    apply()
  }

  // swiftlint:disable:next block_based_kvo
  override func observeValue(forKeyPath keyPath: String?, of object: Any?, change: [NSKeyValueChangeKey: Any]?,
                             context: UnsafeMutableRawPointer?) {
    DispatchQueue.main.async { self.apply() }
  }

  private func apply() {
    let enabled = OwlAgentAccessPreferences.isEnabled(defaults)
    if enabled, bridge == nil {
      let bridge = makeBridge(self)
      do {
        try bridge.start()
        self.bridge = bridge
      } catch {
        NSLog("Owltype agent bridge did not start: \(error)")
      }
    } else if !enabled, let bridge {
      bridge.stop()
      self.bridge = nil
    }
  }

  // MARK: OwlAgentBridgeService

  var appBuild: Wire.AppBuild {
    Wire.AppBuild(version: bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "",
                  build: bundle.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "")
  }

  func handle(_ call: Wire.Call, from client: OwlAgentBridgeClient, cancellation: OwlAgentBridgeCancellation,
              reply: @escaping (OwlAgentBridgeReply) -> Void) {
    let finish: (OwlAgentBridgeReply) -> Void = { [callLog] result in
      callLog.record(call, from: client, reply: result)
      reply(result)
    }
    struct AccessCheckResult: Decodable {
      let allowed: Bool
      let error: Wire.ErrorObject?
    }
    let check: AccessCheckResult = OwlAppCore.required([
      "operation": "agent_rule", "rule": "check_access",
      "args": ["enabled": OwlAgentAccessPreferences.isEnabled(defaults)]
    ])
    guard check.allowed else {
      return finish(.failure(check.error ?? .init(code: .agentAccessDisabled, message: "Agent access is turned off in Owltype settings")))
    }
    answer(call, from: client, cancellation: cancellation, reply: finish)
  }

  private func answer(_ call: Wire.Call, from client: OwlAgentBridgeClient, cancellation: OwlAgentBridgeCancellation,
                      reply: @escaping (OwlAgentBridgeReply) -> Void) {
    switch call {
    case .owltypeStatus:
      answerStatus(cancellation: cancellation, reply: reply)
    case .templatesList: reply(answerTemplateCollection())
    case .templateGet(let ref): reply(answerTemplates(call.method, id: ref.id))
    case .templateRender(let params): reply(answerTemplates(call.method, id: params.id, arguments: params.arguments))
    case .deliverText(let params):
      DispatchQueue.main.async {
        guard !cancellation.isCancelled else { return }
        self.deliveryCoordinator.deliver(params, from: client, cancellation: cancellation, reply: reply)
      }
    case .owltypeSnapshot(let params):
      answerSnapshot(params, cancellation: cancellation, reply: reply)
    case .owltypeQuery(let params):
      answerQuery(params, cancellation: cancellation, reply: reply)
    case .owltypeAct(let params):
      answerAct(params, cancellation: cancellation, reply: reply)
    case .hello:
      reply(.failure(.init(code: .invalidRequest, message: "hello was already sent")))
    }
  }

  private func answerStatus(cancellation: OwlAgentBridgeCancellation, reply: @escaping (OwlAgentBridgeReply) -> Void) {
    let generation = resourceGeneration()
    let exposedCount = (try? self.exposedCount(in: loadLibrary())) ?? 0
    let build = appBuild
    DispatchQueue.main.async {
      guard !cancellation.isCancelled else { return }
      let snapshot = self.inputSnapshot()
      let status: Wire.Status = OwlAppCore.required([
        "operation": "agent_rule", "rule": "status",
        "args": [
          "app_version": build.version, "app_build": build.build, "resource_generation": generation,
          "schema_id": snapshot.schemaID, "ascii_mode": snapshot.asciiMode,
          "exposed_template_count": exposedCount
        ]
      ])
      reply(.success(OwlJSONValue(encoding: status)))
    }
  }

  private func exposedCount(in library: OwlTemplateLibrary) -> Int {
    (try? templateBatch(library.agentCandidates, args: ["action": "count"], empty: 0, combine: +)) ?? 0
  }

  // Storage accepts libraries larger than the ordinary App ABI. Split on transport rejection,
  // skipping any single entry that still exceeds it so healthy entries remain accessible.
  private func templateBatch<T: Decodable>(_ entries: [OwlTemplateEntry], rule: String = "templates", args: [String: Any],
                                           empty: T, combine: (T, T) -> T) throws -> T {
    do {
      var batchArgs = args
      batchArgs["entries"] = OwlAppCore.payload(entries)
      return try OwlAppCore.call(["operation": "agent_rule", "rule": rule, "args": batchArgs])
    } catch let failure as OwlAppCore.Failure where failure.code == "invalid_request" && !entries.isEmpty {
      guard entries.count > 1 else { return empty }
      let middle = entries.count / 2
      return try combine(templateBatch(Array(entries.prefix(middle)), rule: rule, args: args, empty: empty, combine: combine),
                         templateBatch(Array(entries.dropFirst(middle)), rule: rule, args: args, empty: empty, combine: combine))
    }
  }

  private func answerTemplateCollection(query: [String: Any]? = nil) -> OwlAgentBridgeReply {
    do {
      let entries = try loadLibrary().agentCandidates
      if let args = query {
        var cachedLimit: Int?
        let empty: Wire.QueryResult = .templates(totalCount: 0, truncated: false, templates: [])
        let result = try templateBatch(entries, rule: "query_execute", args: args, empty: empty) { left, right in
          guard case .templates(let leftTotal, _, let leftItems) = left,
                case .templates(let rightTotal, _, let rightItems) = right else { return left }
          let limit = cachedLimit ?? {
            struct Validation: Decodable { let limit: Int }
            let resolved = (args["limit"] as? Int).flatMap { $0 > 0 ? $0 : nil }
              ?? (OwlAppCore.required(["operation": "agent_rule", "rule": "query_validate_params", "args": args]) as Validation).limit
            cachedLimit = resolved
            return resolved
          }()
          let total = leftTotal + rightTotal
          return .templates(totalCount: total, truncated: total > limit, templates: Array((leftItems + rightItems).prefix(limit)))
        }
        return .success(OwlJSONValue(encoding: result))
      }
      return .success(OwlJSONValue(encoding: Wire.TemplateList(templates: try templateSummaries(entries))))
    } catch {
      return .failure(.init(code: .internalError, message: "The template library could not be read"))
    }
  }

  private func templateSummaries(_ entries: [OwlTemplateEntry]) throws -> [Wire.TemplateSummary] {
    try templateBatch(entries, args: ["action": Wire.Method.templatesList.rawValue], empty: [], combine: +)
  }

  private func answerTemplates(_ method: Wire.Method, id: String, arguments: [String: String]? = nil) -> OwlAgentBridgeReply {
    struct Response: Decodable {
      let result: OwlJSONValue?
      let error: Wire.ErrorObject?
      let needsTemporal: OwlTemplateEngine.Parsed?
    }
    do {
      let uuid = UUID(uuidString: id)
      let entries = try loadLibrary().agentCandidates.filter { $0.id == uuid }
      var args: [String: Any] = ["action": method.rawValue, "id": id, "entries": OwlAppCore.payload(entries), "arguments": arguments ?? [:]]
      func execute() throws -> Response {
        try OwlAppCore.call(["operation": "agent_rule", "rule": "templates", "args": args])
      }
      var response = try execute()
      if let parsed = response.needsTemporal {
        let context = OwlTemplateContextCapture.capture([.temporal], readClipboard: { "" })
        args["temporal"] = OwlTemplateEngine.contextFacts(parsed, context: context)["temporal"]
        response = try execute()
      }
      if let error = response.error { return .failure(error) }
      return response.result.map(OwlAgentBridgeReply.success) ?? .failure(.init(code: .internalError, message: "Invalid template response"))
    } catch {
      return .failure(.init(code: .internalError, message: "The template library could not be read"))
    }
  }
}

private extension OwlTemplateLibrary {
  // Keep private bodies out of the batch. Rust still checks exposure, review and parse diagnostics.
  var agentCandidates: [OwlTemplateEntry] { entries.filter { $0.isExposedToAgents && !$0.isPendingReview } }
}

private struct OwlAgentSectionsResolution: Decodable {
  let valid: Bool
  let sections: [String]
  let invalidField: String?
  enum CodingKeys: String, CodingKey { case valid, sections; case invalidField = "invalid_field" }
}

private struct OwlAgentActPlanPayload: Decodable {
  let effect: String
  let asciiMode: Bool?
  let key, category: String?
  let boolValue: Bool?
  let intValue: Int?
  let stringValue: String?
  let reappliesConfiguration: Bool?
  let bundleId: String?
  let enabled: Bool?
  let code, text: String?
  let traditional: Bool?
  let detail: String?
}

private struct OwlAgentActPlanResponse: Decodable {
  let valid: Bool
  let plan: OwlAgentActPlanPayload?
  let error: OwlAgentBridgeProtocol.ErrorObject?
  let invalidField: String?
  enum CodingKeys: String, CodingKey { case valid, plan, error; case invalidField = "invalid_field" }
}

extension OwlAgentAccess {
  func answerSnapshot(_ params: Wire.SnapshotParams, cancellation: OwlAgentBridgeCancellation,
                      reply: @escaping (OwlAgentBridgeReply) -> Void) {
    let resolved: OwlAgentSectionsResolution = OwlAppCore.required([
      "operation": "agent_rule", "rule": "snapshot_resolve_sections",
      "args": ["sections": params.sections?.map(\.rawValue) as Any? ?? NSNull()]
    ])
    guard resolved.valid else {
      return reply(.failure(.init(code: .invalidParams, message: "Invalid params", data: .init(field: resolved.invalidField))))
    }
    let sectionSet = Set(resolved.sections)
    var args: [String: Any] = ["sections": resolved.sections]

    let needLibrary = sectionSet.contains("status") || sectionSet.contains("templates_summary")
    let library = needLibrary ? (try? loadLibrary()) : nil
    let exposedCount = library.map { self.exposedCount(in: $0) } ?? 0
    let generation = sectionSet.contains("status") ? resourceGeneration() : ""
    let build = appBuild

    if sectionSet.contains("templates_summary") {
      args["templates_summary"] = [
        "exposed_count": exposedCount,
        "total_count": library?.entries.count ?? 0,
        "pending_review_count": library?.entries.filter(\.isPendingReview).count ?? 0
      ]
    }
    if sectionSet.contains("providers") {
      let providers = providerMetadataSnapshot()
      let formatter = ISO8601DateFormatter()
      args["providers"] = [
        "cloud_enabled": providers.cloudEnabled,
        "voice_input_enabled": providers.voiceInputEnabled,
        "selection_menu_enabled": providers.selectionMenuEnabled,
        "profiles": providers.profiles.map { profile -> [String: Any] in
          [
            "id": profile.id, "name": profile.name, "endpoint": profile.endpoint,
            "model": profile.model, "is_default": profile.isDefault,
            "verified_at": profile.verifiedAt.map { formatter.string(from: $0) } as Any? ?? NSNull()
          ]
        }
      ]
    }
    if sectionSet.contains("agent") {
      args["agent"] = [
        "access_enabled": OwlAgentAccessPreferences.isEnabled(defaults),
        "allow_config_write": OwlAgentAccessPreferences.isConfigWriteAllowed(defaults),
        "call_log_count": callLog.records.count
      ]
    }

    let needsMain = sectionSet.contains("status") || sectionSet.contains("keyboard")
      || sectionSet.contains("pins") || sectionSet.contains("diagnostics")
    guard needsMain else {
      let snapshot: Wire.SnapshotResult = OwlAppCore.required(["operation": "agent_rule", "rule": "snapshot_assemble", "args": args])
      return reply(.success(OwlJSONValue(encoding: snapshot)))
    }
    let capturedArgs = args
    DispatchQueue.main.async {
      guard !cancellation.isCancelled else { return }
      var fullArgs = capturedArgs
      self.appendMainActorSnapshotSections(
        sectionSet: sectionSet, build: build, generation: generation,
        exposedCount: exposedCount, into: &fullArgs
      )
      let snapshot: Wire.SnapshotResult = OwlAppCore.required(["operation": "agent_rule", "rule": "snapshot_assemble", "args": fullArgs])
      reply(.success(OwlJSONValue(encoding: snapshot)))
    }
  }

  @MainActor
  private func appendMainActorSnapshotSections(sectionSet: Set<String>, build: Wire.AppBuild, generation: String,
                                               exposedCount: Int, into args: inout [String: Any]) {
    if sectionSet.contains("status") {
      let input = inputSnapshot()
      args["status"] = [
        "app_version": build.version, "app_build": build.build, "resource_generation": generation,
        "schema_id": input.schemaID, "ascii_mode": input.asciiMode,
        "exposed_template_count": exposedCount, "is_secure_input_enabled": isSecureInputEnabled()
      ]
    }
    if sectionSet.contains("keyboard") {
      let keyboard = keyboardSnapshot()
      args["keyboard"] = [
        "input_method": keyboard.inputMethod, "double_pinyin_scheme": keyboard.doublePinyinScheme,
        "wubi_scheme": keyboard.wubiScheme, "page_size": keyboard.pageSize, "fuzzy_mask": keyboard.fuzzyMask,
        "keyboard_rerank_enabled": keyboard.keyboardRerankEnabled, "settled_rerank_enabled": keyboard.settledRerankEnabled,
        "app_english_bundle_ids": keyboard.appEnglishBundleIDs, "remember_app_mode": keyboard.rememberAppMode
      ]
    }
    if sectionSet.contains("pins") {
      let pins = pinsSnapshot()
      args["pins"] = [
        "revision": pins.revision,
        "items": pins.items.map { ["code": $0.code, "text": $0.text, "traditional": $0.traditional] }
      ]
    }
    if sectionSet.contains("diagnostics") {
      let report = tisDiagnosticsReport()
      let currentID = report.currentSourceID
      args["diagnostics"] = [
        "tis_status": report.summary.code ?? "ok",
        "current_input_source_id": currentID as Any? ?? NSNull(),
        "is_owltype_selected": currentID?.hasPrefix(OwlInstaller.inputSourcePrefix) == true
      ]
    }
  }

  func answerQuery(_ params: Wire.QueryParams, cancellation: OwlAgentBridgeCancellation,
                   reply: @escaping (OwlAgentBridgeReply) -> Void) {
    var baseArgs: [String: Any] = [
      "domain": params.domain.rawValue,
      "limit": params.limit as Any? ?? NSNull(),
      "query": params.query as Any? ?? NSNull()
    ]
    switch params.domain {
    case .templates:
      reply(answerTemplateCollection(query: baseArgs))
    case .keyboardCatalog:
      replyQueryExecute(baseArgs, reply: reply)
    case .callLog:
      let formatter = ISO8601DateFormatter()
      baseArgs["entries"] = callLog.records.map { record -> [String: Any] in
        [
          "at": formatter.string(from: record.at), "client": record.client,
          "peerProcess": record.peerProcess as Any? ?? NSNull(), "method": record.method, "outcome": record.outcome
        ]
      }
      replyQueryExecute(baseArgs, reply: reply)
    case .tisDiagnostics:
      let capturedArgs = baseArgs
      DispatchQueue.main.async {
        guard !cancellation.isCancelled else { return }
        let report = self.tisDiagnosticsReport()
        let currentID = report.currentSourceID
        var args = capturedArgs
        args["report"] = [
          "summary_code": report.summary.code as Any? ?? NSNull(),
          "current_source_id": currentID as Any? ?? NSNull(),
          "is_owltype_selected": currentID?.hasPrefix(OwlInstaller.inputSourcePrefix) == true,
          "installed": report.identity.installed, "bundle_id_matches": report.identity.bundleIDMatches,
          "data_root_exists": report.dataRoot.exists,
          "first_failing_layer": report.summary.firstFailingLayer?.rawValue as Any? ?? NSNull(),
          "user_message": report.summary.userMessage as Any? ?? NSNull(),
          "actionable": report.summary.actionable,
          "layers": report.layers.map { layer -> [String: Any] in
            [
              "layer": layer.layer.rawValue, "ok": layer.ok as Any? ?? NSNull(),
              "code": layer.code as Any? ?? NSNull(), "detail": layer.detail
            ]
          }
        ]
        self.replyQueryExecute(args, reply: reply)
      }
    case .pins:
      let capturedArgs = baseArgs
      DispatchQueue.main.async {
        guard !cancellation.isCancelled else { return }
        let pins = self.pinsSnapshot()
        var args = capturedArgs
        args["revision"] = pins.revision
        args["pins"] = pins.items.map { ["code": $0.code, "text": $0.text, "traditional": $0.traditional] }
        self.replyQueryExecute(args, reply: reply)
      }
    case .hostCapability:
      let capturedArgs = baseArgs
      DispatchQueue.main.async {
        guard !cancellation.isCancelled else { return }
        let fact = self.hostCapabilityFact()
        var args = capturedArgs
        args["host"] = [
          "bundle_id": fact.bundleID as Any? ?? NSNull(),
          "is_secure_input": fact.isSecureInput,
          "links_electron_framework": fact.linksElectronFramework
        ]
        self.replyQueryExecute(args, reply: reply)
      }
    }
  }

  private func executeQuery(_ args: [String: Any]) throws -> OwlJSONValue {
    let result: Wire.QueryResult = try OwlAppCore.call(["operation": "agent_rule", "rule": "query_execute", "args": args])
    return OwlJSONValue(encoding: result)
  }

  private func replyQueryExecute(_ args: [String: Any], reply: @escaping (OwlAgentBridgeReply) -> Void) {
    do { reply(.success(try executeQuery(args))) } catch {
      reply(.failure(.init(code: .internalError, message: "The query could not be completed")))
    }
  }

  func answerAct(_ params: Wire.ActParams, cancellation: OwlAgentBridgeCancellation,
                 reply: @escaping (OwlAgentBridgeReply) -> Void) {
    let planned: OwlAgentActPlanResponse = OwlAppCore.required([
      "operation": "agent_rule", "rule": "act_plan",
      "args": ["allow_config_write": OwlAgentAccessPreferences.isConfigWriteAllowed(defaults),
               "action": params.action.rawValue, "params": params.params?.mapValues(\.foundationValue) as Any? ?? NSNull()]
    ])
    if let error = planned.error { return reply(.failure(error)) }
    guard planned.valid, let plan = planned.plan else {
      return reply(.failure(.init(code: .invalidParams, message: "Invalid params", data: .init(field: planned.invalidField))))
    }
    DispatchQueue.main.async {
      guard !cancellation.isCancelled else { return }
      let outcome = self.executeActionPlan(plan)
      let result = Wire.ActResult(action: params.action, applied: outcome.applied, detail: outcome.detail)
      reply(.success(OwlJSONValue(encoding: result)))
    }
  }

  @MainActor
  private func executeActionPlan(_ plan: OwlAgentActPlanPayload) -> OwlAgentActionOutcome {
    switch plan.effect {
    case "set_input_mode":
      return applyInputMode(plan.asciiMode ?? false)
    case "set_keyboard_option":
      let write = OwlAgentKeyboardOptionWrite(
        key: plan.key ?? "", category: plan.category ?? "", boolValue: plan.boolValue,
        intValue: plan.intValue, stringValue: plan.stringValue,
        reappliesConfiguration: plan.reappliesConfiguration ?? false
      )
      return OwlAgentActionOutcome(applied: applyKeyboardOption(write), detail: plan.detail)
    case "set_app_english":
      return OwlAgentActionOutcome(applied: applyAppEnglish(plan.bundleId ?? "", plan.enabled ?? false), detail: plan.detail)
    case "pin_word":
      return applyPinWord(plan.code ?? "", plan.text ?? "", plan.traditional ?? false, true)
    case "unpin_word":
      return applyPinWord(plan.code ?? "", plan.text ?? "", plan.traditional ?? false, false)
    case "redeploy_engine":
      let applied = redeployEngine()
      return OwlAgentActionOutcome(applied: applied, detail: applied ? "redeployed" : "blocked_by_live_session")
    default:
      return OwlAgentActionOutcome(applied: false, detail: "unsupported_effect")
    }
  }

  @MainActor
  static func liveApplyInputMode(
    _ enableASCII: Bool,
    hasActiveSession: Bool? = nil,
    post: (Bool) -> Void = { NotificationCenter.default.post(name: .init("OwlSetASCIIModeNotification"), object: $0) }
  ) -> OwlAgentActionOutcome {
    let active = hasActiveSession ?? ((NSApp?.delegate as? OwlApplicationDelegate)?.runtime.activatedInputController?.engineSession != nil)
    guard active else {
      return OwlAgentActionOutcome(applied: false, detail: "no_active_session")
    }
    post(enableASCII)
    return OwlAgentActionOutcome(applied: true, detail: enableASCII ? "inputMode=english" : "inputMode=chinese")
  }

  @MainActor
  static func liveApplyKeyboardOption(
    _ write: OwlAgentKeyboardOptionWrite,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool = OwlAgentAccess.defaultApplyConfig,
    selectSchema: @MainActor (String) -> Bool = OwlAgentAccess.defaultSelectSchema
  ) -> Bool {
    switch write.category {
    case "selection": return liveApplySelectionOption(write, applyConfig: applyConfig, selectSchema: selectSchema)
    case "switch": return liveApplySwitchOption(write, applyConfig: applyConfig)
    case "fuzzy": return liveApplyFuzzyOption(write, applyConfig: applyConfig)
    case "experimental", "habit": return liveApplyAuxiliaryOption(write)
    default: return false
    }
  }

  @MainActor
  private static func defaultApplyConfig(_ mode: OwlKeyboardSettingsApplication.Mode) -> Bool {
    guard let delegate = NSApp?.delegate as? OwlApplicationDelegate else { return true }
    return (try? delegate.runtime.applyKeyboardSettings(mode).succeeded) ?? false
  }

  @MainActor
  private static func defaultSelectSchema(_ schemaID: String) -> Bool {
    guard let delegate = NSApp?.delegate as? OwlApplicationDelegate else { return true }
    var completed = false
    var succeeded = false
    delegate.selectSettingsSchema(schemaID) { result in
      completed = true
      succeeded = result
    }
    return completed ? succeeded : true
  }

  @MainActor
  private static func liveApplySelectionOption(
    _ write: OwlAgentKeyboardOptionWrite,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool,
    selectSchema: @MainActor (String) -> Bool
  ) -> Bool {
    if write.key == "pageSize" {
      guard let size = write.intValue else { return false }
      let previous = OwlKeyboardPreferences.pageSize
      OwlKeyboardPreferences.pageSize = size
      if !applyConfig(.config) {
        OwlKeyboardPreferences.pageSize = previous
        return false
      }
      return true
    }
    guard let raw = write.stringValue else { return false }
    return liveApplySchemeSelection(key: write.key, rawValue: raw, applyConfig: applyConfig, selectSchema: selectSchema)
  }

  @MainActor
  private static func applyWithRollback<T>(
    get: () -> T,
    set: (T) -> Void,
    newValue: T,
    commit: () -> Bool
  ) -> Bool {
    let previous = get()
    set(newValue)
    if !commit() {
      set(previous)
      return false
    }
    return true
  }

  @MainActor
  private static func liveApplySchemeSelection(
    key: String,
    rawValue: String,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool,
    selectSchema: @MainActor (String) -> Bool
  ) -> Bool {
    func commitSchemaAndConfig() -> Bool {
      selectSchema(OwlKeyboardPreferences.preferredSchemaID) && applyConfig(.config)
    }
    switch key {
    case "inputMethod":
      guard let method = OwlInputMethod(rawValue: rawValue) else { return false }
      return applyWithRollback(get: { OwlKeyboardPreferences.inputMethod }, set: { OwlKeyboardPreferences.inputMethod = $0 },
                               newValue: method, commit: commitSchemaAndConfig)
    case "doublePinyinScheme":
      guard let scheme = OwlDoublePinyin(rawValue: rawValue) else { return false }
      return applyWithRollback(get: { OwlKeyboardPreferences.doublePinyin }, set: { OwlKeyboardPreferences.doublePinyin = $0 },
                               newValue: scheme, commit: { OwlKeyboardPreferences.inputMethod != .doublePinyin || commitSchemaAndConfig() })
    case "wubiScheme":
      guard let scheme = OwlWubiScheme(rawValue: rawValue) else { return false }
      return applyWithRollback(get: { OwlKeyboardPreferences.wubiScheme }, set: { OwlKeyboardPreferences.wubiScheme = $0 },
                               newValue: scheme, commit: { OwlKeyboardPreferences.inputMethod != .wubi || commitSchemaAndConfig() })
    case "wubiCandidateMode":
      guard let mode = OwlWubiCandidateMode(rawValue: rawValue) else { return false }
      return applyWithRollback(get: { OwlKeyboardPreferences.wubiCandidateMode }, set: { OwlKeyboardPreferences.wubiCandidateMode = $0 },
                               newValue: mode, commit: { applyConfig(.config) })
    default:
      return false
    }
  }

  @MainActor
  private static func liveApplySwitchOption(
    _ write: OwlAgentKeyboardOptionWrite,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool
  ) -> Bool {
    guard let flag = write.boolValue,
          let toggle = OwlKeyboardSwitch.allCases.first(where: { String(describing: $0) == write.key }) else { return false }
    let previous = OwlKeyboardSettingsCatalog.live.load(toggle)
    OwlKeyboardSettingsCatalog.live.set(toggle, flag)
    if write.reappliesConfiguration, !applyConfig(.config) {
      OwlKeyboardSettingsCatalog.live.set(toggle, previous)
      return false
    }
    let delegate = NSApp?.delegate as? OwlApplicationDelegate
    if toggle == .traditionalOutput { delegate?.applyTraditionalOutputToLiveSession(flag) }
    if toggle == .defaultAsciiMode { delegate?.applyDefaultAsciiModeToLiveSession(flag) }
    if toggle == .defaultFullShape { delegate?.applyDefaultFullShapeToLiveSession(flag) }
    return true
  }

  @MainActor
  private static func liveApplyFuzzyOption(
    _ write: OwlAgentKeyboardOptionWrite,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool
  ) -> Bool {
    guard let flag = write.boolValue, write.key.hasPrefix("fuzzy.") else { return false }
    let accessors: [String: (get: () -> Bool, set: (Bool) -> Void)] = [
      "zhz": ({ OwlFuzzyPreferences.zhz }, { OwlFuzzyPreferences.zhz = $0 }),
      "chc": ({ OwlFuzzyPreferences.chc }, { OwlFuzzyPreferences.chc = $0 }),
      "shs": ({ OwlFuzzyPreferences.shs }, { OwlFuzzyPreferences.shs = $0 }),
      "nl": ({ OwlFuzzyPreferences.nl }, { OwlFuzzyPreferences.nl = $0 }),
      "rl": ({ OwlFuzzyPreferences.rl }, { OwlFuzzyPreferences.rl = $0 }),
      "fh": ({ OwlFuzzyPreferences.fh }, { OwlFuzzyPreferences.fh = $0 }),
      "anang": ({ OwlFuzzyPreferences.anang }, { OwlFuzzyPreferences.anang = $0 }),
      "eneng": ({ OwlFuzzyPreferences.eneng }, { OwlFuzzyPreferences.eneng = $0 }),
      "ining": ({ OwlFuzzyPreferences.ining }, { OwlFuzzyPreferences.ining = $0 })
    ]
    guard let pair = accessors[String(write.key.dropFirst("fuzzy.".count))] else { return false }
    let previous = pair.get()
    pair.set(flag)
    if !applyConfig(.fuzzy) {
      pair.set(previous)
      return false
    }
    return true
  }

  @MainActor
  private static func liveApplyAuxiliaryOption(_ write: OwlAgentKeyboardOptionWrite) -> Bool {
    guard let flag = write.boolValue else { return false }
    switch write.key {
    case "keyboardRerankEnabled": OwlExperimentalPreferences.keyboardRerankEnabled = flag
    case "settledRerankEnabled": OwlExperimentalPreferences.settledRerankEnabled = flag
    case "rememberAppMode": OwlAppInputMemory.shared.enabled = flag
    default: return false
    }
    return true
  }

  @MainActor
  static func liveApplyAppEnglish(
    bundleID: String,
    enabled: Bool,
    applyConfig: @MainActor (OwlKeyboardSettingsApplication.Mode) -> Bool = OwlAgentAccess.defaultApplyConfig
  ) -> Bool {
    let previous = OwlKeyboardPreferences.appEnglishBundleIDs
    var updated = previous
    updated.removeAll { $0 == bundleID }
    if enabled { updated.append(bundleID) }
    OwlKeyboardPreferences.appEnglishBundleIDs = updated.sorted()
    if !applyConfig(.config) {
      OwlKeyboardPreferences.appEnglishBundleIDs = previous
      return false
    }
    return true
  }

  @MainActor
  static func liveApplyPinWord(code: String, text: String, traditional: Bool, pin: Bool,
                               store: OwlPinnedWords = .shared) -> OwlAgentActionOutcome {
    let word = OwlPinnedWord(code: code, text: text, traditional: traditional)
    if pin {
      if store.words.contains(word) { return OwlAgentActionOutcome(applied: true, detail: "already_pinned") }
      _ = store.toggle(word)
      return OwlAgentActionOutcome(applied: true, detail: "pinned")
    }
    guard store.words.contains(word) else {
      return OwlAgentActionOutcome(applied: true, detail: "not_pinned")
    }
    store.remove(word)
    return OwlAgentActionOutcome(applied: true, detail: "unpinned")
  }
}
