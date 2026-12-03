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
    let defaults = OwlDefaults.standard
    let pageSizeKey = "OwlKeyboardPageSize"
    let savedPageSize = defaults.object(forKey: pageSizeKey)
    let savedSlashMenu = OwlKeyboardPreferences.slashSymbolMenu
    defer {
      defaults.set(savedPageSize, forKey: pageSizeKey)
      OwlKeyboardPreferences.refreshCache(.slashSymbolMenu, savedSlashMenu)
    }
    defaults.set(5, forKey: pageSizeKey)

    let snapshots = [false, true].map { enabled in
      OwlFuzzySnapshot(zhz: enabled, chc: enabled, shs: enabled, nl: enabled, rl: enabled,
                       fh: enabled, anang: enabled, eneng: enabled, ining: enabled)
    }
    let masks = snapshots.map(OwlAppCore.fuzzyMask)
    XCTAssertNotEqual(masks[0], masks[1])

    DispatchQueue.concurrentPerform(iterations: 8) { worker in
      for round in 0..<2_000 {
        let index = (worker + round) % snapshots.count
        let pageSize = 5 + index
        if worker == 0 {
          OwlDefaults.standard.set(pageSize, forKey: pageSizeKey)
          OwlKeyboardPreferences.refreshCache(.slashSymbolMenu, index == 1)
          XCTAssertEqual(OwlKeyboardPreferences.slashSymbolMenu, index == 1)
          XCTAssertEqual(OwlKeyboardPreferences.pageSize, pageSize)
        } else {
          _ = OwlKeyboardPreferences.slashSymbolMenu
          XCTAssertTrue((5...6).contains(OwlKeyboardPreferences.pageSize))
        }
        let actual = OwlAppCore.fuzzyMask(snapshots[index])
        guard actual == masks[index] else {
          return XCTFail("snapshot \(index) returned mask \(actual), expected \(masks[index])")
        }
      }
    }
  }

  func testFuzzyWaitsForPrismBeforeRefreshing() throws {
    let engine = FakeInputEngine()
    var refreshed = false
    let application = OwlKeyboardSettingsApplication(
      engine: engine, directory: directory, refresh: {
        refreshed = true
        XCTAssertEqual(engine.lifecycleTrace, ["startMaintenance", "joinMaintenance"])
      })
    XCTAssertTrue(try application.apply(mode: .fuzzy).succeeded)
    XCTAssertTrue(refreshed)
    XCTAssertTrue(engine.deployedConfigFiles.isEmpty)
  }

  func testConfigApplyDeploysThroughTheEngineWithoutWritingRimeFiles() throws {
    let engine = FakeInputEngine()
    let application = OwlKeyboardSettingsApplication(
      engine: engine,
      directory: directory,
      refresh: {}
    )

    let outcome = try application.apply(mode: .config)

    XCTAssertTrue(outcome.succeeded)
    XCTAssertEqual(outcome.written, [])
    XCTAssertEqual(engine.deployedConfigFiles, ["default.yaml"])
    XCTAssertFalse(FileManager.default.fileExists(
      atPath: directory.appendingPathComponent("default.custom.yaml").path
    ))
  }

  func testFailedConfigApplyIsNotReportedAsEffective() throws {
    let engine = FakeInputEngine(deployConfigFileResult: false)
    let application = OwlKeyboardSettingsApplication(
      engine: engine,
      directory: directory,
      refresh: {}
    )

    let outcome = try application.apply(mode: .config)

    XCTAssertFalse(outcome.succeeded)
    XCTAssertEqual(outcome.written, [])
  }
}
