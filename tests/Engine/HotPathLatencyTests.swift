//
//  HotPathLatencyTests.swift
//  OwltypeTests — P0 added-cost latency proxy (spec P0-06)
//
//  Offline timings cover snapshot emission, synthetic monitor events and real Rust key routing.
//  They do not measure WindowServer delivery or live IMK scheduling.
//

import AppKit
import Carbon
import os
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

private final class CountingDefaults: UserDefaults {
  private(set) var reads = 0

  override func object(forKey key: String) -> Any? {
    reads += 1
    return super.object(forKey: key)
  }

  override func bool(forKey key: String) -> Bool {
    reads += 1
    return super.bool(forKey: key)
  }

  override func string(forKey key: String) -> String? {
    reads += 1
    return super.string(forKey: key)
  }

  override func integer(forKey key: String) -> Int {
    reads += 1
    return super.integer(forKey: key)
  }
}

extension HotPathLatencyTests {
  nonisolated private func withRollback<T>(_ flag: String, _ legacy: Bool, body: () throws -> T) rethrows -> T {
    let old = getenv(flag).map { String(cString: $0) }
    defer {
      if let old { setenv(flag, old, 1) } else { unsetenv(flag) }
    }
    if legacy { setenv(flag, "1", 1) } else { unsetenv(flag) }
    return try body()
  }

  private func makeDefaults() throws -> CountingDefaults {
    let suite = "OwlHotPath-\(UUID())"
    let defaults = try XCTUnwrap(CountingDefaults(suiteName: suite))
    addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
    return defaults
  }

  func testIdleMonitorFallbackParity() throws {
    let defaults = try makeDefaults()
    defaults.set(true, forKey: OwlSkillsSettingsStore.enabledKey)
    let session = try OwlAppSession("selectionGesture")
    var calls = 0
    let detector = OwlOptionDoubleTapDetector { event, args in
      calls += 1
      return session.call(event, args)
    }
    let coordinator = OwlSelectionMenuCoordinator(defaults: defaults, doubleTap: detector)
    let events: [(NSEvent.EventType, NSEvent.ModifierFlags)] = [
      (.keyDown, []), (.leftMouseDown, []), (.rightMouseDown, []), (.flagsChanged, .shift), (.flagsChanged, [])
    ]
    let now = Date(timeIntervalSinceReferenceDate: 123)
    func measure(_ legacy: Bool) -> Duration {
      withRollback("OWLTYPE_NO_FAST_EVENT_MONITORS", legacy) {
        _ = coordinator.processGesture(.keyDown, flags: [], at: now)
        let before = (calls, defaults.reads)
        var summons = 0
        let elapsed = clock.measure {
          for _ in 0..<10_000 {
            for (type, flags) in events {
              if coordinator.processGesture(type, flags: flags, at: now) { summons += 1 }
            }
          }
        }
        let ffi = calls - before.0
        let reads = defaults.reads - before.1
        print("OWL-1 legacy=\(legacy) events=50000 ffi=\(ffi) reads=\(reads) ms=\(elapsed / .milliseconds(1))")
        XCTAssertEqual(summons, 0)
        XCTAssertEqual(ffi, legacy ? 50_000 : 0)
        if legacy { XCTAssertGreaterThan(reads, 0) } else { XCTAssertEqual(reads, 0) }
        return elapsed
      }
    }
    let baseline = measure(true)
    XCTAssertGreaterThanOrEqual(baseline / measure(false), 50)
  }

  func testSelectionGestureFallbackParity() throws {
    let defaults = try makeDefaults()
    let coordinator = OwlSelectionMenuCoordinator(defaults: defaults)
    let origin = Date(timeIntervalSinceReferenceDate: 123)
    func replay(_ legacy: Bool) -> [Int] {
      withRollback("OWLTYPE_NO_FAST_EVENT_MONITORS", legacy) {
        defaults.set(true, forKey: OwlSkillsSettingsStore.enabledKey)
        let events: [(NSEvent.EventType, NSEvent.ModifierFlags)] = [
          (.flagsChanged, .option), (.flagsChanged, []), (.keyDown, []),
          (.flagsChanged, .option), (.flagsChanged, []), (.leftMouseDown, []),
          (.flagsChanged, .option), (.flagsChanged, []), (.flagsChanged, .shift),
          (.flagsChanged, .option), (.flagsChanged, []), (.flagsChanged, .option), (.flagsChanged, []),
          (.flagsChanged, .option), (.flagsChanged, []), (.rightMouseDown, []),
          (.flagsChanged, .option), (.flagsChanged, [])
        ]
        var fired = [Int]()
        for (index, event) in events.enumerated() {
          if index == 15 { defaults.set(false, forKey: OwlSkillsSettingsStore.enabledKey) }
          if index == 16 { defaults.set(true, forKey: OwlSkillsSettingsStore.enabledKey) }
          let now = origin.addingTimeInterval(Double(index) * 0.05)
          if coordinator.processGesture(event.0, flags: event.1, at: now) { fired.append(index) }
        }
        _ = coordinator.processGesture(.keyDown, flags: [], at: origin)
        return fired
      }
    }
    XCTAssertEqual(replay(false), [12])
    XCTAssertEqual(replay(true), [12])
  }

  func testHotKeyTapFallbackParity() throws {
    let activations = OSAllocatedUnfairLock(initialState: [Bool]())
    var tap = OwlHotKeyEventTap.Shared()
    tap.enableTap = { enabled in activations.withLock { $0.append(enabled) } }
    for legacy in [false, true, false] {
      withRollback("OWLTYPE_NO_FAST_EVENT_MONITORS", legacy) {
        tap.applyActivation()
        tap.refresh(true)
        tap.refresh(false)
        tap.applyActivation() // timeout recovery while an unrelated IME is active
        XCTAssertEqual(activations.withLock { $0 }, [legacy, true, legacy, legacy])
        activations.withLock { $0.removeAll() }
      }
    }

    let defaults = OwlDefaults.standard
    let slot = OwlHotKeySlot.aiWritingPanel
    let oldCombo = defaults.object(forKey: slot.defaultsKey)
    let oldEnabled = defaults.object(forKey: OwlAIWritingSettings.enabledKey)
    defer {
      defaults.set(oldCombo, forKey: slot.defaultsKey)
      defaults.set(oldEnabled, forKey: OwlAIWritingSettings.enabledKey)
    }
    let combos = OwlHotKeyEventTap.Combos()
    let key = UInt16(kVK_ANSI_J)
    let flags: NSEvent.ModifierFlags = [.control, .option]
    for legacy in [false, true] {
      try withRollback("OWLTYPE_NO_FAST_EVENT_MONITORS", legacy) {
        func match() -> OwlHotKeySlot? {
          combos.match(keyCode: key, flags: flags, suppressed: false, current: true)
        }
        OwlAIWritingSettings.isEnabled = true
        slot.current = try XCTUnwrap(OwlRecordedHotKey.fromRecordedEvent(keyCode: key, flags: flags))
        XCTAssertEqual(match(), slot)
        OwlAIWritingSettings.isEnabled = false
        XCTAssertNil(match())
        OwlAIWritingSettings.isEnabled = true
        slot.current = nil
        XCTAssertNil(match())
      }
    }
  }

  func testRouteFallbackParity() throws {
    let defaults = try makeDefaults()
    let settings = OwlKeyboardSettings(defaults: defaults)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("owl-route-\(UUID())")
    defer { try? FileManager.default.removeItem(at: root) }
    let bundled = Bundle.main.sharedSupportURL
    let seed = bundled.flatMap { FileManager.default.fileExists(atPath: $0.appendingPathComponent("msime/msime-pinyin.db").path) ? $0 : nil }
      ?? URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().appendingPathComponent("data/owl-rime")
    let engine = OwlRustEngine(sharedSupportURL: seed, userDataURL: root)
    try OwlKeyboardSettings.$live.withValue(settings) {
      let session = engine.createSession()
      defer { session.destroy() }
      XCTAssertTrue(session.isValid)
      let events = [UInt32(UInt8(ascii: "n")), UInt32(XK_Escape)].map { OwlMsimeKeyEvent(replay: $0, modifiers: 0) }
      func measure(_ legacy: Bool) throws -> [Bool] {
        try withRollback("OWLTYPE_NO_HOTPATH_PREF_CACHE", legacy) {
          for event in events { _ = try XCTUnwrap(session.route(event)) }
          var samples = [Double]()
          var handled = [Bool]()
          samples.reserveCapacity(10_000)
          handled.reserveCapacity(10_000)
          let before = defaults.reads
          for index in 0..<10_000 {
            let event = events[index % events.count]
            let start = clock.now
            let result = session.route(event)
            samples.append(start.duration(to: clock.now) / .microseconds(1))
            handled.append(try XCTUnwrap(result).handled)
          }
          let reads = defaults.reads - before
          samples.sort()
          print("OWL-3 legacy=\(legacy) routes=10000 reads=\(reads) p50_us=\(samples[4999]) p95_us=\(samples[9499])")
          if legacy { XCTAssertGreaterThan(reads, 0) } else { XCTAssertEqual(reads, 0) }
          return handled
        }
      }
      let baseline = try measure(true)
      XCTAssertEqual(baseline, try measure(false))
      XCTAssertTrue(baseline.allSatisfy { $0 })

      // Change both a deferred setting and a per-event flag during composition.
      for legacy in [false, true] {
        try withRollback("OWLTYPE_NO_HOTPATH_PREF_CACHE", legacy) {
          settings.pageSize = 6
          settings.slashSymbolMenu = false
          _ = try XCTUnwrap(session.route(events[0]))
          settings.pageSize = 8
          settings.slashSymbolMenu = true
          XCTAssertEqual(try XCTUnwrap(session.route(events[0])).frame?.pageSize, 6)
          _ = try XCTUnwrap(session.route(events[1]))
          let slash = OwlMsimeKeyEvent(replay: UInt32(UInt8(ascii: "/")), modifiers: 0)
          let result = try XCTUnwrap(session.route(slash))
          XCTAssertEqual(result.frame?.pageSize, 8)
          XCTAssertEqual(result.frame?.preedit, "/")
          session.clearComposition()
        }
      }
    }
  }
}
