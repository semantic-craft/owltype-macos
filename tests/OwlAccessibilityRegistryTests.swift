import AppKit
import Foundation
import SwiftUI
import XCTest
@testable import Owltype

final class OwlAccessibilityRegistryTests: XCTestCase {
  private static let repoRoot: URL = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()

  func testAllStaticIdentifiersAreNonEmptyAndUnique() {
    let identifiers = OwlAccessibilityID.allStaticIdentifiers
    XCTAssertFalse(identifiers.isEmpty)
    var seen: Set<String> = []
    var duplicates: [String] = []
    for identifier in identifiers {
      XCTAssertFalse(identifier.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, "Empty accessibility identifier")
      if !seen.insert(identifier).inserted {
        duplicates.append(identifier)
      }
    }
    XCTAssertEqual(duplicates, [], "Duplicate accessibility identifiers found in OwlAccessibilityID.allStaticIdentifiers")
  }

  func testEveryDeclaredStaticConstantIsRegisteredAndReferencedInSources() throws {
    let registryURL = Self.repoRoot.appendingPathComponent("sources/UI/OwlAccessibilityID.swift")
    let registrySource = try String(contentsOf: registryURL, encoding: .utf8)
    let declared = try Self.declaredStaticConstants(in: registrySource)
    XCTAssertFalse(declared.isEmpty)

    let registeredValues = Set(OwlAccessibilityID.allStaticIdentifiers)
    let missingFromRegistry = declared.filter { !registeredValues.contains($0.value) }.map(\.qualifiedName)
    XCTAssertEqual(missingFromRegistry, [], "Declared OwlAccessibilityID constants missing from allStaticIdentifiers")

    let declaredValues = Set(declared.map(\.value))
    let extraInRegistry = OwlAccessibilityID.allStaticIdentifiers.filter { !declaredValues.contains($0) }
    XCTAssertEqual(extraInRegistry, [], "Unexpected entries in allStaticIdentifiers not declared as static let")

    let combinedSources = try Self.combinedSource(under: ["sources"], excluding: registryURL)
    let referenced = try Self.referencedIdentifiers(in: combinedSources)
    let unreferenced = declared.filter { !referenced.contains($0.qualifiedName) }.map(\.qualifiedName)
    XCTAssertEqual(unreferenced, [], "OwlAccessibilityID constants must be referenced at least once in sources/")
  }

  func testNoRawAccessibilityIdentifierLiteralsRemainInUISources() throws {
    let registryURL = Self.repoRoot.appendingPathComponent("sources/UI/OwlAccessibilityID.swift")
    let pattern = try NSRegularExpression(pattern: #"(?:\.accessibilityIdentifier|setAccessibilityIdentifier)\s*\(\s*""#)
    let directories = ["sources/Settings", "sources/UI", "sources/Voice", "sources/Agent"]
    var violations: [String] = []

    for fileURL in try Self.swiftFiles(under: directories, excluding: registryURL) {
      let content = try String(contentsOf: fileURL, encoding: .utf8)
      for (index, line) in content.components(separatedBy: .newlines).enumerated() {
        let range = NSRange(line.startIndex..<line.endIndex, in: line)
        if pattern.firstMatch(in: line, range: range) != nil {
          let relative = fileURL.path.replacingOccurrences(of: Self.repoRoot.path + "/", with: "")
          violations.append("\(relative):\(index + 1): \(line.trimmingCharacters(in: .whitespaces))")
        }
      }
    }

    XCTAssertEqual(violations, [], "Use OwlAccessibilityID instead of raw string literals for accessibility identifiers")
  }

  func testSharedSettingsComponentsExposeAccessibilityValues() throws {
    let componentsURL = Self.repoRoot.appendingPathComponent("sources/Settings/OwlSettingsComponents.swift")
    let source = try String(contentsOf: componentsURL, encoding: .utf8)

    for typeName in ["OwlSegmentedControl", "SettingsCheckRow", "SettingsRadioRow", "SettingsToggleRow"] {
      let body = try XCTUnwrap(Self.structBody(named: typeName, in: source), "Missing struct \(typeName)")
      XCTAssertTrue(body.contains(".accessibilityValue("), "\(typeName) must expose semantic .accessibilityValue(...)")
      XCTAssertTrue(body.contains(".owlAccessibilityIdentifier("), "\(typeName) must wire .owlAccessibilityIdentifier(...)")
    }

    let radioBody = try XCTUnwrap(Self.structBody(named: "SettingsRadioRow", in: source))
    XCTAssertFalse(
      radioBody.contains(".accessibilityElement(children: .combine)"),
      "SettingsRadioRow must not combine the HStack or the trailing Picker disappears from the AX tree"
    )
  }

  private struct InteractiveControlsHarness: View {
    let palette: OwlCandidatePalette
    @State var isToggleOn = true
    @State var isCheckOn = false
    @State var selectedMethod = "pinyin"
    @State var appearance: OwlPanelAppearance = .dark

    var body: some View {
      VStack {
        SettingsToggleRow(
          title: "测试开关", isOn: isToggleOn, palette: palette,
          accessibilityID: OwlAccessibilityID.Agent.enabledToggle,
          onToggle: { isToggleOn.toggle() }
        )
        SettingsCheckRow(
          title: "测试勾选", isOn: isCheckOn, palette: palette,
          accessibilityID: OwlAccessibilityID.Shortcuts.shiftSwitchCJK,
          onToggle: { isCheckOn.toggle() }
        )
        SettingsRadioRow(
          title: "双拼输入", isSelected: selectedMethod == "doublePinyin", palette: palette,
          accessibilityID: OwlAccessibilityID.Keyboard.inputMethod("doublePinyin"),
          onSelect: { selectedMethod = "doublePinyin" }
        ) {
          let scheme = OwlDoublePinyin.allCases[0]
          Picker("双拼方案", selection: .constant(scheme)) {
            ForEach(OwlDoublePinyin.allCases, id: \.self) { Text($0.displayName).tag($0) }
          }
          .pickerStyle(.menu)
          .labelsHidden()
          .accessibilityIdentifier(OwlAccessibilityID.Keyboard.doublePinyinPicker)
          .accessibilityValue(scheme.displayName)
        }
        OwlSegmentedControl(
          selection: $appearance,
          options: [("跟随系统", .system), ("亮", .light), ("暗", .dark)],
          palette: palette,
          accessibilityID: OwlAccessibilityID.Skin.appearance,
          segmentID: { OwlAccessibilityID.Skin.appearanceOption($0.rawValue) }
        )
      }
    }
  }

  @MainActor
  func testRenderedSharedControlsAndPanelsExposeAccessibilityIdentifiersAndValues() throws {
    let palette = OwlCandidateTheme.shenda.palette(for: .light)

    try withHostedAXWindow(InteractiveControlsHarness(palette: palette)) { host in
      var nodes = collectAXNodes(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]?.value, "off")
      XCTAssertEqual(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]?.value, "unselected")
      XCTAssertNotNil(
        nodes[OwlAccessibilityID.Keyboard.doublePinyinPicker],
        "Trailing Picker inside SettingsRadioRow must stay reachable in the live AX tree"
      )
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("dark")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]?.value, "unselected")

      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Agent.enabledToggle]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]), in: host)

      nodes = collectAXNodes(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "off")
      XCTAssertEqual(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("dark")]?.value, "unselected")
    }

    let candidateState = CandidatePanelState()
    candidateState.preedit = "zhong"
    candidateState.isVertical = true
    candidateState.highlightedIndex = 1
    candidateState.candidates = [
      CandidateViewModel(id: 0, label: "1", text: "中", comment: nil),
      CandidateViewModel(id: 1, label: "2", text: "种", comment: nil)
    ]
    let candidateNodes = renderAXTree(OwlCandidatePanelView(state: candidateState, onSelect: { _ in }, onPage: { _ in }))
    XCTAssertEqual(candidateNodes[OwlAccessibilityID.CandidatePanel.preeditHeader]?.value, "zhong")
    XCTAssertEqual(candidateNodes[OwlAccessibilityID.CandidatePanel.verticalCandidate(0)]?.value, "normal")
    XCTAssertEqual(candidateNodes[OwlAccessibilityID.CandidatePanel.verticalCandidate(1)]?.value, "highlighted")

    let statusNodes = renderAXTree(
      OwlInputStatusView(
        presentation: .init(
          schema: "rime_ice", ascii: true, punctuation: false, fullShape: true, traditional: true,
          settings: OwlCandidatePanelSettings.live.snapshot()
        ),
        action: { _ in }
      )
    )
    XCTAssertEqual(statusNodes[OwlAccessibilityID.StatusBar.schema]?.value, "rime_ice")
    XCTAssertEqual(statusNodes[OwlAccessibilityID.StatusBar.language]?.value, "en")
    XCTAssertEqual(statusNodes[OwlAccessibilityID.StatusBar.punctuation]?.value, "zh")
    XCTAssertEqual(statusNodes[OwlAccessibilityID.StatusBar.fullShape]?.value, "full")
    XCTAssertEqual(statusNodes[OwlAccessibilityID.StatusBar.traditional]?.value, "traditional")
    XCTAssertNotNil(statusNodes[OwlAccessibilityID.StatusBar.settings])

    let hudState = OwlStatusHUDState()
    hudState.message = "中"
    let hudNodes = renderAXTree(OwlStatusHUDView(state: hudState))
    XCTAssertEqual(hudNodes[OwlAccessibilityID.StatusHUD.toast]?.value, "中")

    let voicePanel = OwlVoiceCapsulePanel()
    voicePanel.present(state: .recording(level: 0.4, duration: 2.0, isHandsFreeLocked: true), anchor: .zero)
    defer { voicePanel.dismiss() }
    pumpAXTree(for: voicePanel.contentView)
    let voiceNodes = collectAXNodes(from: voicePanel.contentView)
    XCTAssertEqual(voiceNodes[OwlAccessibilityID.VoiceCapsule.panel]?.value, "recording_locked")

    let deliveryPanel = OwlAgentDeliveryPanel()
    deliveryPanel.show(text: "preview text", agentName: "Codex") { _ in }
    deliveryPanel.showTarget("TextEdit")
    defer { deliveryPanel.dismiss() }
    let deliveryNodes = collectAXNodes(from: deliveryPanel.contentView)
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.heading])
    XCTAssertEqual(deliveryNodes[OwlAccessibilityID.DeliveryPanel.target]?.value, "将写入：TextEdit 当前的输入框")
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.textView])
    XCTAssertEqual(deliveryNodes[OwlAccessibilityID.DeliveryPanel.confirm]?.value, "waiting")
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.cancel])

    let diagNodes = renderAXTree(
      OwlDiagnosticsPage(palette: palette, theme: .shenda, reduceTransparency: false),
      waitUntil: { nodes in nodes[OwlAccessibilityID.Diagnostics.summaryCode] != nil }
    )
    XCTAssertFalse((diagNodes[OwlAccessibilityID.Diagnostics.summaryCode]?.value ?? "").isEmpty)
    XCTAssertNotNil(diagNodes[OwlAccessibilityID.Diagnostics.refresh])
    let registerValue = diagNodes[OwlAccessibilityID.Diagnostics.layerRow("register")]?.value
    XCTAssertTrue(["ok", "failed", "unknown"].contains(registerValue ?? ""), "Unexpected register layer value: \(String(describing: registerValue))")

    let aboutState = OwlSettingsState()
    aboutState.engineVersion = "0.9.0"
    let aboutNodes = renderAXTree(
      OwlAboutPage(
        state: aboutState,
        palette: palette,
        theme: .shenda,
        reduceTransparency: false,
        actionSection: { AnyView(EmptyView()) },
        statusLine: { AnyView(EmptyView()) }
      )
    )
    XCTAssertFalse((aboutNodes[OwlAccessibilityID.About.appVersion]?.value ?? "").isEmpty)
    XCTAssertEqual(aboutNodes[OwlAccessibilityID.About.engineVersion]?.value, "0.9.0")
    XCTAssertEqual(aboutNodes[OwlAccessibilityID.About.schemaCount]?.value, "0")
  }

  private struct AXSnapshot {
    let identifier: String
    let value: String?
    let object: NSObject
  }

  @MainActor
  private func withHostedAXWindow<Content: View>(
    _ view: Content,
    waitUntil predicate: (([String: AXSnapshot]) -> Bool)? = nil,
    body: (NSHostingView<Content>) throws -> Void
  ) rethrows {
    NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
    let host = NSHostingView(rootView: view)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
      styleMask: [.borderless], backing: .buffered, defer: false
    )
    window.contentView = host
    window.setContentSize(NSSize(width: max(host.fittingSize.width, 460), height: max(host.fittingSize.height, 260)))
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    pumpAXTree(for: host)
    if let predicate {
      let deadline = Date().addingTimeInterval(2)
      while !predicate(collectAXNodes(from: host)) && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      }
    }
    try body(host)
  }

  @MainActor
  private func renderAXTree<Content: View>(
    _ view: Content,
    waitUntil predicate: (([String: AXSnapshot]) -> Bool)? = nil
  ) -> [String: AXSnapshot] {
    var result: [String: AXSnapshot] = [:]
    withHostedAXWindow(view, waitUntil: predicate) { host in
      result = collectAXNodes(from: host)
    }
    return result
  }

  @MainActor
  private func pressAXNode(_ snapshot: AXSnapshot, in host: NSView) {
    let pressSelector = #selector(NSAccessibilityProtocol.accessibilityPerformPress)
    XCTAssertTrue(snapshot.object.responds(to: pressSelector), "\(snapshot.identifier) must support AXPress")
    _ = snapshot.object.perform(pressSelector)
    RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    host.layoutSubtreeIfNeeded()
  }

  @MainActor
  private func pumpAXTree(for view: NSView?) {
    guard let view else { return }
    view.layoutSubtreeIfNeeded()
    let deadline = Date().addingTimeInterval(1)
    while (view.accessibilityChildren() ?? []).isEmpty && Date() < deadline {
      RunLoop.main.run(until: Date().addingTimeInterval(0.01))
    }
  }

  private func collectAXNodes(from root: Any?) -> [String: AXSnapshot] {
    var result: [String: AXSnapshot] = [:]
    var queue: [Any] = root.map { [$0] } ?? []
    var visited: Set<ObjectIdentifier> = []
    let identifierSelector = #selector(NSAccessibilityProtocol.accessibilityIdentifier)
    let valueSelector = #selector(NSAccessibilityProtocol.accessibilityValue)
    let childrenSelector = #selector(NSAccessibilityProtocol.accessibilityChildren)

    while !queue.isEmpty {
      let current = queue.removeFirst()
      let obj = current as AnyObject
      guard visited.insert(ObjectIdentifier(obj)).inserted else { continue }

      if let nsObject = current as? NSObject {
        var identifier: String?
        if let element = current as? NSAccessibilityElementProtocol,
           let elementID = element.accessibilityIdentifier?(), !elementID.isEmpty {
          identifier = elementID
        } else if nsObject.responds(to: identifierSelector),
                  let rawID = nsObject.perform(identifierSelector)?.takeUnretainedValue() as? String,
                  !rawID.isEmpty {
          identifier = rawID
        }
        if let identifier {
          let rawValue: Any? = nsObject.responds(to: valueSelector)
            ? nsObject.perform(valueSelector)?.takeUnretainedValue()
            : nil
          let valueText = rawValue.map { ($0 as? String) ?? String(describing: $0) }
          result[identifier] = AXSnapshot(identifier: identifier, value: valueText, object: nsObject)
        }
        if nsObject.responds(to: childrenSelector),
           let children = nsObject.perform(childrenSelector)?.takeUnretainedValue() as? [Any] {
          queue.append(contentsOf: children)
        }
      }
      if let view = current as? NSView {
        queue.append(contentsOf: view.subviews)
      }
    }
    return result
  }

  private static func referencedIdentifiers(in source: String) throws -> Set<String> {
    let regex = try NSRegularExpression(pattern: #"OwlAccessibilityID\.([A-Za-z0-9_]+\.[A-Za-z0-9_]+)"#)
    let nsSource = source as NSString
    let matches = regex.matches(in: source, range: NSRange(location: 0, length: nsSource.length))
    var referenced: Set<String> = []
    referenced.reserveCapacity(matches.count)
    for match in matches {
      referenced.insert(nsSource.substring(with: match.range(at: 1)))
    }
    return referenced
  }

  private struct DeclaredConstant {
    let qualifiedName: String
    let value: String
  }

  private static func declaredStaticConstants(in source: String) throws -> [DeclaredConstant] {
    let enumRegex = try NSRegularExpression(pattern: #"^\s*enum\s+([A-Za-z0-9_]+)\s*\{"#)
    let constRegex = try NSRegularExpression(pattern: #"^\s*static\s+let\s+([A-Za-z0-9_]+)\s*=\s*"([^"]*)""#)
    var currentNamespace: String?
    var results: [DeclaredConstant] = []

    for line in source.components(separatedBy: .newlines) {
      let range = NSRange(line.startIndex..<line.endIndex, in: line)
      if let match = enumRegex.firstMatch(in: line, range: range),
         let nameRange = Range(match.range(at: 1), in: line) {
        let name = String(line[nameRange])
        if name != "OwlAccessibilityID" {
          currentNamespace = name
        }
        continue
      }
      if let namespace = currentNamespace,
         let match = constRegex.firstMatch(in: line, range: range),
         let nameRange = Range(match.range(at: 1), in: line),
         let valueRange = Range(match.range(at: 2), in: line) {
        let constantName = String(line[nameRange])
        let value = String(line[valueRange])
        results.append(DeclaredConstant(qualifiedName: "\(namespace).\(constantName)", value: value))
      }
    }
    return results
  }

  private static func swiftFiles(under relativeDirectories: [String], excluding excludedURL: URL) throws -> [URL] {
    let fm = FileManager.default
    var files: [URL] = []
    for relative in relativeDirectories {
      let directoryURL = repoRoot.appendingPathComponent(relative)
      guard let enumerator = fm.enumerator(at: directoryURL, includingPropertiesForKeys: nil) else { continue }
      for case let fileURL as URL in enumerator where fileURL.pathExtension == "swift" {
        if fileURL.standardizedFileURL == excludedURL.standardizedFileURL { continue }
        files.append(fileURL)
      }
    }
    return files.sorted { $0.path < $1.path }
  }

  private static func combinedSource(under relativeDirectories: [String], excluding excludedURL: URL) throws -> String {
    try swiftFiles(under: relativeDirectories, excluding: excludedURL)
      .map { try String(contentsOf: $0, encoding: .utf8) }
      .joined(separator: "\n")
  }

  private static func structBody(named name: String, in source: String) -> String? {
    guard let start = source.range(of: "struct \(name)") else { return nil }
    var index = start.lowerBound
    var depth = 0
    var opened = false
    while index < source.endIndex {
      let character = source[index]
      if character == "{" {
        depth += 1
        opened = true
      } else if character == "}" {
        depth -= 1
        if opened && depth == 0 {
          return String(source[start.lowerBound...index])
        }
      }
      index = source.index(after: index)
    }
    return nil
  }
}
