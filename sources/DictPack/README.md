# DictPack

## Overview
This directory resolves and validates immutable dictionary and rerank model assets bundled under `SharedSupport/msime` against a catalog queried from `OwlAppCore`, without multi-generation staging or leases. It also prepares mutable per-user `msime-user` and `msime-cache` directories under the user root and maintains a thread-safe runtime status registry for rerank models.

## Interface
- `OwlRustResourceError` (`Error, LocalizedError, Equatable, Sendable`) with cases `sharedSupportUnavailable`, `directoryMissing(String)`, `fileMissing(String)`, `fileNotRegular(String)`, `fileOperationFailed(path:message:)`, and `errorDescription` [OwlRustDictPackResource.swift:OwlRustResourceError]
- `OwlRustResourceGeneration` (`Equatable, Sendable`) holding `resourcesURL: URL` and `contentID: String` [OwlRustDictPackResource.swift:OwlRustResourceGeneration]
- `OwlRustCompatibleResources` enum exposing `Catalog` (`Decodable, Sendable`), `catalog`, `packageVersion`, `configurationVersion`, `wubiDictionaryDigest`, `requiredFiles`, `models`, `contentID`, `bundledResourcesURL(sharedSupport:)`, and `validateBundledResources(sharedSupport:)` [OwlRustDictPackResource.swift:OwlRustCompatibleResources]
- `OwlRustResourceEnvironment` (`Sendable`) wrapping `store: OwlRustResourceStore`, `production(userRoot:sharedSupportURL:)`, and `activeGeneration()` [OwlRustDictPackResource.swift:OwlRustResourceEnvironment]
- `OwlRerankModelKind` (`String, CaseIterable, Codable, Hashable, Sendable`) with cases `keyboard` and `settled` [OwlRustDictPackResource.swift:OwlRerankModelKind]
- `OwlRerankModelDescriptor` (`Codable, Equatable, Sendable`) with `kind`, `fileName`, `expectedSize`, `expectedSHA256`, `source`, `version`, `license`, `descriptor(for:)`, `sha256Prefix`, and `url(sharedSupportURL:)` [OwlRustDictPackResource.swift:OwlRerankModelDescriptor]
- `OwlRerankRuntimeModelStatus` (`Equatable, Sendable`) with `state: String`, and thread-safe singleton `OwlRerankRuntimeStatusRegistry` (`@unchecked Sendable`) with `shared`, `update(kind:state:error:)`, and `snapshot()` [OwlRustDictPackResource.swift:OwlRerankRuntimeStatusRegistry]
- `OwlRustResourceStore` (`Sendable`) with `userRoot`, `sharedSupportURL`, `init(userRoot:sharedSupportURL:)`, `mutableUserDir`, `mutableCacheDir`, `prepareMutableDirectories()`, and `resolveBundledGeneration()` [OwlRustResourceStore.swift:OwlRustResourceStore]

## Invariants
- `bundledResourcesURL(sharedSupport:)` requires a non-nil `sharedSupport` URL (throwing `sharedSupportUnavailable` if nil) and appends `msime` [OwlRustDictPackResource.swift:OwlRustCompatibleResources.bundledResourcesURL]
- `validateBundledResources(sharedSupport:)` requires `<sharedSupport>/msime` to be an existing directory and every entry in `requiredFiles` to exist as a regular non-symlink file (`isRegularFile == true`, `isSymbolicLink != true`) [OwlRustDictPackResource.swift:OwlRustCompatibleResources.validateBundledResources]
- `OwlRerankModelDescriptor.descriptor(for:)` force-unwraps (`!`) the first model matching `kind` in `OwlRustCompatibleResources.models`, assuming the catalog always contains every `OwlRerankModelKind` [OwlRustDictPackResource.swift:OwlRerankModelDescriptor.descriptor(for:)]
- `OwlRerankRuntimeStatusRegistry` synchronizes all reads and writes to `statuses` with `NSLock` (`lock`) to maintain `@unchecked Sendable` thread safety [OwlRustDictPackResource.swift:OwlRerankRuntimeStatusRegistry]
- `resolveBundledGeneration()` validates bundled resources before calling `prepareMutableDirectories()` [OwlRustResourceStore.swift:OwlRustResourceStore.resolveBundledGeneration]
- `prepareMutableDirectories()` creates `msime-user` and `msime-cache` with POSIX `0o700` permissions [OwlRustResourceStore.swift:OwlRustResourceStore.prepareMutableDirectories]

## Side Effects
- `OwlRustCompatibleResources.catalog` executes `OwlAppCore.required(["operation": "resource_catalog"] as OwlFields)` during static initialization [OwlRustDictPackResource.swift:OwlRustCompatibleResources.catalog]
- `validateBundledResources(sharedSupport:)` reads filesystem existence and resource values (`isRegularFileKey`, `isSymbolicLinkKey`) under `<sharedSupport>/msime` [OwlRustDictPackResource.swift:OwlRustCompatibleResources.validateBundledResources]
- `OwlRerankRuntimeStatusRegistry` acquires `NSLock` and mutates global singleton state `shared.statuses` in `update(kind:state:error:)` [OwlRustDictPackResource.swift:OwlRerankRuntimeStatusRegistry.update]
- `prepareMutableDirectories()` performs disk directory creation (`FileManager.default.createDirectory`) for `msime-user` and `msime-cache` with `0o700` POSIX permissions [OwlRustResourceStore.swift:OwlRustResourceStore.prepareMutableDirectories]

## Verification
- Run: `make test`
