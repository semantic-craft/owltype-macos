import Darwin
import Foundation
import Observation
import os
import SystemConfiguration

enum OwlTemplateCloudSyncState: Equatable, Sendable {
  case disabled
  case syncing
  case synced(lastSyncedAt: Date)
  case pendingDownload(count: Int, lastSyncedAt: Date?)
  case warning(summary: String, details: [String], lastSyncedAt: Date?)
  case unavailable(String)
  case error(String)
}

/// Thin native coordinator for Quick Snippets iCloud Drive replica sync.
/// All merge, deduplication, conflict projection, and tombstone rules live in Rust (`template::sync`).
@Observable
final class OwlTemplateCloudSync: @unchecked Sendable {
  struct SyncSummary: Decodable, Sendable {
    let remoteReplicasRead: Int
    let remoteReplicasSkipped: Int
    let addedCount: Int
    let updatedCount: Int
    let deletedCount: Int
    let deduplicatedCount: Int
    let triggerConflictsDemoted: Int

    static let zero = Self(
      remoteReplicasRead: 0, remoteReplicasSkipped: 0, addedCount: 0,
      updatedCount: 0, deletedCount: 0, deduplicatedCount: 0, triggerConflictsDemoted: 0
    )
  }

  struct SyncResult: Sendable {
    let state: OwlTemplateCloudSyncState
    let localLibraryChanged: Bool
    let localStateChanged: Bool
    let replicaWritten: Bool
    let deviceID: String?
    let summary: SyncSummary
    let warnings: [String]
    let evictedPlaceholderCount: Int

    static func failure(
      _ state: OwlTemplateCloudSyncState,
      localLibraryChanged: Bool = false,
      localStateChanged: Bool = false,
      deviceID: String? = nil,
      summary: SyncSummary = .zero,
      warnings: [String] = [],
      evictedPlaceholderCount: Int = 0
    ) -> Self {
      Self(
        state: state, localLibraryChanged: localLibraryChanged, localStateChanged: localStateChanged,
        replicaWritten: false, deviceID: deviceID, summary: summary,
        warnings: warnings, evictedPlaceholderCount: evictedPlaceholderCount
      )
    }
  }

  fileprivate struct ReplicaInput: Encodable {
    let fileName: String
    let rawJson: String?
    let readError: String?
  }

  fileprivate struct ReconcileReply: Decodable {
    let deviceId: String
    let localLibraryChanged: Bool
    let localStateChanged: Bool
    let replicaShouldWrite: Bool
    let replicaFileName: String
    let replicaJson: String?
    let summary: SyncSummary
    let warnings: [String]
  }

  fileprivate struct DirectoryEntryFingerprint: Equatable {
    let name: String
    let size: Int64
    let mtimeNanos: Int64
  }

  fileprivate struct ScanSnapshot {
    let replicas: [ReplicaInput]
    let evictedPlaceholderCount: Int
    let fingerprint: [DirectoryEntryFingerprint]
  }

  fileprivate enum ReplicaDirectoryEntry {
    case evictedPlaceholder
    case regularReplica(size: Int?)
    case ignore
  }

  fileprivate struct MonitoringResources {
    var watcherSource: DispatchSourceFileSystemObject?
    var pollTimer: DispatchSourceTimer?
    var debouncedWorkItem: DispatchWorkItem?
    var commitObserver: NSObjectProtocol?

    func cancelAll() {
      watcherSource?.cancel(); pollTimer?.cancel(); debouncedWorkItem?.cancel()
      if let commitObserver { NotificationCenter.default.removeObserver(commitObserver) }
    }
  }

  fileprivate struct RuntimeState {
    var isEnabled: Bool
    var isMonitoringActive = false
    var generation: UInt64 = 0
    var lifecycleGeneration: UInt64 = 0
    var lastAttemptAt: Date?
    var lastDirectoryFingerprint: [DirectoryEntryFingerprint]?
    var onRemoteLibraryApplied: @Sendable () -> Void
    var resources = MonitoringResources()

    var isActive: Bool { isEnabled && isMonitoringActive }

    mutating func detachResources() -> MonitoringResources {
      let current = resources
      resources = MonitoringResources()
      lastDirectoryFingerprint = nil
      return current
    }
  }

  static let enabledKey = "OwlTemplateICloudSyncEnabled"
  static let shared = OwlTemplateCloudSync()

  private static let maxReplicaBytes = 16 * 1024 * 1024
  private static let maxTotalReplicaBytes = 64 * 1024 * 1024
  private static let maxReplicaFileCount = 64
  private static let unavailableMessage = "未检测到 iCloud 云盘，请在系统设置中开启 iCloud 云盘。"
  private static let syncQueueKey = DispatchSpecificKey<Bool>()
  private static let log = Logger(subsystem: "im.owltype.inputmethod.Owltype", category: "template-cloud-sync")
  private static let scanResourceKeys: [URLResourceKey] = [
    .isRegularFileKey, .isSymbolicLinkKey, .isDirectoryKey,
    .fileSizeKey, .contentModificationDateKey, .ubiquitousItemDownloadingStatusKey
  ]

  static var defaultCloudDocsRoot: URL? {
    guard !OwlTestStorage.isEnabled else { return nil }
    return realHomeDirectory
      .appending(components: "Library", "Mobile Documents", "com~apple~CloudDocs", directoryHint: .isDirectory)
  }

  static var defaultReplicasDir: URL {
    if let root = defaultCloudDocsRoot {
      return root.appending(components: "Apps", "Owltype", "templates", "replicas", directoryHint: .isDirectory)
    }
    return OwlTestStorage.root.appendingPathComponent("cloud-replicas", isDirectory: true)
  }

  private static var realHomeDirectory: URL {
    let suggested = sysconf(_SC_GETPW_R_SIZE_MAX)
    let bufSize = suggested > 0 ? suggested : 4096
    var pwd = passwd()
    var result: UnsafeMutablePointer<passwd>?
    var buffer = [CChar](repeating: 0, count: bufSize)
    let status = buffer.withUnsafeMutableBufferPointer { ptr in
      getpwuid_r(getuid(), &pwd, ptr.baseAddress, ptr.count, &result)
    }
    if status == 0, let entry = result, let dir = entry.pointee.pw_dir {
      return URL(fileURLWithFileSystemRepresentation: dir, isDirectory: true, relativeTo: nil)
    }
    return FileManager.default.homeDirectoryForCurrentUser
  }

  static func localComputerName() -> String {
    if let name = SCDynamicStoreCopyComputerName(nil, nil) as String?,
       !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return name
    }
    return ProcessInfo.processInfo.hostName
  }

  private(set) var isEnabled: Bool
  private(set) var state: OwlTemplateCloudSyncState = .disabled
  var isSyncing: Bool { state == .syncing }

  private let dataDir: URL
  private let replicasDir: URL
  private let cloudDocsRoot: URL?
  private let defaults: UserDefaults
  private let clock: @Sendable () -> UInt64
  private let deviceNameProvider: @Sendable () -> String
  private let deviceIDOverride: UUID?
  private let debounceInterval: TimeInterval
  private let pollInterval: TimeInterval
  private let syncQueue: DispatchQueue
  private let runtime: OSAllocatedUnfairLock<RuntimeState>

  init(
    dataDir: URL = OwlApp.userDir,
    replicasDir: URL = OwlTemplateCloudSync.defaultReplicasDir,
    cloudDocsRoot: URL? = OwlTemplateCloudSync.defaultCloudDocsRoot,
    defaults: UserDefaults = OwlDefaults.standard,
    clock: @escaping @Sendable () -> UInt64 = { UInt64(Date().timeIntervalSince1970 * 1000) },
    deviceNameProvider: @escaping @Sendable () -> String = { OwlTemplateCloudSync.localComputerName() },
    deviceIDOverride: UUID? = nil,
    debounceInterval: TimeInterval = 0.4,
    pollInterval: TimeInterval = 60.0,
    onRemoteLibraryApplied: @escaping @Sendable () -> Void = {}
  ) {
    let initialEnabled = defaults.bool(forKey: Self.enabledKey)
    self.dataDir = dataDir.standardizedFileURL
    self.replicasDir = replicasDir.standardizedFileURL
    self.cloudDocsRoot = cloudDocsRoot?.standardizedFileURL
    self.defaults = defaults
    self.clock = clock
    self.deviceNameProvider = deviceNameProvider
    self.deviceIDOverride = deviceIDOverride
    self.debounceInterval = debounceInterval
    self.pollInterval = pollInterval
    self.isEnabled = initialEnabled
    let queue = DispatchQueue(label: "im.owltype.template-cloud-sync", qos: .utility)
    queue.setSpecific(key: Self.syncQueueKey, value: true)
    self.syncQueue = queue
    self.runtime = OSAllocatedUnfairLock(
      initialState: RuntimeState(isEnabled: initialEnabled, onRemoteLibraryApplied: onRemoteLibraryApplied)
    )
  }

  deinit { teardownMonitoring(markInactive: true) }

  /// Starts background monitoring asynchronously when enabled. Performs zero main-thread disk I/O.
  func start(onRemoteLibraryApplied: (@Sendable () -> Void)? = nil) {
    let (shouldActivate, generation) = runtime.withLock { state -> (Bool, UInt64) in
      if let onRemoteLibraryApplied { state.onRemoteLibraryApplied = onRemoteLibraryApplied }
      guard state.isEnabled else { return (false, state.generation) }
      state.isMonitoringActive = true
      state.lifecycleGeneration &+= 1
      state.generation &+= 1
      return (true, state.generation)
    }
    guard shouldActivate else { return }
    publishState(.syncing, generation: generation)
    syncQueue.async { [weak self] in self?.activateMonitoringAndSyncOnQueue() }
  }

  func stop() { teardownMonitoring(markInactive: true) }

  func setEnabled(_ enabled: Bool) {
    defaults.set(enabled, forKey: Self.enabledKey)
    let (generation, tornDown) = runtime.withLock { state -> (UInt64, MonitoringResources?) in
      state.isEnabled = enabled
      state.isMonitoringActive = enabled
      state.lifecycleGeneration &+= 1
      state.generation &+= 1
      return (state.generation, enabled ? nil : state.detachResources())
    }
    tornDown?.cancelAll()
    publishOnMain {
      self.isEnabled = enabled
      if self.matchesGeneration(generation) { self.state = enabled ? .syncing : .disabled }
    }
    if enabled { syncQueue.async { [weak self] in self?.activateMonitoringAndSyncOnQueue() } }
  }

  @discardableResult
  func reconcileNow() -> SyncResult {
    let (result, generation) = reconcileSync()
    if let generation { publishState(result.state, generation: generation) }
    return result
  }

  @discardableResult
  func syncNow() async -> SyncResult {
    let (result, generation) = await Task.detached(priority: .utility) { [self] in
      self.syncQueue.sync { self.runtime.withLock({ $0.isEnabled }) ? self.reconcileOnQueue() : (.failure(.disabled), nil) }
    }.value
    if let generation {
      await MainActor.run {
        if self.runtime.withLock({ $0.isEnabled && $0.generation == generation }) { self.state = result.state }
      }
    }
    return result
  }

  func syncIfEnabled(minInterval: TimeInterval = 5.0) {
    let shouldSync = runtime.withLock { state -> Bool in
      guard state.isEnabled else { return false }
      return state.lastAttemptAt.map { Date().timeIntervalSince($0) >= minInterval } ?? true
    }
    guard shouldSync else { return }
    syncQueue.async { [weak self] in self?.reconcileAndPublishOnQueue() }
  }
}

// MARK: - Monitoring & Reconcile Pipeline

private extension OwlTemplateCloudSync {
  func reconcileSync() -> (SyncResult, UInt64?) { syncQueue.sync { self.reconcileOnQueue() } }

  func activateMonitoringAndSyncOnQueue() {
    guard runtime.withLock({ $0.isActive }) else { return }
    installCommitObserver()
    if ensureReplicasDirectory() == nil { installWatcherOnQueue() }
    installPollTimerOnQueue()
    reconcileAndPublishOnQueue()
  }

  func teardownMonitoring(markInactive: Bool) {
    let resources = runtime.withLock { state -> MonitoringResources in
      if markInactive {
        state.isMonitoringActive = false
        state.lifecycleGeneration &+= 1
        state.generation &+= 1
      }
      return state.detachResources()
    }
    resources.cancelAll()
  }

  func installCommitObserver() {
    guard runtime.withLock({ $0.isActive && $0.resources.commitObserver == nil }) else { return }
    let targetDir = dataDir
    let observer = NotificationCenter.default.addObserver(
      forName: OwlTemplateStore.libraryDidCommit, object: nil, queue: nil
    ) { [weak self] notification in
      guard let self,
            DispatchQueue.getSpecific(key: Self.syncQueueKey) != true,
            let changed = notification.object as? URL,
            changed.standardizedFileURL == targetDir,
            self.runtime.withLock({ $0.isActive }) else { return }
      self.syncQueue.async { [weak self] in self?.scheduleDebouncedReconcileOnQueue() }
    }
    let discarded = runtime.withLock { state -> NSObjectProtocol? in
      guard state.isActive, state.resources.commitObserver == nil else { return observer }
      state.resources.commitObserver = observer
      return nil
    }
    if let discarded { NotificationCenter.default.removeObserver(discarded) }
  }

  func installWatcherOnQueue() {
    guard runtime.withLock({ $0.isActive }) else { return }
    let fileDescriptor = open(replicasDir.path, O_EVTONLY | O_NOFOLLOW | O_CLOEXEC)
    guard fileDescriptor >= 0 else { return }
    let source = DispatchSource.makeFileSystemObjectSource(
      fileDescriptor: fileDescriptor, eventMask: [.write, .rename, .delete, .extend, .attrib], queue: syncQueue
    )
    source.setEventHandler { [weak self, weak source] in
      guard let self, let source, self.runtime.withLock({ $0.isActive }) else { return }
      let flags = source.data
      if flags.contains(.delete) || flags.contains(.rename) {
        let detached = self.runtime.withLock { state -> DispatchSourceFileSystemObject? in
          guard state.resources.watcherSource === source else { return nil }
          state.resources.watcherSource = nil
          return source
        }
        detached?.cancel()
        if self.ensureReplicasDirectory() == nil { self.installWatcherOnQueue() }
        self.scheduleDebouncedReconcileOnQueue()
        return
      }
      let current = self.directoryFingerprint()
      if let previous = self.runtime.withLock({ $0.lastDirectoryFingerprint }), current == previous { return }
      self.scheduleDebouncedReconcileOnQueue()
    }
    source.setCancelHandler { close(fileDescriptor) }
    let (installed, oldSource) = runtime.withLock { state -> (Bool, DispatchSourceFileSystemObject?) in
      guard state.isActive else { return (false, nil) }
      let previous = state.resources.watcherSource
      state.resources.watcherSource = source
      return (true, previous)
    }
    oldSource?.cancel()
    if !installed { source.cancel() }
    source.resume()
  }

  func installPollTimerOnQueue() {
    guard runtime.withLock({ $0.isActive }) else { return }
    let timer = DispatchSource.makeTimerSource(queue: syncQueue)
    let leewaySeconds = min(10, max(1, Int(pollInterval / 6)))
    timer.schedule(deadline: .now() + pollInterval, repeating: pollInterval, leeway: .seconds(leewaySeconds))
    timer.setEventHandler { [weak self] in
      guard let self, self.runtime.withLock({ $0.isActive }) else { return }
      self.reconcileAndPublishOnQueue()
    }
    let (installed, oldTimer) = runtime.withLock { state -> (Bool, DispatchSourceTimer?) in
      guard state.isActive else { return (false, nil) }
      let previous = state.resources.pollTimer
      state.resources.pollTimer = timer
      return (true, previous)
    }
    oldTimer?.cancel()
    if !installed { timer.cancel() }
    timer.resume()
  }

  func scheduleDebouncedReconcileOnQueue() {
    guard runtime.withLock({ $0.isActive }) else { return }
    let workItem = DispatchWorkItem { [weak self] in
      guard let self, self.runtime.withLock({ $0.isActive }) else { return }
      self.reconcileAndPublishOnQueue()
    }
    let (installed, previous) = runtime.withLock { state -> (Bool, DispatchWorkItem?) in
      guard state.isActive else { return (false, nil) }
      let old = state.resources.debouncedWorkItem
      state.resources.debouncedWorkItem = workItem
      return (true, old)
    }
    previous?.cancel()
    if installed { syncQueue.asyncAfter(deadline: .now() + debounceInterval, execute: workItem) }
  }

  // MARK: - Reconcile Pipeline

  func reconcileAndPublishOnQueue() {
    guard runtime.withLock({ $0.isEnabled }) else { return }
    let (result, generation) = reconcileOnQueue()
    guard let generation, runtime.withLock({ $0.isEnabled }) else { return }
    publishState(result.state, generation: generation)
  }

  func reconcileOnQueue() -> (SyncResult, UInt64?) {
    let (startGeneration, startLifecycle) = runtime.withLock { state -> (UInt64, UInt64) in
      state.lastAttemptAt = Date()
      state.generation &+= 1
      return (state.generation, state.lifecycleGeneration)
    }
    publishState(.syncing, generation: startGeneration)

    if let unavailableState = ensureReplicasDirectory() {
      return finishReconcile(.failure(unavailableState), startLifecycle: startLifecycle)
    }
    if runtime.withLock({ $0.isActive && $0.resources.watcherSource == nil }) {
      installWatcherOnQueue()
    }

    // Step A (unlocked): scan replicas directory with NSFileCoordinator + stat local library mtime.
    let scan: ScanSnapshot
    do { scan = try scanReplicas() } catch {
      return finishReconcile(.failure(.error("读取 iCloud 副本目录失败：\(error.localizedDescription)")), startLifecycle: startLifecycle)
    }

    let nowMs = clock()
    let mtimeMs = localLibraryMtimeMs()
    let deviceName = deviceNameProvider()

    // Step B (short Rust lock via OwlStorageHost.exclusively): atomic local reconcile.
    let reply: ReconcileReply
    do {
      reply = try OwlTemplateStore.storage(dataDir: dataDir).call(
        "template_sync_reconcile",
        [
          "deviceId": deviceIDOverride?.uuidString,
          "deviceName": deviceName,
          "nowMs": nowMs,
          "localLibraryMtimeMs": mtimeMs,
          "replicas": scan.replicas,
          "evictedPlaceholderCount": scan.evictedPlaceholderCount
        ]
      )
    } catch {
      let message = (error as? OwlAppCore.Failure)?.code == "library_unavailable"
        ? "本地快捷片段库无法读取，已暂停同步。" : OwlTemplateStore.message(error)
      return finishReconcile(.failure(.error(message), evictedPlaceholderCount: scan.evictedPlaceholderCount), startLifecycle: startLifecycle)
    }

    if reply.localLibraryChanged {
      let callback = runtime.withLock { $0.onRemoteLibraryApplied }
      callback()
    }

    // Step C (unlocked): coordinated atomic private write of own replica when semantic digest changed.
    var replicaWritten = false
    var updatedFingerprint = scan.fingerprint
    if reply.replicaShouldWrite, let replicaJson = reply.replicaJson {
      let targetURL = replicasDir.appendingPathComponent(reply.replicaFileName)
      do {
        try writeOwnReplica(Data(replicaJson.utf8), to: targetURL)
        replicaWritten = true
        if let ownEntry = fingerprintEntry(for: targetURL) {
          updatedFingerprint.removeAll { $0.name == ownEntry.name }
          updatedFingerprint.append(ownEntry)
          updatedFingerprint.sort { $0.name < $1.name }
        }
      } catch {
        return finishReconcile(.failure(
          .error("写入 iCloud 副本失败：\(error.localizedDescription)"),
          localLibraryChanged: reply.localLibraryChanged, localStateChanged: reply.localStateChanged,
          deviceID: reply.deviceId, summary: reply.summary, warnings: reply.warnings,
          evictedPlaceholderCount: scan.evictedPlaceholderCount
        ), startLifecycle: startLifecycle)
      }
    }

    runtime.withLock { $0.lastDirectoryFingerprint = updatedFingerprint }

    let syncedAt = Date(timeIntervalSince1970: Double(nowMs) / 1000.0)
    let nextState = classifyState(
      summary: reply.summary, warnings: reply.warnings,
      evictedPlaceholderCount: scan.evictedPlaceholderCount, syncedAt: syncedAt
    )
    return finishReconcile(SyncResult(
      state: nextState, localLibraryChanged: reply.localLibraryChanged, localStateChanged: reply.localStateChanged,
      replicaWritten: replicaWritten, deviceID: reply.deviceId, summary: reply.summary,
      warnings: reply.warnings, evictedPlaceholderCount: scan.evictedPlaceholderCount
    ), startLifecycle: startLifecycle)
  }

  func finishReconcile(_ result: SyncResult, startLifecycle: UInt64) -> (SyncResult, UInt64?) {
    let generation = runtime.withLock { state -> UInt64? in
      guard state.lifecycleGeneration == startLifecycle else { return nil }
      state.generation &+= 1
      return state.generation
    }
    let summary = result.summary
    Self.log.info(
      """
      sync device=\(result.deviceID ?? "none", privacy: .public) \
      libChanged=\(result.localLibraryChanged) stateChanged=\(result.localStateChanged) \
      replicaWritten=\(result.replicaWritten) read=\(summary.remoteReplicasRead) \
      skipped=\(summary.remoteReplicasSkipped) added=\(summary.addedCount) \
      updated=\(summary.updatedCount) deleted=\(summary.deletedCount) \
      dedup=\(summary.deduplicatedCount) demoted=\(summary.triggerConflictsDemoted) \
      evicted=\(result.evictedPlaceholderCount) warnings=\(result.warnings.count)
      """
    )
    return (result, generation)
  }

  func classifyState(
    summary: SyncSummary, warnings: [String], evictedPlaceholderCount: Int, syncedAt: Date
  ) -> OwlTemplateCloudSyncState {
    if !warnings.isEmpty {
      let warningText: String
      if summary.triggerConflictsDemoted > 0 && summary.remoteReplicasSkipped > 0 {
        warningText = "已同步 · \(summary.triggerConflictsDemoted) 冲突/\(summary.remoteReplicasSkipped) 损坏"
      } else if summary.triggerConflictsDemoted > 0 {
        warningText = "已同步 · \(summary.triggerConflictsDemoted) 条冲突降级"
      } else if summary.remoteReplicasSkipped > 0 {
        warningText = "已同步 · 跳过 \(summary.remoteReplicasSkipped) 个损坏副本"
      } else {
        warningText = warnings[0]
      }
      return .warning(summary: warningText, details: warnings, lastSyncedAt: syncedAt)
    }
    if evictedPlaceholderCount > 0 { return .pendingDownload(count: evictedPlaceholderCount, lastSyncedAt: syncedAt) }
    return .synced(lastSyncedAt: syncedAt)
  }

  // MARK: - Filesystem & NSFileCoordinator I/O

  static func isEvictedReplicaPlaceholder(_ name: String) -> Bool {
    let lower = name.lowercased()
    return lower.hasPrefix(".") && lower.hasSuffix(".json.icloud")
  }

  static func rejectSymlink(at path: String) throws {
    var info = stat()
    if lstat(path, &info) == 0 {
      if (info.st_mode & S_IFMT) == S_IFLNK { throw POSIXError(.ELOOP) }
    } else if errno != ENOENT {
      throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
    }
  }

  func rejectSymlinkedReplicaPath(including child: URL? = nil) throws {
    if let root = cloudDocsRoot {
      try Self.rejectSymlink(at: root.path)
      let target = (child ?? replicasDir).standardizedFileURL
      let rootComps = root.standardizedFileURL.pathComponents
      let targetComps = target.pathComponents
      if targetComps.starts(with: rootComps) {
        var current = root.standardizedFileURL
        for comp in targetComps.dropFirst(rootComps.count) {
          current.appendPathComponent(comp)
          try Self.rejectSymlink(at: current.path)
        }
        return
      }
    }
    try Self.rejectSymlink(at: replicasDir.path)
    if let child { try Self.rejectSymlink(at: child.path) }
  }

  func ensureReplicasDirectory() -> OwlTemplateCloudSyncState? {
    let fileManager = FileManager.default
    if let root = cloudDocsRoot {
      var rootInfo = stat()
      guard lstat(root.path, &rootInfo) == 0, (rootInfo.st_mode & S_IFMT) == S_IFDIR else {
        return .unavailable(Self.unavailableMessage)
      }
    }
    do {
      try rejectSymlinkedReplicaPath()
      var existed = stat()
      let alreadyExists = lstat(replicasDir.path, &existed) == 0
      try fileManager.createDirectory(at: replicasDir, withIntermediateDirectories: true)
      try rejectSymlinkedReplicaPath()
      if !alreadyExists {
        try? fileManager.setAttributes([.posixPermissions: 0o700], ofItemAtPath: replicasDir.path)
      }
      return nil
    } catch {
      return .error("无法创建 iCloud 同步目录：\(error.localizedDescription)")
    }
  }

  func classifyDirectoryEntry(_ url: URL) -> ReplicaDirectoryEntry {
    let name = url.lastPathComponent
    let isPlaceholder = Self.isEvictedReplicaPlaceholder(name)
    let isReplicaJSON = !name.hasPrefix(".") && name.lowercased().hasSuffix(".json")
    guard isPlaceholder || isReplicaJSON else { return .ignore }
    guard let values = try? url.resourceValues(forKeys: Set(Self.scanResourceKeys)),
          values.isSymbolicLink != true,
          values.isDirectory != true else { return .ignore }
    if isPlaceholder || values.ubiquitousItemDownloadingStatus == .notDownloaded {
      return .evictedPlaceholder
    }
    guard values.isRegularFile == true else { return .ignore }
    return .regularReplica(size: values.fileSize)
  }

  func scanReplicas() throws -> ScanSnapshot {
    let fileManager = FileManager.default
    let children = try fileManager.contentsOfDirectory(
      at: replicasDir, includingPropertiesForKeys: Self.scanResourceKeys, options: []
    ).sorted { $0.lastPathComponent < $1.lastPathComponent }

    var replicas: [ReplicaInput] = []
    var evictedCount = 0
    var totalBytesRead = 0
    var fingerprint: [DirectoryEntryFingerprint] = []

    for url in children {
      let name = url.lastPathComponent
      switch classifyDirectoryEntry(url) {
      case .ignore:
        continue
      case .evictedPlaceholder:
        evictedCount += 1
        try? fileManager.startDownloadingUbiquitousItem(at: url)
        if let entry = fingerprintEntry(for: url) { fingerprint.append(entry) }
      case .regularReplica(let fileSize):
        if let entry = fingerprintEntry(for: url) { fingerprint.append(entry) }
        if replicas.count >= Self.maxReplicaFileCount {
          replicas.append(ReplicaInput(fileName: name, rawJson: nil, readError: "too_many_replicas"))
          continue
        }
        let remainingBudget = Self.maxTotalReplicaBytes - totalBytesRead
        if let fileSize, fileSize > Self.maxReplicaBytes || fileSize > remainingBudget {
          replicas.append(ReplicaInput(fileName: name, rawJson: nil, readError: "file_too_large"))
          continue
        }
        let (input, bytesConsumed) = readReplicaCoordinated(
          at: url, fileName: name, maxBytes: min(Self.maxReplicaBytes, remainingBudget)
        )
        totalBytesRead += bytesConsumed
        replicas.append(input)
      }
    }
    return ScanSnapshot(replicas: replicas, evictedPlaceholderCount: evictedCount, fingerprint: fingerprint)
  }

  func readReplicaCoordinated(at url: URL, fileName: String, maxBytes: Int) -> (ReplicaInput, Int) {
    var coordinatorError: NSError?
    var result: (ReplicaInput, Int)?
    let coordinator = NSFileCoordinator(filePresenter: nil)
    coordinator.coordinate(readingItemAt: url, options: .withoutChanges, error: &coordinatorError) { coordinatedURL in
      result = Self.readBoundedRegularFile(at: coordinatedURL, fileName: fileName, maxBytes: maxBytes)
    }
    if let result { return result }
    if let coordinatorError {
      Self.log.warning("coordinated read failed for \(fileName, privacy: .public): \(coordinatorError.localizedDescription, privacy: .public)")
    }
    return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "read_failed"), 0)
  }

  private static func readBoundedRegularFile(at url: URL, fileName: String, maxBytes: Int) -> (ReplicaInput, Int) {
    let fileDescriptor = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
    guard fileDescriptor >= 0 else { return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "read_failed"), 0) }
    defer { close(fileDescriptor) }

    var info = stat()
    guard fstat(fileDescriptor, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else {
      return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "read_failed"), 0)
    }
    guard maxBytes >= 0, info.st_size <= Int64(maxBytes) else {
      return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "file_too_large"), 0)
    }

    var data = Data()
    data.reserveCapacity(min(Int(max(0, info.st_size)), maxBytes))
    var chunk = [UInt8](repeating: 0, count: 65_536)
    while true {
      let toRead = min(chunk.count, (maxBytes + 1) - data.count)
      let count = chunk.withUnsafeMutableBytes { Darwin.read(fileDescriptor, $0.baseAddress, toRead) }
      if count > 0 {
        data.append(chunk, count: count)
        if data.count > maxBytes { return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "file_too_large"), 0) }
      } else if count == 0 {
        break
      } else if errno == EINTR {
        continue
      } else {
        return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "read_failed"), 0)
      }
    }

    if let text = String(data: data, encoding: .utf8) {
      return (ReplicaInput(fileName: fileName, rawJson: text, readError: nil), data.count)
    }
    return (ReplicaInput(fileName: fileName, rawJson: nil, readError: "invalid_utf8"), 0)
  }

  func writeOwnReplica(_ data: Data, to targetURL: URL) throws {
    try rejectSymlinkedReplicaPath(including: targetURL)
    var coordinatorError: NSError?
    var writeError: Error?
    let coordinator = NSFileCoordinator(filePresenter: nil)
    coordinator.coordinate(writingItemAt: targetURL, options: .forReplacing, error: &coordinatorError) { coordinatedURL in
      do { try Self.writePrivateAtomicFile(data, to: coordinatedURL) } catch { writeError = error }
    }
    if let writeError { throw writeError }
    if let coordinatorError { throw coordinatorError }
  }

  private static func writePrivateAtomicFile(_ data: Data, to destination: URL) throws {
    try rejectSymlink(at: destination.path)
    let tempURL = destination.deletingLastPathComponent().appendingPathComponent(".owl-replica-\(UUID().uuidString).tmp")
    let fileDescriptor = open(tempURL.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fileDescriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
    var closed = false
    defer { if !closed { close(fileDescriptor) } }
    do {
      guard fchmod(fileDescriptor, 0o600) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
      try data.withUnsafeBytes { rawBuffer in
        guard let base = rawBuffer.baseAddress else { return }
        var written = 0
        while written < rawBuffer.count {
          let step = Darwin.write(fileDescriptor, base.advanced(by: written), rawBuffer.count - written)
          if step > 0 { written += step } else if step < 0 && errno == EINTR { continue } else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
          }
        }
      }
      closed = true
      guard close(fileDescriptor) == 0, Darwin.rename(tempURL.path, destination.path) == 0 else {
        throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
      }
      try? OwlPrivateStorage.hardenFile(destination)
    } catch { _ = Darwin.unlink(tempURL.path); throw error }
  }

  func localLibraryMtimeMs() -> UInt64? {
    let fileURL = dataDir.appendingPathComponent(OwlTemplateStore.fileName)
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: fileURL.path),
          let date = attrs[.modificationDate] as? Date else { return nil }
    let millis = date.timeIntervalSince1970 * 1000
    return millis > 0 ? UInt64(millis) : nil
  }

  func directoryFingerprint() -> [DirectoryEntryFingerprint] {
    guard let children = try? FileManager.default.contentsOfDirectory(
      at: replicasDir, includingPropertiesForKeys: Self.scanResourceKeys, options: []
    ) else { return [] }
    return children.compactMap { url -> DirectoryEntryFingerprint? in
      if case .ignore = classifyDirectoryEntry(url) { return nil }
      return fingerprintEntry(for: url)
    }.sorted { $0.name < $1.name }
  }

  func fingerprintEntry(for url: URL) -> DirectoryEntryFingerprint? {
    var info = stat()
    guard lstat(url.path, &info) == 0 else { return nil }
    let mtimeNanos = Int64(info.st_mtimespec.tv_sec) &* 1_000_000_000 &+ Int64(info.st_mtimespec.tv_nsec)
    return DirectoryEntryFingerprint(name: url.lastPathComponent, size: Int64(info.st_size), mtimeNanos: mtimeNanos)
  }

  // MARK: - Main-Thread State Publication

  func matchesGeneration(_ generation: UInt64) -> Bool { runtime.withLock { $0.generation == generation } }

  func publishState(_ nextState: OwlTemplateCloudSyncState, generation: UInt64) {
    publishOnMain {
      guard self.matchesGeneration(generation) else { return }
      self.state = nextState
    }
  }

  func publishOnMain(_ block: @escaping @Sendable () -> Void) {
    if Thread.isMainThread { block() } else { DispatchQueue.main.async(execute: block) }
  }
}
