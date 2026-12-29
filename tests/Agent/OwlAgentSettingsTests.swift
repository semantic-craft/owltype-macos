//
//  OwlAgentSettingsTests.swift
//  OwltypeTests
//
//  设置 → Agent 接入: the Grok Build snippets, per-template exposure and the redacted call log.
//

import XCTest
@testable import Owltype

final class OwlAgentSettingsTests: XCTestCase {
  private typealias Wire = OwlAgentBridgeProtocol

  func testTestHostRoutesTemplatesAndAgentLogToItsOwnDataRoot() throws {
    XCTAssertTrue(OwlTestStorage.isEnabled)
    XCTAssertTrue(OwlApp.userDir.path.hasPrefix(OwlTestStorage.root.path + "/"))
    XCTAssertEqual(OwlAgentBridge.defaultSocketURL.deletingLastPathComponent(),
                   OwlApp.userDir.appendingPathComponent("AgentBridge", isDirectory: true))
    let entry = OwlTemplateEntry(title: "isolated acceptance", body: "synthetic")
    let original = OwlTemplateStore.mode() == .empty ? OwlTemplateLibrary(entries: []) : try OwlTemplateStore.load()
    defer { try? OwlTemplateStore.save(original) }
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry]))
    XCTAssertEqual(try OwlTemplateStore.load().entries.map(\.id), [entry.id])
  }

  func testDefaultAgentSwitchAndServiceUseIsolatedPreferences() throws {
    XCTAssertTrue(OwlTestStorage.isEnabled)
    let isolated = OwlDefaults.standard
    let key = OwlAgentAccessPreferences.enabledKey
    let previous = isolated.object(forKey: key)
    let domain = try XCTUnwrap(Bundle.main.bundleIdentifier)
    let dailyBefore = UserDefaults.standard.persistentDomain(forName: domain) ?? [:]
    defer {
      if let previous { isolated.set(previous, forKey: key) } else { isolated.removeObject(forKey: key) }
    }
    // Prove the read path first: a regression must fail without writing the daily domain.
    for enabled in [false, true] {
      isolated.set(enabled, forKey: key)
      guard OwlAgentAccessPreferences.isEnabled() == enabled else {
        XCTFail("Default Agent preference read escaped the isolated suite; no default write attempted")
        return
      }
    }
    let log = OwlAgentCallLog(fileURL: nil)
    let access = OwlAgentAccess(callLog: log)
    access.loadLibrary = { OwlTemplateLibrary() }
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"),
                                      agentClient: nil, processID: 1)
    for enabled in [false, true, false] {
      log.clear()
      OwlAgentAccessPreferences.setEnabled(enabled)
      XCTAssertEqual(isolated.bool(forKey: key), enabled)
      XCTAssertEqual(OwlAgentAccessPreferences.isEnabled(), enabled)
      access.handle(.templatesList, from: client, cancellation: OwlAgentBridgeCancellation()) { _ in }
      XCTAssertEqual(log.records.last?.outcome, enabled ? "ok" : "agent_access_disabled")
      let dailyAfter = UserDefaults.standard.persistentDomain(forName: domain) ?? [:]
      XCTAssertTrue(NSDictionary(dictionary: dailyBefore).isEqual(to: dailyAfter), "Daily preferences changed")
    }
    print("OWL_AGENT_ISOLATION_SUITE=" + OwlDefaults.testSuiteName)
  }

  func testGrokSnippetsPointAtTheBundledHelper() {
    let path = "/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp"
    let config = OwlAgentSettings.cliConfig(helperPath: path)
    XCTAssertEqual(config.agyCommand,
                   "agy mcp add owltype '/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp'")
    XCTAssertEqual(config.grokCommand,
                   "grok mcp add owltype '/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp'")
    XCTAssertEqual(config.grokConfig, """
      [mcp_servers.owltype]
      command = "/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp"
      tool_timeout_sec = 610
      """)
    XCTAssertEqual(config.cliInstallUserCommand,
                   "'/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp' install-cli")
    XCTAssertEqual(config.cliInstallSystemCommand,
                   "sudo ln -sf '/Library/Input Methods/Owltype.app/Contents/Helpers/owltype-mcp' /usr/local/bin/owltype")
    let quoted = OwlAgentSettings.cliConfig(helperPath: "/tmp/it's/owltype-mcp")
    XCTAssertEqual(quoted.agyCommand, #"agy mcp add owltype '/tmp/it'\''s/owltype-mcp'"#)
    XCTAssertEqual(quoted.cliInstallUserCommand, #"'/tmp/it'\''s/owltype-mcp' install-cli"#)
    XCTAssertEqual(quoted.cliInstallSystemCommand, #"sudo ln -sf '/tmp/it'\''s/owltype-mcp' /usr/local/bin/owltype"#)
    XCTAssertGreaterThan(610 * 1000, 600_000,
                         "Grok must outwait the longest confirmation window")
    let bundle = Bundle(url: URL(fileURLWithPath: "/Library/Input Methods/Owltype.app")) ?? .main
    XCTAssertTrue(OwlAgentSettings.helperPath(bundle: bundle).hasSuffix("Owltype.app/Contents/Helpers/owltype-mcp"))
  }

  func testExposureIsSavedPerTemplateAgainstTheLibraryRead() throws {
    let first = OwlTemplateEntry(title: "签名", body: "此致")
    let second = OwlTemplateEntry(title: "问候", body: "你好")
    var pending = OwlTemplateEntry(title: "导入", body: "x")
    pending.reviewState = .pending
    let library = OwlTemplateLibrary(entries: [first, second, pending])
    XCTAssertEqual(OwlAgentSettings.listedTemplates(library).map(\.id).sorted { $0.uuidString < $1.uuidString },
                   [first.id, second.id].sorted { $0.uuidString < $1.uuidString }, "pending imports are not offered")

    var saved: [(OwlTemplateLibrary, OwlTemplateLibrary)] = []
    let next = try OwlAgentSettings.setExposed(true, id: second.id, in: library) { saved.append(($0, $1)) }
    XCTAssertEqual(next.entries.map(\.isExposedToAgents), [false, true, false])
    XCTAssertEqual(saved.count, 1)
    XCTAssertEqual(saved[0].0, next)
    XCTAssertEqual(saved[0].1, library, "saved against the library the page read")

    struct Changed: Error {}
    XCTAssertThrowsError(try OwlAgentSettings.setExposed(false, id: second.id, in: next) { _, _ in throw Changed() })
  }

  private func waitForPersist(on log: OwlAgentCallLog, expectedCount: Int, work: () -> Void) {
    let persisted = expectation(description: "agent call log persisted")
    persisted.expectedFulfillmentCount = expectedCount
    let token = NotificationCenter.default.addObserver(
      forName: OwlAgentCallLog.didChange, object: log, queue: .main
    ) { _ in
      persisted.fulfill()
    }
    defer { NotificationCenter.default.removeObserver(token) }
    work()
    log.flush()
    wait(for: [persisted], timeout: 5)
  }

  func testOutcomeTitlesPreserveUnknownCodes() {
    XCTAssertEqual(OwlAgentSettings.outcomeTitle("delivered"), "已写入")
    XCTAssertEqual(OwlAgentSettings.outcomeTitle("custom"), "custom")
  }

  func testCallLogKeepsOnlyWhoWhatAndHowItEnded() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("owl-agent-log-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: directory) }
    let file = directory.appendingPathComponent("calls.json")
    let log = OwlAgentCallLog(fileURL: file)
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"),
                                      agentClient: .init(name: "grok", version: "1.0.70"), processID: 1)
    let secret = "今天的发版改到下午三点"
    let deliver = Wire.Call.deliverText(.init(requestId: "r-1", text: secret, timeoutMs: nil))
    let delivered = try JSONDecoder().decode(
      Wire.DeliverResult.self,
      from: Data(#"{"requestId":"r-1","status":"delivered","verified":false,"replayed":false}"#.utf8)
    )
    waitForPersist(on: log, expectedCount: 3) {
      log.record(deliver, from: client, reply: .success(OwlJSONValue(encoding: delivered)), at: Date(timeIntervalSince1970: 1))
      log.record(.templateGet(.init(id: UUID().uuidString)), from: client,
                 reply: .failure(.init(code: .templateNotFound, message: "Template not found")), at: Date(timeIntervalSince1970: 2))
      log.record(.owltypeStatus, from: OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1),
                 reply: .success(.object([:])), at: Date(timeIntervalSince1970: 3))
    }

    XCTAssertEqual(log.records.map(\.method), ["owltype_status", "template_get", "deliver_text"], "newest first")
    XCTAssertEqual(log.records.map(\.outcome), ["ok", "template_not_found", "delivered"])
    XCTAssertEqual(log.records.map(\.client), ["owltype-mcp 0.1.0", "grok 1.0.70", "grok 1.0.70"])
    let stored = try String(contentsOf: file, encoding: .utf8)
    XCTAssertFalse(stored.contains(secret), "delivered text is never logged")
    XCTAssertFalse(stored.contains("r-1"), "request ids are not logged")
    let mode = try XCTUnwrap(FileManager.default.attributesOfItem(atPath: file.path)[.posixPermissions] as? Int)
    XCTAssertEqual(mode & 0o777, 0o600)
    XCTAssertEqual(OwlAgentCallLog(fileURL: file).records, log.records, "read back after a restart")

    waitForPersist(on: log, expectedCount: OwlAgentCallLog.limit + 5) {
      for index in 0..<(OwlAgentCallLog.limit + 5) {
        log.record(.owltypeStatus, from: client, reply: .success(.object([:])), at: Date(timeIntervalSince1970: Double(10 + index)))
      }
    }
    XCTAssertEqual(log.records.count, OwlAgentCallLog.limit)
    XCTAssertEqual(log.records.last?.at, Date(timeIntervalSince1970: 15))
    XCTAssertEqual(OwlAgentCallLog(fileURL: file).records, log.records)
    waitForPersist(on: log, expectedCount: 1) {
      log.clear()
    }
    XCTAssertEqual(OwlAgentCallLog(fileURL: file).records, [])
  }

  func testConcurrentRecordsAndClearLeaveTheDiskMatchingMemory() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("owl-agent-log-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: directory) }
    let file = directory.appendingPathComponent("calls.json")
    let log = OwlAgentCallLog(fileURL: file)
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    for _ in 0..<20 {
      waitForPersist(on: log, expectedCount: 40) {
        DispatchQueue.concurrentPerform(iterations: 40) { index in
          if index == 20 { log.clear() } else { log.record(.owltypeStatus, from: client, reply: .success(.object([:]))) }
        }
      }
      XCTAssertEqual(OwlAgentCallLog(fileURL: file).records.count, log.records.count, "the last write on disk is the latest state")
    }
  }

  func testAccessRecordsEachAnsweredCall() {
    let defaults = makeIsolatedDefaults(prefix: "OwlAgentSettingsTests")
    let log = OwlAgentCallLog(fileURL: nil)
    let access = OwlAgentAccess(defaults: defaults, callLog: log)
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"),
                                      agentClient: .init(name: "grok", version: "1.0.70"), processID: 1)
    var answered = 0
    access.handle(.templatesList, from: client, cancellation: OwlAgentBridgeCancellation()) { _ in answered += 1 }
    XCTAssertEqual(answered, 1)
    XCTAssertEqual(log.records.map(\.outcome), ["agent_access_disabled"], "refused calls are recorded too")
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    access.loadLibrary = { OwlTemplateLibrary() }
    access.handle(.templatesList, from: client, cancellation: OwlAgentBridgeCancellation()) { _ in answered += 1 }
    XCTAssertEqual(log.records.map(\.outcome), ["ok", "agent_access_disabled"])
    XCTAssertEqual(log.records.first?.method, "templates_list")
  }

  func testAllowConfigWriteDefaultsOffAndStaysIsolated() throws {
    XCTAssertTrue(OwlTestStorage.isEnabled)
    let isolated = OwlDefaults.standard
    let key = OwlAgentAccessPreferences.allowConfigWriteKey
    let previous = isolated.object(forKey: key)
    let domain = try XCTUnwrap(Bundle.main.bundleIdentifier)
    let dailyBefore = UserDefaults.standard.persistentDomain(forName: domain) ?? [:]
    defer {
      if let previous { isolated.set(previous, forKey: key) } else { isolated.removeObject(forKey: key) }
    }
    isolated.removeObject(forKey: key)
    XCTAssertFalse(OwlAgentAccessPreferences.isConfigWriteAllowed())
    OwlAgentAccessPreferences.setConfigWriteAllowed(true)
    XCTAssertTrue(OwlAgentAccessPreferences.isConfigWriteAllowed())
    OwlAgentAccessPreferences.setConfigWriteAllowed(false)
    XCTAssertFalse(OwlAgentAccessPreferences.isConfigWriteAllowed())
    let dailyAfter = UserDefaults.standard.persistentDomain(forName: domain) ?? [:]
    XCTAssertTrue(NSDictionary(dictionary: dailyBefore).isEqual(to: dailyAfter), "Daily preferences changed")
  }

  func testCallLogDecodesLegacyFilesAndRecordsPeerProcessProvenance() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent("owl-agent-log-legacy-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: directory) }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let file = directory.appendingPathComponent("calls.json")
    let legacyJSON = #"[{"at":"2026-10-30T10:00:00Z","client":"grok 1.0.70","method":"owltype_status","outcome":"ok"}]"#
    try Data(legacyJSON.utf8).write(to: file)

    let log = OwlAgentCallLog(fileURL: file)
    XCTAssertEqual(log.records.count, 1)
    XCTAssertNil(log.records[0].peerProcess)
    XCTAssertEqual(log.records[0].client, "grok 1.0.70")

    let spoofed = OwlAgentBridgeClient(
      helper: .init(name: "owltype-mcp", version: "0.1.0"),
      agentClient: .init(name: "spoofed\r\nclient", version: "2.0\t\u{7F}"),
      processID: 42,
      peerProcess: "Terminal"
    )
    waitForPersist(on: log, expectedCount: 1) {
      log.record(.owltypeAct(.init(action: .redeployEngine, params: nil)), from: spoofed,
                 reply: .failure(.init(code: .capabilityDisabled, message: "disabled")),
                 at: Date(timeIntervalSince1970: 1_765_706_400))
    }
    XCTAssertEqual(log.records.count, 2)
    XCTAssertEqual(log.records[0].client, "spoofed client 2.0 (Terminal)")
    XCTAssertEqual(log.records[0].peerProcess, "Terminal")
    XCTAssertEqual(log.records[0].outcome, "capability_disabled")
    XCTAssertNil(log.records[1].peerProcess)
    XCTAssertEqual(OwlAgentCallLog(fileURL: file).records, log.records)
  }

  func testInstallUserCLIIsIdempotentAndProtectsConflicts() throws {
    XCTAssertTrue(OwlTestStorage.isEnabled)
    XCTAssertTrue(OwlAgentSettings.defaultUserCLIBinDirectory().path.hasPrefix(OwlApp.userDir.path + "/"))

    let root = FileManager.default.temporaryDirectory
      .appendingPathComponent("owl-cli-install-\(UUID().uuidString)", isDirectory: true)
    defer { try? FileManager.default.removeItem(at: root) }
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)

    let helperURL = root.appendingPathComponent("owltype-mcp")
    try Data("#!/bin/sh\n".utf8).write(to: helperURL)
    let binDir = root.appendingPathComponent("nested/bin", isDirectory: true)

    let missingHelper = root.appendingPathComponent("missing-helper").path
    XCTAssertThrowsError(try OwlAgentSettings.installUserCLI(helperPath: missingHelper, binDirectory: binDir)) { error in
      XCTAssertEqual(error as? OwlAgentSettings.CLIInstallError, .helperMissing(missingHelper))
    }

    let first = try OwlAgentSettings.installUserCLI(
      helperPath: helperURL.path,
      binDirectory: binDir,
      pathEnvironment: "/usr/bin:/bin"
    )
    XCTAssertFalse(first.alreadyLinked)
    XCTAssertFalse(first.onPath)
    XCTAssertTrue(OwlAgentSettings.isUserCLIInstalled(helperPath: helperURL.path, binDirectory: binDir))

    let second = try OwlAgentSettings.installUserCLI(
      helperPath: helperURL.path,
      binDirectory: binDir,
      pathEnvironment: "\(binDir.path):/usr/bin"
    )
    XCTAssertTrue(second.alreadyLinked)
    XCTAssertTrue(second.onPath)

    let conflictDir = root.appendingPathComponent("conflict", isDirectory: true)
    try FileManager.default.createDirectory(at: conflictDir, withIntermediateDirectories: true)
    let regularFile = conflictDir.appendingPathComponent("owltype")
    try Data("keep".utf8).write(to: regularFile)
    XCTAssertThrowsError(try OwlAgentSettings.installUserCLI(helperPath: helperURL.path, binDirectory: conflictDir)) { error in
      XCTAssertEqual(error as? OwlAgentSettings.CLIInstallError, .conflictExistingFile(regularFile.path))
    }
    XCTAssertEqual(try Data(contentsOf: regularFile), Data("keep".utf8))

    let staleDir = root.appendingPathComponent("stale", isDirectory: true)
    try FileManager.default.createDirectory(at: staleDir, withIntermediateDirectories: true)
    try FileManager.default.createSymbolicLink(
      atPath: staleDir.appendingPathComponent("owltype").path,
      withDestinationPath: "/nonexistent/Contents/Helpers/owltype-mcp"
    )
    let replaced = try OwlAgentSettings.installUserCLI(helperPath: helperURL.path, binDirectory: staleDir)
    XCTAssertFalse(replaced.alreadyLinked)
    XCTAssertTrue(OwlAgentSettings.isUserCLIInstalled(helperPath: helperURL.path, binDirectory: staleDir))
  }

  func testBridgeStatusValueReflectsEnabledAndLiveState() {
    XCTAssertEqual(OwlAgentSettings.bridgeStatusValue(enabled: false, isIsolatedTestMode: true, isLiveBridgeRunning: true), "disabled")
    XCTAssertEqual(OwlAgentSettings.bridgeStatusValue(enabled: true, isIsolatedTestMode: true, isLiveBridgeRunning: false), "listening")
    XCTAssertEqual(OwlAgentSettings.bridgeStatusValue(enabled: true, isIsolatedTestMode: false, isLiveBridgeRunning: false), "disabled")
    XCTAssertEqual(OwlAgentSettings.bridgeStatusValue(enabled: true, isIsolatedTestMode: false, isLiveBridgeRunning: true), "listening")
  }
}
