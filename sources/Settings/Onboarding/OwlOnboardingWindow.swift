import AppKit

/// First-run flag for the onboarding window. Get/set so the `"OwlOnboardingDone"`
/// UserDefaults key string has exactly one home (matching the single-key-home convention of
/// `OwlCandidatePanelSettings`).
/// Defaults to `false`, so the window auto-shows once on first launch.
enum OwlOnboarding {
  static var isDone: Bool {
    get { OwlDefaults.standard.bool(forKey: "OwlOnboardingDone") }
    set { OwlDefaults.standard.set(newValue, forKey: "OwlOnboardingDone") }
  }
}

final class OwlOnboardingWindow: NSWindowController, NSWindowDelegate {
  init() {
    let window = NSWindow(
      contentRect: NSRect(
        x: 0, y: 0,
        width: OwlOnboardingMetrics.width, height: OwlOnboardingMetrics.height),
      styleMask: [.titled, .closable],
      backing: .buffered,
      defer: false
    )
    window.title = NSLocalizedString("欢迎使用法墨输入法", comment: "Owltype onboarding window title")
    window.isReleasedWhenClosed = false
    OwlTestWindowPlacement.position(window)
    super.init(window: window)
    window.delegate = self
  }

  func windowWillClose(_ notification: Notification) {
    window?.contentView = nil
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("init(coder:) has not been implemented")
  }

  /// Wire the view to the supplied callbacks and bring the window front. Reuses
  /// the existing window on subsequent calls; only the hosted root view is rebuilt
  /// so it picks up the latest closures.
  func show(
    onOpenSystemSettings: @escaping () -> Void,
    onSelectSchema: @escaping (String) -> Void,
    onOpenInputSettings: @escaping () -> Void,
    onFinish: @escaping () -> Void,
    isOwltypeEnabled: @escaping () -> Bool
  ) {
    let rootView = OwlOnboardingView(
      onOpenSystemSettings: onOpenSystemSettings,
      onSelectSchema: onSelectSchema,
      onOpenInputSettings: onOpenInputSettings,
      onFinish: onFinish,
      isOwltypeEnabled: isOwltypeEnabled
    )
    if let window {
      window.contentView = rootView
      OwlTestWindowPlacement.position(window, onReuse: true)
    }

    // Bring the app forward so the onboarding window is interactive even when the
    // IME runs as an accessory (the menu action originates from another app, and
    // the first-launch call happens before any app is frontmost).
    if OwlTestWindowPlacement.shouldActivateApplication() {
      NSApp.activate(ignoringOtherApps: true)
    }
    showWindow(nil)
    window?.makeKeyAndOrderFront(nil)
  }
}
