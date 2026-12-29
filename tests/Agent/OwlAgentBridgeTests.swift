//
//  OwlAgentBridgeTests.swift
//  OwltypeTests
//
//  The bridge socket end to end with a real Unix socket: private directory and socket modes, the
//  hello rule, peer refusal, timeouts, cancellation on disconnect, and the access switch.
//

import Darwin
import XCTest
@testable import Owltype

/// Admits same-user peers without a code-signature check (the test host is not the helper).
private struct SameUserVerifier: OwlAgentPeerVerifying {
  var refuse = false
  func admit(_ descriptor: Int32) -> pid_t? {
    var uid: uid_t = 0
    var gid: gid_t = 0
    guard !refuse, getpeereid(descriptor, &uid, &gid) == 0, uid == getuid() else { return nil }
    return getpid()
  }
}

private final class FakeService: OwlAgentBridgeService {
  var appBuild = OwlAgentBridgeProtocol.AppBuild(version: "2.2.0", build: "1")
  var calls: [(OwlAgentBridgeProtocol.Call, OwlAgentBridgeClient)] = []
  var heldRequest: OwlAgentBridgeCancellation?
  var holdReplies = false
  let received = XCTestExpectation(description: "held request received")
  var cancelled = XCTestExpectation(description: "cancelled")

  func handle(_ call: OwlAgentBridgeProtocol.Call, from client: OwlAgentBridgeClient,
              cancellation: OwlAgentBridgeCancellation, reply: @escaping (OwlAgentBridgeReply) -> Void) {
    calls.append((call, client))
    cancellation.onCancel { [cancelled] in cancelled.fulfill() }
    if holdReplies {
      heldRequest = cancellation
      received.fulfill()
    } else {
      reply(.success(.object(["ok": .bool(true)])))
    }
  }
}

/// A blocking client socket with a 2 s read timeout.
private final class TestClient {
  let descriptor: Int32

  init?(_ path: String) {
    descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &address.sun_path) { buffer in
      for (index, byte) in path.utf8.enumerated() { buffer[index] = byte }
    }
    var timeout = timeval(tv_sec: 2, tv_usec: 0)
    setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
    var noSigPipe: Int32 = 1
    setsockopt(descriptor, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
    let connected = withUnsafePointer(to: &address) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
    }
    if connected != 0 { close(descriptor); return nil }
  }

  deinit { close(descriptor) }

  func send(_ line: String, terminated: Bool = true) {
    let data = Array((terminated ? line + "\n" : line).utf8)
    data.withUnsafeBytes { bytes in
      var offset = 0
      while offset < bytes.count {
        let written = write(descriptor, bytes.baseAddress! + offset, bytes.count - offset)
        if written < 0, errno == EINTR { continue }
        // A refused peer can be disconnected before it finishes writing.
        guard written > 0 else { return }
        offset += written
      }
    }
  }

  /// The next line, or nil when the server closed the connection or nothing came in time.
  func receive() -> OwlJSONValue? {
    var line = [UInt8]()
    var byte: UInt8 = 0
    while read(descriptor, &byte, 1) == 1 {
      if byte == 0x0A { return try? JSONDecoder().decode(OwlJSONValue.self, from: Data(line)) }
      line.append(byte)
    }
    return nil
  }

  func hello(version: Int = 1) -> OwlJSONValue? {
    send(#"{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocolVersion":\#(version),"helper":{"name":"owltype-mcp","version":"0.1.0"},"agentClient":{"name":"grok-build","version":"0.9.3"}}}"#)
    return receive()
  }
}

final class OwlAgentBridgeTests: XCTestCase {
  private var directory: URL!
  private var service: FakeService!
  private var bridge: OwlAgentBridge!

  private var socketPath: String { directory.appendingPathComponent("AgentBridge/bridge.sock").path }

  override func setUpWithError() throws {
    // /tmp keeps the socket path inside sun_path's 104 bytes.
    directory = URL(fileURLWithPath: "/tmp", isDirectory: true).appendingPathComponent("owlab-\(UUID().uuidString.prefix(8))")
    service = FakeService()
    bridge = OwlAgentBridge(socketURL: URL(fileURLWithPath: socketPath), verifier: SameUserVerifier(), service: service)
  }

  override func tearDownWithError() throws {
    bridge.stop()
    try? FileManager.default.removeItem(at: directory)
  }

  private func mode(_ path: String) -> mode_t {
    var info = stat()
    XCTAssertEqual(lstat(path, &info), 0)
    return info.st_mode & 0o777
  }

  func testDirectoryIsPrivateAndSocketIsOwnerOnly() throws {
    try FileManager.default.createDirectory(atPath: (socketPath as NSString).deletingLastPathComponent,
                                            withIntermediateDirectories: true, attributes: [.posixPermissions: 0o755])
    try bridge.start()
    XCTAssertEqual(mode((socketPath as NSString).deletingLastPathComponent), 0o700)
    XCTAssertEqual(mode(socketPath), 0o600)
    bridge.stop()
    XCTAssertFalse(FileManager.default.fileExists(atPath: socketPath))
  }

  func testHelloThenCallReachesTheServiceWithTheClientNamed() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let hello = try XCTUnwrap(client.hello())
    XCTAssertEqual(hello["result"]?["protocolVersion"], .number(1))
    XCTAssertEqual(hello["result"]?["app"]?["version"], .string("2.2.0"))
    client.send(#"{"jsonrpc":"2.0","id":2,"method":"owltype_status"}"#)
    XCTAssertEqual(client.receive(), .object(["jsonrpc": .string("2.0"), "id": .number(2), "result": .object(["ok": .bool(true)])]))
    XCTAssertEqual(bridge.queue.sync { service.calls.count }, 1)
    XCTAssertEqual(service.calls.first?.0, .owltypeStatus)
    XCTAssertEqual(service.calls.first?.1.agentClient, .init(name: "grok-build", version: "0.9.3"))
  }

  func testRequestBeforeHelloIsRefused() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    client.send(#"{"jsonrpc":"2.0","id":5,"method":"owltype_status"}"#)
    XCTAssertEqual(client.receive()?["error"]?["code"], .number(-32002))
    XCTAssertTrue(service.calls.isEmpty)
  }

  func testOtherProtocolVersionIsRefusedWithTheSupportedOne() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let answer = client.hello(version: 9)
    XCTAssertEqual(answer?["error"]?["code"], .number(-32001))
    XCTAssertEqual(answer?["error"]?["data"]?["supportedProtocolVersions"], .array([.number(1)]))
  }

  func testMalformedLinesGetContractErrors() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    client.send("not json")
    let parse = client.receive()
    XCTAssertEqual(parse?["error"]?["code"], .number(-32700))
    XCTAssertEqual(parse?["id"], .null)
    _ = client.hello()
    client.send(#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#)
    XCTAssertEqual(client.receive()?["error"]?["code"], .number(-32601))
    client.send(#"{"jsonrpc":"2.0","id":4,"method":"deliver_text","params":{"requestId":"a b","text":"x"}}"#)
    let invalid = client.receive()
    XCTAssertEqual(invalid?["error"]?["code"], .number(-32602))
    XCTAssertEqual(invalid?["error"]?["data"]?["field"], .string("requestId"))
  }

  func testHelloAtLineLimitAndFollowingRequestAreFramedSeparately() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let hello = #"{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocolVersion":1,"helper":{"name":"owltype-mcp","version":"0"}}}"#
    let padding = String(repeating: " ", count: OwlAgentBridgeProtocol.maxLineBytes - hello.utf8.count)
    client.send(hello + padding + "\n" + #"{"jsonrpc":"2.0","id":2,"method":"owltype_status"}"#)
    XCTAssertEqual(client.receive()?["result"]?["protocolVersion"], .number(1))
    XCTAssertEqual(client.receive()?["result"]?["ok"], .bool(true))
  }

  func testOverlongLineIsRefusedWithoutWaitingForANewline() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    client.send(String(repeating: "x", count: OwlAgentBridgeProtocol.maxLineBytes + 1), terminated: false)
    XCTAssertEqual(client.receive()?["error"]?["code"], .number(-32600))
    XCTAssertNil(client.receive(), "the connection is closed")
    XCTAssertTrue(service.calls.isEmpty)
  }

  func testOverlongLineIsRefusedEvenWhenItsNewlineArrivesInTheSameRead() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let padding = String(repeating: "x", count: OwlAgentBridgeProtocol.maxLineBytes)
    client.send(#"{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocolVersion":1,"helper":{"name":"\#(padding)","version":"0"}}}"#)
    let answer = client.receive()
    XCTAssertEqual(answer?["error"]?["code"], .number(-32600))
    XCTAssertNil(client.receive(), "the connection is closed")
    XCTAssertTrue(service.calls.isEmpty)
  }

  func testRefusedPeerIsClosedWithoutAnAnswer() throws {
    bridge = OwlAgentBridge(socketURL: URL(fileURLWithPath: socketPath), verifier: SameUserVerifier(refuse: true), service: service)
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    XCTAssertNil(client.hello())
    XCTAssertTrue(service.calls.isEmpty)
  }

  func testSilentConnectionClosesAfterTheHelloTimeout() throws {
    bridge.helloTimeout = .milliseconds(100)
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let started = Date()
    XCTAssertNil(client.receive())
    XCTAssertLessThan(Date().timeIntervalSince(started), 1.5)
  }

  func testDisconnectCancelsTheRequestInFlight() throws {
    service.holdReplies = true
    try bridge.start()
    var client = TestClient(socketPath)
    XCTAssertEqual(client?.hello()?["result"]?["protocolVersion"], .number(1))
    var expire: (() -> Void)?
    bridge.queue.sync { bridge.scheduleTimeout = { _, _, fire in
      expire = fire
      return {}
    } }
    client?.send(#"{"jsonrpc":"2.0","id":2,"method":"owltype_status"}"#)
    // A pending request keeps the connection past its idle timeout.
    wait(for: [service.received], timeout: 2)
    try bridge.queue.sync {
      try XCTUnwrap(expire)()
      XCTAssertEqual(service.heldRequest?.isCancelled, false)
    }
    XCTAssertEqual(bridge.queue.sync { service.calls.count }, 1)
    client = nil
    wait(for: [service.cancelled], timeout: 2)
  }

  func testStopClosesOpenConnections() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    _ = client.hello()
    bridge.stop()
    XCTAssertNil(client.receive())
    XCTAssertNil(TestClient(socketPath))
  }

  func testRefusesASymlinkedSocketDirectory() throws {
    let elsewhere = directory.appendingPathComponent("elsewhere")
    try FileManager.default.createDirectory(at: elsewhere, withIntermediateDirectories: true)
    try FileManager.default.createSymbolicLink(at: directory.appendingPathComponent("AgentBridge"), withDestinationURL: elsewhere)
    XCTAssertThrowsError(try bridge.start())
  }

  func testPeerPolicyNeedsTheAppTeamAndHelperIdentifier() {
    let team = OwlAgentPeerVerifier.Policy.team("ABCDE12345")
    func info(_ team: String?, _ identifier: String) -> [String: Any] {
      var info: [String: Any] = [kSecCodeInfoIdentifier as String: identifier]
      if let team { info[kSecCodeInfoTeamIdentifier as String] = team }
      return info
    }
    XCTAssertTrue(OwlAgentPeerVerifier.allows(team, info: info("ABCDE12345", "owltype-mcp"), path: nil))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(team, info: info("ZZZZZ99999", "owltype-mcp"), path: nil))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(team, info: info("ABCDE12345", "com.example.tool"), path: nil))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(team, info: info(nil, "owltype-mcp"), path: nil))
    let hash = Data([1, 2, 3])
    let bundled = OwlAgentPeerVerifier.Policy.bundledHelper(path: "/A/Contents/Helpers/owltype-mcp", cdhash: hash)
    XCTAssertTrue(OwlAgentPeerVerifier.allows(bundled, info: [kSecCodeInfoUnique as String: hash], path: "/A/Contents/Helpers/owltype-mcp"))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(bundled, info: [kSecCodeInfoUnique as String: Data([9])], path: "/A/Contents/Helpers/owltype-mcp"))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(bundled, info: [kSecCodeInfoUnique as String: hash], path: "/tmp/owltype-mcp"))
    XCTAssertFalse(OwlAgentPeerVerifier.allows(.refuseAll, info: info("ABCDE12345", "owltype-mcp"), path: nil))
  }

  func testTheProductionVerifierRefusesThisTestProcess() throws {
    bridge = OwlAgentBridge(socketURL: URL(fileURLWithPath: socketPath), verifier: OwlAgentPeerVerifier(), service: service)
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    XCTAssertNil(client.hello())
  }

  func testPeerParentProcessProvenanceAndDisplayName() throws {
    let resolved = OwlAgentBridge.resolveParentProcessName(of: getpid())
    if let resolved {
      XCTAssertFalse(resolved.isEmpty)
      XCTAssertFalse(resolved.contains("/"), "provenance must record basename only")
    }
    XCTAssertNil(OwlAgentBridge.resolveParentProcessName(of: 0))
    XCTAssertNil(OwlAgentBridge.resolveParentProcessName(of: 1))

    let log = OwlAgentCallLog(fileURL: nil)
    func recordedLabel(_ client: OwlAgentBridgeClient) -> String? {
      log.record(.owltypeStatus, from: client, reply: .success(.object([:])))
      return log.records.first?.client
    }
    let helper = OwlAgentBridgeProtocol.Component(name: "owltype-mcp", version: "0.1.0")
    let reported = OwlAgentBridgeProtocol.Component(name: "grok", version: "1.0.70")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: reported, processID: 1, peerProcess: nil)), "grok 1.0.70")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: reported, processID: 1, peerProcess: "Grok")), "grok 1.0.70")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: reported, processID: 1, peerProcess: "Terminal")), "grok 1.0.70 (Terminal)")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: nil, processID: 1, peerProcess: "node")), "owltype-mcp 0.1.0 (node)")
    let emptyName = OwlAgentBridgeProtocol.Component(name: "", version: "1.0")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: emptyName, processID: 1, peerProcess: "node")), "node")
    let dirty = OwlAgentBridgeProtocol.Component(name: "evil\r\nfake\t", version: "1.0\u{1B}\u{7F}")
    XCTAssertEqual(recordedLabel(OwlAgentBridgeClient(helper: helper, agentClient: dirty, processID: 1, peerProcess: "Terminal\n")), "evil fake 1.0 (Terminal)")
  }

  func testFloatNullAndOversizedHelloParamsReturnInvalidParamsWithRequestID() throws {
    try bridge.start()
    let client = try XCTUnwrap(TestClient(socketPath))
    let longName = String(repeating: "x", count: 129)
    client.send(#"{"jsonrpc":"2.0","id":9,"method":"hello","params":{"protocolVersion":1,"helper":{"name":"owltype-mcp","version":"0.1.0"},"agentClient":{"name":"\#(longName)","version":"1.0"}}}"#)
    let badHello = try XCTUnwrap(client.receive())
    XCTAssertEqual(badHello["id"], .number(9))
    XCTAssertEqual(badHello["error"]?["code"], .number(-32602))

    _ = client.hello()
    let cases: [(Int, String)] = [
      (20, #"{"jsonrpc":"2.0","id":20,"method":"owltype_snapshot","params":{"sections":null}}"#),
      (30, #"{"jsonrpc":"2.0","id":30,"method":"owltype_query","params":{"domain":"pins","limit":5.0}}"#),
      (41, #"{"jsonrpc":"2.0","id":41,"method":"owltype_act","params":{"action":"set_keyboard_option","params":{"key":"pageSize","value":6.0}}}"#)
    ]
    for (expectedID, payload) in cases {
      client.send(payload)
      let response = try XCTUnwrap(client.receive())
      XCTAssertEqual(response["id"], .number(Double(expectedID)))
      XCTAssertEqual(response["error"]?["code"], .number(-32602), payload)
    }
  }
}

final class OwlAgentAccessTests: XCTestCase {
  private var defaults: UserDefaults!
  private var directory: URL!

  override func setUp() {
    defaults = makeIsolatedDefaults(prefix: "OwlAgentAccessTests")
    directory = URL(fileURLWithPath: "/tmp", isDirectory: true).appendingPathComponent("owlaa-\(UUID().uuidString.prefix(8))")
  }

  override func tearDown() {
    defaults = nil
    try? FileManager.default.removeItem(at: directory)
  }

  private func access() -> OwlAgentAccess {
    let access = OwlAgentAccess(defaults: defaults)
    access.inputSnapshot = { OwlAgentInputSnapshot(schemaID: "wubi86_jidian", asciiMode: true) }
    access.resourceGeneration = { "generation-7" }
    access.loadLibrary = {
      var exposed = OwlTemplateEntry(title: "签名", body: "此致")
      exposed.isExposedToAgents = true
      var second = OwlTemplateEntry(title: "问候", body: "你好")
      second.isExposedToAgents = true
      return OwlTemplateLibrary(entries: [exposed, second, OwlTemplateEntry(title: "私有", body: "不开放")])
    }
    return access
  }

  private func waitForMain() {
    let drained = expectation(description: "main queue")
    DispatchQueue.main.async { drained.fulfill() }
    wait(for: [drained], timeout: 2)
  }

  func testOffByDefaultAndFollowsTheSwitch() {
    XCTAssertFalse(OwlAgentAccessPreferences.isEnabled(defaults))
    let access = access()
    let socket = directory.appendingPathComponent("AgentBridge/bridge.sock")
    access.start { OwlAgentBridge(socketURL: socket, verifier: SameUserVerifier(), service: $0) }
    XCTAssertNil(access.bridge)
    XCTAssertFalse(FileManager.default.fileExists(atPath: socket.path))

    OwlAgentAccessPreferences.setEnabled(true, defaults)
    waitForMain()
    XCTAssertNotNil(access.bridge)
    XCTAssertNotNil(TestClient(socket.path))
    XCTAssertTrue(FileManager.default.fileExists(atPath: socket.path))

    OwlAgentAccessPreferences.setEnabled(false, defaults)
    waitForMain()
    XCTAssertNil(access.bridge)
    XCTAssertFalse(FileManager.default.fileExists(atPath: socket.path))
  }

  func testCallingStartTwiceDoesNotDoubleObserveOrCrashAfterDeinit() {
    let socket = directory.appendingPathComponent("AgentBridge/bridge.sock")
    var firstFactoryCalls = 0
    var secondFactoryCalls = 0
    weak var weakAccess: OwlAgentAccess?

    autoreleasepool {
      let instance = access()
      weakAccess = instance
      instance.start {
        firstFactoryCalls += 1
        return OwlAgentBridge(socketURL: socket, verifier: SameUserVerifier(), service: $0)
      }
      instance.start {
        secondFactoryCalls += 1
        return OwlAgentBridge(socketURL: socket, verifier: SameUserVerifier(), service: $0)
      }

      OwlAgentAccessPreferences.setEnabled(true, defaults)
      waitForMain()
      XCTAssertEqual(firstFactoryCalls, 0)
      XCTAssertEqual(secondFactoryCalls, 1)
      XCTAssertNotNil(instance.bridge)

      OwlAgentAccessPreferences.setEnabled(false, defaults)
      waitForMain()
      XCTAssertNil(instance.bridge)

      OwlAgentAccessPreferences.setEnabled(true, defaults)
      waitForMain()
      XCTAssertEqual(secondFactoryCalls, 2)
    }

    waitForMain()
    XCTAssertNil(weakAccess)
    OwlAgentAccessPreferences.setEnabled(false, defaults)
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    OwlAgentAccessPreferences.setEnabled(false, defaults)
    waitForMain()
    XCTAssertEqual(secondFactoryCalls, 2)
  }

  private func answer(_ access: OwlAgentAccess, _ call: OwlAgentBridgeProtocol.Call) -> OwlAgentBridgeReply? {
    let done = expectation(description: "reply")
    var result: OwlAgentBridgeReply?
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    access.handle(call, from: client, cancellation: OwlAgentBridgeCancellation()) {
      result = $0
      done.fulfill()
    }
    wait(for: [done], timeout: 2)
    return result
  }

  func testCallsWhileSwitchedOffAreRefused() {
    guard case .failure(let error) = answer(access(), .owltypeStatus) else { return XCTFail("expected a refusal") }
    XCTAssertEqual(error.code, .agentAccessDisabled)
  }

  @MainActor
  func testDisconnectBeforeMainHandoffDoesNotTouchInputOrDelivery() {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    let access = access()
    access.inputSnapshot = {
      XCTFail("disconnected status request read input state")
      return .init(schemaID: "", asciiMode: false)
    }
    access.makeDeliveryCoordinator = {
      XCTFail("disconnected delivery request initialized delivery")
      return OwlAgentDeliveryCoordinator(host: OwlAgentLiveDeliveryHost(), preview: { OwlAgentDeliveryPanel() })
    }
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    let drained = expectation(description: "main handoffs drained")
    for call: OwlAgentBridgeProtocol.Call in [.owltypeStatus, .deliverText(.init(requestId: "retired", text: "test"))] {
      let cancellation = OwlAgentBridgeCancellation()
      access.handle(call, from: client, cancellation: cancellation) { _ in XCTFail("disconnected request replied") }
      cancellation.cancel()
    }
    DispatchQueue.main.async { drained.fulfill() }
    wait(for: [drained], timeout: 2)
  }

  func testStatusIsTheRedactedContractShape() throws {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    guard case .success(let value) = answer(access(), .owltypeStatus) else { return XCTFail("expected a status") }
    let status = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.Status.self, from: value)
    XCTAssertEqual(status.inputSchema, .init(id: "wubi86_jidian", name: "极点五笔86"))
    XCTAssertEqual(status.inputMode, .english)
    XCTAssertEqual(status.resourceGeneration, "generation-7")
    XCTAssertEqual(status.exposedTemplateCount, 2)
  }

  private func configuredAccess() -> OwlAgentAccess {
    let instance = access()
    instance.isSecureInputEnabled = { false }
    instance.keyboardSnapshot = {
      OwlAgentKeyboardSnapshot(
        inputMethod: "pinyin", doublePinyinScheme: "flypy", wubiScheme: "jidian86", pageSize: 5,
        fuzzyMask: 3, keyboardRerankEnabled: true, settledRerankEnabled: false,
        appEnglishBundleIDs: ["com.microsoft.VSCode", "com.apple.Terminal"], rememberAppMode: true
      )
    }
    instance.pinsSnapshot = {
      let items = (0..<120).map { OwlAgentBridgeProtocol.PinnedWord(code: "code\($0)", text: "词\($0)", traditional: false) }
      return OwlAgentPinsSnapshot(revision: 9, items: items)
    }
    instance.providerMetadataSnapshot = {
      OwlAgentProvidersSnapshot(
        cloudEnabled: true, voiceInputEnabled: false, selectionMenuEnabled: true,
        profiles: [
          OwlAgentProviderMetadata(
            id: "p1", name: "DeepSeek",
            endpoint: ["https://", "user", ":", "secret-key", "@api.deepseek.com:443/v1/chat?token=leak"].joined(),
            model: "deepseek-chat", isDefault: true, verifiedAt: Date(timeIntervalSince1970: 1_765_706_400)
          ),
          OwlAgentProviderMetadata(
            id: "p2", name: "Opaque",
            endpoint: "https:sk-secret-token",
            model: "m", isDefault: false, verifiedAt: nil
          ),
          OwlAgentProviderMetadata(
            id: "p3", name: "Backslash",
            endpoint: "https://api.deepseek.com\\v1\\secret",
            model: "m", isDefault: false, verifiedAt: nil
          )
        ]
      )
    }
    instance.tisDiagnosticsReport = {
      let homePrefix = ["/", "Users", "/"].joined()
      let identity = OwlTISReport.Identity(
        expectedBundleID: OwlInstaller.inputSourcePrefix,
        expectedSourceIDs: [OwlInstaller.InputMode.hans.rawValue],
        primarySourceID: OwlInstaller.InputMode.hans.rawValue,
        installPath: "/Library/Input Methods/Owltype.app", installed: true,
        installedBundleID: OwlInstaller.inputSourcePrefix, bundleIDMatches: true,
        runningBundlePath: "\(homePrefix)tester/DerivedData/Owltype.app", installCode: nil
      )
      let dataRoot = OwlTISReport.DataRoot(path: "\(homePrefix)tester/Library/Application Support/Owltype", exists: true, code: nil)
      let claims = LSClaimReport(bundleID: OwlInstaller.inputSourcePrefix, claimCount: 1, unsignedCount: 0, claims: [], code: nil, detail: "ok")
      let layers = [
        LayerResult(layer: .register, ok: true, code: nil, detail: "checked at \(homePrefix)tester/Library"),
        LayerResult(layer: .menuVisible, ok: nil, code: nil, detail: "read-only ceiling")
      ]
      let summary = OwlTISReport.Summary(code: nil, userMessage: nil, firstFailingLayer: nil,
                                         actionable: "healthy at \(homePrefix)tester/Library")
      return OwlTISReport(identity: identity, dataRoot: dataRoot, launchServices: claims,
                          currentSourceID: OwlInstaller.InputMode.hans.rawValue, sources: [], layers: layers, summary: summary)
    }
    instance.hostCapabilityFact = {
      OwlAgentHostCapabilityFact(bundleID: "com.google.Chrome", isSecureInput: false, linksElectronFramework: false)
    }
    return instance
  }

  func testSnapshotDefaultsAndFullSectionRedaction() throws {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    let instance = configuredAccess()

    guard case .success(let defaultVal) = answer(instance, .owltypeSnapshot(.init(sections: nil))) else {
      return XCTFail("expected default snapshot")
    }
    let defaultSnap = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.SnapshotResult.self, from: defaultVal)
    XCTAssertEqual(defaultSnap.sections, [.status, .keyboard, .agent])
    XCTAssertNotNil(defaultSnap.status)
    XCTAssertNotNil(defaultSnap.keyboard)
    XCTAssertNotNil(defaultSnap.agent)
    XCTAssertNil(defaultSnap.providers)
    XCTAssertEqual(defaultSnap.agent?.allowConfigWrite, false)
    XCTAssertEqual(defaultSnap.agent?.contractVersion, 2)
    XCTAssertEqual(defaultSnap.keyboard?.appEnglishBundleIDs, ["com.apple.Terminal", "com.microsoft.VSCode"])
    XCTAssertEqual(defaultSnap.keyboard?.fuzzyPinyinEnabled, true)

    guard case .success(let fullVal) = answer(instance, .owltypeSnapshot(.init(sections: OwlAgentBridgeProtocol.SnapshotSection.allCases))) else {
      return XCTFail("expected full snapshot")
    }
    let fullSnap = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.SnapshotResult.self, from: fullVal)
    XCTAssertEqual(fullSnap.templatesSummary?.exposedCount, 2)
    XCTAssertEqual(fullSnap.templatesSummary?.totalCount, 3)
    XCTAssertEqual(fullSnap.pins?.count, 120)
    XCTAssertEqual(fullSnap.pins?.truncated, true)
    XCTAssertEqual(fullSnap.pins?.items.count, 100)
    XCTAssertEqual(fullSnap.providers?.profiles.map(\.endpointHost), ["api.deepseek.com", "", "api.deepseek.com"])
    XCTAssertEqual(fullSnap.diagnostics?.tisStatus, "ok")
    XCTAssertEqual(fullSnap.diagnostics?.isOwltypeSelected, true)
    let serialized = String(decoding: fullVal.data, as: UTF8.self)
    XCTAssertFalse(serialized.contains("secret-key"))
    XCTAssertFalse(serialized.contains("sk-secret-token"))
    XCTAssertFalse(serialized.contains("secret"))
    XCTAssertFalse(serialized.contains("token=leak"))
    XCTAssertFalse(serialized.contains("私有"))
    XCTAssertFalse(serialized.contains("不开放"))
  }

  func testTisDiagnosticsExecutesOnMainThreadForSnapshotAndQuery() throws {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    let instance = configuredAccess()
    var mainThreadChecks: [Bool] = []
    let baseReport = instance.tisDiagnosticsReport
    instance.tisDiagnosticsReport = {
      mainThreadChecks.append(Thread.isMainThread)
      return baseReport()
    }
    let client = OwlAgentBridgeClient(helper: .init(name: "owltype-mcp", version: "0.1.0"), agentClient: nil, processID: 1)
    for call: OwlAgentBridgeProtocol.Call in [
      .owltypeSnapshot(.init(sections: [.diagnostics])),
      .owltypeQuery(.init(domain: .tisDiagnostics, limit: nil, query: nil))
    ] {
      let done = expectation(description: "off-main call")
      var reply: OwlAgentBridgeReply?
      DispatchQueue.global(qos: .userInitiated).async {
        instance.handle(call, from: client, cancellation: OwlAgentBridgeCancellation()) {
          reply = $0
          done.fulfill()
        }
      }
      wait(for: [done], timeout: 2)
      guard case .success = reply else { return XCTFail("expected success") }
    }
    XCTAssertEqual(mainThreadChecks, [true, true], "Carbon TIS diagnostics must run on the main thread")
  }

  func testQueryCoversAllSixDomainsWithRedaction() throws {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    let instance = configuredAccess()

    guard case .success(let tplVal) = answer(instance, .owltypeQuery(.init(domain: .templates, limit: 10, query: "签"))) else {
      return XCTFail("expected templates query")
    }
    let tplRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: tplVal)
    if case .templates(let total, let truncated, let templates) = tplRes {
      XCTAssertEqual(total, 1)
      XCTAssertFalse(truncated)
      XCTAssertEqual(templates.map(\.title), ["签名"])
    } else { XCTFail("wrong domain") }

    guard case .success(let pinVal) = answer(instance, .owltypeQuery(.init(domain: .pins, limit: 5, query: "code1"))) else {
      return XCTFail("expected pins query")
    }
    let pinRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: pinVal)
    if case .pins(_, let truncated, let revision, let pins) = pinRes {
      XCTAssertTrue(truncated)
      XCTAssertEqual(revision, 9)
      XCTAssertEqual(pins.count, 5)
    } else { XCTFail("wrong domain") }

    guard case .success(let catVal) = answer(instance, .owltypeQuery(.init(domain: .keyboardCatalog, limit: 50, query: "fuzzy"))) else {
      return XCTFail("expected keyboard catalog query")
    }
    let catRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: catVal)
    if case .keyboardCatalog(let total, _, let options, let schemas) = catRes {
      XCTAssertEqual(total, 9)
      XCTAssertEqual(options.count, 9)
      XCTAssertFalse(schemas.isEmpty)
    } else { XCTFail("wrong domain") }

    guard case .success(let tisVal) = answer(instance, .owltypeQuery(.init(domain: .tisDiagnostics, limit: nil, query: nil))) else {
      return XCTFail("expected tis diagnostics query")
    }
    let tisText = String(decoding: tisVal.data, as: UTF8.self)
    XCTAssertFalse(tisText.contains("tester"), "user home directory must be redacted")
    let tisRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: tisVal)
    if case .tisDiagnostics(let payload) = tisRes {
      XCTAssertEqual(payload.tisStatus, "ok")
      XCTAssertTrue(payload.isOwltypeSelected)
      XCTAssertEqual(payload.layers.count, 2)
    } else { XCTFail("wrong domain") }

    guard case .success(let capVal) = answer(instance, .owltypeQuery(.init(domain: .hostCapability, limit: nil, query: nil))) else {
      return XCTFail("expected host capability query")
    }
    let capRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: capVal)
    if case .hostCapability(let payload) = capRes {
      XCTAssertEqual(payload.bundleId, "com.google.Chrome")
      XCTAssertFalse(payload.allowsSelectedRange)
      XCTAssertFalse(payload.allowsSurroundingText)
      XCTAssertEqual(payload.selectedRangeReason, "deniedChromiumClient")
    } else { XCTFail("wrong domain") }

    guard case .success(let logVal) = answer(instance, .owltypeQuery(.init(domain: .callLog, limit: 10, query: nil))) else {
      return XCTFail("expected call log query")
    }
    let logRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.QueryResult.self, from: logVal)
    if case .callLog(let total, _, let entries) = logRes {
      XCTAssertGreaterThanOrEqual(total, 5)
      XCTAssertFalse(entries.isEmpty)
    } else { XCTFail("wrong domain") }
  }

  func testActRefusesByDefaultWithCapabilityDisabledAndMutatesNothing() {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    XCTAssertFalse(OwlAgentAccessPreferences.isConfigWriteAllowed(defaults))
    let instance = configuredAccess()
    var mutated = false
    instance.applyInputMode = { _ in mutated = true; return OwlAgentActionOutcome(applied: true, detail: nil) }
    instance.applyKeyboardOption = { _ in mutated = true; return true }
    instance.applyAppEnglish = { _, _ in mutated = true; return true }
    instance.applyPinWord = { _, _, _, _ in mutated = true; return OwlAgentActionOutcome(applied: true, detail: nil) }
    instance.redeployEngine = { mutated = true; return true }

    let calls: [OwlAgentBridgeProtocol.ActParams] = [
      .init(action: .setInputMode, params: ["mode": .string("english")]),
      .init(action: .setKeyboardOption, params: ["key": .string("pageSize"), "value": .number(6)]),
      .init(action: .setAppEnglish, params: ["bundleId": .string("com.apple.Terminal"), "enabled": .bool(true)]),
      .init(action: .pinWord, params: ["code": .string("famo"), "text": .string("法墨")]),
      .init(action: .unpinWord, params: ["code": .string("famo"), "text": .string("法墨")]),
      .init(action: .redeployEngine, params: nil)
    ]
    for call in calls {
      guard case .failure(let error) = answer(instance, .owltypeAct(call)) else {
        return XCTFail("expected capability_disabled for \(call.action.rawValue)")
      }
      XCTAssertEqual(error.code, .capabilityDisabled)
    }
    XCTAssertFalse(mutated, "no writer may execute while OwlAgentAllowConfigWrite is false")
  }

  func testActExecutesAllSixReversibleActionsWhenAllowed() throws {
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    OwlAgentAccessPreferences.setConfigWriteAllowed(true, defaults)
    let instance = configuredAccess()

    var recordedMode: Bool?
    var recordedWrites: [OwlAgentKeyboardOptionWrite] = []
    var recordedAppEnglish: (String, Bool)?
    var recordedPins: [(String, String, Bool, Bool)] = []
    var redeployed = 0

    instance.applyInputMode = { recordedMode = $0; return OwlAgentActionOutcome(applied: true, detail: $0 ? "inputMode=english" : "inputMode=chinese") }
    instance.applyKeyboardOption = { recordedWrites.append($0); return true }
    instance.applyAppEnglish = { recordedAppEnglish = ($0, $1); return true }
    instance.applyPinWord = { code, text, trad, pin in
      recordedPins.append((code, text, trad, pin))
      return OwlAgentActionOutcome(applied: true, detail: pin ? "pinned" : "unpinned")
    }
    instance.redeployEngine = { redeployed += 1; return true }

    guard case .success(let modeVal) = answer(instance, .owltypeAct(.init(action: .setInputMode, params: ["mode": .string("english")]))) else {
      return XCTFail("expected set_input_mode success")
    }
    XCTAssertEqual(try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.ActResult.self, from: modeVal).applied, true)
    XCTAssertEqual(recordedMode, true)

    guard case .success = answer(instance, .owltypeAct(.init(action: .setKeyboardOption, params: ["key": .string("pageSize"), "value": .number(7)]))),
          case .success = answer(instance, .owltypeAct(.init(action: .setKeyboardOption, params: ["key": .string("fuzzy.zhz"), "value": .bool(true)]))) else {
      return XCTFail("expected set_keyboard_option success")
    }
    XCTAssertEqual(recordedWrites.map(\.key), ["pageSize", "fuzzy.zhz"])
    XCTAssertEqual(recordedWrites[0].intValue, 7)
    XCTAssertEqual(recordedWrites[1].boolValue, true)

    guard case .success = answer(instance, .owltypeAct(.init(action: .setAppEnglish, params: ["bundleId": .string("com.apple.Terminal"), "enabled": .bool(true)]))) else {
      return XCTFail("expected set_app_english success")
    }
    XCTAssertEqual(recordedAppEnglish?.0, "com.apple.Terminal")
    XCTAssertEqual(recordedAppEnglish?.1, true)

    guard case .success = answer(instance, .owltypeAct(.init(action: .pinWord, params: ["code": .string("famo"), "text": .string("法墨"), "traditional": .bool(false)]))),
          case .success = answer(instance, .owltypeAct(.init(action: .unpinWord, params: ["code": .string("famo"), "text": .string("法墨")]))) else {
      return XCTFail("expected pin/unpin success")
    }
    XCTAssertEqual(recordedPins.count, 2)
    XCTAssertEqual(recordedPins[0].3, true)
    XCTAssertEqual(recordedPins[1].3, false)

    guard case .success(let redeployVal) = answer(instance, .owltypeAct(.init(action: .redeployEngine, params: nil))) else {
      return XCTFail("expected redeploy success")
    }
    let redeployRes = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.ActResult.self, from: redeployVal)
    XCTAssertTrue(redeployRes.applied)
    XCTAssertEqual(redeployed, 1)

    guard case .failure(let badKey) = answer(instance, .owltypeAct(.init(action: .setKeyboardOption, params: ["key": .string("OwlAgentAllowConfigWrite"), "value": .bool(true)]))) else {
      return XCTFail("expected invalid_params for forbidden key")
    }
    XCTAssertEqual(badKey.code, .invalidParams)
    XCTAssertEqual(badKey.data?.field, "key")
  }

  @MainActor
  func testSetInputModeReportsNoActiveSessionAndLiveRollbackRestoresPreferences() {
    var posted: [Bool] = []
    let noSession = OwlAgentAccess.liveApplyInputMode(true, hasActiveSession: false) { posted.append($0) }
    XCTAssertEqual(noSession, OwlAgentActionOutcome(applied: false, detail: "no_active_session"))
    XCTAssertTrue(posted.isEmpty)
    let active = OwlAgentAccess.liveApplyInputMode(true, hasActiveSession: true) { posted.append($0) }
    XCTAssertEqual(active, OwlAgentActionOutcome(applied: true, detail: "inputMode=english"))
    XCTAssertEqual(posted, [true])

    let origPageSize = OwlKeyboardPreferences.pageSize
    let origMethod = OwlKeyboardPreferences.inputMethod
    let origShift = OwlKeyboardPreferences.shiftSwitchCJK
    let origZhz = OwlFuzzyPreferences.zhz
    let origApps = OwlKeyboardPreferences.appEnglishBundleIDs
    defer {
      OwlKeyboardPreferences.pageSize = origPageSize
      OwlKeyboardPreferences.inputMethod = origMethod
      OwlKeyboardPreferences.shiftSwitchCJK = origShift
      OwlFuzzyPreferences.zhz = origZhz
      OwlKeyboardPreferences.appEnglishBundleIDs = origApps
    }

    let pageWrite = OwlAgentKeyboardOptionWrite(key: "pageSize", category: "selection", boolValue: nil,
                                                intValue: origPageSize == 7 ? 6 : 7, stringValue: nil, reappliesConfiguration: true)
    XCTAssertFalse(OwlAgentAccess.liveApplyKeyboardOption(pageWrite, applyConfig: { _ in false }))
    XCTAssertEqual(OwlKeyboardPreferences.pageSize, origPageSize)

    let methodWrite = OwlAgentKeyboardOptionWrite(key: "inputMethod", category: "selection", boolValue: nil, intValue: nil,
                                                  stringValue: origMethod == .wubi ? "pinyin" : "wubi", reappliesConfiguration: true)
    XCTAssertFalse(OwlAgentAccess.liveApplyKeyboardOption(methodWrite, applyConfig: { _ in true }, selectSchema: { _ in false }))
    XCTAssertEqual(OwlKeyboardPreferences.inputMethod, origMethod)

    let switchWrite = OwlAgentKeyboardOptionWrite(key: "shiftSwitchCJK", category: "switch", boolValue: !origShift,
                                                  intValue: nil, stringValue: nil, reappliesConfiguration: true)
    XCTAssertFalse(OwlAgentAccess.liveApplyKeyboardOption(switchWrite, applyConfig: { _ in false }))
    XCTAssertEqual(OwlKeyboardPreferences.shiftSwitchCJK, origShift)

    let fuzzyWrite = OwlAgentKeyboardOptionWrite(key: "fuzzy.zhz", category: "fuzzy", boolValue: !origZhz,
                                                 intValue: nil, stringValue: nil, reappliesConfiguration: true)
    XCTAssertFalse(OwlAgentAccess.liveApplyKeyboardOption(fuzzyWrite, applyConfig: { _ in false }))
    XCTAssertEqual(OwlFuzzyPreferences.zhz, origZhz)

    XCTAssertFalse(OwlAgentAccess.liveApplyAppEnglish(bundleID: "com.example.Rollback", enabled: true, applyConfig: { _ in false }))
    XCTAssertEqual(OwlKeyboardPreferences.appEnglishBundleIDs, origApps)
  }

  @MainActor
  func testUnpinWordIsIdempotentWithoutIncrementingRevision() {
    let pinStore = OwlPinnedWords(defaults: defaults)
    XCTAssertEqual(pinStore.revision, 0)

    let firstPin = OwlAgentAccess.liveApplyPinWord(code: "famo", text: "法墨", traditional: false, pin: true, store: pinStore)
    XCTAssertEqual(firstPin, OwlAgentActionOutcome(applied: true, detail: "pinned"))
    XCTAssertEqual(pinStore.revision, 1)

    let dupPin = OwlAgentAccess.liveApplyPinWord(code: "famo", text: "法墨", traditional: false, pin: true, store: pinStore)
    XCTAssertEqual(dupPin, OwlAgentActionOutcome(applied: true, detail: "already_pinned"))
    XCTAssertEqual(pinStore.revision, 1)

    let firstUnpin = OwlAgentAccess.liveApplyPinWord(code: "famo", text: "法墨", traditional: false, pin: false, store: pinStore)
    XCTAssertEqual(firstUnpin, OwlAgentActionOutcome(applied: true, detail: "unpinned"))
    XCTAssertEqual(pinStore.revision, 2)

    let repeatedUnpin = OwlAgentAccess.liveApplyPinWord(code: "famo", text: "法墨", traditional: false, pin: false, store: pinStore)
    XCTAssertEqual(repeatedUnpin, OwlAgentActionOutcome(applied: true, detail: "not_pinned"))
    XCTAssertEqual(pinStore.revision, 2, "unpinning a missing word must not increment revision")
  }
}

/// The built owltype-mcp (bin/, from scripts/build-rust-ffi.sh) against this bridge, with the real
/// signature check: MCP in on the helper's stdin, the bridge's status out as structured content.
final class OwlAgentHelperInteropTests: XCTestCase {
  func testRealHelperIsAdmittedAndAnswersOwltypeStatus() throws {
    let built = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .appendingPathComponent("bin/owltype-mcp")
    try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: built.path), "bin/owltype-mcp is not built")
    let directory = URL(fileURLWithPath: "/tmp", isDirectory: true).appendingPathComponent("owlhi-\(UUID().uuidString.prefix(8))")
    defer { try? FileManager.default.removeItem(at: directory) }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    // strip leaves the linker's signature invalid; the App signs its copy, so this test signs its own.
    let helper = directory.appendingPathComponent("owltype-mcp")
    try FileManager.default.copyItem(at: built, to: helper)
    let sign = Process()
    sign.executableURL = URL(fileURLWithPath: "/usr/bin/codesign")
    sign.arguments = ["--force", "--sign", "-", helper.path]
    try sign.run()
    sign.waitUntilExit()
    XCTAssertEqual(sign.terminationStatus, 0)
    var code: SecStaticCode?
    var info: CFDictionary?
    XCTAssertEqual(SecStaticCodeCreateWithPath(helper as CFURL, [], &code), errSecSuccess)
    XCTAssertEqual(SecCodeCopySigningInformation(code!, SecCSFlags(rawValue: kSecCSSigningInformation), &info), errSecSuccess)
    let cdhash = try XCTUnwrap((info as? [String: Any])?[kSecCodeInfoUnique as String] as? Data)

    let defaults = makeIsolatedDefaults(prefix: "OwlAgentHelperInteropTests")
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    let access = OwlAgentAccess(defaults: defaults)
    access.inputSnapshot = { OwlAgentInputSnapshot(schemaID: "rime_ice", asciiMode: false) }
    access.resourceGeneration = { "generation-1" }
    let socket = directory.appendingPathComponent("AgentBridge/bridge.sock")
    let policy = OwlAgentPeerVerifier.Policy.bundledHelper(path: helper.resolvingSymlinksInPath().path, cdhash: cdhash)
    let bridge = OwlAgentBridge(socketURL: socket, verifier: OwlAgentPeerVerifier(policy: policy), service: access)
    try bridge.start()
    defer { bridge.stop() }

    let process = Process()
    process.executableURL = helper
    process.environment = ["OWLTYPE_AGENT_BRIDGE_SOCKET": socket.path]
    let input = Pipe()
    let output = Pipe()
    process.standardInput = input
    process.standardOutput = output
    try process.run()
    defer { process.terminate() }
    let messages = [
      #"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"interop-test","version":"1"}}}"#,
      #"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
      #"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"owltype_status","arguments":{}}}"#
    ]
    input.fileHandleForWriting.write(Data((messages.joined(separator: "\n") + "\n").utf8))

    // Read off the main thread: owltype_status takes its snapshot on the main queue, which the
    // expectation wait keeps running.
    let answered = expectation(description: "tools/call answer")
    let lock = NSLock()
    var buffer = Data()
    var answer: OwlJSONValue?
    output.fileHandleForReading.readabilityHandler = { handle in
      lock.withLock {
        buffer.append(handle.availableData)
        guard answer == nil else { return }
        for line in buffer.split(separator: 0x0A) {
          if let value = try? JSONDecoder().decode(OwlJSONValue.self, from: Data(line)), value["id"] == .number(2) {
            answer = value
            answered.fulfill()
          }
        }
      }
    }
    wait(for: [answered], timeout: 10)
    output.fileHandleForReading.readabilityHandler = nil
    let result = try XCTUnwrap(answer?["result"])
    XCTAssertEqual(result["isError"], .bool(false), "\(result)")
    let status = try OwlAgentBridgeProtocol.decodeStrict(OwlAgentBridgeProtocol.Status.self, from: try XCTUnwrap(result["structuredContent"]))
    XCTAssertEqual(status.inputSchema, .init(id: "rime_ice", name: "雾凇拼音"))
    XCTAssertEqual(status.resourceGeneration, "generation-1")
  }

  func testRealHelperExposesEightToolsAndEnforcesSnapshotRedactionAndActGate() throws {
    let built = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .appendingPathComponent("bin/owltype-mcp")
    try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: built.path), "bin/owltype-mcp is not built")
    let directory = URL(fileURLWithPath: "/tmp", isDirectory: true).appendingPathComponent("owlhi8-\(UUID().uuidString.prefix(8))")
    defer { try? FileManager.default.removeItem(at: directory) }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let helper = directory.appendingPathComponent("owltype-mcp")
    try FileManager.default.copyItem(at: built, to: helper)
    let sign = Process()
    sign.executableURL = URL(fileURLWithPath: "/usr/bin/codesign")
    sign.arguments = ["--force", "--sign", "-", helper.path]
    try sign.run()
    sign.waitUntilExit()
    XCTAssertEqual(sign.terminationStatus, 0)
    var code: SecStaticCode?
    var info: CFDictionary?
    XCTAssertEqual(SecStaticCodeCreateWithPath(helper as CFURL, [], &code), errSecSuccess)
    XCTAssertEqual(SecCodeCopySigningInformation(code!, SecCSFlags(rawValue: kSecCSSigningInformation), &info), errSecSuccess)
    let cdhash = try XCTUnwrap((info as? [String: Any])?[kSecCodeInfoUnique as String] as? Data)

    let defaults = makeIsolatedDefaults(prefix: "OwlAgentHelperInterop8Tests")
    OwlAgentAccessPreferences.setEnabled(true, defaults)
    OwlAgentAccessPreferences.setConfigWriteAllowed(false, defaults)
    let access = OwlAgentAccess(defaults: defaults)
    access.inputSnapshot = { OwlAgentInputSnapshot(schemaID: "rime_ice", asciiMode: false) }
    access.resourceGeneration = { "generation-2" }
    access.providerMetadataSnapshot = {
      OwlAgentProvidersSnapshot(
        cloudEnabled: true, voiceInputEnabled: false, selectionMenuEnabled: true,
        profiles: [OwlAgentProviderMetadata(id: "p1", name: "DeepSeek",
                                            endpoint: ["https://", "user", ":", "topsecret", "@api.deepseek.com/v1?k=1"].joined(),
                                            model: "deepseek-chat", isDefault: true, verifiedAt: nil)]
      )
    }
    var switchedASCII: Bool?
    access.applyInputMode = { switchedASCII = $0; return OwlAgentActionOutcome(applied: true, detail: $0 ? "inputMode=english" : "inputMode=chinese") }

    let socket = directory.appendingPathComponent("AgentBridge/bridge.sock")
    let policy = OwlAgentPeerVerifier.Policy.bundledHelper(path: helper.resolvingSymlinksInPath().path, cdhash: cdhash)
    let bridge = OwlAgentBridge(socketURL: socket, verifier: OwlAgentPeerVerifier(policy: policy), service: access)
    try bridge.start()
    defer { bridge.stop() }

    let process = Process()
    process.executableURL = helper
    process.environment = ["OWLTYPE_AGENT_BRIDGE_SOCKET": socket.path]
    let input = Pipe()
    let output = Pipe()
    process.standardInput = input
    process.standardOutput = output
    try process.run()
    defer { process.terminate() }

    let lock = NSLock()
    var buffer = Data()
    var replies: [Int: OwlJSONValue] = [:]
    var waitingID: Int?
    var waitingExpectation: XCTestExpectation?
    output.fileHandleForReading.readabilityHandler = { handle in
      let chunk = handle.availableData
      guard !chunk.isEmpty else { return }
      lock.withLock {
        buffer.append(chunk)
        while let newline = buffer.firstIndex(of: 0x0A) {
          let line = Data(buffer[buffer.startIndex..<newline])
          buffer.removeSubrange(buffer.startIndex...newline)
          if let value = try? JSONDecoder().decode(OwlJSONValue.self, from: line),
             case .number(let num) = value["id"] {
            let id = Int(num)
            replies[id] = value
            if waitingID == id, let exp = waitingExpectation {
              waitingID = nil
              waitingExpectation = nil
              exp.fulfill()
            }
          }
        }
      }
    }
    defer { output.fileHandleForReading.readabilityHandler = nil }

    func rpc(_ id: Int, _ line: String) throws -> OwlJSONValue {
      let exp = expectation(description: "rpc-\(id)")
      lock.withLock {
        if replies[id] != nil {
          exp.fulfill()
        } else {
          waitingID = id
          waitingExpectation = exp
        }
      }
      input.fileHandleForWriting.write(Data((line + "\n").utf8))
      wait(for: [exp], timeout: 10)
      return try XCTUnwrap(lock.withLock { replies[id] })
    }

    _ = try rpc(1, #"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"interop-8","version":"2"}}}"#)
    input.fileHandleForWriting.write(Data((#"{"jsonrpc":"2.0","method":"notifications/initialized"}"# + "\n").utf8))

    let listReply = try rpc(2, #"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
    guard case .array(let tools) = listReply["result"]?["tools"] else { return XCTFail("expected tools array") }
    let names = tools.compactMap { tool -> String? in if case .string(let name) = tool["name"] { return name }; return nil }
    XCTAssertEqual(names, ["owltype_status", "templates_list", "template_get", "template_render", "deliver_text", "owltype_snapshot", "owltype_query", "owltype_act"])

    let snapReply = try rpc(3, #"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"owltype_snapshot","arguments":{"sections":["status","providers","agent"]}}}"#)
    XCTAssertEqual(snapReply["result"]?["isError"], .bool(false))
    let snapText = String(decoding: try XCTUnwrap(snapReply["result"]?["structuredContent"]).data, as: UTF8.self)
    XCTAssertTrue(snapText.contains("api.deepseek.com"))
    XCTAssertFalse(snapText.contains("topsecret"))

    let blockedAct = try rpc(4, #"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"owltype_act","arguments":{"action":"set_input_mode","params":"{\"mode\":\"english\"}"}}}"#)
    XCTAssertEqual(blockedAct["result"]?["isError"], .bool(true))
    if case .array(let content) = blockedAct["result"]?["content"], case .string(let msg) = content.first?["text"] {
      XCTAssertTrue(msg.contains("capability_disabled"), msg)
    } else { XCTFail("expected error text") }
    XCTAssertNil(switchedASCII)

    OwlAgentAccessPreferences.setConfigWriteAllowed(true, defaults)
    let allowedAct = try rpc(5, #"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"owltype_act","arguments":{"action":"set_input_mode","params":"{\"mode\":\"english\"}"}}}"#)
    XCTAssertEqual(allowedAct["result"]?["isError"], .bool(false))
    XCTAssertEqual(allowedAct["result"]?["structuredContent"]?["applied"], .bool(true))
    XCTAssertEqual(switchedASCII, true)
  }
}
