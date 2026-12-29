import Foundation
import XCTest

@MainActor
final class OwlStaticGuardrailsTests: XCTestCase {

  private var repoRoot: String {
    URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .path
  }

  func testHotPathPurity() throws {
    let controllerDir = URL(fileURLWithPath: repoRoot).appendingPathComponent("sources/Controller")
    let engineDir = URL(fileURLWithPath: repoRoot).appendingPathComponent("sources/Engine")

    let pattern = "\\b(OwlLLMGateway|OwlLLMTransport|OwlURLSessionTransport|" +
      "OwlSelectionPolishService|OwlStructuredDrafting|URLSession|" +
      "OwlAgentBridge[A-Za-z]*|OwlAgentAccess[A-Za-z]*|OwlAgentPeerVerifier)\\b|" +
      "\\b(accept|listen|getpeereid)\\("
    let forbiddenRegex = try NSRegularExpression(pattern: pattern, options: [])

    var violations: [String] = []
    let fileManager = FileManager.default

    let sources = URL(fileURLWithPath: repoRoot).appendingPathComponent("sources")
    var files = [
      "Core/OwlAppCore.swift", "Core/OwlLatencyTrace.swift", "OwlApplicationDelegate.swift",
      "UI/OwlInputMenuTitles.swift", "UI/OwlUserDictResetPrompt.swift", "Activation/OwlUpdateLogoutPrompt.swift"
    ].map { sources.appendingPathComponent($0) }
    for dir in [controllerDir, engineDir, sources.appendingPathComponent("Core/Preferences/Input")] {
      let enumerator = try XCTUnwrap(fileManager.enumerator(at: dir, includingPropertiesForKeys: nil))
      files += enumerator.compactMap { $0 as? URL }.filter { $0.pathExtension == "swift" }
    }
    for fileURL in files {
      let content = try String(contentsOf: fileURL, encoding: .utf8)
      let range = NSRange(location: 0, length: (content as NSString).length)
      let matches = forbiddenRegex.matches(in: content, options: [], range: range)
      for match in matches {
        let matchedStr = (content as NSString).substring(with: match.range)
        violations.append("\(fileURL.lastPathComponent): contains '\(matchedStr)'")
      }
    }

    XCTAssertEqual(violations, [], "Controller and Engine must stay free of network and LLM code")
  }

  func testMicrophoneAbsence() throws {
    let rootURL = URL(fileURLWithPath: repoRoot)
    let infoPlistData = try Data(contentsOf: rootURL.appendingPathComponent("resources/Info.plist"))
    let infoPlist = try XCTUnwrap(
      PropertyListSerialization.propertyList(from: infoPlistData, format: nil) as? [String: Any]
    )
    XCTAssertNil(infoPlist["NSMicrophoneUsageDescription"])

    let entitlementsData = try Data(contentsOf: rootURL.appendingPathComponent("resources/Owltype.entitlements"))
    let entitlements = try XCTUnwrap(
      PropertyListSerialization.propertyList(from: entitlementsData, format: nil) as? [String: Any]
    )
    XCTAssertNil(entitlements["com.apple.security.device.audio-input"])

    let sourcesURL = rootURL.appendingPathComponent("sources")
    let enumerator = try XCTUnwrap(FileManager.default.enumerator(at: sourcesURL, includingPropertiesForKeys: nil))
    let forbiddenRegex = try NSRegularExpression(pattern: #"\b(AVFoundation|AVAudioEngine|AVCaptureDevice)\b"#)
    var violations: [String] = []
    for case let fileURL as URL in enumerator where fileURL.pathExtension == "swift" {
      let content = try String(contentsOf: fileURL, encoding: .utf8)
      let range = NSRange(location: 0, length: (content as NSString).length)
      for match in forbiddenRegex.matches(in: content, range: range) {
        let token = (content as NSString).substring(with: match.range)
        let relative = fileURL.path.replacingOccurrences(of: repoRoot + "/", with: "")
        violations.append("\(relative): \(token)")
      }
    }
    XCTAssertEqual(violations, [], "Owltype sources must not import AVFoundation or reference audio capture APIs")
  }

  func testBusinessBoundaryRegistration() {
    let jsonPath = URL(fileURLWithPath: repoRoot).appendingPathComponent("docs/agents/business-ownership.json")
    XCTAssertTrue(FileManager.default.fileExists(atPath: jsonPath.path), "business-ownership.json must exist")

    guard let data = try? Data(contentsOf: jsonPath),
          let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let files = json["files"] as? [[String: Any]] else {
      XCTFail("Failed to parse business-ownership.json")
      return
    }

    let splitFiles = files.filter { ($0["role"] as? String) == "split" }
    let migrateFiles = files.filter { ($0["role"] as? String) == "migrate" }
    XCTAssertTrue(splitFiles.isEmpty, "Boundary lock: 0 split files allowed")
    XCTAssertTrue(migrateFiles.isEmpty, "Boundary lock: 0 migrate files allowed")
  }

}
