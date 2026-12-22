# package

## Overview
The `package/` directory implements macOS release packaging, Apple code-signing/notarization/stapling adaptation, Sparkle appcast generation, and user-facing installer/maintenance entrypoints for Owltype. It splits distribution into two `.pkg` installers (`Owltype.pkg` and `Owltype-update.pkg` carrying a zipped app payload under `/Library/Input Methods/.Owltype.pkg-staging`), a first-install `Owltype-<version>.dmg` wrapping `OwltypeInstaller.app` plus maintenance `.command` scripts, and Sparkle EdDSA-signed RSS appcasts tied to a release cohort state machine (`scripts/release-cohort-state.py`).

## Interface
- [apple_tool_adapter:action] CLI dispatch (`cohort-id`, `sign`, `notarize`, `staple`) over `$2` artifact kinds (`app`, `installer-pkg`, `update-pkg`, `dmg`) with exit codes `RETRYABLE_EXIT=75`, `REJECTED_EXIT=65`, `70`, `64`.
- [apple_tool_adapter:run_signing_tool] Helper wrapping `codesign`/`productsign` to map transient timestamp/network errors to exit `75` and other failures to `70`.
- [common.sh:get_app_version] Function resolving `CFBundleVersion` via `xcrun agvtool what-version`.
- [common.sh:get_marketing_version] Function parsing `MARKETING_VERSION` from `Owltype.xcodeproj/project.pbxproj`.
- [make_package:RELEASE_OUTPUT_ROOT] Positional CLI arg (`$1`, absolute path) producing `Owltype.pkg` and `Owltype-update.pkg` with `BUNDLE_IDENTIFIER='im.owltype.inputmethod.Owltype'` and `INSTALL_LOCATION='/'`.
- [make_dmg:RELEASE_OUTPUT_ROOT] Positional CLI arg (`$1`, absolute path) and optional `DEV_ID` / `NOTARY_PROFILE` env vars building `package/Owltype-<marketing_version>.dmg`.
- [make_archive:write_appcast] Function emitting Sparkle RSS 2.0 XML (`xmlns:sparkle`, `xmlns:owl="https://responsay.com/owltype/release-cohort"`, `sparkle:installationType="package"`) for `appcast.xml`, `testing-appcast.xml`, and `debug-appcast.xml`.
- [make_archive:SPARKLE_ED25519_PRIVATE_KEY_FILE] Env inputs (`RELEASE_OUTPUT_ROOT`, `SPARKLE_ED25519_PRIVATE_KEY_FILE`, `SPARKLE_ED25519_ACCOUNT`) selecting EdDSA signing key source for `./sign_update`.
- [sign_app:DEV_ID] CLI entrypoint taking `$1` (`DEV_ID`), `$2` (`RELEASE_OUTPUT_ROOT`), and `$3` (`NOTARY_PROFILE`) and delegating app sealing to `scripts/release-cohort-state.py seal`.
- [修复法墨.command:CANDIDATES] Interactive `.command` launcher locating `repair-owltype.sh` in `$DIR` or `../scripts/` and propagating its exit status.
- [卸载法墨.command:CANDIDATES] Interactive `.command` launcher locating `uninstall-owltype.sh` in `$DIR`, `scripts/`, or `../scripts/` and propagating its exit status.
- [Owltype-component.plist:plist] Empty `<array/>` `pkgbuild` component property list passed via `--component-plist`.
- [welcome.html:body] Installer UI HTML resources (`welcome.html`, `conclusion.html`, `conclusion-update.html`) rendered by `productbuild` distribution packages.

## Invariants
- [apple_tool_adapter:cohort-id] `installer-pkg`/`update-pkg` `Distribution` XML must contain exactly one `releaseCohort` element in namespace `https://responsay.com/owltype/release-cohort` with non-empty text matching `expected_cohort_id`; `dmg` must contain `OWLTYPE-RELEASE-COHORT-ID` matching `expected_cohort_id`.
- [apple_tool_adapter:sign] Signs `.app` with `--deep --force --options runtime --timestamp` and `resources/Owltype.entitlements`, verifies with `codesign --verify --deep --strict`; signs `.pkg` with `productsign` and verifies via `pkgutil --check-signature`; signs `.dmg` with `codesign --force --timestamp` and verifies strictly.
- [apple_tool_adapter:notarize] Maps `notarytool` JSON status `Accepted` with exit `0` to `0`, `Invalid`/`Rejected` to `65`, and `In Progress` or network/timeout patterns to `75`.
- [make_package:RELEASE_OUTPUT_ROOT] Requires absolute `RELEASE_OUTPUT_ROOT`, existing `Owltype.app`, `release-cohort-state.py` `app` state (`stapled` if `DEV_ID` set, else `built`/`stapled`), `inventory-release-bundle.py check`, and post-build `cohort-id` verification of both `.pkg` outputs.
- [make_dmg:INSTALLER_APP] Requires absolute `RELEASE_OUTPUT_ROOT`, all maintenance scripts, cohort states (`app`, `installer-pkg`, `update-pkg`), `inventory-release-bundle.py check`, and `lipo -archs` equal to `arm64` for `OwltypeInstaller`.
- [make_dmg:EMBED_DIR] Embeds already-stapled `Owltype.app` at `OwltypeInstaller.app/Contents/Library/Owltype.app` without re-signing it; when `DEV_ID` is set, signs outer `OwltypeInstaller.app` without `--deep`.
- [make_archive:sparkle_mode] Requires `release-cohort-state.py appcast-ready`, existing `package/Owltype-update.pkg`, `sparkleFeedMode` in `OWLTYPE-RELEASE-COHORT.json` strictly `bridge` or `successor`, and non-empty `edSignature` and `length`.
- [make_archive:sparkle_account] Enforces `SPARKLE_ED25519_ACCOUNT=ed25519` for `bridge` mode and `owltype-ed25519` (default) for `successor` mode when `SPARKLE_ED25519_PRIVATE_KEY_FILE` is unset, without falling back to keychain if a key file is specified.
- [common.sh:get_app_version] Separates `CFBundleVersion` (`sparkle:version` comparison) from `MARKETING_VERSION` (`sparkle:shortVersionString` and user-facing labels).

## Side Effects
- [apple_tool_adapter:sign] Runs `codesign`, `productsign`, `xcrun notarytool submit --wait` (uploading `.pkg`/`.dmg` or `ditto`-zipped `.app`), `xcrun stapler`, `spctl`, `pkgutil --expand`, and `hdiutil attach`/`detach`, creating/removing temp files in `TMPDIR`.
- [make_package:pkgbuild] Archives `Owltype.app` via `ditto`, invokes `pkgbuild` and `productbuild` twice, writes `package/Owltype.pkg` and `package/Owltype-update.pkg`, removes intermediate XML/component files, and updates cohort state via `release-cohort-state.py register`.
- [make_dmg:hdiutil] Runs `xcodegen generate` and `xcodebuild` in `installer/`, copies `Owltype.app` into `OwltypeInstaller.app/Contents/Library`, creates `package/Owltype-<marketing_version>.dmg` via `hdiutil create -format UDZO`, and invokes `release-cohort-state.py register` and `seal` (when `DEV_ID` is set).
- [make_archive:write_appcast] Runs `./sign_update` (accessing keychain account or key file) and `shasum -a 256`, writes `package/appcast.xml`, `package/testing-appcast.xml`, and `package/debug-appcast.xml`, and registers `appcast` via `release-cohort-state.py`.
- [sign_app:DEV_ID] Invokes `scripts/release-cohort-state.py seal` to sign, notarize, and staple `Owltype.app`.
- [修复法墨.command:REPAIR] Executes `repair-owltype.sh` via `/bin/bash` and blocks on stdin (`read -r -p`) in Terminal.
- [卸载法墨.command:UNINSTALL] Executes `uninstall-owltype.sh` via `/bin/bash` and blocks on stdin (`read -r -p`) in Terminal.

## Verification
- Run: `make release-cohort-selftest` (and full packaging/release verification via `scripts/gate.sh`)
