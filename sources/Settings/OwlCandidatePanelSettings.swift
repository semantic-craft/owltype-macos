//
//  OwlCandidatePanelSettings.swift
//  法墨输入法 (Owltype) — candidate-panel settings lifecycle seam
//

import AppKit
import CoreText
import Observation
import SwiftUI

/// Candidate-panel appearance mode. `system` follows the host environment; `light` / `dark`
/// force the hosting panel's AppKit appearance and therefore SwiftUI color scheme.
enum OwlPanelAppearance: String, CaseIterable, Sendable {
  case system
  case light
  case dark
}

/// The user-visible candidate typeface choice. This is persisted; the runtime panel receives a
/// resolved `OwlCandidateFont` so it never needs to know how installed-family fallback works.
enum OwlCandidateFontSelection: String, CaseIterable, Sendable {
  case `default`
  case serif
  case rounded
  case notoSerifSC
  case mapleMono

  static let notoSerifSCDownloadURL = URL(
    string: "https://github.com/googlefonts/noto-cjk/raw/main/Serif/Variable/OTF/NotoSerifCJKsc-VF.otf"
  )!
  static let mapleMonoDownloadURL = URL(
    string: "https://github.com/subframe7536/maple-font/releases/latest/download/MapleMono-CN.zip"
  )!
}

/// Runtime candidate-font value. Named-font availability is resolved before this value crosses
/// the panel seam, and an unavailable choice remains explicit instead of becoming an invisible UI
/// branch. Tests can therefore assert system, installed-family, and fallback semantics directly.
struct OwlCandidateFont: Sendable, Equatable {
  enum SystemDesign: Sendable, Equatable {
    case `default`
    case serif
    case rounded
    case monospaced

    fileprivate var swiftUIDesign: Font.Design {
      switch self {
      case .default: .default
      case .serif: .serif
      case .rounded: .rounded
      case .monospaced: .monospaced
      }
    }
  }

  enum Resolution: Sendable, Equatable {
    case system(SystemDesign)
    case installedFamily(String)
    case fallback(SystemDesign)
  }

  let selection: OwlCandidateFontSelection
  let resolution: Resolution

  static let systemDefault = OwlCandidateFont(selection: .default, resolution: .system(.default))

  /// Present only when a named font was requested but is not installed locally.
  var unavailableSelection: OwlCandidateFontSelection? {
    guard case .fallback = resolution else { return nil }
    return selection
  }

  func font(size: CGFloat) -> Font {
    switch resolution {
    case .system(let design), .fallback(let design):
      .system(size: size, design: design.swiftUIDesign)
    case .installedFamily(let family):
      .custom(family, size: size)
    }
  }
}

/// Local font-discovery boundary. The AppKit adapter is the only place that reads
/// `NSFontManager.shared`; lifecycle tests substitute a deterministic in-memory catalog.
protocol OwlCandidateFontCatalog {
  func availableFontFamilies() -> [String]
  func matchingFontFamily(from preferredFamilies: [String]) -> String?
}

extension OwlCandidateFontCatalog {
  func matchingFontFamily(from preferredFamilies: [String]) -> String? {
    let available = availableFontFamilies()
    return preferredFamilies.lazy.compactMap { preferred in
      available.first { $0.caseInsensitiveCompare(preferred) == .orderedSame }
    }.first
  }
}

final class OwlLocalCandidateFontCatalog: OwlCandidateFontCatalog {
  static let shared = OwlLocalCandidateFontCatalog()

  private let lock = NSLock()
  private let notificationCenter: NotificationCenter
  private let loader: () -> [String]
  private var cacheGeneration: UInt64 = 0
  private var cachedFamilies: [String]?
  private var cachedByLowercased: [String: String]?
  private var observers: [NSObjectProtocol] = []

  init(
    notificationCenter: NotificationCenter = .default,
    loader: @escaping () -> [String] = { NSFontManager.shared.availableFontFamilies }
  ) {
    self.notificationCenter = notificationCenter
    self.loader = loader
    let names: [Notification.Name] = [
      NSFontCollection.didChangeNotification,
      kCTFontManagerRegisteredFontsChangedNotification as Notification.Name
    ]
    observers = names.map { name in
      notificationCenter.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
        self?.invalidate()
      }
    }
  }

  deinit {
    for observer in observers {
      notificationCenter.removeObserver(observer)
    }
  }

  func invalidate() {
    lock.lock()
    cacheGeneration &+= 1
    cachedFamilies = nil
    cachedByLowercased = nil
    lock.unlock()
  }

  func availableFontFamilies() -> [String] {
    loadSnapshot().0
  }

  func matchingFontFamily(from preferredFamilies: [String]) -> String? {
    let lookup = loadSnapshot().1
    for preferred in preferredFamilies {
      if let match = lookup[preferred.lowercased()] {
        return match
      }
    }
    return nil
  }

  private func loadSnapshot() -> ([String], [String: String]) {
    lock.lock()
    if let families = cachedFamilies, let lookup = cachedByLowercased {
      lock.unlock()
      return (families, lookup)
    }
    let generation = cacheGeneration
    lock.unlock()

    let families = loader()
    var lookup: [String: String] = [:]
    lookup.reserveCapacity(families.count)
    for family in families {
      let key = family.lowercased()
      if lookup[key] == nil {
        lookup[key] = family
      }
    }

    lock.lock()
    if cacheGeneration == generation {
      cachedFamilies = families
      cachedByLowercased = lookup
    }
    lock.unlock()
    return (families, lookup)
  }
}

/// Injectable `@Observable` deep module for candidate-panel settings. Every preference crosses
/// one edit/snapshot lifecycle and its runtime consumer boundary; settings pages bind directly
/// to this store with no flat mirror or manual seeding.
@Observable
final class OwlCandidatePanelSettings: @unchecked Sendable {
  struct Snapshot: Sendable, Equatable {
    let appearance: OwlPanelAppearance
    let skin: OwlSkin
    let font: OwlCandidateFont
    let animationsEnabled: Bool
    let size: OwlPanelFontSize
    let orientation: OwlPanelOrientation
    let showPreedit: Bool
    let inlineCandidate: Bool
    let showPaging: Bool
    let showNotificationsWhen: OwlNotificationWhen
    let candidateFormat: OwlCandidateFormat
    let scrollRows: Int
  }

  enum Edit: Sendable, Equatable {
    case appearance(OwlPanelAppearance)
    case skin(OwlSkin)
    case font(OwlCandidateFontSelection)
    case animationsEnabled(Bool)
    case size(OwlPanelFontSize)
    case orientation(OwlPanelOrientation)
    case showPreedit(Bool)
    case inlineCandidate(Bool)
    case showPaging(Bool)
    case showNotificationsWhen(OwlNotificationWhen)
    case candidateFormat(OwlCandidateFormat)
    case scrollRows(Int)
  }

  enum NotificationEvent: Sendable, Equatable {
    case option
    case schema
  }

  static let defaultSize: OwlPanelFontSize = .medium
  static let defaultOrientation: OwlPanelOrientation = .vertical
  static let defaultShowPreedit = true
  static let defaultInlineCandidate = false
  static let defaultShowPaging = true
  static let defaultShowNotificationsWhen: OwlNotificationWhen = .always
  static let defaultCandidateFormat: OwlCandidateFormat = .full
  static let minimumScrollRows = 1
  static let maximumScrollRows = 4
  static let defaultScrollRows = maximumScrollRows

  static let live = OwlCandidatePanelSettings(
    defaults: OwlDefaults.standard,
    fontCatalog: OwlLocalCandidateFontCatalog.shared
  )

  private static let appearanceKey = "OwlPanelAppearance"
  private static let skinKey = "OwlSkin"
  private static let fontSelectionKey = "OwlPanelFontDesign"
  private static let animationsEnabledKey = "OwlPanelAnimations"
  private static let sizeKey = "OwlPanelFontSize"
  private static let orientationKey = "OwlPanelOrientation"
  private static let showPreeditKey = "OwlPanelShowPreedit"
  private static let inlineCandidateKey = "OwlPanelInlineCandidate"
  private static let showPagingKey = "OwlPanelShowPaging"
  private static let showNotificationsWhenKey = "OwlPanelShowNotificationsWhen"
  private static let candidateFormatKey = "OwlPanelCandidateFormat"
  private static let scrollRowsKey = "OwlPanelPreviewRows"
  private static let scrollRowsRange = minimumScrollRows...maximumScrollRows
  private static let notoSerifSCFamilies = [
    "Noto Serif SC",
    "Noto Serif CJK SC",
    "Noto Serif CJK SC VF"
  ]
  private static let mapleMonoFamilies = [
    "Maple Mono CN",
    "Maple Mono NF CN",
    "Maple Mono Normal CN",
    "Maple Mono Normal NF CN",
    "Maple Mono",
    "Maple Mono NF",
    "Maple Mono Normal",
    "Maple Mono Normal NF"
  ]

  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private let fontCatalog: any OwlCandidateFontCatalog
  @ObservationIgnored private var observer: OwlDefaultsObserver?

  init(
    defaults: UserDefaults = OwlDefaults.standard,
    fontCatalog: any OwlCandidateFontCatalog = OwlLocalCandidateFontCatalog.shared
  ) {
    self.defaults = defaults
    self.fontCatalog = fontCatalog
    observer = OwlDefaultsObserver(defaults) { [weak self] in
      self?.withMutation(keyPath: \.defaults) {}
    }
  }

  // MARK: - Observable domain properties

  var appearance: OwlPanelAppearance {
    access(keyPath: \.defaults)
    return OwlPanelAppearance(rawValue: defaults.string(forKey: Self.appearanceKey) ?? "") ?? .system
  }

  var skin: OwlSkin {
    access(keyPath: \.defaults)
    return currentSkin()
  }

  var candidateFont: OwlCandidateFont {
    access(keyPath: \.defaults)
    let raw = defaults.string(forKey: Self.fontSelectionKey) ?? ""
    let selection = OwlCandidateFontSelection(rawValue: raw) ?? .default
    return resolveFont(selection)
  }

  var animationsEnabled: Bool {
    access(keyPath: \.defaults)
    return defaults.object(forKey: Self.animationsEnabledKey) as? Bool ?? true
  }

  var size: OwlPanelFontSize {
    access(keyPath: \.defaults)
    return OwlPanelFontSize(rawValue: defaults.string(forKey: Self.sizeKey) ?? "") ?? Self.defaultSize
  }

  var orientation: OwlPanelOrientation {
    access(keyPath: \.defaults)
    return currentOrientation()
  }

  var showPreedit: Bool {
    access(keyPath: \.defaults)
    return defaults.object(forKey: Self.showPreeditKey) as? Bool ?? Self.defaultShowPreedit
  }

  var inlineCandidate: Bool {
    access(keyPath: \.defaults)
    return currentInlineCandidate()
  }

  var showPaging: Bool {
    access(keyPath: \.defaults)
    return defaults.object(forKey: Self.showPagingKey) as? Bool ?? Self.defaultShowPaging
  }

  var showNotificationsWhen: OwlNotificationWhen {
    access(keyPath: \.defaults)
    return currentShowNotificationsWhen()
  }

  var candidateFormat: OwlCandidateFormat {
    access(keyPath: \.defaults)
    return OwlCandidateFormat(
      rawValue: defaults.string(forKey: Self.candidateFormatKey) ?? ""
    ) ?? Self.defaultCandidateFormat
  }

  var scrollRows: Int {
    access(keyPath: \.defaults)
    return constrainedScrollRows(
      defaults.object(forKey: Self.scrollRowsKey) as? Int ?? Self.defaultScrollRows
    )
  }

  /// Settings-window reopen boundary: invalidate cached local fonts so newly installed
  /// typefaces are observed without mirroring preferences.
  func refresh() {
    (fontCatalog as? OwlLocalCandidateFontCatalog)?.invalidate()
    withMutation(keyPath: \.defaults) {}
  }

  // Twelve explicit cases are the lifecycle contract; splitting them would duplicate dispatch.
  // swiftlint:disable cyclomatic_complexity
  /// The only edit path for candidate-window fields: persist, notify observable views,
  /// then notify runtime consumers to refresh from the new module snapshot.
  func edit(
    _ edit: Edit,
    onChange: () -> Void = {}
  ) {
    switch edit {
    case .appearance(let appearance):
      defaults.set(appearance.rawValue, forKey: Self.appearanceKey)
    case .skin(let skin):
      defaults.set(skin.rawValue, forKey: Self.skinKey)
    case .font(let selection):
      defaults.set(selection.rawValue, forKey: Self.fontSelectionKey)
    case .animationsEnabled(let enabled):
      defaults.set(enabled, forKey: Self.animationsEnabledKey)
    case .size(let size):
      defaults.set(size.rawValue, forKey: Self.sizeKey)
    case .orientation(let orientation):
      defaults.set(orientation.rawValue, forKey: Self.orientationKey)
    case .showPreedit(let show):
      defaults.set(show, forKey: Self.showPreeditKey)
    case .inlineCandidate(let show):
      defaults.set(show, forKey: Self.inlineCandidateKey)
    case .showPaging(let show):
      defaults.set(show, forKey: Self.showPagingKey)
    case .showNotificationsWhen(let when):
      defaults.set(when.rawValue, forKey: Self.showNotificationsWhenKey)
    case .candidateFormat(let format):
      defaults.set(format.rawValue, forKey: Self.candidateFormatKey)
    case .scrollRows(let rows):
      defaults.set(constrainedScrollRows(rows), forKey: Self.scrollRowsKey)
    }
    onChange()
  }
  // swiftlint:enable cyclomatic_complexity

  /// Runtime snapshot boundary. Availability is re-read here so installing a font while Owltype is
  /// running is observed by the next settings refresh or panel update.
  func snapshot() -> Snapshot {
    Snapshot(
      appearance: appearance,
      skin: skin,
      font: candidateFont,
      animationsEnabled: animationsEnabled,
      size: size,
      orientation: orientation,
      showPreedit: showPreedit,
      inlineCandidate: inlineCandidate,
      showPaging: showPaging,
      showNotificationsWhen: showNotificationsWhen,
      candidateFormat: candidateFormat,
      scrollRows: scrollRows
    )
  }

  /// Lightweight read for companion surfaces that share the selected palette but do not render
  /// candidates. The candidate panel itself always consumes the complete runtime snapshot.
  func currentSkin() -> OwlSkin {
    OwlSkin(rawValue: defaults.string(forKey: Self.skinKey) ?? "") ?? .deepred
  }

  /// Lightweight runtime read for the IMK composition path. Reads UserDefaults directly without
  /// touching the AppKit font catalog.
  func currentOrientation() -> OwlPanelOrientation {
    OwlPanelOrientation(
      rawValue: defaults.string(forKey: Self.orientationKey) ?? ""
    ) ?? Self.defaultOrientation
  }

  /// Lightweight runtime read for the IMK composition path. Unlike `snapshot()`, this does not
  /// resolve installed fonts, so reloads never make an AppKit font-catalog call.
  func currentInlineCandidate() -> Bool {
    defaults.object(forKey: Self.inlineCandidateKey) as? Bool ?? Self.defaultInlineCandidate
  }

  /// Apply the persisted orientation and inline-preview preferences to the flags consumed on
  /// every composition update. Runs on settings load and after any candidate-panel edit so the
  /// next keystroke observes changes immediately without reading fonts.
  func applyLayoutPreferences(to style: inout OwlStyleFlags) {
    let vertical = currentOrientation().isVertical(engineVertical: false)
    style.vertical = vertical
    style.linear = !vertical
    style.inlinePreedit = true
    style.inlineCandidate = currentInlineCandidate()
  }

  /// Lightweight runtime read for engine notifications, which may arrive off the main thread.
  /// Keeping it on this seam avoids touching the AppKit-backed font catalog in `snapshot()`.
  func currentShowNotificationsWhen() -> OwlNotificationWhen {
    OwlNotificationWhen(
      rawValue: defaults.string(forKey: Self.showNotificationsWhenKey) ?? ""
    ) ?? Self.defaultShowNotificationsWhen
  }

  /// Runtime policy consumed by the engine notification callback. This stays lightweight because
  /// notifications may arrive off-main and must never resolve the AppKit-backed font catalog.
  func shouldShowNotification(for event: NotificationEvent) -> Bool {
    switch (currentShowNotificationsWhen(), event) {
    case (.always, _), (.appropriate, .schema): true
    case (.appropriate, .option), (.never, _): false
    }
  }

  /// Panel-apply boundary. The observable rendering state and hosting-window appearance are applied
  /// from the same module snapshot, so forced light/dark and following-system cannot drift.
  func apply(
    _ snapshot: Snapshot,
    to state: CandidatePanelState,
    engineVertical: Bool = false,
    schemaID: String = "",
    setAppearance: (NSAppearance?) -> Void = { _ in }
  ) {
    state.schemaID = schemaID
    state.isVertical = snapshot.orientation.isVertical(
      engineVertical: engineVertical,
      schemaID: schemaID
    )
    state.isScroll = snapshot.orientation.scrolls
    state.fontSize = snapshot.size.base
    state.appearance = snapshot.appearance
    state.theme = snapshot.skin.theme
    state.candidateFont = snapshot.font
    state.animationsEnabled = snapshot.animationsEnabled
    state.showPreedit = snapshot.showPreedit
    state.showPaging = snapshot.showPaging
    state.candidateFormat = snapshot.candidateFormat
    state.scrollRowLimit = snapshot.scrollRows
    setAppearance(appKitAppearance(for: snapshot))
  }

  func appKitAppearance(for snapshot: Snapshot) -> NSAppearance? {
    resolvedAppearance(snapshot.appearance)
  }

  func resolveFont(_ selection: OwlCandidateFontSelection) -> OwlCandidateFont {
    switch selection {
    case .default:
      OwlCandidateFont(selection: selection, resolution: .system(.default))
    case .serif:
      OwlCandidateFont(selection: selection, resolution: .system(.serif))
    case .rounded:
      OwlCandidateFont(selection: selection, resolution: .system(.rounded))
    case .notoSerifSC:
      resolveNamedFont(selection, preferredFamilies: Self.notoSerifSCFamilies, fallback: .serif)
    case .mapleMono:
      resolveNamedFont(selection, preferredFamilies: Self.mapleMonoFamilies, fallback: .monospaced)
    }
  }

  private func resolveNamedFont(
    _ selection: OwlCandidateFontSelection,
    preferredFamilies: [String],
    fallback: OwlCandidateFont.SystemDesign
  ) -> OwlCandidateFont {
    let family = fontCatalog.matchingFontFamily(from: preferredFamilies)
    let resolution: OwlCandidateFont.Resolution = family.map { .installedFamily($0) }
      ?? .fallback(fallback)
    return OwlCandidateFont(selection: selection, resolution: resolution)
  }

  private func resolvedAppearance(_ appearance: OwlPanelAppearance) -> NSAppearance? {
    switch appearance {
    case .system: nil
    case .light: NSAppearance(named: .aqua)
    case .dark: NSAppearance(named: .darkAqua)
    }
  }

  private func constrainedScrollRows(_ rows: Int) -> Int {
    min(Self.scrollRowsRange.upperBound, max(Self.scrollRowsRange.lowerBound, rows))
  }
}

// MARK: - Temporary bridge for settings and onboarding

struct OwlCandidatePalette: Equatable {
  let native: OwlNativePalette
  var accent: Color { Color(nsColor: native.accent) }
  var accentDeep: Color { Color(nsColor: native.accentDeep) }
  var onAccent: Color { Color(nsColor: native.onAccent) }
  var card: Color { Color(nsColor: native.card) }
  var card2: Color { Color(nsColor: native.card2) }
  var ink: Color { Color(nsColor: native.ink) }
  var ink2: Color { Color(nsColor: native.ink2) }
  var ink3: Color { Color(nsColor: native.ink3) }
}

extension OwlCandidateTheme {
  func palette(for scheme: ColorScheme) -> OwlCandidatePalette {
    OwlCandidatePalette(native: scheme == .dark ? dark : light)
  }
}

extension Font {
  /// 法墨标题衬线（Claude design 编辑式标题）。`.serif` design 在 macOS 以 New York +
  /// 系统中文衬线（Songti 风格）呈现，自带回退，无需硬编码字体名；正文仍用系统无衬线。
  static func owlSerif(size: CGFloat, weight: Font.Weight = .semibold) -> Font {
    .system(size: size, weight: weight, design: .serif)
  }
}
