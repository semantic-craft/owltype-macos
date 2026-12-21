import XCTest
@testable import Owltype

final class OwlKeyboardSettingsApplicationTests: XCTestCase {
  private var directory: URL!

  override func setUpWithError() throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  }

  override func tearDownWithError() throws {
    try FileManager.default.removeItem(at: directory)
  }

  func testKeyboardCachesUnderConcurrentReadsAndWrites() {
    let defaults = makeIsolatedDefaults(prefix: "KeyboardConcurrency")
    let store = OwlKeyboardSettings(defaults: defaults)
    let pageSizeKey = "OwlKeyboardPageSize"
    defaults.set(5, forKey: pageSizeKey)

    let snapshots = [false, true].map { enabled in
      OwlFuzzySnapshot(zhz: enabled, chc: enabled, shs: enabled, nl: enabled, rl: enabled,
                       fh: enabled, anang: enabled, eneng: enabled, ining: enabled)
    }
    let masks = snapshots.map { store.fuzzyMask(for: $0) }
    XCTAssertNotEqual(masks[0], masks[1])

    DispatchQueue.concurrentPerform(iterations: 8) { worker in
      for round in 0..<2_000 {
        let index = (worker + round) % snapshots.count
        let pageSize = 5 + index
        if worker == 0 {
          store.pageSize = pageSize
          store.set(.slashSymbolMenu, index == 1)
          XCTAssertEqual(store.slashSymbolMenu, index == 1)
          XCTAssertEqual(store.pageSize, pageSize)
        } else {
          _ = store.slashSymbolMenu
          XCTAssertTrue((5...6).contains(store.pageSize))
        }
        let actual = store.fuzzyMask(for: snapshots[index])
        guard actual == masks[index] else {
          return XCTFail("snapshot \(index) returned mask \(actual), expected \(masks[index])")
        }
      }
    }
  }

  func testFuzzyWaitsForPrismBeforeRefreshing() throws {
    let engine = FakeInputEngine()
    var refreshed = false
    let runtime = EngineRuntime(engine: engine, userDirectory: directory)
    let result = try runtime.applyKeyboardSettings(.fuzzy) {
      refreshed = true
      XCTAssertEqual(engine.lifecycleTrace, ["startMaintenance", "joinMaintenance"])
    }
    XCTAssertTrue(result.succeeded)
    XCTAssertTrue(refreshed)
    XCTAssertTrue(engine.deployedConfigFiles.isEmpty)
  }

  func testConfigApplyDeploysThroughTheEngineWithoutWritingRimeFiles() throws {
    let engine = FakeInputEngine()
    let runtime = EngineRuntime(engine: engine, userDirectory: directory)
    let outcome = try runtime.applyKeyboardSettings(.config, refresh: {})

    XCTAssertTrue(outcome.succeeded)
    XCTAssertEqual(engine.deployedConfigFiles, ["default.yaml"])
    XCTAssertFalse(FileManager.default.fileExists(
      atPath: directory.appendingPathComponent("default.custom.yaml").path
    ))
  }

  func testFailedConfigApplyIsNotReportedAsEffective() throws {
    let engine = FakeInputEngine(deployConfigFileResult: false)
    let runtime = EngineRuntime(engine: engine, userDirectory: directory)
    let outcome = try runtime.applyKeyboardSettings(.config, refresh: {})

    XCTAssertFalse(outcome.succeeded)
  }
}
