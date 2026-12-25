# sources

## Overview
The top-level `sources` files define Owltype's `@main` Swift application entry point, Objective-C/C bridging header for `owl_msime_ffi.h`, and foundational Swift helpers. `Main.swift` routes CLI administrative/installer/diagnostic commands, enforces IMK bundle-location and test-storage/UserDefaults isolation guards, and initializes `IMKServer`, `OwlApplicationDelegate`, the Rime/Rust runtime, `OwlTemplateCloudSync`, and `OwlAgentAccess` for the live input method process.

## Interface
- C FFI bridging import exposing Rust `owl_msime_ffi.h` to Swift `[Owltype-Bridging-Header.h:#import "owl_msime_ffi.h"]`
- `OwlPrivateStorage` enum exposing `prepareDirectory(_:fileManager:)` and `hardenFile(_:fileManager:)` `[Main.swift:OwlPrivateStorage]`
- `@main struct OwlApp` exposing `userDir`, `appDir`, `logDir`, `isShowingSettingsForUITests`, `helpDoc`, `isInstalledInputMethodBundle(_:libraryDir:)`, and `main()` `[Main.swift:OwlApp]`
- CLI process/mode flags: `--quit`, `--reload`, `--ascii`, `--nascii`, `--getascii`, `--help`, and `--ui-test-show-settings` `[Main.swift:OwlApp.main]`
- CLI TIS/installer flags: `--install`, `--register-input-source`, `--enable-input-source`, `--commit-install`, `--finish-install`, `--install-session-enable`, `--install-session-probe`, `--activate-once`, `--disable-input-source`, `--select-input-source`, `--current-input-source`, `--detect-activation`, `--diagnose-tis` `[Main.swift:OwlApp.main]`
- `OwlTestStorage` enum exposing `isEnabled`, `root`, and `directory(override:child:production:)` `[Main.swift:OwlTestStorage]`
- `OwlDefaults` enum exposing `testSuiteName`, `isRunningUnitTests`, and `standard` (`UserDefaults`) `[Main.swift:OwlDefaults]`
- `OwlPerf` enum exposing `log`, `mark()`, and `since(_:_:)` `[Main.swift:OwlPerf]`
- `?=` infix operator (`AssignmentPrecedence`) assigning non-nil optional values `[BridgingFunctions.swift:?=]`
- `NSRange.empty` static property (`NSRange(location: NSNotFound, length: 0)`) `[BridgingFunctions.swift:NSRange.empty]`
- `Activation/`: [`./Activation/README.md`](./Activation/README.md) - Implements macOS Text Input Source (TIS) lifecycle management, read-only activation diagnostics, privileged bundle installation, and user-session restart orchestration for Owltype.
- `Agent/`: [`./Agent/README.md`](./Agent/README.md) - Implements Owltype's app-side Agent Bridge Unix domain socket server, peer code-signature verification, JSON-RPC 2.0 protocol and preference-gated service dispatch, redacted call logging, and user-confirmed IMK/AX text delivery.
- `Candidates/`: [`./Candidates/README.md`](./Candidates/README.md) - Defines the observable candidate panel state, candidate view models, AI/rerank layout helpers, theme tokens, and composition snapshot tracking for Owltype's SwiftUI candidate UI.
- `Controller/`: [`./Controller/README.md`](./Controller/README.md) - Implements Owltype's macOS IME application lifecycle, serialized Rust engine orchestration, InputMethodKit input/output pipeline, enrichment/punctuation/expansion coordinators, and recovery/reset user prompts in sources/Controller.
- `Data/`: [`./Data/README.md`](./Data/README.md) - Provides emoji/symbol panel glyph types, category definitions, OwlAppCore-backed lookup/search, and UserDefaults-backed recent glyph persistence.
- `DictPack/`: [`./DictPack/README.md`](./DictPack/README.md) - Provides bundled Rust msime dictionary/model catalog validation, mutable user/cache directory preparation, and thread-safe rerank model runtime status tracking.
- `Engine/`: [`./Engine/README.md`](./Engine/README.md) - sources/Engine is the Swift engine seam and adapter layer providing IMK policies, host detection, tracing utilities, and JSON-over-C-ABI bridges between the macOS input controller/application delegate and the Rust `owl-app-core` and `owl-msime-ffi` (`lib/libowl_msime_ffi.a`) libraries.
- `Lane/`: [`./Lane/README.md`](./Lane/README.md) - Implements Owltype's off-hot-path AI features, cloud LLM gateway and wire adapters, multi-provider registry, writing skills, and host writeback execution backed by Rust FFI state machines and policies.
- `Settings/`: [`./Settings/README.md`](./Settings/README.md) - `sources/Settings` implements Owltype's SwiftUI/AppKit settings and onboarding UI, preference stores, and template/diagnostic adapters decoupled from the IMK key-event hot path and backed by `UserDefaults`, `OwlAppCore`, and `owl_msime_*` C FFI.
- `Theme/`: [`./Theme/README.md`](./Theme/README.md) - Defines eight university-inspired light/dark `OwlCandidateTheme` palettes, the nine-case `OwlSkin` theme catalog enum, and the `Font.owlSerif` typography helper for Owltype's SwiftUI UI.
- `UI/`: [`./UI/README.md`](./UI/README.md) - sources/UI implements Owltype's non-activating AppKit and SwiftUI floating UI panels, AI writing and selection-rewrite workflows, hotkey and HUD surfaces, and host-focus-aware text delivery integrated with Rust core backends.

## Invariants
- Live IMK/Rime startup is gated on `!isRunningUnitTests && !isShowingSettingsForUITests && isInstalledInputMethodBundle(Bundle.main.bundleURL)`, requiring symlink-resolved bundle parent path to match `/Library/Input Methods` or `~/Library/Input Methods` or exiting with `EX_CONFIG` `[Main.swift:OwlApp.isInstalledInputMethodBundle]`
- `OwlTestStorage.directory(override:child:production:)` rejects non-absolute paths or paths equal to, inside, or enclosing `production` or `OwlApp.defaultUserDir` (after symlink resolution), exiting with `EX_CONFIG` `[Main.swift:OwlTestStorage.directory]`
- `OwlDefaults.standard` isolates unit/UI/env-overridden test processes into a fresh UUID-scoped `UserDefaults` suite (`im.owltype.inputmethod.Owltype.tests.<UUID>`) instead of `.standard` `[Main.swift:OwlDefaults.standard]`
- `--commit-install` requires 1 path arg (`args.count == 3`), `--finish-install` requires `first|update`, `sourceBefore`, and `version` (`args.count == 5`), and `--install-session-probe` requires an `Int32` PID and mode (`args.count == 4`), exiting with status `1` on validation or execution failure `[Main.swift:OwlApp.main]`
- `--getascii` polls `RunLoop.current` in `0.01`s steps up to a `2.0`s timeout for `OwlASCIIModeResponse`, defaulting to printing `"nascii"` on timeout `[Main.swift:OwlApp.main]`
- Live launch changes working directory to `Bundle.main.sharedSupportPath!` before calling `delegate.setupEngine()`, `delegate.runtime.start(fullCheck: false)`, `OwlTemplateCloudSync.shared.start(...)`, `OwlAgentAccess.shared.start()`, and `app.run()`, then calls `delegate.runtime.engine.finalize()` on exit when `!runningUnitTests` `[Main.swift:OwlApp.main]`
- `?=` only mutates `left` when `right` is non-nil `[BridgingFunctions.swift:?=]`

## Side Effects
- Creates directories with `0o700` permissions and sets files to `0o600` permissions via `FileManager` `[Main.swift:OwlPrivateStorage]`
- Creates temporary `OwltypeAcceptance-<UUID>` directory in `FileManager.default.temporaryDirectory` and registers an `atexit` hook to delete it `[Main.swift:OwlTestStorage.root]`
- Clears the UUID-scoped test `UserDefaults` domain on access and deletes both the domain and `~/Library/Preferences/<testSuiteName>.plist` via `atexit` `[Main.swift:OwlDefaults.standard]`
- Posts `DistributedNotificationCenter` notifications (`OwlReloadNotification`, `OwlToggleASCIIModeNotification`, `OwlGetASCIIModeNotification`) with `deliverImmediately: true` and observes `OwlASCIIModeResponse` `[Main.swift:OwlApp.main]`
- Terminates running `NSRunningApplication` instances matching `Bundle.main.bundleIdentifier!` on `--quit` `[Main.swift:OwlApp.main]`
- Registers `IMKServer(name:bundleIdentifier:)`, sets `NSApplication` activation policy (`.regular` or `.accessory`), changes process cwd to `Bundle.main.sharedSupportPath!`, runs `NSApplication.shared.run()`, and finalizes the engine on exit `[Main.swift:OwlApp.main]`
- Dispatches CLI installer/TIS/diagnostic actions to `OwlInstaller`, `OwlInstallFiles`, `OwlInstallSession`, and `OwlTISDiagnostics`, and starts `OwlApplicationDelegate`, `OwlTemplateCloudSync.shared`, and `OwlAgentAccess.shared` on app launch `[Main.swift:OwlApp.main]`
- Writes CLI results/errors to stdout/stderr and emits `os.Logger` logs under subsystem `"im.owltype.inputmethod.Owltype"` (`"launch"` and `"perf"` categories) `[Main.swift:OwlPerf.since]`

## Verification
- Run: `make test`
