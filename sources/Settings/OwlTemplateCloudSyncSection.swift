import AppKit
import Observation

final class OwlTemplateCloudSyncSection: NSStackView {
  private let sync: OwlTemplateCloudSync

  init(sync: OwlTemplateCloudSync) {
    self.sync = sync
    super.init(frame: .zero)
    orientation = .vertical
    alignment = .leading
    refresh()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  private func refresh() {
    withObservationTracking {
      arrangedSubviews.forEach { $0.removeFromSuperview() }
      let toggle = OwlForm.toggle("iCloud 同步", sync.isEnabled, OwlAccessibilityID.Templates.iCloudSyncToggle) { [sync] in
        sync.setEnabled($0)
      }
      append(toggle)
      if showsStatusRow {
        if case .warning(let summary, let details, let date) = sync.state {
          let text = date.map { "\(summary) · \(Self.timeFormatter.string(from: $0))" } ?? summary
          let warning = OwlForm.note(text, OwlAccessibilityID.Templates.iCloudSyncWarning)
          warning.toolTip = details.joined(separator: "\n")
          warning.textColor = .systemOrange
          append(warning)
        } else {
          append(OwlForm.note(statusText, OwlAccessibilityID.Templates.iCloudSyncStatus))
        }
        if sync.isEnabled {
          append(OwlForm.button("立即同步", OwlAccessibilityID.Templates.iCloudSyncNow, enabled: !sync.isSyncing) { [sync] in
            Task { _ = await sync.syncNow() }
          })
        }
      }
    } onChange: { [weak self] in
      DispatchQueue.main.async { [weak self] in self?.refresh() }
    }
  }

  private func append(_ view: NSView) {
    addArrangedSubview(view)
    view.widthAnchor.constraint(equalTo: widthAnchor).isActive = true
  }

  private static let timeFormatter: DateFormatter = {
    let formatter = DateFormatter()
    formatter.dateFormat = "HH:mm"
    return formatter
  }()

  private var showsStatusRow: Bool {
    if sync.isEnabled { return true }
    switch sync.state {
    case .unavailable, .error:
      return true
    default:
      return false
    }
  }

  private var statusText: String {
    switch sync.state {
    case .disabled:
      return sync.isEnabled ? "正在同步…" : "已关闭"
    case .syncing:
      return "正在同步…"
    case .synced(let date):
      return "已同步 · \(Self.timeFormatter.string(from: date))"
    case .pendingDownload(let count, let date):
      if let date {
        return "等待 iCloud 下载（\(count)） · \(Self.timeFormatter.string(from: date))"
      }
      return "等待 iCloud 下载（\(count)）"
    case .unavailable(let message), .error(let message):
      return message
    case .warning(let summary, _, _):
      return summary
    }
  }

}
