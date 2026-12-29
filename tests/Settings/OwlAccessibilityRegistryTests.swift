import AppKit
import Foundation
import XCTest
@testable import Owltype

final class OwlAccessibilityRegistryTests: XCTestCase {
  private static let repoRoot: URL = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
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
    let registryURL = Self.repoRoot.appendingPathComponent("sources/Core/OwlAccessibilityID.swift")
    let registrySource = Self.stripComments(from: try String(contentsOf: registryURL, encoding: .utf8))
    let declared = try Self.declaredStaticConstants(in: registrySource)
    XCTAssertFalse(declared.isEmpty)

    let registeredValues = Set(OwlAccessibilityID.allStaticIdentifiers)
    let missingFromRegistry = declared.filter { !registeredValues.contains($0.value) }.map(\.qualifiedName)
    XCTAssertEqual(missingFromRegistry, [], "Declared OwlAccessibilityID constants missing from allStaticIdentifiers")

    let declaredValues = Set(declared.map(\.value))
    let extraInRegistry = OwlAccessibilityID.allStaticIdentifiers.filter { !declaredValues.contains($0) }
    XCTAssertEqual(extraInRegistry, [], "Unexpected entries in allStaticIdentifiers not declared as static let")

    let combinedSources = Self.stripComments(from: try Self.combinedSource(under: ["sources"], excluding: registryURL))
    let referenced = try Self.referencedIdentifiers(in: combinedSources)
    let unreferenced = declared.filter { !referenced.contains($0.qualifiedName) }.map(\.qualifiedName)
    XCTAssertEqual(unreferenced, [], "OwlAccessibilityID constants must be referenced at least once in sources/")
  }

  func testDynamicHelperPrefixesDoNotCollideWithStaticIdentifiers() throws {
    let registryURL = Self.repoRoot.appendingPathComponent("sources/Core/OwlAccessibilityID.swift")
    let registrySource = Self.stripComments(from: try String(contentsOf: registryURL, encoding: .utf8))
    let dynamicPrefixes = try Self.dynamicHelperPrefixes(in: registrySource)
    XCTAssertFalse(dynamicPrefixes.isEmpty)

    var collisions: [String] = []
    for helper in dynamicPrefixes {
      for staticID in OwlAccessibilityID.allStaticIdentifiers where staticID.hasPrefix(helper.prefix) {
        collisions.append("\(helper.qualifiedName) (prefix '\(helper.prefix)') collides with static '\(staticID)'")
      }
    }
    XCTAssertEqual(collisions, [], "Dynamic helper prefixes must not collide with static identifiers")
    XCTAssertTrue(OwlAccessibilityID.Keyboard.fuzzyPair("zh_z").hasPrefix("keyboard.fuzzy.pair."))
    XCTAssertTrue(OwlAccessibilityID.Appearance.fontOption("system").hasPrefix("appearance.font.option."))
    XCTAssertTrue(OwlAccessibilityID.AI.providerRow("p1").hasPrefix("ai.provider.row."))
  }

  func testNoRawAccessibilityIdentifierLiteralsRemainInUISources() throws {
    let registryURL = Self.repoRoot.appendingPathComponent("sources/Core/OwlAccessibilityID.swift")
    let patterns = [
      try NSRegularExpression(pattern: #"(?:\.accessibilityIdentifier|setAccessibilityIdentifier|\.owlAccessibilityIdentifier)\s*\(\s*""#),
      try NSRegularExpression(pattern: #"accessibilityID\s*:\s*""#),
      try NSRegularExpression(pattern: #"segmentID\s*:\s*\{[^}]*""#)
    ]
    let directories = ["sources/Settings", "sources/UI", "sources/Agent", "sources/Core", "sources/Writing",
                       "sources/Delivery", "sources/Controller"]
    var violations: [String] = []

    for fileURL in try Self.swiftFiles(under: directories, excluding: registryURL) {
      let stripped = Self.stripComments(from: try String(contentsOf: fileURL, encoding: .utf8))
      let nsContent = stripped as NSString
      let fullRange = NSRange(location: 0, length: nsContent.length)
      for pattern in patterns {
        for match in pattern.matches(in: stripped, range: fullRange) {
          let prefix = nsContent.substring(to: match.range.location)
          let lineNumber = prefix.components(separatedBy: .newlines).count
          let snippet = nsContent.substring(with: match.range).replacingOccurrences(of: "\n", with: " ")
          let relative = fileURL.path.replacingOccurrences(of: Self.repoRoot.path + "/", with: "")
          violations.append("\(relative):\(lineNumber): \(snippet)")
        }
      }
    }

    XCTAssertEqual(violations, [], "Use OwlAccessibilityID instead of raw string literals for accessibility identifiers")
  }

  @MainActor
  func testSettingsSidebarRoutesToNativePagesAndKeepsSaveHittable() throws {
    let session = OwlSettingsSession()
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "NativeSettings"))
    let root = OwlSettingsView(session: session, host: host)
    try withHostedAXWindow(root, size: NSSize(width: 900, height: 660)) { view in
      let window = try XCTUnwrap(view.window)
      if let display = NSScreen.screens.first(where: { $0.localizedName == OwlTestWindowPlacement.targetDisplayName() }) {
        XCTAssertEqual(window.screen, display)
      }
      for page in OwlSettingsPage.visibleCases {
        let sidebar = OwlAccessibilityID.Settings.sidebar(page.rawValue)
        let item = try XCTUnwrap(collectAXByID(from: view)[sidebar])
        let button = try XCTUnwrap(item.object as? NSButton)
        let frame = button.accessibilityFrame()
        let point = window.convertPoint(fromScreen: NSPoint(x: frame.maxX - 8, y: frame.midY))
        XCTAssertTrue(view.hitTest(point) === button, page.rawValue)
        pressAXNode(item, in: view)
        XCTAssertEqual(session.selectedPage, page)
        XCTAssertEqual(collectAXByID(from: view)[sidebar]?.value, "selected")
        if page == .keyboard {
          let nodes = collectAXByID(from: view)
          let toggle = try XCTUnwrap(nodes[OwlAccessibilityID.Keyboard.rememberAppMode]?.object as? NSButton)
          let manage = try XCTUnwrap(nodes[OwlAccessibilityID.Keyboard.manageAppMemory]?.object as? NSButton)
          XCTAssertEqual(toggle.accessibilityFrame().maxX, manage.accessibilityFrame().maxX, accuracy: 2)
          XCTAssertGreaterThan(toggle.accessibilityFrame().width, 400)
        }
        if page == .quickSend {
          let nodes = collectAXByID(from: view)
          let save = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.save]?.object as? NSButton)
          let rect = save.accessibilityFrame()
          let center = window.convertPoint(fromScreen: NSPoint(x: rect.midX, y: rect.midY))
          XCTAssertTrue(view.hitTest(center) === save)
          XCTAssertEqual(nodes[OwlAccessibilityID.Templates.body]?.role, "AXTextArea")
        }
        try capturePanel(view, name: "settings-" + page.rawValue)
      }
    }
  }

  @MainActor
  func testModelMenuTracksFreeformAndPresetValues() throws {
    let page = OwlAIPage(host: .stub(defaults: makeIsolatedDefaults(prefix: "ModelSelection")))
    let presetID = OwlAccessibilityID.AI.providerPreset
    try withHostedAXWindow(page, waitUntil: { $0[presetID] != nil }) { view in
      let preset = try XCTUnwrap(collectAXByID(from: view)[presetID]?.object as? NSPopUpButton)
      preset.selectItem(withTitle: "DeepSeek")
      XCTAssertTrue(preset.sendAction(preset.action, to: preset.target))
      let nodes = collectAXByID(from: view)
      let model = try XCTUnwrap(nodes[OwlAccessibilityID.AI.providerModel]?.object as? NSTextField)
      let menu = try XCTUnwrap(nodes[OwlAccessibilityID.AI.providerModelMenu]?.object as? NSPopUpButton)
      for value in ["local-model", ""] {
        model.stringValue = value
        NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: model)
        XCTAssertEqual(menu.accessibilityValue() as? String, value.isEmpty ? "empty" : value)
      }
      menu.selectItem(at: 0)
      XCTAssertTrue(menu.sendAction(menu.action, to: menu.target))
      XCTAssertEqual(model.stringValue, menu.titleOfSelectedItem)
      XCTAssertEqual(menu.accessibilityValue() as? String, model.stringValue)
    }
  }

  @MainActor
  func testOnboardingReportsApplyingBeforeAllowingNextStep() throws {
    var selections: [String] = []
    let view = OwlOnboardingView(onOpenSystemSettings: {}, onSelectSchema: { selections.append($0) },
                                 onOpenInputSettings: {}, onFinish: {}, initialStep: 3)
    try withHostedAXWindow(view) { host in
      let primary = OwlAccessibilityID.Onboarding.primaryButton
      let apply = try XCTUnwrap(collectAXByID(from: host)[primary])
      pressAXNode(apply, in: host)
      let pending = try XCTUnwrap(collectAXByID(from: host)[primary])
      XCTAssertEqual(pending.value, "应用中…")
      XCTAssertFalse(try XCTUnwrap(pending.object as? NSButton).isEnabled)
      let deadline = Date().addingTimeInterval(2)
      while collectAXByID(from: host)[primary]?.value != "下一步" && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
      }
      XCTAssertEqual(collectAXByID(from: host)[primary]?.value, "下一步")
      XCTAssertEqual(selections, ["rime_ice"])
    }
  }

  @MainActor
  func testTemplateSaveHitTargetInCompactWindow() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let model = OwlTemplateEditorModel(dataDir: directory, defaults: makeIsolatedDefaults(prefix: "CompactSave"),
                                       automaticRuntime: OwlAutomaticExpansionRuntime())
    let page = OwlTemplatePage(model: model, hasLoadedLibrary: true)
    try withHostedAXWindow(page, size: NSSize(width: 440, height: 438)) { host in
      let window = try XCTUnwrap(host.window)
      let nodes = collectAXByID(from: host)
      let title = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.title]?.object as? NSTextField)
      title.stringValue = "Save"
      NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: title)
      let body = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.body]?.object as? NSTextView)
      body.insertText("first\nsecond", replacementRange: NSRange(location: 0, length: 0))
      let button = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.save]?.object as? NSButton)
      let frame = button.accessibilityFrame()
      let point = window.convertPoint(fromScreen: NSPoint(x: frame.midX, y: frame.midY))
      XCTAssertTrue(button.isEnabled)
      XCTAssertTrue(host.hitTest(point) === button)
      button.performClick(nil)
      let saved = try XCTUnwrap(OwlTemplateStore.load(dataDir: directory).entries.first)
      XCTAssertEqual(saved.title, "Save")
      XCTAssertEqual(saved.body, "first\nsecond")
    }
  }

  @MainActor
  private func interactiveControlsHarness(record: @escaping (String) -> Void) -> NSView {
    let scheme = OwlDoublePinyin.allCases[0]
    return OwlForm.column([
      OwlForm.toggle("测试开关", true, OwlAccessibilityID.Agent.enabledToggle) { record("toggle:\($0)") },
      OwlForm.toggle("测试勾选", false, OwlAccessibilityID.Shortcuts.shiftSwitchCJK) { record("check:\($0)") },
      OwlForm.row([
        OwlForm.choice("双拼输入", false, OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")) { record("choice") },
        OwlForm.popup("双拼方案", scheme, OwlDoublePinyin.allCases.map { ($0.displayName, $0) },
                      OwlAccessibilityID.Keyboard.doublePinyinPicker) { record("popup:\($0.rawValue)") }
      ]),
      OwlForm.segments(OwlPanelAppearance.dark, options: [("跟随系统", .system), ("亮", .light), ("暗", .dark)],
                       id: OwlAccessibilityID.Skin.appearance,
                       optionID: { OwlAccessibilityID.Skin.appearanceOption($0.rawValue) }) { record("appearance:\($0.rawValue)") }
    ])
  }

  @MainActor
  func testRenderedSharedControlsAndPanelsExposeAccessibilityIdentifiersAndValues() throws {

    var events: [String] = []
    try withHostedAXWindow(interactiveControlsHarness { events.append($0) }) { host in
      var nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]?.value, "off")
      XCTAssertEqual(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]?.value, "unselected")
      XCTAssertNotNil(
        nodes[OwlAccessibilityID.Keyboard.doublePinyinPicker],
        "Trailing Picker inside SettingsRadioRow must stay reachable in the live AX tree"
      )
      XCTAssertNotNil(nodes[OwlAccessibilityID.Skin.appearance])
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("dark")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]?.value, "unselected")

      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Agent.enabledToggle]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]), in: host)

      let popupID = OwlAccessibilityID.Keyboard.doublePinyinPicker
      let popup = try XCTUnwrap(nodes[popupID]?.object as? NSPopUpButton)
      let scheme = OwlDoublePinyin.allCases[1]
      popup.selectItem(at: 1)
      XCTAssertTrue(popup.sendAction(popup.action, to: popup.target))
      XCTAssertEqual(events, ["toggle:false", "check:true", "choice", "appearance:light", "popup:\(scheme.rawValue)"])
      nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[popupID]?.value, scheme.displayName)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "off")
      XCTAssertEqual(nodes[OwlAccessibilityID.Shortcuts.shiftSwitchCJK]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Keyboard.inputMethod("doublePinyin")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("light")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.Skin.appearanceOption("dark")]?.value, "unselected")
    }

    let statusNodes = renderAXByID(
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
    let hudNodes = renderAXByID(OwlStatusHUDView(state: hudState))
    XCTAssertEqual(hudNodes[OwlAccessibilityID.StatusHUD.toast]?.value, "中")

    let deliveryPanel = OwlAgentDeliveryPanel()
    deliveryPanel.show(text: "preview text", agentName: "Codex") { _ in }
    deliveryPanel.showTarget("TextEdit")
    defer { deliveryPanel.dismiss() }
    let deliveryNodes = collectAXByID(from: deliveryPanel.contentView)
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.heading])
    XCTAssertEqual(deliveryNodes[OwlAccessibilityID.DeliveryPanel.target]?.value, "将写入：TextEdit 当前的输入框")
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.textView])
    XCTAssertEqual(deliveryNodes[OwlAccessibilityID.DeliveryPanel.confirm]?.value, "waiting")
    XCTAssertNotNil(deliveryNodes[OwlAccessibilityID.DeliveryPanel.cancel])

    let diagNodes = renderAXByID(
      OwlDiagnosticsPage(),
      waitUntil: { nodes in nodes[OwlAccessibilityID.Diagnostics.summaryCode] != nil }
    )
    XCTAssertFalse((diagNodes[OwlAccessibilityID.Diagnostics.summaryCode]?.value ?? "").isEmpty)
    XCTAssertNotNil(diagNodes[OwlAccessibilityID.Diagnostics.refresh])
    let registerValue = diagNodes[OwlAccessibilityID.Diagnostics.layerRow("register")]?.value
    XCTAssertTrue(["ok", "failed", "unknown"].contains(registerValue ?? ""), "Unexpected register layer value: \(String(describing: registerValue))")

    let aboutState = OwlSettingsSession()
    aboutState.engineVersion = "0.9.0"
    let aboutNodes = renderAXByID(
      OwlAboutPage(state: aboutState, host: .stub())
    )
    XCTAssertFalse((aboutNodes[OwlAccessibilityID.About.appVersion]?.value ?? "").isEmpty)
    XCTAssertEqual(aboutNodes[OwlAccessibilityID.About.engineVersion]?.value, "0.9.0")
    XCTAssertEqual(aboutNodes[OwlAccessibilityID.About.schemaCount]?.value, "0")
  }

  @MainActor
  func testTemplateDisclosuresPreserveChildIDsAndUniqueBodyEditor() throws {
    let tempDir = FileManager.default.temporaryDirectory
      .appendingPathComponent("OwlAccessibilityTemplateTests-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let model = OwlTemplateEditorModel(dataDir: tempDir, category: .general)
    model.draft.title = "Agent snippet"
    model.draft.body = "hello"
    model.draft.invocationMode = .automatic
    model.draft.isExposedToAgents = true

    let page = OwlTemplatePage(model: model, hasLoadedLibrary: true)

    try withHostedAXWindow(page, size: NSSize(width: 900, height: 760)) { host in
      let allNodes = collectAXNodes(from: host)
      let byID = Dictionary(allNodes.compactMap { node in node.identifier.map { ($0, node) } }, uniquingKeysWith: { _, last in last })

      let bodyNodes = allNodes.filter { $0.identifier == OwlAccessibilityID.Templates.body }
      XCTAssertEqual(bodyNodes.count, 1, "template-body must uniquely identify the editable NSTextView")
      XCTAssertTrue(bodyNodes.first?.object is NSTextView)

      XCTAssertEqual(byID[OwlAccessibilityID.Templates.advancedDisclosure]?.value, "1")
      XCTAssertNotNil(byID[OwlAccessibilityID.Templates.invocationMode], "Expanded advancedDisclosure must preserve invocationMode ID")
      XCTAssertNotNil(byID[OwlAccessibilityID.Templates.expansionMode], "Expanded advancedDisclosure must preserve expansionMode ID")
      XCTAssertNotNil(byID[OwlAccessibilityID.Templates.bodyType], "Expanded advancedDisclosure must preserve bodyType ID")
      let exposed = try XCTUnwrap(byID[OwlAccessibilityID.Templates.exposedToAgents], "Expanded advancedDisclosure must preserve exposedToAgents ID")
      XCTAssertEqual(exposed.value, "on")
      pressAXNode(exposed, in: host)
      XCTAssertEqual(collectAXByID(from: host)[OwlAccessibilityID.Templates.exposedToAgents]?.value, "off")

      let libraryLabel = try XCTUnwrap(byID[OwlAccessibilityID.Templates.libraryManagement])
      let disclosureButton = findDisclosureToggle(near: libraryLabel, in: allNodes)
      pressAXNode(try XCTUnwrap(disclosureButton, "Missing disclosure toggle for libraryManagement"), in: host)
      let expandedNodes = collectAXByID(from: host)
      XCTAssertNotNil(expandedNodes[OwlAccessibilityID.Templates.importRaycast], "Expanded libraryManagement must preserve importRaycast ID")
      XCTAssertNotNil(expandedNodes[OwlAccessibilityID.Templates.exportBackup], "Expanded libraryManagement must preserve exportBackup ID")
      XCTAssertNotNil(expandedNodes[OwlAccessibilityID.Templates.disabledAppsDisclosure])
    }
  }

  @MainActor
  func testPromptFillMissingClipboardPreservesPressableContinueButton() throws {
    var entry = OwlTemplateEntry(title: "clip", body: "Clip: {clipboard}")
    entry.bodyType = .template
    entry.syntax = .standard
    let invocation = OwlTemplateInvocation(
      content: .template(entry),
      broker: OwlPanelInsertionBroker(),
      deliver: { _ in .confirmed },
      captureContext: { _ in OwlTemplateEngine.FrozenContext(clipboard: .empty) }
    )
    let sheet = OwlPromptFillSheet(showsWindows: true)
    sheet.begin(invocation: invocation)
    defer { sheet.dismissForNewInvocation() }

    NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
    let contentView = try XCTUnwrap(sheet.window?.contentView)
    pumpAXTree(for: contentView)
    let before = collectAXByID(from: contentView)
    try capturePanel(contentView, name: "prompt")
    XCTAssertNotNil(before[OwlAccessibilityID.PromptFill.missingClipboard])
    let continueButton = try XCTUnwrap(
      before[OwlAccessibilityID.PromptFill.continueEmptyClipboard],
      "missingClipboard container must not overwrite continueEmptyClipboard button ID"
    )
    pressAXNode(continueButton, in: contentView)
    let after = collectAXByID(from: contentView)
    XCTAssertNil(after[OwlAccessibilityID.PromptFill.continueEmptyClipboard])
  }

  @MainActor
  func testDiagnosticsLayerRowPreservesErrorCodeAndDetailText() throws {
    let page = OwlDiagnosticsPage()
    let layer = LayerResult(
      layer: .enumerate,
      ok: false,
      code: "OWL-TIS-001",
      detail: "TIS enumerate detail message"
    )
    withHostedAXWindow(page.layerRow(layer)) { host in
      let allNodes = collectAXNodes(from: host)
      let byID = Dictionary(allNodes.compactMap { node in node.identifier.map { ($0, node) } }, uniquingKeysWith: { _, last in last })
      XCTAssertEqual(byID[OwlAccessibilityID.Diagnostics.layerRow("enumerate")]?.value, "failed")
      let visibleTexts = allNodes.flatMap { [$0.title, $0.value, $0.label].compactMap { $0 } }
      XCTAssertTrue(visibleTexts.contains { $0.contains("OWL-TIS-001") }, "OWL-* code must stay readable in AX children: \(visibleTexts)")
      XCTAssertTrue(visibleTexts.contains { $0.contains("TIS enumerate detail message") }, "Layer detail must stay readable in AX children: \(visibleTexts)")
    }
  }

  @MainActor
  func testStaticTextValuesAndAXPressOnConvertedTapGestureControls() throws {

    var selectedCandidateID: Int?
    var expandToggled = false
    let compactState = CandidatePanelState()
    compactState.preedit = "zhong"
    compactState.isVertical = false
    compactState.showPaging = true
    compactState.hasNextPage = true
    compactState.page = 1
    compactState.highlightedIndex = 0
    compactState.candidates = [
      CandidateViewModel(id: 0, label: "1", text: "中", comment: nil),
      CandidateViewModel(id: 1, label: "2", text: "种", comment: nil)
    ]
    try withHostedAXWindow(
      OwlCandidatePanelView(
        state: compactState,
        onSelect: { selectedCandidateID = $0 },
        onPage: { _ in },
        onToggleExpand: { expandToggled = true }
      )
    ) { host in
      let nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.CandidatePanel.preeditHeader]?.value, "zhong")
      let pageCurrent = try XCTUnwrap(nodes[OwlAccessibilityID.CandidatePanel.pageCurrent])
      XCTAssertEqual(pageCurrent.role, "AXStaticText")
      XCTAssertEqual(pageCurrent.value, "2")

      let secondCandidate = try XCTUnwrap(nodes[OwlAccessibilityID.CandidatePanel.currentCandidate(1)])
      XCTAssertEqual(secondCandidate.value, "normal")
      pressAXNode(secondCandidate, in: host)
      XCTAssertEqual(selectedCandidateID, 1)

      let expand = try XCTUnwrap(nodes[OwlAccessibilityID.CandidatePanel.expandToggle])
      XCTAssertEqual(expand.value, "collapsed")
      pressAXNode(expand, in: host)
      XCTAssertTrue(expandToggled)
    }

    var verticalSelectedID: Int?
    let verticalState = CandidatePanelState()
    verticalState.preedit = "zhong"
    verticalState.isVertical = true
    verticalState.highlightedIndex = 1
    verticalState.candidates = [
      CandidateViewModel(id: 0, label: "1", text: "中", comment: nil),
      CandidateViewModel(id: 1, label: "2", text: "种", comment: nil)
    ]
    try withHostedAXWindow(OwlCandidatePanelView(state: verticalState, onSelect: { verticalSelectedID = $0 }, onPage: { _ in })) { host in
      let nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.CandidatePanel.verticalCandidate(0)]?.value, "normal")
      XCTAssertEqual(nodes[OwlAccessibilityID.CandidatePanel.verticalCandidate(1)]?.value, "highlighted")
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.CandidatePanel.verticalCandidate(0)]), in: host)
      XCTAssertEqual(verticalSelectedID, 0)
    }

    var skinChangedCount = 0
    let settingsHost = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "SkinAX"), perform: { action in
      if case .panelPreferencesChanged = action { skinChangedCount += 1 }
    })
    let skinState = settingsHost.panel
    let firstSkin = OwlSkin.allCases[0]
    let secondSkin = OwlSkin.allCases[1]
    skinState.edit(.skin(firstSkin))
    try withHostedAXWindow(
      OwlSkinPage(host: settingsHost)
    ) { host in
      let nodes = collectAXByID(from: host)
      let targetCard = try XCTUnwrap(nodes[OwlAccessibilityID.Skin.skinCard(secondSkin.rawValue)])
      XCTAssertEqual(targetCard.value, "unselected")
      pressAXNode(targetCard, in: host)
      XCTAssertEqual(skinState.skin, secondSkin)
      XCTAssertGreaterThan(skinChangedCount, 0)
      XCTAssertEqual(collectAXByID(from: host)[OwlAccessibilityID.Skin.skinCard(secondSkin.rawValue)]?.value, "selected")
    }

    var pickedGlyph: String?
    try withHostedAXWindow(OwlEmojiPanelView(onPick: { pickedGlyph = $0 }, onClose: {}), size: NSSize(width: 372, height: 318)) { host in
      let nodes = collectAXByID(from: host)
      let tab = try XCTUnwrap(nodes[OwlAccessibilityID.EmojiPanel.categoryTab(OwlEmojiCategory.emoji.rawValue)])
      pressAXNode(tab, in: host)
      try capturePanel(host, name: "emoji")
      let afterTab = collectAXNodes(from: host)
      let firstGlyph = try XCTUnwrap(afterTab.first { ($0.identifier ?? "").hasPrefix("emojiPanel.glyph.") })
      pressAXNode(firstGlyph, in: host)
      XCTAssertNotNil(pickedGlyph)
    }

    try withHostedAXWindow(
      OwlOnboardingView(
        onOpenSystemSettings: {},
        onSelectSchema: { _ in },
        onOpenInputSettings: {},
        onFinish: {},
        initialStep: 3
      ),
      size: NSSize(width: 720, height: 480)
    ) { host in
      let nodes = collectAXByID(from: host)
      let stepper = try XCTUnwrap(nodes[OwlAccessibilityID.Onboarding.stepper])
      XCTAssertEqual(stepper.role, "AXStaticText")
      XCTAssertEqual(stepper.value, "4/5:选方案")

      let wubiCard = try XCTUnwrap(nodes[OwlAccessibilityID.Onboarding.schemeCard("wubi86_jidian")])
      XCTAssertEqual(wubiCard.value, "unselected")
      pressAXNode(wubiCard, in: host)
      XCTAssertEqual(collectAXByID(from: host)[OwlAccessibilityID.Onboarding.schemeCard("wubi86_jidian")]?.value, "selected")
    }
  }

  @MainActor
  func testSelectionMenuRequestsAccessibilityOnlyWhenTurningOn() throws {
    let defaults = makeIsolatedDefaults(prefix: "SelectionMenuAX")
    var actions: [OwlSettingsHost.Action] = []
    let settings = OwlSettingsHost.stub(defaults: defaults, perform: { actions.append($0) })
    let page = OwlSkillsPage(host: settings)
    try withHostedAXWindow(page, size: NSSize(width: 720, height: 860)) { host in
      let toggle = OwlAccessibilityID.Skills.selectionMenuEnabled
      XCTAssertTrue(actions.isEmpty)
      pressAXNode(try XCTUnwrap(collectAXByID(from: host)[toggle]), in: host)
      XCTAssertTrue(settings.skills.isEnabled)
      XCTAssertEqual(actions, [.requestAccessibility])
      pressAXNode(try XCTUnwrap(collectAXByID(from: host)[toggle]), in: host)
      XCTAssertFalse(settings.skills.isEnabled)
      XCTAssertEqual(actions, [.requestAccessibility])
    }
  }

  func testMacOS273FourStateAccessibilityEvaluationAndTargetScoping() throws {
    let v264 = OperatingSystemVersion(majorVersion: 26, minorVersion: 4, patchVersion: 0)
    let v271 = OperatingSystemVersion(majorVersion: 27, minorVersion: 1, patchVersion: 0)
    let v273 = OperatingSystemVersion(majorVersion: 27, minorVersion: 3, patchVersion: 1)

    // Pre-27.0: pure two-state (granted vs denied)
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v264, processTrusted: true, allAppsTrusted: nil, postEventTrusted: false),
      .granted
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v264, processTrusted: false, allAppsTrusted: nil, postEventTrusted: false),
      .denied
    )

    // macOS 27.0–27.2: granted vs needs_restart vs denied (no Choose Apps tier yet)
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v271, processTrusted: true, allAppsTrusted: nil, postEventTrusted: true),
      .granted
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v271, processTrusted: true, allAppsTrusted: nil, postEventTrusted: false),
      .needsRestart
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v271, processTrusted: false, allAppsTrusted: nil, postEventTrusted: true),
      .denied
    )

    // macOS 27.3+: 4-state (granted vs needs_restart vs limited vs denied)
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v273, processTrusted: true, allAppsTrusted: true, postEventTrusted: true),
      .granted
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v273, processTrusted: true, allAppsTrusted: true, postEventTrusted: false),
      .needsRestart
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v273, processTrusted: true, allAppsTrusted: false, postEventTrusted: false),
      .limited
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v273, processTrusted: true, allAppsTrusted: false, postEventTrusted: true),
      .limited
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.evaluateState(osVersion: v273, processTrusted: false, allAppsTrusted: false, postEventTrusted: false),
      .denied
    )

    // Target bundle scoping prevents false-positive AX reads when Choose Apps only grants an unrelated app
    var queriedTargets: [String] = []
    XCTAssertTrue(
      OwlAccessibilitySettings.isTargetTrusted(
        bundleIdentifier: "com.apple.TextEdit",
        osVersion: v273,
        processTrusted: { true },
        targetChecker: { target in
          queriedTargets.append(target)
          return target == "com.apple.TextEdit"
        }
      )
    )
    XCTAssertFalse(
      OwlAccessibilitySettings.isTargetTrusted(
        bundleIdentifier: "com.apple.Notes",
        osVersion: v273,
        processTrusted: { true },
        targetChecker: { target in
          queriedTargets.append(target)
          return target == "com.apple.TextEdit"
        }
      )
    )
    XCTAssertFalse(
      OwlAccessibilitySettings.isTargetTrusted(
        bundleIdentifier: nil,
        osVersion: v273,
        processTrusted: { true },
        targetChecker: { target in
          queriedTargets.append(target)
          return target == "com.apple.TextEdit"
        }
      )
    )
    XCTAssertEqual(queriedTargets, ["com.apple.TextEdit", "com.apple.Notes", OwlAccessibilitySettings.targetAllApplicationsValue()])

    // Settings deep links & dynamic pane title resolution
    let urls273 = OwlAccessibilitySettings.settingsCandidateURLs(osVersion: v273).map(\.absoluteString)
    XCTAssertEqual(
      urls273.first,
      "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
    )
    let urls264 = OwlAccessibilitySettings.settingsCandidateURLs(osVersion: v264).map(\.absoluteString)
    XCTAssertEqual(
      urls264,
      ["x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"]
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.resolvedPaneTitle(osVersion: v273, preferredLanguages: ["en-US"], appexPath: "/nonexistent"),
      "System & App Protection Override"
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.resolvedPaneTitle(osVersion: v273, preferredLanguages: ["zh-Hans-CN"], appexPath: "/nonexistent"),
      "系统与App保护覆盖"
    )
  }

  func testMacOSPermProbeWritesV1JSONAndRejectsMalformedArguments() throws {
    let scratchDir = OwlTestStorage.root.appendingPathComponent("perm-probe-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: scratchDir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: scratchDir) }

    let outFile = scratchDir.appendingPathComponent("probe.json")
    let exitCode = OwlAccessibilitySettings.runMacOSPermProbe(
      arguments: ["/Library/Input Methods/Owltype.app/Contents/MacOS/Owltype", "-psn_0_4242", "--macos-perm-probe", outFile.path],
      environment: ["MACOS_PERM_OS_VERSION": "27.3.1", "MACOS_PERM_LOCALE": "en-US"]
    )
    XCTAssertEqual(exitCode, 0)
    let data = try Data(contentsOf: outFile)
    let payload = try JSONDecoder().decode(OwlAccessibilitySettings.ProbePayload.self, from: data)
    XCTAssertEqual(payload.schema, "macos-perm-probe-v1")
    XCTAssertEqual(payload.osVersion, "27.3.1")
    XCTAssertTrue(["granted", "needs_restart", "limited", "denied"].contains(payload.axState))
    XCTAssertEqual(payload.paneTitle, "System & App Protection Override")
    let rawJSON = try XCTUnwrap(String(data: data, encoding: .utf8))
    XCTAssertTrue(rawJSON.contains("\"ax_state\""))
    XCTAssertTrue(rawJSON.contains("\"process_trusted\""))
    XCTAssertTrue(rawJSON.contains("\"post_event_access\""))

    XCTAssertEqual(
      OwlAccessibilitySettings.runMacOSPermProbe(arguments: ["Owltype", "--macos-perm-probe"]),
      2
    )
    XCTAssertEqual(
      OwlAccessibilitySettings.runMacOSPermProbe(arguments: ["Owltype", "--macos-perm-probe", outFile.path, "--unknown"]),
      2
    )

    // Verify needs_restart relaunch recovery stays inert in test mode and terminates only after spawning relaunch in live mode.
    var spawnedURLs: [URL] = []
    var terminatedCount = 0
    let sampleBundleURL = URL(fileURLWithPath: "/Library/Input Methods/Owltype.app")
    XCTAssertFalse(
      OwlAccessibilitySettings.relaunchForFreshEventAccess(
        bundleURL: sampleBundleURL,
        isTestMode: true,
        spawnRelaunch: { url in spawnedURLs.append(url); return true },
        terminate: { terminatedCount += 1 }
      )
    )
    XCTAssertTrue(spawnedURLs.isEmpty)
    XCTAssertEqual(terminatedCount, 0)

    XCTAssertFalse(
      OwlAccessibilitySettings.relaunchForFreshEventAccess(
        bundleURL: sampleBundleURL,
        isTestMode: false,
        spawnRelaunch: { url in spawnedURLs.append(url); return false },
        terminate: { terminatedCount += 1 }
      )
    )
    XCTAssertEqual(spawnedURLs, [sampleBundleURL])
    XCTAssertEqual(terminatedCount, 0)

    XCTAssertTrue(
      OwlAccessibilitySettings.relaunchForFreshEventAccess(
        bundleURL: sampleBundleURL,
        isTestMode: false,
        spawnRelaunch: { url in spawnedURLs.append(url); return true },
        terminate: { terminatedCount += 1 }
      )
    )
    XCTAssertEqual(spawnedURLs.count, 2)
    XCTAssertEqual(terminatedCount, 1)
  }

  @MainActor
  func testRenderedAgentPageExposesCapabilityBridgeStatusAndCLIControls() throws {
    let isolated = makeIsolatedDefaults(prefix: "AgentAX")
    let page = OwlAgentPage(defaults: isolated)
    try withHostedAXWindow(page, size: NSSize(width: 720, height: 860)) { host in
      var nodes = collectAXByID(from: host)
      let enabledToggle = try XCTUnwrap(nodes[OwlAccessibilityID.Agent.enabledToggle])
      let writeToggle = try XCTUnwrap(nodes[OwlAccessibilityID.Agent.allowConfigWriteToggle])
      let bridgeStatus = try XCTUnwrap(nodes[OwlAccessibilityID.Agent.bridgeStatus])
      XCTAssertEqual(enabledToggle.value, "off")
      XCTAssertEqual(writeToggle.value, "off")
      XCTAssertEqual(bridgeStatus.value, "disabled")
      XCTAssertNotNil(nodes[OwlAccessibilityID.Agent.installCLIButton])
      let cliStatus = try XCTUnwrap(nodes[OwlAccessibilityID.Agent.cliInstallStatus])
      XCTAssertTrue(["installed", "not_installed"].contains(cliStatus.value ?? ""))
      XCTAssertNotNil(nodes[OwlAccessibilityID.Agent.copySnippet("cli-user")])
      XCTAssertNotNil(nodes[OwlAccessibilityID.Agent.copySnippet("cli-system")])

      pressAXNode(enabledToggle, in: host)
      pressAXNode(writeToggle, in: host)
      nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.bridgeStatus]?.value, "listening")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.allowConfigWriteToggle]?.value, "on")
      XCTAssertTrue(OwlAgentAccessPreferences.isEnabled(isolated))
      XCTAssertTrue(OwlAgentAccessPreferences.isConfigWriteAllowed(isolated))

      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Agent.enabledToggle]), in: host)
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.Agent.allowConfigWriteToggle]), in: host)
      nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "off")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.bridgeStatus]?.value, "disabled")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.allowConfigWriteToggle]?.value, "off")

      OwlAgentAccessPreferences.setEnabled(true, isolated)
      OwlAgentAccessPreferences.setConfigWriteAllowed(true, isolated)
      let syncDeadline = Date().addingTimeInterval(2)
      while Date() < syncDeadline {
        let synced = collectAXByID(from: host)
        if synced[OwlAccessibilityID.Agent.enabledToggle]?.value == "on"
          && synced[OwlAccessibilityID.Agent.bridgeStatus]?.value == "listening"
          && synced[OwlAccessibilityID.Agent.allowConfigWriteToggle]?.value == "on" {
          break
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      }
      nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.enabledToggle]?.value, "on")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.bridgeStatus]?.value, "listening")
      XCTAssertEqual(nodes[OwlAccessibilityID.Agent.allowConfigWriteToggle]?.value, "on")
    }
  }

  @MainActor
  private func capturePanel(_ view: NSView, name: String) throws {
    view.layoutSubtreeIfNeeded()
    let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
    view.cacheDisplay(in: view.bounds, to: rep)
    let data = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
    let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.png")
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor
  func testPickerSelectionAndPreviewViaAccessibility() throws {
    let entries = [OwlTemplateEntry(title: "约定时间", body: "周三下午两点见。"), OwlTemplateEntry(title: "确认收件", body: "材料已收到，谢谢。")]
    var preview: String?
    let picker = OwlTemplatePickerView(entries: entries, promptOnly: false, onPick: { _ in XCTFail() },
                                       onPreview: { preview = $0.body }, onClose: {})
    try withHostedAXWindow(picker, size: picker.fittingSize) { host in
      let before = collectAXByID(from: host)
      XCTAssertEqual(before[OwlAccessibilityID.TemplatePicker.scopePicker]?.value, "all")
      XCTAssertEqual(before[OwlAccessibilityID.TemplatePicker.tagPicker]?.value, "all")
      let target = try XCTUnwrap(entries.first {
        before[OwlAccessibilityID.TemplatePicker.row($0.id.uuidString)]?.value == "unselected"
      })
      let row = OwlAccessibilityID.TemplatePicker.row(target.id.uuidString)
      pressAXNode(try XCTUnwrap(before[row]), in: host)
      let after = collectAXByID(from: host)
      XCTAssertEqual(after[row]?.value, "selected")
      XCTAssertEqual(after[OwlAccessibilityID.TemplatePicker.fullPreview]?.value, target.body)
      pressAXNode(try XCTUnwrap(after[OwlAccessibilityID.TemplatePicker.openResultPreview]), in: host)
      XCTAssertEqual(preview, target.body)
      try capturePanel(host, name: "picker")
    }
  }

  @MainActor
  func testReceiptDisclosureAndSummaryFollowVerification() throws {
    let text = "根据《中华人民共和国民法典》第五百七十七条。"
    let anchors = OwlVerificationReceiptModel.admittedAnchors(from: text, currentYear: 2026)
    let anchor = try XCTUnwrap(anchors.first)
    let model = OwlVerificationReceiptModel(selectedText: text, anchors: anchors, onlineVerifyAvailable: true,
                                            verifier: { _ in OwlSourceVerificationOutcome(content: "", sources: []) })
    let view = OwlVerificationReceiptView(model: model)
    try withHostedAXWindow(view, size: view.fittingSize) { host in
      host.onSizeChange = { [weak host] in host?.window?.setContentSize($0) }
      let before = collectAXByID(from: host)
      XCTAssertEqual(before[OwlAccessibilityID.VerificationReceipt.seal]?.value, "pending")
      pressAXNode(try XCTUnwrap(before[OwlAccessibilityID.VerificationReceipt.anchorVerify(anchor.id)]), in: host)
      let disclosure = OwlAccessibilityID.VerificationReceipt.anchorDisclosure(anchor.id)
      let deadline = Date().addingTimeInterval(2)
      while collectAXByID(from: host)[disclosure] == nil && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      let after = collectAXByID(from: host)
      XCTAssertEqual(after[OwlAccessibilityID.VerificationReceipt.seal]?.value, "ready")
      XCTAssertEqual(after[OwlAccessibilityID.VerificationReceipt.summaryCounts]?.value, "verified:0,pending:1,suspected:1")
      let closed = host.fittingSize.height
      XCTAssertEqual(after[disclosure]?.value, "collapsed")
      pressAXNode(try XCTUnwrap(after[disclosure]), in: host)
      XCTAssertEqual(collectAXByID(from: host)[disclosure]?.value, "expanded")
      XCTAssertGreaterThan(host.fittingSize.height, closed)
      try capturePanel(host, name: "receipt")
    }
  }

  @MainActor
  func testConversationAndCardActionsExposeCurrentAnswer() throws {
    let model = OwlAIConversationModel(selectedText: "请帮我确认周三的会议时间。", initialState: .done(answer: "会议安排在周三下午两点。"))
    defer { model.teardown() }
    var chosen: String?
    let view = OwlAIConversationView(model: model, context: .standalone, initialMode: .chat, initialQuestion: "请翻译成英文",
                                     initialDisplayQuestion: nil, autoSubmit: false, initialTask: nil, toolbox: nil,
                                     onWriteback: { chosen = $0 }, onCopy: { _ in }, onClose: {})
    try withHostedAXWindow(view, size: view.fittingSize) { host in
      let nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.AIWindow.modeTab("chat")]?.value, "selected")
      XCTAssertEqual(nodes[OwlAccessibilityID.AIWindow.composerInput]?.value, "请翻译成英文")
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.AIWindow.writeback]), in: host)
      XCTAssertEqual(chosen, "会议安排在周三下午两点。")
      try capturePanel(host, name: "conversation")
    }
    let polish = OwlAIPolishViewModel(originalText: "请确认开会时间", context: .standalone)
    polish.candidates = ["请确认会议时间。", "烦请确认会议时间，谢谢。"]
    let reply = OwlQuickReplyViewModel(contextText: "周三下午开会吗？", invocationContext: .standalone)
    reply.candidates = ["好的，周三见。", "周三下午可以。", "可以，时间已记下。"]
    let frames = NSSize(width: 428, height: 220)
    try withHostedAXWindow(OwlAIPolishCardsView(model: polish, onChoose: { chosen = $0 }), size: frames) { host in
      let nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.AIWindow.polishStyle("faithful")]?.value, "selected")
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.AIWindow.polishCardChoose(2)]), in: host)
      XCTAssertEqual(chosen, polish.candidates[1])
      try capturePanel(host, name: "polish")
    }
    try withHostedAXWindow(OwlQuickReplyView(model: reply, onChoose: { chosen = $0 }), size: frames) { host in
      let nodes = collectAXByID(from: host)
      XCTAssertEqual(nodes[OwlAccessibilityID.AIWindow.quickReplyTemplate("agree")]?.value, "selected")
      pressAXNode(try XCTUnwrap(nodes[OwlAccessibilityID.AIWindow.quickReplyChoose(3)]), in: host)
      XCTAssertEqual(chosen, reply.candidates[2])
      try capturePanel(host, name: "reply")
    }
  }

  private struct AXSnapshot {
    let identifier: String?
    let role: String?
    let title: String?
    let label: String?
    let value: String?
    let parent: NSObject?
    let object: NSObject
  }

  @MainActor
  private func renderAXByID(_ view: NSView, waitUntil predicate: (([String: AXSnapshot]) -> Bool)? = nil) -> [String: AXSnapshot] {
    var result: [String: AXSnapshot] = [:]
    withHostedAXWindow(view, waitUntil: predicate) { result = collectAXByID(from: $0) }
    return result
  }

  @MainActor
  private func withHostedAXWindow<Content: NSView>(
    _ host: Content,
    size: NSSize? = nil,
    waitUntil predicate: (([String: AXSnapshot]) -> Bool)? = nil,
    body: (Content) throws -> Void
  ) rethrows {
    NSApp.accessibilitySetValue(true, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
    let initialRect = NSRect(origin: .zero, size: size ?? NSSize(width: 640, height: 480))
    let window = NSWindow(
      contentRect: initialRect,
      styleMask: [.borderless], backing: .buffered, defer: false
    )
    window.contentView = host
    let targetSize = size ?? NSSize(width: max(host.fittingSize.width, 460), height: max(host.fittingSize.height, 260))
    window.setContentSize(targetSize)
    OwlTestWindowPlacement.position(window)
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    pumpAXTree(for: host)
    if let predicate {
      let deadline = Date().addingTimeInterval(2)
      while !predicate(collectAXByID(from: host)) && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
      }
    }
    try body(host)
  }

  @MainActor
  private func pressAXNode(_ snapshot: AXSnapshot, in host: NSView, file: StaticString = #filePath, line: UInt = #line) {
    let selector = #selector(NSAccessibilityProtocol.accessibilityPerformPress)
    XCTAssertTrue(snapshot.object.responds(to: selector), "\(snapshot.identifier ?? "<unnamed>") must respond to AXPress", file: file, line: line)
    let method = snapshot.object.method(for: selector)
    typealias PressIMP = @convention(c) (AnyObject, Selector) -> ObjCBool
    let press = unsafeBitCast(method, to: PressIMP.self)
    XCTAssertTrue(
      press(snapshot.object, selector).boolValue,
      "accessibilityPerformPress() returned false for \(snapshot.identifier ?? snapshot.role ?? "<unnamed>")",
      file: file,
      line: line
    )
    RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    host.layoutSubtreeIfNeeded()
  }

  private func findDisclosureToggle(near labelNode: AXSnapshot, in nodes: [AXSnapshot]) -> AXSnapshot? {
    let pressSelector = #selector(NSAccessibilityProtocol.accessibilityPerformPress)
    if labelNode.role == "AXDisclosureTriangle" || labelNode.role == "AXButton" {
      return labelNode
    }
    if let parent = labelNode.parent {
      if let sibling = nodes.first(where: { $0.parent === parent && $0.role == "AXDisclosureTriangle" }) {
        return sibling
      }
      if let parentNode = nodes.first(where: { $0.object === parent && $0.object.responds(to: pressSelector) }) {
        return parentNode
      }
    }
    return nodes.first { $0.role == "AXDisclosureTriangle" }
  }

  @MainActor
  private func pumpAXTree(for view: NSView?, until ready: () -> Bool = { true }) {
    guard let view else { return }
    view.layoutSubtreeIfNeeded()
    let deadline = Date().addingTimeInterval(1)
    while (view.accessibilityChildren() ?? []).isEmpty && Date() < deadline {
      RunLoop.main.run(until: Date().addingTimeInterval(0.01))
    }
    repeat {
      RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    } while !ready() && Date() < deadline
  }

  private func collectAXByID(from root: Any?) -> [String: AXSnapshot] {
    var result: [String: AXSnapshot] = [:]
    for node in collectAXNodes(from: root) {
      if let identifier = node.identifier {
        result[identifier] = node
      }
    }
    return result
  }

  private func collectAXNodes(from root: Any?) -> [AXSnapshot] {
    var result: [AXSnapshot] = []
    var queue: [(Any, NSObject?)] = root.map { [($0, nil)] } ?? []
    var visited: Set<ObjectIdentifier> = []
    let identifierSelector = #selector(NSAccessibilityProtocol.accessibilityIdentifier)
    let roleSelector = #selector(NSAccessibilityProtocol.accessibilityRole)
    let titleSelector = #selector(NSAccessibilityProtocol.accessibilityTitle)
    let labelSelector = #selector(NSAccessibilityProtocol.accessibilityLabel)
    let valueSelector = #selector(NSAccessibilityProtocol.accessibilityValue)
    let childrenSelector = #selector(NSAccessibilityProtocol.accessibilityChildren)

    while !queue.isEmpty {
      let (current, parent) = queue.removeFirst()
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
        let role = Self.axString(on: nsObject, selector: roleSelector)
        let title = Self.axString(on: nsObject, selector: titleSelector)
        let label = Self.axString(on: nsObject, selector: labelSelector)
        let value = Self.axString(on: nsObject, selector: valueSelector)
        result.append(AXSnapshot(identifier: identifier, role: role, title: title, label: label, value: value, parent: parent, object: nsObject))

        if nsObject.responds(to: childrenSelector),
           let children = nsObject.perform(childrenSelector)?.takeUnretainedValue() as? [Any] {
          queue.append(contentsOf: children.map { ($0, nsObject) })
        }
        if let view = current as? NSView {
          queue.append(contentsOf: view.subviews.map { ($0, nsObject) })
        }
      }
    }
    return result
  }

  private static func axString(on object: NSObject, selector: Selector) -> String? {
    guard object.responds(to: selector),
          let raw = object.perform(selector)?.takeUnretainedValue() else { return nil }
    if let text = raw as? String { return text }
    if let role = raw as? NSAccessibility.Role { return role.rawValue }
    return String(describing: raw)
  }

  private struct DeclaredConstant {
    let qualifiedName: String
    let value: String
  }

  private struct DynamicPrefix {
    let qualifiedName: String
    let prefix: String
  }

  private static func stripComments(from source: String) -> String {
    var output = ""
    output.reserveCapacity(source.count)
    let chars = Array(source)
    var index = 0
    var inString = false
    var inLineComment = false
    var blockDepth = 0

    while index < chars.count {
      let current = chars[index]
      let next: Character? = index + 1 < chars.count ? chars[index + 1] : nil
      if inLineComment {
        if current == "\n" {
          inLineComment = false
          output.append(current)
        }
        index += 1
      } else if blockDepth > 0 {
        if current == "/" && next == "*" {
          blockDepth += 1
          index += 2
        } else if current == "*" && next == "/" {
          blockDepth -= 1
          index += 2
        } else {
          if current == "\n" { output.append("\n") }
          index += 1
        }
      } else if inString {
        output.append(current)
        if current == "\\" && next != nil {
          output.append(next!)
          index += 2
        } else {
          if current == "\"" { inString = false }
          index += 1
        }
      } else {
        if current == "/" && next == "/" {
          inLineComment = true
          index += 2
        } else if current == "/" && next == "*" {
          blockDepth = 1
          index += 2
        } else {
          if current == "\"" { inString = true }
          output.append(current)
          index += 1
        }
      }
    }
    return output
  }

  private static func declaredStaticConstants(in source: String) throws -> [DeclaredConstant] {
    let enumRegex = try NSRegularExpression(pattern: #"^\s*enum\s+([A-Za-z0-9_]+)\s*\{"#)
    let constRegex = try NSRegularExpression(pattern: #"^\s*static\s+let\s+([A-Za-z0-9_]+)\s*=\s*"([^"]*)""#)
    var currentNamespace: String?
    var namespaceDepth = 0
    var depth = 0
    var results: [DeclaredConstant] = []

    for line in source.components(separatedBy: .newlines) {
      let range = NSRange(line.startIndex..<line.endIndex, in: line)
      if let match = enumRegex.firstMatch(in: line, range: range),
         let nameRange = Range(match.range(at: 1), in: line) {
        let name = String(line[nameRange])
        let delta = braceDelta(in: line)
        depth += delta
        if name != "OwlAccessibilityID" {
          currentNamespace = name
          namespaceDepth = depth
        }
        continue
      }
      if let namespace = currentNamespace,
         depth == namespaceDepth,
         let match = constRegex.firstMatch(in: line, range: range),
         let nameRange = Range(match.range(at: 1), in: line),
         let valueRange = Range(match.range(at: 2), in: line) {
        let constantName = String(line[nameRange])
        let value = String(line[valueRange])
        results.append(DeclaredConstant(qualifiedName: "\(namespace).\(constantName)", value: value))
      }
      depth += braceDelta(in: line)
      if currentNamespace != nil && depth < namespaceDepth {
        currentNamespace = nil
        namespaceDepth = 0
      }
    }
    return results
  }

  private static func dynamicHelperPrefixes(in source: String) throws -> [DynamicPrefix] {
    let enumRegex = try NSRegularExpression(pattern: #"^\s*enum\s+([A-Za-z0-9_]+)\s*\{"#)
    let prefixVarRegex = try NSRegularExpression(pattern: #"^\s*static\s+var\s+([A-Za-z0-9_]+)\s*:\s*String\s*\{\s*"([^"]+)"\s*\}"#)
    let funcRegex = try NSRegularExpression(pattern: #"^\s*static\s+func\s+([A-Za-z0-9_]+)\([^)]*\)\s*->\s*String\s*\{\s*"([^"]+)"#)
    var currentNamespace: String?
    var namespaceDepth = 0
    var depth = 0
    var prefixVars: [String: String] = [:]
    var results: [DynamicPrefix] = []

    for line in source.components(separatedBy: .newlines) {
      let range = NSRange(line.startIndex..<line.endIndex, in: line)
      if let match = enumRegex.firstMatch(in: line, range: range),
         let nameRange = Range(match.range(at: 1), in: line) {
        let name = String(line[nameRange])
        depth += braceDelta(in: line)
        if name != "OwlAccessibilityID" {
          currentNamespace = name
          namespaceDepth = depth
          prefixVars = [:]
        }
        continue
      }
      if let namespace = currentNamespace, depth == namespaceDepth {
        if let match = prefixVarRegex.firstMatch(in: line, range: range),
           let keyRange = Range(match.range(at: 1), in: line),
           let valRange = Range(match.range(at: 2), in: line) {
          prefixVars[String(line[keyRange])] = String(line[valRange])
        } else if let match = funcRegex.firstMatch(in: line, range: range),
                  let funcRange = Range(match.range(at: 1), in: line),
                  let templateRange = Range(match.range(at: 2), in: line) {
          var template = String(line[templateRange])
          for (key, value) in prefixVars {
            template = template.replacingOccurrences(of: "\\(\(key))", with: value)
          }
          if let interp = template.range(of: "\\(") {
            let prefix = String(template[..<interp.lowerBound])
            if !prefix.isEmpty {
              results.append(DynamicPrefix(qualifiedName: "\(namespace).\(line[funcRange])", prefix: prefix))
            }
          }
        }
      }
      depth += braceDelta(in: line)
      if currentNamespace != nil && depth < namespaceDepth {
        currentNamespace = nil
        namespaceDepth = 0
      }
    }
    return results
  }

  private static func braceDelta(in line: String) -> Int {
    var delta = 0
    var inString = false
    var escaped = false
    for character in line {
      if inString {
        if escaped {
          escaped = false
        } else if character == "\\" {
          escaped = true
        } else if character == "\"" {
          inString = false
        }
      } else if character == "\"" {
        inString = true
      } else if character == "{" {
        delta += 1
      } else if character == "}" {
        delta -= 1
      }
    }
    return delta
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
}

@MainActor
private extension OwlAccessibilityRegistryTests {
  func descendants<T: NSView>(_ type: T.Type, in root: NSView) -> [T] {
    root.subviews.compactMap { $0 as? T } + root.subviews.flatMap { descendants(type, in: $0) }
  }

  func templateModel() throws -> OwlTemplateEditorModel {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    addTeardownBlock { try FileManager.default.removeItem(at: directory) }
    return OwlTemplateEditorModel(dataDir: directory, defaults: makeIsolatedDefaults(prefix: "Editing"),
                                  automaticRuntime: OwlAutomaticExpansionRuntime())
  }
}

@MainActor
extension OwlAccessibilityRegistryTests {
  func testHidingRecorderImmediatelyRestoresKeyDownDelivery() throws {
    final class Receiver: NSView {
      override var acceptsFirstResponder: Bool { true }
      var received = 0
      override func keyDown(with event: NSEvent) { received += 1 }
    }
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "Recorder"))
    let receiver = Receiver()
    let recorder = OwlHotKeyRecorder(slot: .aiWritingPanel, palette: host.panel.skin.theme.light)
    receiver.addSubview(recorder)
    try withHostedAXWindow(receiver) { view in
      let window = try XCTUnwrap(view.window)
      // The borderless AX host cannot become the key window for NSApp.sendEvent.
      window.styleMask = [.titled]
      window.makeKeyAndOrderFront(nil)
      XCTAssertTrue(window.makeFirstResponder(view))
      let key = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                              windowNumber: window.windowNumber, context: nil, characters: "a",
                                              charactersIgnoringModifiers: "a", isARepeat: false, keyCode: 0))
      let id = OwlAccessibilityID.Shortcuts.hotKeyRecorder("aiWritingPanel")
      defer { recorder.stopRecording() }
      NSApp.sendEvent(key)
      XCTAssertEqual(view.received, 1)
      pressAXNode(try XCTUnwrap(collectAXByID(from: recorder)[id]), in: view)
      XCTAssertTrue(OwlHotKeyEventTap.isSuppressed)
      NSApp.sendEvent(key)
      XCTAssertEqual(view.received, 1)
      recorder.isHidden = true
      XCTAssertFalse(OwlHotKeyEventTap.isSuppressed)
      NSApp.sendEvent(key)
      XCTAssertEqual(view.received, 2)
    }
  }

  func testDisablingWritingPanelCancelsActiveRecorder() throws {
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "WritingPanel"))
    host.ai.aiWritingPanelEnabled = true
    let id = OwlAccessibilityID.Shortcuts.hotKeyRecorder("aiWritingPanel")
    try withHostedAXWindow(OwlAIPage(host: host), waitUntil: { $0[id] != nil }) { page in
      let recorder = try XCTUnwrap(descendants(OwlHotKeyRecorder.self, in: page).first)
      defer { recorder.stopRecording() }
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[id]), in: page)
      XCTAssertTrue(OwlHotKeyEventTap.isSuppressed)
      host.ai.aiWritingPanelEnabled = false
      pumpAXTree(for: page) { recorder.isHidden }
      XCTAssertTrue(recorder.isHidden)
      XCTAssertFalse(OwlHotKeyEventTap.isSuppressed)
    }
  }

  func testShortcutsTracksExternalPinsWithoutReplacingRecorders() throws {
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "LivePins"))
    let pins = OwlPinnedWords.shared
    let pin = OwlPinnedWord(code: "shixing", text: "试行", traditional: false)
    let initial = pins.words.count
    try withHostedAXWindow(OwlKeyboardPage(host: host, variant: .shortcuts), size: NSSize(width: 620, height: 660)) { page in
      let id = OwlAccessibilityID.Shortcuts.pinnedWordsCount
      let recorder = try XCTUnwrap(descendants(OwlHotKeyRecorder.self, in: page).first)
      XCTAssertEqual(collectAXByID(from: page)[id]?.value, "\(initial)")
      try XCTSkipIf(pins.words.contains(pin), "The pin fixture already exists")
      XCTAssertTrue(pins.toggle(pin))
      defer { if pins.words.contains(pin) { pins.remove(pin) } }
      pumpAXTree(for: page) { self.collectAXByID(from: page)[id]?.value == "\(initial + 1)" }
      let count = try XCTUnwrap(collectAXByID(from: page)[id])
      XCTAssertEqual(count.value, "\(initial + 1)")
      XCTAssertEqual((count.object as? NSTextField)?.stringValue, "已置顶 \(initial + 1) 个词")
      try capturePanel(page, name: "shortcuts-pins")
      pins.remove(pin)
      pumpAXTree(for: page) { self.collectAXByID(from: page)[id]?.value == "\(initial)" }
      XCTAssertEqual(collectAXByID(from: page)[id]?.value, "\(initial)")
      XCTAssertTrue(recorder.isDescendant(of: page))
    }
  }

  func testPromptRowMatchesExactUITestButtonName() throws {
    let model = try templateModel()
    var entry = OwlTemplateEntry(title: "e2e prompt", body: "Synthetic filter fixture")
    entry.category = .prompt
    model.library.entries = [entry]
    let nodes = renderAXByID(OwlTemplatePage(model: model, hasLoadedLibrary: true))
    let row = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.entryRow(entry.id.uuidString)])
    XCTAssertEqual(row.role, "AXButton")
    XCTAssertEqual(row.label, "e2e prompt")
    XCTAssertEqual(row.title, "e2e prompt")
  }

  func testKeyboardLiveWritesAndMutuallyExclusiveWubiControls() throws {
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "LiveKeyboard"))
    host.keyboard.wubiZWildcard = false
    host.keyboard.wubiZReverseLookup = false
    try withHostedAXWindow(OwlKeyboardPage(host: host)) { page in
      typealias Key = OwlAccessibilityID.Keyboard
      @MainActor func button(_ id: String) throws -> NSButton {
        try XCTUnwrap(collectAXByID(from: page)[id]?.object as? NSButton)
      }
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[Key.tab("wubi")]), in: page)
      let wildcard = try button(Key.wubiZWildcard)
      host.keyboard.wubiZWildcard = true
      XCTAssertTrue(wildcard.accessibilityPerformPress())
      XCTAssertFalse(host.keyboard.wubiZWildcard)
      pumpAXTree(for: page)
      host.defaults.set(true, forKey: OwlKeyboardSwitch.wubiZWildcard.key)
      pumpAXTree(for: page)
      XCTAssertEqual(collectAXByID(from: page)[Key.wubiZWildcard]?.value, "on")
      let reverse = try button(Key.wubiZReverseLookup)
      XCTAssertFalse(reverse.isEnabled)
      XCTAssertFalse(try XCTUnwrap(descendants(NSSwitch.self, in: reverse).first).isEnabled)
      XCTAssertFalse(reverse.accessibilityPerformPress())
      XCTAssertFalse(host.keyboard.wubiZReverseLookup)
      try capturePanel(page, name: "wubi-guard")
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[Key.wubiZWildcard]), in: page)
      XCTAssertTrue(try button(Key.wubiZReverseLookup).isEnabled)
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[Key.wubiZWildcard]), in: page)
      XCTAssertFalse(try button(Key.wubiZReverseLookup).isEnabled)
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[Key.tab("habits")]), in: page)
      let emoji = try button(Key.candidateEmoji)
      let initial = host.keyboard.candidateEmojiEnabled
      host.keyboard.candidateEmojiEnabled = !initial
      XCTAssertTrue(emoji.accessibilityPerformPress())
      XCTAssertEqual(host.keyboard.candidateEmojiEnabled, initial)
    }
  }

  func testStandaloneCardResolvesBackgroundAfterWindowAppearanceChanges() throws {
    let card = OwlForm.card("模板", [OwlForm.label("正文")])
    try withHostedAXWindow(card) { view in
      let window = try XCTUnwrap(view.window)
      for name in [NSAppearance.Name.darkAqua, .aqua] {
        window.appearance = NSAppearance(named: name)
        pumpAXTree(for: view)
        view.effectiveAppearance.performAsCurrentDrawingAppearance {
          XCTAssertEqual(view.layer?.backgroundColor, NSColor.controlBackgroundColor.cgColor)
        }
      }
    }
  }

  func testSessionAndThemeFollowExternalChangesOnActivePage() throws {
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "LiveTheme"))
    let session = OwlSettingsSession(selectedPage: .schemes)
    let root = OwlSettingsView(session: session, host: host)
    try withHostedAXWindow(root) { view in
      session.schemas = [SchemaItem(id: "one", name: "一"), SchemaItem(id: "two", name: "二")]
      session.currentSchemaId = "two"
      pumpAXTree(for: view)
      session.currentSchemaId = "one"
      session.engineVersion = "msime-rust-1"
      pumpAXTree(for: view)
      XCTAssertEqual(collectAXByID(from: view)[OwlAccessibilityID.Settings.schemaRow("one")]?.value, "selected")
      XCTAssertEqual(collectAXByID(from: view)[OwlAccessibilityID.Settings.engineFooter]?.value, "msime-rust · v1")
      session.selectedPage = .shortcuts
      pumpAXTree(for: view) { !self.descendants(OwlHotKeyRecorder.self, in: view).isEmpty }
      host.editPanel(.appearance(.dark))
      host.editPanel(.skin(.wuda))
      let palette = OwlSkin.wuda.theme.dark
      pumpAXTree(for: view) { view.window?.backgroundColor == palette.card2 }
      XCTAssertEqual(view.window?.appearance?.name, .darkAqua)
      XCTAssertEqual(view.window?.backgroundColor, palette.card2)
      XCTAssertEqual(descendants(OwlHotKeyRecorder.self, in: view).first?.colors, palette)
      let sidebar = try XCTUnwrap(collectAXByID(from: view)[OwlAccessibilityID.Settings.sidebar("shortcuts")]?.object as? NSButton)
      XCTAssertEqual(sidebar.layer?.borderColor, palette.accent.cgColor)
      let card = try XCTUnwrap(descendants(NSStackView.self, in: view).first { $0.layer?.borderWidth == 1 })
      XCTAssertEqual(card.layer?.cornerRadius, OwlSkin.wuda.theme.cornerRadius)
      XCTAssertEqual(card.layer?.borderColor, palette.ink.withAlphaComponent(0.07).cgColor)
      try capturePanel(view, name: "live-theme")
      host.editPanel(.appearance(.light))
      pumpAXTree(for: view) { view.window?.backgroundColor == OwlSkin.wuda.theme.light.card2 }
      XCTAssertEqual(view.window?.backgroundColor, OwlSkin.wuda.theme.light.card2)
      session.selectedPage = .appearance
      pumpAXTree(for: view) { self.collectAXByID(from: view)[OwlAccessibilityID.Appearance.orientation] != nil }
      host.editPanel(.orientation(.scroll))
      pumpAXTree(for: view) { self.collectAXByID(from: view)[OwlAccessibilityID.Appearance.scrollRows] != nil }
      XCTAssertNotNil(collectAXByID(from: view)[OwlAccessibilityID.Appearance.scrollRows])
    }
  }

  func testExternalAIChangesKeepEditorAndUpdateSkillsAndClipboard() throws {
    let host = OwlSettingsHost.stub(defaults: makeIsolatedDefaults(prefix: "LiveAI"))
    typealias AI = OwlAccessibilityID.AI
    try withHostedAXWindow(OwlAIPage(host: host), waitUntil: { $0[AI.providerModel] != nil }) { page in
      let field = try XCTUnwrap(collectAXByID(from: page)[AI.providerModel]?.object as? NSTextField)
      field.stringValue = "in-progress"
      field.selectText(nil)
      let editor = try XCTUnwrap(field.currentEditor())
      host.ai.aiAssociationEnabled = true
      pumpAXTree(for: page)
      XCTAssertEqual(collectAXByID(from: page)[AI.aiAssociation]?.value, "on")
      XCTAssertTrue(field.currentEditor() === editor)
      XCTAssertEqual(field.stringValue, "in-progress")
    }
    try withHostedAXWindow(OwlSkillsPage(host: host)) { page in
      host.ai.cloudEnabled = true
      host.skills.askEnabled = false
      pumpAXTree(for: page)
      let ask = try XCTUnwrap(collectAXByID(from: page)[OwlAccessibilityID.Skills.askAnything])
      XCTAssertEqual(ask.value, "off")
      XCTAssertTrue(try XCTUnwrap(ask.object as? NSButton).isEnabled)
    }
    withHostedAXWindow(OwlClipboardPage(defaults: host.defaults)) { page in
      host.defaults.set(true, forKey: OwlClipboardStore.enabledKey)
      pumpAXTree(for: page)
      XCTAssertEqual(collectAXByID(from: page)[OwlAccessibilityID.Clipboard.enabledToggle]?.value, "on")
    }
  }

  func testTemplateTagSurvivesBodyEditsAndSubmitsOnReturn() throws {
    let model = try templateModel()
    model.draft.tags = ["existing"]
    let page = OwlTemplatePage(model: model, hasLoadedLibrary: true)
    try withHostedAXWindow(page) { view in
      @MainActor func input() throws -> NSTextField {
        try XCTUnwrap(descendants(NSTextField.self, in: view).first { $0.placeholderString == "添加一个标签" })
      }
      let tag = try input()
      tag.stringValue = "未提交"
      NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: tag)
      let body = try XCTUnwrap(collectAXByID(from: view)[OwlAccessibilityID.Templates.body]?.object as? NSTextView)
      body.insertText("body", replacementRange: NSRange(location: 0, length: 0))
      XCTAssertTrue(try input() === tag)
      XCTAssertEqual(try input().stringValue, "未提交")
      let field = try input()
      XCTAssertEqual(field.delegate?.control?(field, textView: NSTextView(), doCommandBy: #selector(NSResponder.insertNewline(_:))), true)
      XCTAssertTrue(model.draft.tags.contains("未提交"))
      XCTAssertEqual(try input().stringValue, "")
    }
  }

  func testTemplateSheetShortcuts() throws {
    let model = try templateModel()
    @MainActor func check(_ root: NSView, confirm: String) throws {
      let buttons = descendants(NSButton.self, in: root)
      let submit = try XCTUnwrap(buttons.first { $0.title == confirm })
      XCTAssertEqual(submit.keyEquivalent, "\r", confirm)
      XCTAssertEqual(submit.bezelColor, .controlAccentColor)
      XCTAssertEqual(buttons.first { $0.title == "取消" }?.keyEquivalent, "\u{1b}")
    }
    let preview = try OwlRaycastImport(dataDir: model.dataDir).preview(data: Data(#"[{"name":"test","text":"body"}]"#.utf8))
    try check(OwlRaycastImportView(preview: preview) { _ in XCTFail() }, confirm: "导入所选 1 项")
    try withHostedAXWindow(OwlTemplatePage(model: model, hasLoadedLibrary: true)) { page in
      pressAXNode(try XCTUnwrap(collectAXByID(from: page)[OwlAccessibilityID.Templates.insertParameter]), in: page)
      let sheet = try XCTUnwrap(page.window?.attachedSheet)
      defer { if sheet.sheetParent != nil { page.window?.endSheet(sheet) } }
      try check(XCTUnwrap(sheet.contentView), confirm: "确定")
      let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                                                windowNumber: sheet.windowNumber, context: nil, characters: "\r",
                                                charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
      XCTAssertTrue(sheet.performKeyEquivalent(with: event))
      XCTAssertEqual(model.parsed.parameters.count, 1)
    }
  }

  func testOptionalTemplateChoiceDistinguishesMissingFromEmpty() throws {
    let model = try templateModel()
    model.setBody("prefix")
    XCTAssertTrue(model.insertParameter(name: "目标", required: false, defaultValue: nil, options: "甲, 乙"))
    let key = try XCTUnwrap(model.parsed.parameters.first?.key)
    let original = model.draft.body
    try withHostedAXWindow(OwlTemplatePage(model: model, hasLoadedLibrary: true)) { view in
      @MainActor func popup() throws -> NSPopUpButton {
        try XCTUnwrap(descendants(NSPopUpButton.self, in: view).first { $0.itemTitles.contains("请选择") })
      }
      XCTAssertNil(model.previewValues[key])
      let blank = try XCTUnwrap(descendants(NSButton.self, in: view).first { $0.title == "本次留空" })
      XCTAssertTrue(blank.accessibilityPerformPress())
      XCTAssertEqual(model.previewValues[key], "")
      XCTAssertEqual(model.preview.previewText, "prefix")
      let menu = try popup()
      XCTAssertNotEqual(menu.titleOfSelectedItem, "请选择")
      menu.selectItem(withTitle: "请选择")
      XCTAssertTrue(menu.sendAction(menu.action, to: menu.target))
      XCTAssertNil(model.previewValues[key])
      XCTAssertEqual(model.preview.previewText, original)
      XCTAssertEqual(collectAXByID(from: view)[OwlAccessibilityID.Templates.preview]?.value, original)
    }
  }

  func testTemplateRowMetadataAndFilteringRetainDraft() throws {
    let model = try templateModel()
    var entry = OwlTemplateEntry(title: "草稿", body: "正文")
    entry.isPinned = true
    entry.category = .prompt
    entry.reviewState = .pending
    entry.trigger = ";draft"
    entry.tags = ["甲", "乙"]
    model.library.entries = [entry]
    model.select(entry)
    model.setBody("未保存")
    try withHostedAXWindow(OwlTemplatePage(model: model, hasLoadedLibrary: true), size: NSSize(width: 900, height: 760)) { view in
      view.wantsLayer = true
      view.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
      let nodes = collectAXByID(from: view)
      let row = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.entryRow(entry.id.uuidString)])
      XCTAssertEqual(row.value, "selected")
      let button = try XCTUnwrap(row.object as? NSButton)
      XCTAssertEqual(row.role, "AXButton")
      XCTAssertEqual(row.label, "草稿")
      XCTAssertEqual(button.accessibilityHelp(), "置顶，提示词，待处理 · 不可执行，;draft，甲 · 乙")
      XCTAssertTrue(button.accessibilityChildren()?.isEmpty ?? true)
      let point = button.convert(NSPoint(x: button.bounds.midX, y: button.bounds.midY), to: view.superview)
      XCTAssertTrue(view.hitTest(point) === button)
      let labels = descendants(NSTextField.self, in: button).map(\.stringValue)
      for text in ["草稿", "待处理 · 不可执行", ";draft", "甲 · 乙"] { XCTAssertTrue(labels.contains(text), text) }
      XCTAssertEqual(descendants(NSImageView.self, in: button).count, 2)
      try capturePanel(view, name: "template-metadata")
      let search = try XCTUnwrap(nodes[OwlAccessibilityID.Templates.searchField]?.object as? NSTextField)
      for text in ["no-match", ""] {
        search.stringValue = text
        NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: search)
        let visible = descendants(NSTextField.self, in: view).contains { $0.stringValue == "正在编辑筛选外条目；草稿已保留。" && !$0.isHiddenOrHasHiddenAncestor }
        XCTAssertEqual(visible, !text.isEmpty)
        XCTAssertEqual(model.draft.body, "未保存")
        if !text.isEmpty { try capturePanel(view, name: "template-filter") }
      }
    }
  }
}
