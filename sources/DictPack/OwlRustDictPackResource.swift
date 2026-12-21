//
//  OwlRustDictPackResource.swift
//  Owltype
//
//  Direct bundled SQLite resource catalog and environment for the Rust msime engine.
//  Loads immutable bundled dictionary and model assets directly from
//  `Bundle.main.sharedSupportURL/msime` without multi-generation staging or leases.
//

import Foundation

enum OwlRustResourceError: Error, LocalizedError, Equatable, Sendable {
  case sharedSupportUnavailable
  case directoryMissing(String)
  case fileMissing(String)
  case fileNotRegular(String)
  case fileOperationFailed(path: String, message: String)

  var errorDescription: String? {
    switch self {
    case .sharedSupportUnavailable:
      return "无法定位随包 SharedSupport 目录"
    case .directoryMissing(let path):
      return "随包词库目录缺失：\(path)"
    case .fileMissing(let path):
      return "随包词库资源文件缺失：\(path)"
    case .fileNotRegular(let path):
      return "随包词库资源不是普通文件或经过符号链接：\(path)"
    case .fileOperationFailed(let path, let message):
      return "资源目录操作失败 \(path)：\(message)"
    }
  }
}

struct OwlRustResourceGeneration: Equatable, Sendable {
  let resourcesURL: URL
  let contentID: String
}

enum OwlRustCompatibleResources {
  struct Catalog: Decodable, Sendable {
    let packageVersion: Int
    let configurationVersion: String
    let wubiDictionaryDigest: String
    let requiredFiles: [String]
    let models: [OwlRerankModelDescriptor]
  }

  static let catalog: Catalog = OwlAppCore.required(["operation": "resource_catalog"] as OwlFields)

  static var packageVersion: Int { catalog.packageVersion }
  static var configurationVersion: String { catalog.configurationVersion }
  static var wubiDictionaryDigest: String { catalog.wubiDictionaryDigest }
  static var requiredFiles: [String] { catalog.requiredFiles }
  static var models: [OwlRerankModelDescriptor] { catalog.models }
  static var contentID: String {
    let digestHex = wubiDictionaryDigest.replacingOccurrences(of: "sha256:", with: "")
    return "bundled-v\(packageVersion)-\(digestHex)"
  }

  static func bundledResourcesURL(sharedSupport: URL? = Bundle.main.sharedSupportURL) throws -> URL {
    guard let sharedSupport else {
      throw OwlRustResourceError.sharedSupportUnavailable
    }
    return sharedSupport.appendingPathComponent("msime", isDirectory: true)
  }

  static func validateBundledResources(
    sharedSupport: URL? = Bundle.main.sharedSupportURL
  ) throws -> OwlRustResourceGeneration {
    let msimeURL = try bundledResourcesURL(sharedSupport: sharedSupport)
    var isDir: ObjCBool = false
    guard FileManager.default.fileExists(atPath: msimeURL.path, isDirectory: &isDir),
          isDir.boolValue else {
      throw OwlRustResourceError.directoryMissing(msimeURL.path)
    }
    for relativePath in requiredFiles {
      let fileURL = msimeURL.appendingPathComponent(relativePath, isDirectory: false)
      guard FileManager.default.fileExists(atPath: fileURL.path) else {
        throw OwlRustResourceError.fileMissing(relativePath)
      }
      let values = try? fileURL.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
      guard values?.isRegularFile == true, values?.isSymbolicLink != true else {
        throw OwlRustResourceError.fileNotRegular(relativePath)
      }
    }
    return OwlRustResourceGeneration(
      resourcesURL: msimeURL,
      contentID: contentID
    )
  }
}

struct OwlRustResourceEnvironment: Sendable {
  let store: OwlRustResourceStore

  static func production(
    userRoot: URL = OwlApp.userDir,
    sharedSupportURL: URL? = Bundle.main.sharedSupportURL
  ) -> Self {
    let store = OwlRustResourceStore(userRoot: userRoot, sharedSupportURL: sharedSupportURL)
    return Self(store: store)
  }

  func activeGeneration() throws -> OwlRustResourceGeneration {
    try store.resolveBundledGeneration()
  }
}

// MARK: - Local rerank metadata & runtime status

enum OwlRerankModelKind: String, CaseIterable, Codable, Hashable, Sendable {
  case keyboard
  case settled
}

struct OwlRerankModelDescriptor: Codable, Equatable, Sendable {
  let kind: OwlRerankModelKind
  let fileName: String
  let expectedSize: UInt64
  let expectedSHA256: String
  let source: String
  let version: String
  let license: String

  static func descriptor(for kind: OwlRerankModelKind) -> Self {
    OwlRustCompatibleResources.models.first { $0.kind == kind }!
  }

  var sha256Prefix: String {
    String(expectedSHA256.prefix(12))
  }

  func url(sharedSupportURL: URL?) -> URL? {
    sharedSupportURL?
      .appendingPathComponent("msime", isDirectory: true)
      .appendingPathComponent("models", isDirectory: true)
      .appendingPathComponent(fileName, isDirectory: false)
  }
}

struct OwlRerankRuntimeModelStatus: Equatable, Sendable {
  let state: String
}

/// Thread-safe latest model state published by the input session that owns the FFI handle.
final class OwlRerankRuntimeStatusRegistry: @unchecked Sendable {
  static let shared = OwlRerankRuntimeStatusRegistry()

  let lock = NSLock()
  var statuses: [OwlRerankModelKind: OwlRerankRuntimeModelStatus] = [:]

  private init() {}

  func update(kind: OwlRerankModelKind, state: String, error _: String?) {
    lock.lock()
    statuses[kind] = OwlRerankRuntimeModelStatus(state: state)
    lock.unlock()
  }

  func snapshot() -> [OwlRerankModelKind: OwlRerankRuntimeModelStatus] {
    lock.lock()
    defer { lock.unlock() }
    return statuses
  }
}
