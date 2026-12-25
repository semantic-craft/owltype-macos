import AppKit
import Darwin
import Foundation
import os
import SwiftUI
import XCTest
@testable import Owltype

@MainActor
final class OwlTemplateCloudSyncTests: XCTestCase {
  private var tempRoot: URL!
  private var dataDirA: URL!
  private var dataDirB: URL!
  private var replicasDir: URL!

  private let deviceA = UUID(uuidString: "11111111-1111-4111-8111-111111111111")!
  private let deviceB = UUID(uuidString: "22222222-2222-4222-8222-222222222222")!

  override func setUpWithError() throws {
    tempRoot = FileManager.default.temporaryDirectory
      .appendingPathComponent("OwlTemplateCloudSyncTests-\(UUID().uuidString)", isDirectory: true)
    dataDirA = tempRoot.appendingPathComponent("macA", isDirectory: true)
    dataDirB = tempRoot.appendingPathComponent("macB", isDirectory: true)
    replicasDir = tempRoot.appendingPathComponent("replicas", isDirectory: true)
    try FileManager.default.createDirectory(at: dataDirA, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: dataDirB, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: replicasDir, withIntermediateDirectories: true)
  }

  override func tearDownWithError() throws {
    try? FileManager.default.removeItem(at: tempRoot)
  }

  private final class FakeClock: @unchecked Sendable {
    private let lock: OSAllocatedUnfairLock<UInt64>
    init(_ initial: UInt64) { lock = OSAllocatedUnfairLock(initialState: initial) }
    func now() -> UInt64 { lock.withLock { $0 } }
    func advance(by delta: UInt64 = 1_000) { lock.withLock { $0 += delta } }
    func set(_ value: UInt64) { lock.withLock { $0 = value } }
  }

  private func makeSync(
    dataDir: URL,
    deviceID: UUID,
    deviceName: String,
    clock: FakeClock,
    replicasDir: URL? = nil,
    cloudDocsRoot: URL? = nil,
    debounceInterval: TimeInterval = 0.1,
    pollInterval: TimeInterval = 3600.0,
    onRemoteLibraryApplied: @escaping @Sendable () -> Void = {}
  ) -> OwlTemplateCloudSync {
    OwlTemplateCloudSync(
      dataDir: dataDir,
      replicasDir: replicasDir ?? self.replicasDir,
      cloudDocsRoot: cloudDocsRoot,
      defaults: makeIsolatedDefaults(prefix: "CloudSync-\(deviceName)"),
      clock: { clock.now() },
      deviceNameProvider: { deviceName },
      deviceIDOverride: deviceID,
      debounceInterval: debounceInterval,
      pollInterval: pollInterval,
      onRemoteLibraryApplied: onRemoteLibraryApplied
    )
  }

  private func makeAutomaticEntry(
    id: UUID = UUID(),
    title: String,
    body: String,
    trigger: String
  ) -> OwlTemplateEntry {
    var entry = OwlTemplateEntry(id: id, title: title, body: body)
    entry.trigger = trigger
    entry.invocationMode = .automatic
    entry.expansionMode = .immediate
    return entry
  }

  private func pumpMainRunLoop(seconds: TimeInterval = 0.1) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
  }

  private func fileStat(_ url: URL) throws -> (inode: UInt64, mtimeSec: Int, mtimeNsec: Int) {
    var info = stat()
    XCTAssertEqual(stat(url.path, &info), 0, "Expected file to exist at \(url.path)")
    return (info.st_ino, info.st_mtimespec.tv_sec, info.st_mtimespec.tv_nsec)
  }

  // MARK: - S1: Dual-Mac bidirectional sync

  func testS1DualMacBidirectionalSync() throws {
    let clock = FakeClock(1_735_000_000_000)
    let entryA = makeAutomaticEntry(title: "Alpha", body: "Body A", trigger: ";alpha")
    let entryB = makeAutomaticEntry(title: "Beta", body: "Body B", trigger: ";beta")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryA]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryB]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    let firstA = syncA.reconcileNow()
    XCTAssertTrue(firstA.replicaWritten)
    XCTAssertEqual(firstA.deviceID, deviceA.uuidString)

    clock.advance()
    let firstB = syncB.reconcileNow()
    XCTAssertTrue(firstB.localLibraryChanged)
    XCTAssertTrue(firstB.replicaWritten)

    clock.advance()
    let secondA = syncA.reconcileNow()
    XCTAssertTrue(secondA.localLibraryChanged)
    XCTAssertTrue(secondA.replicaWritten)

    let libA = try OwlTemplateStore.load(dataDir: dataDirA)
    let libB = try OwlTemplateStore.load(dataDir: dataDirB)
    XCTAssertEqual(Set(libA.entries.map(\.id)), Set([entryA.id, entryB.id]))
    XCTAssertEqual(Set(libB.entries.map(\.id)), Set([entryA.id, entryB.id]))

    let replicaFiles = try FileManager.default.contentsOfDirectory(atPath: replicasDir.path)
      .filter { $0.hasSuffix(".json") }
      .sorted()
    XCTAssertEqual(replicaFiles, ["\(deviceA.uuidString).json", "\(deviceB.uuidString).json"].sorted())
  }

  // MARK: - S2: Edit & delete propagation

  func testS2EditAndDeletePropagation() throws {
    let clock = FakeClock(1_735_000_000_000)
    var entryA = makeAutomaticEntry(title: "Alpha", body: "Original A", trigger: ";alpha")
    let entryB = makeAutomaticEntry(title: "Beta", body: "Original B", trigger: ";beta")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryA]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryB]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()

    // Edit entryA on Mac A -> propagates to Mac B.
    let currentA = try OwlTemplateStore.load(dataDir: dataDirA)
    entryA.body = "Edited on Mac A"
    let updatedEntriesA = currentA.entries.map { $0.id == entryA.id ? entryA : $0 }
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: updatedEntriesA), dataDir: dataDirA, expectedLibrary: currentA)

    clock.set(UInt64(Date().timeIntervalSince1970 * 1000) + 10_000)
    XCTAssertTrue(syncA.reconcileNow().replicaWritten)
    clock.advance()
    let applyEditB = syncB.reconcileNow()
    XCTAssertTrue(applyEditB.localLibraryChanged)
    XCTAssertEqual(
      try OwlTemplateStore.load(dataDir: dataDirB).entries.first { $0.id == entryA.id }?.body,
      "Edited on Mac A"
    )

    // Delete entryB on Mac B -> removes from Mac A.
    let currentB = try OwlTemplateStore.load(dataDir: dataDirB)
    _ = try OwlTemplateStore.delete(id: entryB.id, expected: currentB, dataDir: dataDirB)

    clock.advance(by: 10_000)
    XCTAssertTrue(syncB.reconcileNow().replicaWritten)
    clock.advance()
    let applyDeleteA = syncA.reconcileNow()
    XCTAssertTrue(applyDeleteA.localLibraryChanged)
    let finalA = try OwlTemplateStore.load(dataDir: dataDirA)
    XCTAssertEqual(finalA.entries.map(\.id), [entryA.id])
    XCTAssertEqual(finalA.entries.first?.body, "Edited on Mac A")
  }

  // MARK: - S3: First-sync diverged starter packs (Karios & Helios)

  func testS3FirstSyncDivergedStarterPacksConvergeWithoutDuplicates() throws {
    let clock = FakeClock(1_735_000_000_000)
    let editorA = OwlTemplateEditorModel(
      dataDir: dataDirA,
      defaults: makeIsolatedDefaults(prefix: "StarterA"),
      automaticRuntime: OwlAutomaticExpansionRuntime()
    )
    let editorB = OwlTemplateEditorModel(
      dataDir: dataDirB,
      defaults: makeIsolatedDefaults(prefix: "StarterB"),
      automaticRuntime: OwlAutomaticExpansionRuntime()
    )
    XCTAssertTrue(editorA.installStarterPack())
    XCTAssertTrue(editorB.installStarterPack())

    let idsBeforeA = Set(try OwlTemplateStore.load(dataDir: dataDirA).entries.map(\.id))
    let idsBeforeB = Set(try OwlTemplateStore.load(dataDir: dataDirB).entries.map(\.id))
    XCTAssertEqual(idsBeforeA.count, 3)
    XCTAssertEqual(idsBeforeB.count, 3)
    XCTAssertTrue(idsBeforeA.isDisjoint(with: idsBeforeB))

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    _ = syncA.reconcileNow()
    clock.advance()
    let mergeB = syncB.reconcileNow()
    XCTAssertEqual(mergeB.summary.deduplicatedCount, 3)
    XCTAssertEqual(mergeB.summary.triggerConflictsDemoted, 0)
    XCTAssertTrue(mergeB.warnings.isEmpty)

    clock.advance()
    let mergeA = syncA.reconcileNow()
    XCTAssertEqual(mergeA.summary.triggerConflictsDemoted, 0)
    XCTAssertTrue(mergeA.warnings.isEmpty)

    let finalA = try OwlTemplateStore.load(dataDir: dataDirA)
    let finalB = try OwlTemplateStore.load(dataDir: dataDirB)
    XCTAssertEqual(finalA.entries.count, 3)
    XCTAssertEqual(finalB.entries.count, 3)
    XCTAssertEqual(Set(finalA.entries.map(\.id)), Set(finalB.entries.map(\.id)))
    XCTAssertEqual(Set(finalA.entries.compactMap(\.trigger)), [";today", ";clip", ";brainstorm"])
    XCTAssertTrue(finalA.entries.allSatisfy { $0.invocationMode == .automatic })
    XCTAssertTrue(finalB.entries.allSatisfy { $0.invocationMode == .automatic })
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: dataDirA), .unified)
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: dataDirB), .unified)

    // Converged fixed point: no more writes.
    clock.advance()
    let noopA = syncA.reconcileNow()
    let noopB = syncB.reconcileNow()
    XCTAssertFalse(noopA.localLibraryChanged)
    XCTAssertFalse(noopA.replicaWritten)
    XCTAssertFalse(noopB.localLibraryChanged)
    XCTAssertFalse(noopB.replicaWritten)
  }

  // MARK: - S4: Offline trigger collision across 2 Macs

  func testS4OfflineTriggerCollisionDemotesLoserPreservingContent() throws {
    let clockA = FakeClock(1_735_000_001_000)
    let clockB = FakeClock(1_735_000_005_000)
    let entryA = makeAutomaticEntry(title: "旧触发词", body: "来自 Karios 的正文", trigger: ";dup")
    let entryB = makeAutomaticEntry(title: "新触发词", body: "来自 Helios 的正文", trigger: ";dup")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryA]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryB]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clockA)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clockB)

    _ = syncA.reconcileNow()
    let mergeB = syncB.reconcileNow()
    XCTAssertEqual(mergeB.summary.triggerConflictsDemoted, 1)
    if case .warning(_, let details, _) = mergeB.state {
      XCTAssertFalse(details.isEmpty)
    } else {
      XCTFail("Expected warning state after trigger conflict demotion, got \(mergeB.state)")
    }

    clockA.set(1_735_000_010_000)
    _ = syncA.reconcileNow()

    let libA = try OwlTemplateStore.load(dataDir: dataDirA)
    let libB = try OwlTemplateStore.load(dataDir: dataDirB)
    XCTAssertEqual(libA.entries.count, 2)
    XCTAssertEqual(libB.entries.count, 2)
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: dataDirA), .unified)
    XCTAssertEqual(OwlTemplateStore.mode(dataDir: dataDirB), .unified)

    for library in [libA, libB] {
      let byID = Dictionary(uniqueKeysWithValues: library.entries.map { ($0.id, $0) })
      XCTAssertEqual(byID[entryB.id]?.invocationMode, .automatic)
      XCTAssertEqual(byID[entryB.id]?.trigger, ";dup")
      XCTAssertEqual(byID[entryA.id]?.invocationMode, .searchOnly)
      XCTAssertEqual(byID[entryA.id]?.trigger, ";dup")
      XCTAssertEqual(byID[entryA.id]?.body, "来自 Karios 的正文")
    }
  }

  // MARK: - S5: Corrupt / partial remote replica resilience

  func testS5CorruptAndInvalidUTF8RemoteReplicasSkippedWithWarning() throws {
    let clock = FakeClock(1_735_000_000_000)
    let localEntry = makeAutomaticEntry(title: "本地保留", body: "完整内容", trigger: ";keep")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [localEntry]), dataDir: dataDirA)

    try Data("{broken json".utf8).write(to: replicasDir.appendingPathComponent("AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA.json"))
    try Data([0xFF, 0xFE, 0x80, 0x81]).write(to: replicasDir.appendingPathComponent("BBBBBBBB-BBBB-4BBB-8BBB-BBBBBBBBBBBB.json"))

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let result = syncA.reconcileNow()

    XCTAssertEqual(result.summary.remoteReplicasSkipped, 2)
    XCTAssertEqual(result.warnings.count, 2)
    if case .warning(let summary, let details, _) = result.state {
      XCTAssertTrue(summary.contains("2"))
      XCTAssertEqual(details.count, 2)
    } else {
      XCTFail("Expected warning state for corrupt replicas, got \(result.state)")
    }
    let loaded = try OwlTemplateStore.load(dataDir: dataDirA)
    XCTAssertEqual(loaded.entries, [localEntry])
  }

  // MARK: - S6: .icloud evicted placeholder handling

  func testS6EvictedICloudPlaceholderReportsPendingThenMerges() throws {
    let clock = FakeClock(1_735_000_000_000)
    let localEntry = makeAutomaticEntry(title: "本地", body: "本地正文", trigger: ";local")
    let remoteEntry = makeAutomaticEntry(title: "远端", body: "远端正文", trigger: ";remote")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [localEntry]), dataDir: dataDirA)

    let placeholderURL = replicasDir.appendingPathComponent(".\(deviceB.uuidString).json.icloud")
    try Data("evicted placeholder".utf8).write(to: placeholderURL)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let pendingResult = syncA.reconcileNow()
    XCTAssertEqual(pendingResult.evictedPlaceholderCount, 1)
    XCTAssertEqual(pendingResult.summary.remoteReplicasSkipped, 0)
    if case .pendingDownload(let count, _) = pendingResult.state {
      XCTAssertEqual(count, 1)
    } else {
      XCTFail("Expected pendingDownload state, got \(pendingResult.state)")
    }

    // Materialize remote replica by removing placeholder and producing Mac B's replica.
    try FileManager.default.removeItem(at: placeholderURL)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [remoteEntry]), dataDir: dataDirB)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    clock.advance()
    _ = syncB.reconcileNow()

    clock.advance()
    let mergedResult = syncA.reconcileNow()
    XCTAssertEqual(mergedResult.evictedPlaceholderCount, 0)
    XCTAssertTrue(mergedResult.localLibraryChanged)
    if case .synced = mergedResult.state {
      // Expected.
    } else {
      XCTFail("Expected synced state after materialization, got \(mergedResult.state)")
    }
    let finalIDs = Set(try OwlTemplateStore.load(dataDir: dataDirA).entries.map(\.id))
    XCTAssertEqual(finalIDs, Set([localEntry.id, remoteEntry.id]))
  }

  // MARK: - S7: Zero write storm

  func testS7ZeroWriteStormOnConvergedState() throws {
    let clock = FakeClock(1_735_000_000_000)
    let entryA = makeAutomaticEntry(title: "稳定条目", body: "内容不变", trigger: ";stable")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryA]), dataDir: dataDirA)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()

    let libraryURL = dataDirA.appendingPathComponent(OwlTemplateStore.fileName)
    let stateURL = dataDirA.appendingPathComponent("owl_template_sync_state.json")
    let replicaURL = replicasDir.appendingPathComponent("\(deviceA.uuidString).json")

    let beforeLibrary = try fileStat(libraryURL)
    let beforeState = try fileStat(stateURL)
    let beforeReplica = try fileStat(replicaURL)

    Thread.sleep(forTimeInterval: 0.05)
    clock.advance(by: 5_000)
    let repeat1 = syncA.reconcileNow()
    clock.advance(by: 5_000)
    let repeat2 = syncA.reconcileNow()

    XCTAssertFalse(repeat1.localLibraryChanged)
    XCTAssertFalse(repeat1.localStateChanged)
    XCTAssertFalse(repeat1.replicaWritten)
    XCTAssertFalse(repeat2.localLibraryChanged)
    XCTAssertFalse(repeat2.localStateChanged)
    XCTAssertFalse(repeat2.replicaWritten)

    let afterLibrary = try fileStat(libraryURL)
    let afterState = try fileStat(stateURL)
    let afterReplica = try fileStat(replicaURL)

    XCTAssertEqual(beforeLibrary.inode, afterLibrary.inode)
    XCTAssertEqual(beforeLibrary.mtimeSec, afterLibrary.mtimeSec)
    XCTAssertEqual(beforeLibrary.mtimeNsec, afterLibrary.mtimeNsec)
    XCTAssertEqual(beforeState.inode, afterState.inode)
    XCTAssertEqual(beforeState.mtimeSec, afterState.mtimeSec)
    XCTAssertEqual(beforeState.mtimeNsec, afterState.mtimeNsec)
    XCTAssertEqual(beforeReplica.inode, afterReplica.inode)
    XCTAssertEqual(beforeReplica.mtimeSec, afterReplica.mtimeSec)
    XCTAssertEqual(beforeReplica.mtimeNsec, afterReplica.mtimeNsec)
  }

  // MARK: - S8: exposedToAgents isolation across 2 Macs

  func testS8ExposedToAgentsRemainsMachineLocal() throws {
    let clock = FakeClock(1_735_000_000_000)
    var entry = makeAutomaticEntry(title: "Agent 条目", body: "初始正文", trigger: ";agent1")
    entry.isExposedToAgents = true
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry]), dataDir: dataDirA)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    _ = syncA.reconcileNow()
    let rawReplicaA = try String(contentsOf: replicasDir.appendingPathComponent("\(deviceA.uuidString).json"), encoding: .utf8)
    XCTAssertFalse(rawReplicaA.contains("exposedToAgents"), "Cloud replica must strip exposedToAgents")

    clock.advance()
    _ = syncB.reconcileNow()
    let loadedOnB = try XCTUnwrap(try OwlTemplateStore.load(dataDir: dataDirB).entries.first { $0.id == entry.id })
    XCTAssertNil(loadedOnB.exposedToAgents)
    XCTAssertFalse(loadedOnB.isExposedToAgents)

    // Remote update from B preserves A's local exposedToAgents == true.
    var editedOnB = loadedOnB
    editedOnB.body = "Helios 修改后的正文"
    let libBeforeB = try OwlTemplateStore.load(dataDir: dataDirB)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [editedOnB]), dataDir: dataDirB, expectedLibrary: libBeforeB)

    clock.set(UInt64(Date().timeIntervalSince1970 * 1000) + 10_000)
    _ = syncB.reconcileNow()
    clock.advance()
    let mergedOnA = syncA.reconcileNow()
    XCTAssertTrue(mergedOnA.localLibraryChanged)
    let loadedOnA = try XCTUnwrap(try OwlTemplateStore.load(dataDir: dataDirA).entries.first { $0.id == entry.id })
    XCTAssertEqual(loadedOnA.body, "Helios 修改后的正文")
    XCTAssertTrue(loadedOnA.isExposedToAgents)

    // Toggling exposedToAgents locally on Mac A does not trigger cloud replica rewrite.
    var unexposedOnA = loadedOnA
    unexposedOnA.isExposedToAgents = false
    let libBeforeToggle = try OwlTemplateStore.load(dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [unexposedOnA]), dataDir: dataDirA, expectedLibrary: libBeforeToggle)
    clock.advance(by: 10_000)
    let afterToggle = syncA.reconcileNow()
    XCTAssertFalse(afterToggle.replicaWritten)
  }

  // MARK: - S9: CloudDocs missing root guard

  func testS9MissingCloudDocsRootUnavailableWithoutCreatingDirectory() {
    let clock = FakeClock(1_735_000_000_000)
    let missingRoot = tempRoot.appendingPathComponent("MissingCloudDocs", isDirectory: true)
    let nestedReplicas = missingRoot.appendingPathComponent("Apps/Owltype/templates/replicas", isDirectory: true)
    let sync = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      replicasDir: nestedReplicas,
      cloudDocsRoot: missingRoot
    )

    let result = sync.reconcileNow()
    if case .unavailable(let message) = result.state {
      XCTAssertFalse(message.isEmpty)
    } else {
      XCTFail("Expected unavailable state when CloudDocs root is missing, got \(result.state)")
    }
    XCTAssertFalse(FileManager.default.fileExists(atPath: missingRoot.path))
  }

  // MARK: - S10: Live-reload (OwlAutomaticExpansionRuntime + EngineRuntime hook)

  func testS10RemoteSyncReloadsAutomaticExpansionAndFiresHook() throws {
    let clock = FakeClock(1_735_000_000_000)
    let defaults = makeIsolatedDefaults(prefix: "LiveReload")
    let expansionRuntime = OwlAutomaticExpansionRuntime()
    try expansionRuntime.reload(dataDir: dataDirA, defaults: defaults)
    XCTAssertFalse(expansionRuntime.index.hasPrefix(";"))

    let hookCount = OSAllocatedUnfairLock(initialState: 0)
    let syncA = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      onRemoteLibraryApplied: { hookCount.withLock { $0 += 1 } }
    )
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)

    let remoteEntry = makeAutomaticEntry(title: "远端展开", body: "自动展开正文", trigger: ";remote1")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [remoteEntry]), dataDir: dataDirB)
    _ = syncB.reconcileNow()

    clock.advance()
    let firstApply = syncA.reconcileNow()
    XCTAssertTrue(firstApply.localLibraryChanged)
    pumpMainRunLoop(seconds: 0.15)

    XCTAssertEqual(hookCount.withLock { $0 }, 1)
    XCTAssertTrue(expansionRuntime.enabled)
    XCTAssertTrue(expansionRuntime.index.hasPrefix(";"))

    // Second reconcile is a no-op and must not fire the hook again.
    clock.advance()
    let secondApply = syncA.reconcileNow()
    XCTAssertFalse(secondApply.localLibraryChanged)
    XCTAssertEqual(hookCount.withLock { $0 }, 1)
  }

  // MARK: - S11: OwlTemplateEditorModel live refresh & optimistic-lock safety

  func testS11EditorModelLiveRefreshAndUnsavedDraftSafety() async throws {
    let clock = FakeClock(1_735_000_000_000)
    var entry1 = makeAutomaticEntry(title: "条目一", body: "初始一", trigger: ";one")
    var entry2 = makeAutomaticEntry(title: "条目二", body: "初始二", trigger: ";two")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry1, entry2]), dataDir: dataDirA)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()

    let editor = OwlTemplateEditorModel(
      dataDir: dataDirA,
      defaults: makeIsolatedDefaults(prefix: "EditorLiveRefresh"),
      automaticRuntime: OwlAutomaticExpansionRuntime()
    )
    await editor.loadLibraryForEditing()
    editor.select(entry1)
    XCTAssertFalse(editor.hasUnsavedChanges)

    // (a) Clean editor silently refreshes library and selected entry when remote updates it.
    let libB1 = try OwlTemplateStore.load(dataDir: dataDirB)
    entry1.body = "远端版本二"
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: libB1.entries.map { $0.id == entry1.id ? entry1 : $0 }),
      dataDir: dataDirB,
      expectedLibrary: libB1
    )
    clock.set(UInt64(Date().timeIntervalSince1970 * 1000) + 10_000)
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()
    try await Task.sleep(for: .milliseconds(50))

    XCTAssertEqual(editor.draft.body, "远端版本二")
    XCTAssertFalse(editor.hasUnsavedChanges)

    // (b) Unsaved draft on entry1 while unrelated entry2 updates remotely -> silent baseline refresh, save() succeeds.
    editor.setBody("本机正在编辑条目一")
    XCTAssertTrue(editor.hasUnsavedChanges)
    editor.status = ""

    let libB2 = try OwlTemplateStore.load(dataDir: dataDirB)
    entry2.title = "条目二远端更新"
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: libB2.entries.map { $0.id == entry2.id ? entry2 : $0 }),
      dataDir: dataDirB,
      expectedLibrary: libB2
    )
    clock.advance(by: 10_000)
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()
    try await Task.sleep(for: .milliseconds(50))

    XCTAssertEqual(editor.draft.body, "本机正在编辑条目一")
    XCTAssertEqual(editor.library.entries.first { $0.id == entry2.id }?.title, "条目二远端更新")
    XCTAssertTrue(editor.status.isEmpty)
    XCTAssertTrue(editor.save())
    XCTAssertEqual(try OwlTemplateStore.load(dataDir: dataDirA).entries.first { $0.id == entry1.id }?.body, "本机正在编辑条目一")

    // Sync baseline before subcase (c).
    clock.advance(by: 10_000)
    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()

    // (c) Unsaved draft on entry1 while entry1 itself is updated remotely -> preserves draft + shows notice + save() succeeds.
    editor.setBody("本机冲突草稿")
    XCTAssertTrue(editor.hasUnsavedChanges)

    let libB3 = try OwlTemplateStore.load(dataDir: dataDirB)
    var conflictEntry1 = try XCTUnwrap(libB3.entries.first { $0.id == entry1.id })
    conflictEntry1.body = "远端冲突版本三"
    try OwlTemplateStore.save(
      OwlTemplateLibrary(entries: libB3.entries.map { $0.id == entry1.id ? conflictEntry1 : $0 }),
      dataDir: dataDirB,
      expectedLibrary: libB3
    )
    clock.advance(by: 10_000)
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()
    try await Task.sleep(for: .milliseconds(50))

    XCTAssertEqual(editor.draft.body, "本机冲突草稿")
    XCTAssertTrue(editor.status.contains("iCloud"))
    XCTAssertTrue(editor.save())
    XCTAssertEqual(try OwlTemplateStore.load(dataDir: dataDirA).entries.first { $0.id == entry1.id }?.body, "本机冲突草稿")

    // (d) Unsaved draft on entry1 while entry1 is deleted remotely -> preserves draft + shows delete notice + save() recreates.
    clock.advance(by: 10_000)
    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()

    editor.setBody("删除后仍保留的草稿")
    let libB4 = try OwlTemplateStore.load(dataDir: dataDirB)
    _ = try OwlTemplateStore.delete(id: entry1.id, expected: libB4, dataDir: dataDirB)
    clock.advance(by: 10_000)
    _ = syncB.reconcileNow()
    clock.advance()
    _ = syncA.reconcileNow()
    try await Task.sleep(for: .milliseconds(50))

    XCTAssertEqual(editor.draft.body, "删除后仍保留的草稿")
    XCTAssertTrue(editor.status.contains("删除"))
    XCTAssertTrue(editor.save())
    XCTAssertEqual(try OwlTemplateStore.load(dataDir: dataDirA).entries.first { $0.id == entry1.id }?.body, "删除后仍保留的草稿")
  }

  // MARK: - S12: Directory watcher wake

  func testS12DirectoryWatcherTriggersBackgroundMerge() throws {
    let clock = FakeClock(1_735_000_000_000)
    let syncA = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      debounceInterval: 0.08,
      pollInterval: 3600.0
    )
    defer { syncA.stop() }

    syncA.setEnabled(true)
    let ownReplicaURL = replicasDir.appendingPathComponent("\(deviceA.uuidString).json")
    let startupDeadline = Date().addingTimeInterval(3.0)
    while !FileManager.default.fileExists(atPath: ownReplicaURL.path) && Date() < startupDeadline {
      pumpMainRunLoop(seconds: 0.02)
    }
    XCTAssertTrue(FileManager.default.fileExists(atPath: ownReplicaURL.path))

    // Produce Mac B's replica into a separate staging folder, then drop it into replicasDir to wake watcher.
    let stagingDir = tempRoot.appendingPathComponent("staging", isDirectory: true)
    try FileManager.default.createDirectory(at: stagingDir, withIntermediateDirectories: true)
    let watchedEntry = makeAutomaticEntry(title: "监听自动合入", body: "Watcher body", trigger: ";watch1")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [watchedEntry]), dataDir: dataDirB)
    clock.advance(by: 2_000)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock, replicasDir: stagingDir)
    _ = syncB.reconcileNow()

    let stagedFile = stagingDir.appendingPathComponent("\(deviceB.uuidString).json")
    let droppedFile = replicasDir.appendingPathComponent("\(deviceB.uuidString).json")
    try FileManager.default.copyItem(at: stagedFile, to: droppedFile)

    let mergeDeadline = Date().addingTimeInterval(3.0)
    var merged = false
    while Date() < mergeDeadline {
      if let entries = try? OwlTemplateStore.load(dataDir: dataDirA).entries,
         entries.contains(where: { $0.id == watchedEntry.id }) {
        merged = true
        break
      }
      pumpMainRunLoop(seconds: 0.05)
    }
    XCTAssertTrue(merged, "Directory watcher must trigger debounced background reconcile when a remote replica arrives")
  }

  // MARK: - Live SwiftUI & AX rendering check for OwlTemplateCloudSyncSection

  func testTemplatePageRendersCloudSyncToggleDefaultsOffAndToggles() throws {
    let clock = FakeClock(1_735_000_000_000)
    let sync = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    defer { sync.stop() }
    XCTAssertFalse(sync.isEnabled)

    let model = OwlTemplateEditorModel(
      dataDir: dataDirA,
      defaults: makeIsolatedDefaults(prefix: "CloudSyncPageUI"),
      automaticRuntime: OwlAutomaticExpansionRuntime()
    )
    let palette = OwlCandidateTheme.shenda.palette(for: .light)
    let page = OwlTemplatePage(
      palette: palette,
      theme: .shenda,
      reduceTransparency: false,
      model: model,
      hasLoadedLibrary: true,
      cloudSync: sync
    ).frame(width: 900, height: 760)

    NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
    let host = NSHostingView(rootView: page)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 900, height: 760),
      styleMask: [.borderless], backing: .buffered, defer: false
    )
    window.contentView = host
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    host.layoutSubtreeIfNeeded()
    pumpMainRunLoop(seconds: 0.1)

    func findAXElement(withID target: String, in root: Any?) -> NSObject? {
      var queue: [Any] = root.map { [$0] } ?? []
      var visited: Set<ObjectIdentifier> = []
      let idSelector = #selector(NSAccessibilityProtocol.accessibilityIdentifier)
      let childrenSelector = #selector(NSAccessibilityProtocol.accessibilityChildren)
      while !queue.isEmpty {
        let current = queue.removeFirst()
        guard visited.insert(ObjectIdentifier(current as AnyObject)).inserted else { continue }
        if let obj = current as? NSObject {
          if let elem = current as? NSAccessibilityElementProtocol, elem.accessibilityIdentifier?() == target {
            return obj
          }
          if obj.responds(to: idSelector),
             (obj.perform(idSelector)?.takeUnretainedValue() as? String) == target {
            return obj
          }
          if obj.responds(to: childrenSelector),
             let children = obj.perform(childrenSelector)?.takeUnretainedValue() as? [Any] {
            queue.append(contentsOf: children)
          }
          if let view = current as? NSView {
            queue.append(contentsOf: view.subviews)
          }
        }
      }
      return nil
    }

    let toggle = try XCTUnwrap(findAXElement(withID: OwlAccessibilityID.Templates.iCloudSyncToggle, in: host))
    let valueSelector = #selector(NSAccessibilityProtocol.accessibilityValue)
    let pressSelector = #selector(NSAccessibilityProtocol.accessibilityPerformPress)
    XCTAssertEqual(toggle.perform(valueSelector)?.takeUnretainedValue() as? String, "off")

    _ = toggle.perform(pressSelector)
    pumpMainRunLoop(seconds: 0.15)
    XCTAssertTrue(sync.isEnabled)
    let toggleOn = try XCTUnwrap(findAXElement(withID: OwlAccessibilityID.Templates.iCloudSyncToggle, in: host))
    XCTAssertEqual(toggleOn.perform(valueSelector)?.takeUnretainedValue() as? String, "on")
    XCTAssertNotNil(findAXElement(withID: OwlAccessibilityID.Templates.iCloudSyncNow, in: host))

    _ = toggleOn.perform(pressSelector)
    pumpMainRunLoop(seconds: 0.15)
    XCTAssertFalse(sync.isEnabled)
    let toggleOff = try XCTUnwrap(findAXElement(withID: OwlAccessibilityID.Templates.iCloudSyncToggle, in: host))
    XCTAssertEqual(toggleOff.perform(valueSelector)?.takeUnretainedValue() as? String, "off")
  }

  // MARK: - Review Regression Tests

  func testRegressionReplicaPermissions0600SymlinkRejectionAndNonJSONPlaceholderFilter() throws {
    let clock = FakeClock(1_735_000_000_000)
    let customCloudRoot = tempRoot.appendingPathComponent("CloudRoot", isDirectory: true)
    try FileManager.default.createDirectory(at: customCloudRoot, withIntermediateDirectories: true)
    let customReplicas = customCloudRoot.appendingPathComponent("Apps/Owltype/templates/replicas", isDirectory: true)

    let entryA = makeAutomaticEntry(title: "私密片段", body: "secret", trigger: ";sec")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entryA]), dataDir: dataDirA)

    let syncA = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      replicasDir: customReplicas,
      cloudDocsRoot: customCloudRoot
    )
    let first = syncA.reconcileNow()
    XCTAssertTrue(first.replicaWritten)

    // Verify replicasDir is 0700 and written replica file is 0600.
    let dirPerms = try FileManager.default.attributesOfItem(atPath: customReplicas.path)[.posixPermissions] as? Int
    let replicaPath = customReplicas.appendingPathComponent("\(deviceA.uuidString).json").path
    let filePerms = try FileManager.default.attributesOfItem(atPath: replicaPath)[.posixPermissions] as? Int
    XCTAssertEqual(dirPerms, 0o700)
    XCTAssertEqual(filePerms, 0o600)

    // Non-JSON .icloud dotfile (e.g. ..DS_Store.icloud) must not trigger pendingDownload.
    try Data("ds".utf8).write(to: customReplicas.appendingPathComponent("..DS_Store.icloud"))
    // Symlinked remote .json must be ignored without reading target.
    let decoy = tempRoot.appendingPathComponent("decoy-outside.json")
    try Data("{\"not\":\"allowed\"}".utf8).write(to: decoy)
    try FileManager.default.createSymbolicLink(
      at: customReplicas.appendingPathComponent("\(deviceB.uuidString).json"),
      withDestinationURL: decoy
    )
    clock.advance()
    let scanRes = syncA.reconcileNow()
    XCTAssertEqual(scanRes.evictedPlaceholderCount, 0)
    XCTAssertEqual(scanRes.summary.remoteReplicasSkipped, 0)
    if case .synced = scanRes.state {
      // Expected.
    } else {
      XCTFail("Expected .synced state, got \(scanRes.state)")
    }

    // Replacing own replica with a symlink must refuse to write through the symlink.
    try FileManager.default.removeItem(atPath: replicaPath)
    let writeDecoy = tempRoot.appendingPathComponent("write-decoy.json")
    try Data("KEEP_UNTOUCHED".utf8).write(to: writeDecoy)
    try FileManager.default.createSymbolicLink(atPath: replicaPath, withDestinationPath: writeDecoy.path)
    clock.advance()
    let symlinkWriteRes = syncA.reconcileNow()
    XCTAssertFalse(symlinkWriteRes.replicaWritten)
    if case .error = symlinkWriteRes.state {
      // Expected error refusing symlink overwrite.
    } else {
      XCTFail("Expected .error when own replica path is a symlink, got \(symlinkWriteRes.state)")
    }
    XCTAssertEqual(try String(contentsOf: writeDecoy, encoding: .utf8), "KEEP_UNTOUCHED")

    // Symlinked intermediate directory under cloudDocsRoot must be rejected.
    let symlinkCloudRoot = tempRoot.appendingPathComponent("SymlinkCloudRoot", isDirectory: true)
    try FileManager.default.createDirectory(at: symlinkCloudRoot, withIntermediateDirectories: true)
    let externalTarget = tempRoot.appendingPathComponent("ExternalTarget", isDirectory: true)
    try FileManager.default.createDirectory(at: externalTarget, withIntermediateDirectories: true)
    try FileManager.default.createSymbolicLink(
      at: symlinkCloudRoot.appendingPathComponent("Apps"),
      withDestinationURL: externalTarget
    )
    let badSync = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      replicasDir: symlinkCloudRoot.appendingPathComponent("Apps/Owltype/templates/replicas", isDirectory: true),
      cloudDocsRoot: symlinkCloudRoot
    )
    let badRes = badSync.reconcileNow()
    if case .error = badRes.state {
      // Expected.
    } else {
      XCTFail("Expected .error when cloudDocsRoot/Apps is a symlink, got \(badRes.state)")
    }
  }

  func testRegressionSyncNowDoesNotClobberDisabledState() async {
    let clock = FakeClock(1_735_000_000_000)
    let disabledDuringSync = OSAllocatedUnfairLock(initialState: false)
    var syncBox: OwlTemplateCloudSync?
    let sync = OwlTemplateCloudSync(
      dataDir: dataDirA,
      replicasDir: replicasDir,
      cloudDocsRoot: nil,
      defaults: makeIsolatedDefaults(prefix: "DisableRace"),
      clock: {
        let shouldDisable = disabledDuringSync.withLock { flag -> Bool in
          guard !flag else { return false }
          flag = true
          return true
        }
        if shouldDisable {
          syncBox?.setEnabled(false)
        }
        return clock.now()
      },
      deviceNameProvider: { "Karios" },
      deviceIDOverride: deviceA,
      debounceInterval: 0.1,
      pollInterval: 3600.0
    )
    syncBox = sync
    defer { sync.stop() }

    sync.setEnabled(true)
    _ = await sync.syncNow()
    pumpMainRunLoop(seconds: 0.05)

    XCTAssertFalse(sync.isEnabled)
    XCTAssertEqual(sync.state, .disabled, "In-flight syncNow() must not clobber .disabled after setEnabled(false)")
  }

  func testRegressionStopPreventsWatcherReinstallOnReconcileNow() throws {
    let clock = FakeClock(1_735_000_000_000)
    let syncA = makeSync(
      dataDir: dataDirA,
      deviceID: deviceA,
      deviceName: "Karios",
      clock: clock,
      debounceInterval: 0.05,
      pollInterval: 3600.0
    )
    syncA.setEnabled(true)
    pumpMainRunLoop(seconds: 0.15)
    syncA.stop()

    // Calling reconcileNow() after stop() must NOT re-arm the background directory watcher.
    _ = syncA.reconcileNow()

    let stagingDir = tempRoot.appendingPathComponent("stopped-staging", isDirectory: true)
    try FileManager.default.createDirectory(at: stagingDir, withIntermediateDirectories: true)
    let lateEntry = makeAutomaticEntry(title: "停止后条目", body: "should not auto-merge", trigger: ";late")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [lateEntry]), dataDir: dataDirB)
    clock.advance(by: 5_000)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock, replicasDir: stagingDir)
    _ = syncB.reconcileNow()
    try FileManager.default.copyItem(
      at: stagingDir.appendingPathComponent("\(deviceB.uuidString).json"),
      to: replicasDir.appendingPathComponent("\(deviceB.uuidString).json")
    )

    pumpMainRunLoop(seconds: 0.25)
    let entriesA = try OwlTemplateStore.load(dataDir: dataDirA).entries
    XCTAssertFalse(
      entriesA.contains(where: { $0.id == lateEntry.id }),
      "Stopped coordinator must not keep or reinstall an active directory watcher"
    )
  }

  func testRegressionEvictedPlaceholderPreventsZombieResurrectionAfter90Days() throws {
    let clock = FakeClock(1_735_000_000_000)
    let entry = makeAutomaticEntry(title: "待删除", body: "soon deleted", trigger: ";del90")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [entry]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    _ = syncA.reconcileNow()
    clock.advance()
    _ = syncB.reconcileNow()

    // Mac B goes offline; its replica gets evicted to a .icloud placeholder.
    let replicaBURL = replicasDir.appendingPathComponent("\(deviceB.uuidString).json")
    let staleBData = try Data(contentsOf: replicaBURL)
    try FileManager.default.removeItem(at: replicaBURL)
    let evictedBURL = replicasDir.appendingPathComponent(".\(deviceB.uuidString).json.icloud")
    try Data("evicted".utf8).write(to: evictedBURL)

    // Mac A deletes the entry and syncs.
    let libBeforeDelete = try OwlTemplateStore.load(dataDir: dataDirA)
    _ = try OwlTemplateStore.delete(id: entry.id, expected: libBeforeDelete, dataDir: dataDirA)
    clock.set(UInt64(Date().timeIntervalSince1970 * 1000) + 10_000)
    _ = syncA.reconcileNow()

    // Advance 91 days while Mac B's replica is still evicted -> tombstone MUST NOT be pruned.
    let ninetyOneDaysMs: UInt64 = 91 * 24 * 60 * 60 * 1000
    clock.advance(by: ninetyOneDaysMs)
    let whileEvicted = syncA.reconcileNow()
    XCTAssertEqual(whileEvicted.evictedPlaceholderCount, 1)

    // Mac B's stale replica finishes downloading -> deleted entry must NOT zombie-resurrect!
    try FileManager.default.removeItem(at: evictedBURL)
    try staleBData.write(to: replicaBURL)
    clock.advance()
    _ = syncA.reconcileNow()
    let finalEntries = try OwlTemplateStore.load(dataDir: dataDirA).entries
    XCTAssertTrue(finalEntries.isEmpty, "Stale materialized replica must not resurrect >90d deleted entry")
  }

  func testRegressionEditorBackgroundCommitDuringLocalWriteRecoversWithoutDeadEnd() throws {
    let clock = FakeClock(1_735_000_000_000)
    let initial = makeAutomaticEntry(title: "初始", body: "v1", trigger: ";init")
    let remote = makeAutomaticEntry(title: "远端并发", body: "from B", trigger: ";rem")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [initial]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [initial, remote]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    _ = syncA.reconcileNow()
    clock.advance(by: 5_000)
    _ = syncB.reconcileNow()

    var simulatedRaceOnce = false
    let editor = OwlTemplateEditorModel(
      dataDir: dataDirA,
      defaults: makeIsolatedDefaults(prefix: "EditorRace"),
      automaticRuntime: OwlAutomaticExpansionRuntime(),
      write: { library, expected in
        if !simulatedRaceOnce {
          simulatedRaceOnce = true
          // Simulate syncQueue committing a remote merge while main thread is inside performingLocalWrite.
          let group = DispatchGroup()
          group.enter()
          DispatchQueue.global(qos: .utility).async {
            clock.advance(by: 5_000)
            _ = syncA.reconcileNow()
            group.leave()
          }
          group.wait()
        }
        try OwlTemplateStore.save(library, dataDir: self.dataDirA, expectedLibrary: expected)
      }
    )
    editor.library = try OwlTemplateStore.load(dataDir: dataDirA)
    editor.select(initial)
    editor.setBody("本地编辑")

    // First save hits changedOnDisk because syncQueue committed while main was inside performingLocalWrite.
    XCTAssertFalse(editor.save())
    // Main runloop processes the undisposed background libraryDidCommit -> reloads editor.library!
    pumpMainRunLoop(seconds: 0.1)
    XCTAssertTrue(editor.library.entries.contains(where: { $0.id == remote.id }))
    XCTAssertEqual(editor.draft.body, "本地编辑")

    // Second save must succeed cleanly instead of staying permanently stuck on changedOnDisk.
    XCTAssertTrue(editor.save())
    let saved = try OwlTemplateStore.load(dataDir: dataDirA).entries
    XCTAssertEqual(saved.count, 2)
    XCTAssertEqual(saved.first { $0.id == initial.id }?.body, "本地编辑")
  }

  func testRegressionEditorLoadLibraryDoesNotOverwriteConcurrentRemoteSync() async throws {
    let clock = FakeClock(1_735_000_000_000)
    let initial = makeAutomaticEntry(title: "旧条目", body: "old", trigger: ";old")
    let remote = makeAutomaticEntry(title: "新同步条目", body: "synced", trigger: ";new")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [initial]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [initial, remote]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    _ = syncA.reconcileNow()
    clock.advance(by: 5_000)
    _ = syncB.reconcileNow()

    let editor = OwlTemplateEditorModel(
      dataDir: dataDirA,
      defaults: makeIsolatedDefaults(prefix: "EditorLoadRace"),
      automaticRuntime: OwlAutomaticExpansionRuntime()
    )

    let firstReadDone = OSAllocatedUnfairLock(initialState: false)
    await editor.loadLibraryForEditing { dir in
      let loaded = try OwlTemplateStore.load(dataDir: dir)
      let shouldInjectSync = firstReadDone.withLock { done -> Bool in
        guard !done else { return false }
        done = true
        return true
      }
      if shouldInjectSync {
        clock.advance(by: 5_000)
        _ = syncA.reconcileNow()
        // Wait for MainActor to process handleRemoteLibraryCommit() before returning stale pre-sync library.
        DispatchQueue.main.sync {}
      }
      return loaded
    }

    XCTAssertTrue(
      editor.library.entries.contains(where: { $0.id == remote.id }),
      "loadLibraryForEditing must not overwrite a concurrent remote sync commit with a stale read"
    )
  }

  func testRegressionRaycastImportRefreshesBaselineAfterRemoteSync() throws {
    let clock = FakeClock(1_735_000_000_000)
    let existing = makeAutomaticEntry(title: "已有", body: "local", trigger: ";ex")
    let remote = makeAutomaticEntry(title: "远端新增", body: "remote", trigger: ";rm")
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [existing]), dataDir: dataDirA)
    try OwlTemplateStore.save(OwlTemplateLibrary(entries: [existing, remote]), dataDir: dataDirB)

    let syncA = makeSync(dataDir: dataDirA, deviceID: deviceA, deviceName: "Karios", clock: clock)
    let syncB = makeSync(dataDir: dataDirB, deviceID: deviceB, deviceName: "Helios", clock: clock)
    _ = syncA.reconcileNow()
    clock.advance(by: 5_000)
    _ = syncB.reconcileNow()

    let importer = OwlRaycastImport(dataDir: dataDirA)
    let payload = try JSONSerialization.data(withJSONObject: [
      ["name": "导入项", "text": "raycast body", "keyword": ";rc"],
      ["name": "远端新增", "text": "remote", "keyword": ";rm"]
    ])
    let preview = try importer.preview(data: payload)
    XCTAssertEqual(preview.selectedCount, 2)

    // Remote sync arrives while user is reviewing Raycast import sheet.
    clock.advance(by: 5_000)
    let merged = syncA.reconcileNow()
    XCTAssertTrue(merged.localLibraryChanged)

    let latest = try OwlTemplateStore.load(dataDir: dataDirA)
    preview.updateBaseline(latest)
    // Duplicate row matching newly synced remote entry is marked duplicate and unselected.
    XCTAssertEqual(preview.assessment.duplicates[1], .identical)
    XCTAssertEqual(preview.selectedCount, 1)

    let committed = try importer.commit(preview)
    XCTAssertEqual(committed.entries.count, 3)
    XCTAssertTrue(committed.entries.contains(where: { $0.trigger == ";rc" }))
    XCTAssertTrue(committed.entries.contains(where: { $0.id == remote.id }))
  }
}
