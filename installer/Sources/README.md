# Sources

## Overview
The installer/Sources directory implements OwltypeInstaller, a standalone SwiftUI macOS installer and --tis-probe diagnostic tool for Owltype.app. InstallerActivationPolicy encapsulates pure decision tables, version comparison, preflight reporting, completion copy, and probe formatting, while Installer executes payload verification, Carbon TIS/LaunchServices cleanup, cache purging, and NSAppleScript-elevated staging into /Library/Input Methods/Owltype.app. ContentView and InstallerViewModel connect those operations to a two-step install/repair/clear/uninstall GUI wizard.

## Interface
- [main.swift:--tis-probe] CLI flag checked before SwiftUI startup to print InstallerTISProbe.output() and exit 0
- [OwltypeInstallerApp.swift:OwltypeInstallerApp] SwiftUI App entry scene hosting ContentView with AppDelegate adapter
- [OwltypeInstallerApp.swift:AppDelegate] NSApplicationDelegate configuring .regular activation policy and exit-on-last-window-close
- [ContentView.swift:InstallerViewModel] ObservableObject exposing Phase, preflight/phase/statusText/isBusy/showUninstallConfirmation, action dispatchers (refreshPreflight, install, repairInstall, clearAndRepair, uninstall, activateAndOpenSettings, openSystemKeyboardSettings, returnToMain), and failureText(for:)
- [ContentView.swift:ContentView] SwiftUI View rendering the preflight/four-action main wizard, uninstall confirmationDialog, and completion step view
- [Installer.swift:InstallerError] LocalizedError enum (embeddedAppNotFound, userCancelled, validationFailed, privilegedCommandFailed, activationFailed)
- [Installer.swift:Installer] Side-effect namespace exposing installedAppPath, inputMethodID, primaryModeID, AppMetadata, embeddedOwltypeAppURL(), inspectPreflight(), install(), repairInstall(), clearAndRepair(), uninstall(), uninstall(keepUserData:), activateAndOpenSettings(), openSystemKeyboardSettings(), and runProcess(_:_:)
- [InstallerActivationPolicy.swift:InstallerActivationPolicy] Pure decision enum exposing ActivationPlan, VersionRelation, PreflightReport, SessionStatus, ActionKind, CompletionSummary, ProbeSignals, and static helpers (parkingSourceID, plan, parseVersionComponents, compareVersions, versionRelation, parseFinishInstallStatus, completionSummary, probeOutput, parseProbeOutput, successText)
- [InstallerTISProbe.swift:InstallerTISProbe] Enum exposing output() for single-line machine-readable TIS diagnostics

## Invariants
- [main.swift:--tis-probe] Must be evaluated prior to OwltypeInstallerApp.main() so fresh-process TIS probing runs before SwiftUI initialization
- [Installer.swift:Installer.validatePayload(at:)] Requires embedded bundle ID im.owltype.inputmethod.Owltype, parseable dot-separated non-negative integer CFBundleShortVersionString/CFBundleVersion, executable Contents/MacOS/Owltype, no nested Owltype.app, and Developer ID signature matching TeamIdentifier LQAVR62TK2 via Apple Root CA and Developer ID CA in [Installer.swift:Installer.verifyCodeSignature(at:)]
- [Installer.swift:Installer.validateInstalledApp(expected:)] Re-validates bundle ID, short/build versions, and Developer ID code signature at /Library/Input Methods/Owltype.app after privileged replacement
- [Installer.swift:Installer.rejectForeignBundleAtInstallPath()] Rejects install/repair if /Library/Input Methods/Owltype.app exists with a non-empty CFBundleIdentifier different from im.owltype.inputmethod.Owltype
- [Installer.swift:Installer.isForbiddenForeignPath(_:)] and [Installer.swift:Installer.userLevelTargets(keepUserData:)] Restrict cleanup and unregistration to Owltype-owned paths, explicitly skipping squirrel, /library/rime, im.rime, sogou, 搜狗, and weasel
- [Installer.swift:Installer.parkCurrentSource(usingOwltypeApp:)] Requires parking onto an enabled selectable ASCII-capable keyboard layout and verifying readback via --current-input-source before disabling or stopping Owltype, throwing InstallerError.activationFailed otherwise
- [Installer.swift:Installer.disableAllOwltypeTIS()] and [Installer.swift:Installer.currentSourceID()] Synchronize Carbon TIS API calls onto DispatchQueue.main
- [Installer.swift:Installer.privilegedCommitCommand(fromAppPath:)] Stages payload into a 0700 mktemp directory under /private/var/db/im.owltype.inputmethod.Owltype-installer with an EXIT cleanup trap and deep strict codesign requirement verification before invoking Owltype --commit-install; [Installer.swift:Installer.runPrivileged(_:)] maps AppleScript error -128 to InstallerError.userCancelled
- [InstallerActivationPolicy.swift:InstallerActivationPolicy.plan(bundlePreexisted:owltypeProcessWasRunning:owltypeWasCurrentSource:)] Enables parent/primary mode only when neither bundle preexisted nor Owltype was running, and selects Owltype after install only on fresh install or if Owltype was already the active input source
- [InstallerActivationPolicy.swift:InstallerActivationPolicy.parseVersionComponents(_:)] Requires non-empty dot-separated non-negative integers; [InstallerActivationPolicy.swift:InstallerActivationPolicy.parseProbeOutput(_:)] requires both parent and hans keys with values '0' or '1'
- [ContentView.swift:InstallerViewModel.runAction(progressText:work:)] Executes Installer actions on a .userInitiated background queue, refreshes preflight, updates @Published state on DispatchQueue.main, and resets phase to .idle on InstallerError.userCancelled

## Side Effects
- [OwltypeInstallerApp.swift:AppDelegate] Sets NSApp activation policy to .regular, activates the app on launch, and terminates on last window close; [ContentView.swift:ContentView] calls NSApplication.shared.terminate(nil) on exit button
- [Installer.swift:Installer.runPrivileged(_:)] Executes NSAppleScript 'do shell script ... with administrator privileges' to create /private/var/db/im.owltype.inputmethod.Owltype-installer, ditto-stage Owltype.app, invoke Owltype --commit-install, remove system stray copies / Owltype.app / state dir, and run pkgutil --forget im.owltype.inputmethod.Owltype
- [Installer.swift:Installer.runProcess(_:_:)] and [Installer.swift:Installer.refreshInputMenuAgents()] Spawn external binaries: Owltype (--finish-install, --disable-input-source, --install-session-enable, --activate-once, --select-input-source, --current-input-source, --quit, --enable-input-source), codesign, pgrep, open -g, pkgutil, lsregister (-u, -f), and killall (Owltype, System Settings, and -9 on TextInputMenuAgent, TextInputSwitcher, CursorUIViewService)
- [Installer.swift:Installer.stopAllOwltypeProcesses()] Terminates and force-terminates NSRunningApplication instances matching im.owltype.inputmethod.Owltype
- [Installer.swift:Installer.disableAllOwltypeTIS()] Calls TISDeselectInputSource and TISDisableInputSource on Owltype Carbon TIS input sources
- [Installer.swift:Installer.removeUserStrayCopies()], [Installer.swift:Installer.clearUserCachesAndSelfCheckRecord()], [Installer.swift:Installer.purgeIntlDataCaches()], and [Installer.swift:Installer.uninstall(keepUserData:)] Delete user-level Owltype bundles, caches, HTTPStorages, logs, optional Application Support and Preferences plist, and matching com.apple.IntlDataCache.le* files in _CS_DARWIN_USER_CACHE_DIR
- [Installer.swift:Installer.clearSelfCheckFailureRecord()] Mutates UserDefaults(suiteName: "im.owltype.inputmethod.Owltype") by removing OwlInstallSelfCheckFailedVersion and OwlInstallSelfCheckDiagnosis and synchronizing
- [Installer.swift:Installer.activateAndOpenSettings()] and [Installer.swift:Installer.openSystemKeyboardSettings()] Post DistributedNotificationCenter notification OwlShowSettingsNotification and open x-apple.systempreferences:com.apple.Keyboard-Settings.extension via NSWorkspace.shared
- [main.swift:--tis-probe] and [InstallerTISProbe.swift:InstallerTISProbe.output()] Query Carbon TIS input sources and write a diagnostic line to stdout before exiting 0

## Verification
- Run: `make test`
