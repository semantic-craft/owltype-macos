//
//  HotPathLatencyTests.swift
//  OwltypeTests — P0 added-cost latency proxy (spec P0-06)
//
//  A true IMK hot-path latency test needs a live rime session and is not unit-testable. This is
//  a PROXY: it measures only the work P0 actually appends to the hot path per `engineUpdate()` —
//  building a `OwlCompositionSnapshot` from ~9 candidates and running `emitComposing` +
//  `emitCleared` on the main actor — and asserts the added per-iteration cost stays well under
//  1 ms (the parent prd budget). No network, no engine. The real timing/timing-order guarantee
//  is still a manual real-machine check; this only guards against the bypass becoming expensive.
//

import XCTest
@testable import Owltype

@MainActor
final class HotPathLatencyTests: XCTestCase {

  // Only performance budgets sample elapsed time. No scheduling depends on this clock.
  private let clock = ContinuousClock()

  override func setUp() async throws {
    try await super.setUp()
    OwlSnapshotRegistry.shared.update(nil)
  }

  /// Each emit cycle must register a snapshot, then a clear must drop it. Functional sanity for
  /// the benchmarked path.
  func testEmitCycleRegistersThenClears() {
    let emitter = OwlSnapshotEmitter.shared
    emitter.emitComposing(rawInput: "houxuan")
    XCTAssertEqual(OwlSnapshotRegistry.shared.current?.rawInput, "houxuan")

    emitter.emitCleared()
    XCTAssertNil(OwlSnapshotRegistry.shared.current)
  }

  /// The appended hot-path work (build snapshot + emitComposing + emitCleared) must cost well
  /// under the 1 ms budget per `engineUpdate()`. Averaged over many iterations to absorb noise.
  func testEmitAddedCostUnderOneMillisecond() {
    let emitter = OwlSnapshotEmitter.shared
    let iterations = 1000

    // Warm up (first touch of the singletons / allocations) so we measure steady state.
    for _ in 0..<50 {
      emitter.emitComposing(rawInput: "warm")
      emitter.emitCleared()
    }

    let start = clock.now
    for n in 0..<iterations {
      emitter.emitComposing(rawInput: "houxuan\(n)")
      emitter.emitCleared()
    }
    let elapsed = start.duration(to: clock.now)

    let perIterationMillis = (elapsed / .milliseconds(1)) / Double(iterations)
    print("P0 emit added cost: \(perIterationMillis) ms/iter")
    XCTAssertLessThan(
      perIterationMillis, 1.0,
      "P0 emit added cost \(perIterationMillis) ms/iter exceeds the 1 ms hot-path budget"
    )
  }

  func testWave3HostHotPathSubtractionStaysUnderFiftyMicroseconds() {
    let candidates = ["你好吗", "你好嘛", "你好", "你", "拟", "泥", "妮", "倪", "逆"]
    let index = OwlAutomaticExpansionIndex.empty
    let config = OwlRerankConfiguration.current(sharedSupportURL: nil, resourcesURL: nil)
    let baselineConfig = config
    let catalog = OwlLocalCandidateFontCatalog.shared
    let families = ["Maple Mono", "PingFang SC"]

    for _ in 0..<20 {
      _ = index.isEmpty
      for candidate in candidates { _ = OwlTemplateStore.candidateDisplay(candidate) }
      _ = catalog.matchingFontFamily(from: families)
      _ = (config == baselineConfig)
    }

    let rounds = 5
    let keysPerRound = 200
    var roundMediansMs: [Double] = []
    for _ in 0..<rounds {
      var keyUs: [Double] = []
      keyUs.reserveCapacity(keysPerRound)
      for _ in 0..<keysPerRound {
        let started = clock.now
        let empty = index.isEmpty && index.isEmpty
        var displayedCount = 0
        for candidate in candidates where !OwlTemplateStore.candidateDisplay(candidate).isEmpty {
          displayedCount += 1
        }
        let font = catalog.matchingFontFamily(from: families)
        let sameConfig = (config == baselineConfig)
        let elapsedUs = started.duration(to: clock.now) / .microseconds(1)
        XCTAssertTrue(empty)
        XCTAssertEqual(displayedCount, candidates.count)
        XCTAssertNotNil(font)
        XCTAssertTrue(sameConfig)
        keyUs.append(elapsedUs)
      }
      keyUs.sort()
      roundMediansMs.append(keyUs[keyUs.count / 2] / 1_000.0)
    }
    roundMediansMs.sort()
    let medianMs = roundMediansMs[roundMediansMs.count / 2]
    print(String(format: "WAVE3_REAL_HOST_TAX_MS median=%.4f min=%.4f max=%.4f",
                 medianMs, roundMediansMs.first ?? 0, roundMediansMs.last ?? 0))
    XCTAssertLessThan(medianMs, 0.05)
  }
}
