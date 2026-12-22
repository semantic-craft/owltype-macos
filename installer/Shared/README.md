# Shared

## Overview
`installer/Shared` contains two core installation primitives shared by installer front ends and the app's recovery check: atomic bundle replacement (`OwlBundleSwap`) and post-install user-session IME restart and verification (`OwlSessionRestart`). `OwlBundleSwap` handles first-install publication and in-place `Contents` swaps with rollback guarantees via POSIX `renamex_np`, while `OwlSessionRestart` drives process termination, input source enabling/selection, launch, and kernel/TIS verification through an abstract `Effects` interface.

## Interface
- [OwlBundleSwap.swift:OwlBundleSwap] Atomic bundle replacement namespace providing `exchangeContents(in:)`, `publishFirstInstall(from:to:)`, `commitPreparedApp(_:to:retired:validate:)`, and `isCanonical(_:)`.
- [OwlBundleSwap.swift:OwlBundleSwap.commitPreparedApp] Validates candidate, publishes first install or swaps `Contents` via `.Contents.update`, parks old `Contents` at `retired`, and rolls back on validation failure.
- [OwlSessionRestart.swift:OwlSessionRestart] Post-install user-session restart and self-check coordinator with constants `primarySource` (`im.owltype.inputmethod.Owltype.Hans`) and `installedExecutable` (`/Library/Input Methods/Owltype.app/Contents/MacOS/Owltype`).
- [OwlSessionRestart.swift:OwlSessionRestart.Request] Install context (`firstInstall`, `sourceBefore`, `expectedVersion`) with computed `selectionTarget`, `expectedSource`, and `probeMode`.
- [OwlSessionRestart.swift:OwlSessionRestart.Server] Codable/Equatable process snapshot (`pid`, `executable`, `version`, `mapsInstalledExecutable`).
- [OwlSessionRestart.swift:OwlSessionRestart.Observation] Codable/Equatable TIS and server snapshot (`parentEnabled`, `modeEnabled`, `selectedSource`, `servers`).
- [OwlSessionRestart.swift:OwlSessionRestart.Failure] Error cases: `notUserSession`, `missingContext`, `oldProcessDidNotExit`, `inputSourceNotEnabled`, `selfCheckTimedOut`.
- [OwlSessionRestart.swift:OwlSessionRestart.Stage] Codable lifecycle stages: `stopOldProcesses`, `enable`, `select`, `launch`, `verify`.
- [OwlSessionRestart.swift:OwlSessionRestart.Unmet] Codable/Equatable self-check failure conditions (`sourceNotEnabled`, `selectedSourceDiffers`, `noServer`, `multipleServers`, `serverOutsideInstalledApp`, `serverVersionDiffers`, `serverMapsOtherExecutable`).
- [OwlSessionRestart.swift:OwlSessionRestart.Diagnosis] Codable/Equatable failure report (`stage`, `reason`, `unmet`, `lastObservation`, `firstInstall`, `expectedSource`, `expectedVersion`, `probeMode`, and localized `summary`).
- [OwlSessionRestart.swift:OwlSessionRestart.Effects] Host-supplied effect protocol (`isUserSession`, `uptime`, `pause`, `stopOldProcesses`, `oldProcessesRemain`, `registerAndEnableParentAndMode`, `observe`, `selectSource`, `refreshTextInputServices`, `launchInstalledApp`, `didEnter`) with default empty `didEnter(_:)`.
- [OwlSessionRestart.swift:OwlSessionRestart.run] Executes stop, enable, select, launch, and verify stages against `Effects` (`timeout` default 45s, `consentTimeout` default 120s) and returns verified `Server`.
- [OwlSessionRestart.swift:OwlSessionRestart.serverQuery] Returns `pgrep` CLI arguments `["-a", "-U", "\(uid)", "-x", name]` (default `name: "Owltype"`).
- [OwlSessionRestart.swift:OwlSessionRestart.server] Inspects `pid`, `lsof -F fin` `mapping`, and `installedInode` via `executablePath(of:)`, `bundleVersion(of:mapping:)`, and `mapsInstalledExecutable(_:inode:)`.
- [OwlSessionRestart.swift:OwlSessionRestart.unmetConditions] Evaluates `Observation` against `Request` (wrapping `unmetServerConditions(_:expectedVersion:)` plus `selectedSourceDiffers`).
- [OwlSessionRestart.swift:OwlSessionRestart.diagnose] Builds a stage-scoped `Diagnosis` from a thrown error, `Request`, `Stage`, and optional `Observation`.
- [OwlSessionRestart.swift:OwlSessionRestart.label] Provides localized Chinese stage labels (`label(_:)`) and failure reason strings (`label(reason:)`).
- [OwlSessionRestart.swift:OwlSessionRestart.describe] Formats `Unmet` conditions and observed/expected values into a semicolon-joined Chinese diagnostic string.

## Invariants
- [OwlBundleSwap.swift:OwlBundleSwap.isCanonical] Requires `url.isFileURL` and exact byte equality between `realpath(url.path, nil)` and `url.path`, rejecting symlinks, `.`, `..`, and non-canonical prefixes (e.g. missing `/private`).
- [OwlBundleSwap.swift:OwlBundleSwap.directoryInfo] Uses `lstat` and rejects symlinks (`ELOOP`) or non-directories (`ENOTDIR`).
- [OwlBundleSwap.swift:OwlBundleSwap.exchangeContents] Enforces same filesystem device (`liveInfo.st_dev == stagedInfo.st_dev`, throwing `EXDEV` otherwise) and swaps atomically via `renamex_np` with `RENAME_SWAP`.
- [OwlBundleSwap.swift:OwlBundleSwap.publishFirstInstall] Requires canonical `stagedApp` and destination parent directory, verifies `stagedApp/Contents` is a directory, and renames via `RENAME_EXCL` to fail closed on collision or cross-volume target.
- [OwlBundleSwap.swift:OwlBundleSwap.commitPreparedApp] Validates `prepared` upfront, fails with `EEXIST` if `retired` exists, parks old `Contents` at `retired` before calling `validate(live)`, and reverses every completed rename/swap on error without deleting candidate or retired files.
- [OwlSessionRestart.swift:OwlSessionRestart.Request] `selectionTarget` is `primarySource` when `firstInstall` is true, or `sourceBefore` only if it matches `.Hans` or `.Hant` (otherwise `nil`); `probeMode` defaults to `primarySource` when `selectionTarget` is `nil`.
- [OwlSessionRestart.swift:OwlSessionRestart.run] Enforces `effects.isUserSession` (`Failure.notUserSession`), non-empty `expectedVersion`, and `firstInstall || !sourceBefore.isEmpty` (`Failure.missingContext`).
- [OwlSessionRestart.swift:OwlSessionRestart.run] Escalates `stopOldProcesses(force: true)` after 2s and throws `Failure.oldProcessDidNotExit` after 5s; waits up to `consentTimeout` for enablement without consuming the `timeout` self-check budget.
- [OwlSessionRestart.swift:OwlSessionRestart.run] Re-observes after `selectSource` before launching, and invokes `refreshTextInputServices()` and `launchInstalledApp()` at most once per run before polling `unmetConditions`.
- [OwlSessionRestart.swift:OwlSessionRestart.maps] Requires a single `ftxt\n`-delimited `lsof` record to contain both `"n\(path)"` and `"i\(inode)"`.
- [OwlSessionRestart.swift:OwlSessionRestart.bundleVersion] Reads `Info.plist` `CFBundleVersion` only when `stat(executable)` succeeds and the running process maps that exact path and inode.
- [OwlSessionRestart.swift:OwlSessionRestart.unmetServerConditions] Requires `parentEnabled && modeEnabled`, exactly one `Server` with `pid > 0`, `executable == installedExecutable`, `version == expectedVersion`, and `mapsInstalledExecutable == true`.
- [OwlSessionRestart.swift:OwlSessionRestart.diagnose] Clears `unmet` for `.stopOldProcesses` and filters `unmet` to `.sourceNotEnabled` only for `.enable`.

## Side Effects
- [OwlBundleSwap.swift:OwlBundleSwap.rename] Performs atomic filesystem renames and directory swaps via `renamex_np` (`RENAME_EXCL`, `RENAME_SWAP`) on `prepared`, `live`, `.Contents.update`, and `retired` paths.
- [OwlBundleSwap.swift:OwlBundleSwap.isCanonical] Calls `realpath(url.path, nil)` and frees the allocated buffer via `free`.
- [OwlBundleSwap.swift:OwlBundleSwap.directoryInfo] Queries filesystem metadata via `lstat`; `commitPreparedApp` also checks path existence via `FileManager.default.fileExists(atPath:)`.
- [OwlSessionRestart.swift:OwlSessionRestart.executablePath] Queries the kernel for a process executable path via `proc_pidpath`.
- [OwlSessionRestart.swift:OwlSessionRestart.bundleVersion] Calls `stat` on the executable path and reads `Contents/Info.plist` from disk via `NSDictionary(contentsOf:)`.
- [OwlSessionRestart.swift:OwlSessionRestart.run] Invokes caller-provided `Effects` to stop old processes, register/enable and select TIS input sources, refresh Text Input Services, launch the installed app, observe state, and sleep (`pause`).

## Verification
- Run: `make test`
