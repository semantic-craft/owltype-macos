import SwiftUI

/// Minimal native Apple iCloud Drive sync strip rendered inside `OwlTemplatePage`.
struct OwlTemplateCloudSyncSection: View {
  let sync: OwlTemplateCloudSync
  let palette: OwlCandidatePalette
  let reduceTransparency: Bool

  private static let timeFormatter: DateFormatter = {
    let formatter = DateFormatter()
    formatter.dateFormat = "HH:mm"
    return formatter
  }()

  private var symbolName: String {
    switch sync.state {
    case .unavailable, .error, .warning:
      return "exclamationmark.icloud"
    case .disabled:
      return sync.isEnabled ? "icloud" : "icloud.slash"
    case .syncing, .synced, .pendingDownload:
      return "icloud"
    }
  }

  private var symbolColor: Color {
    switch sync.state {
    case .warning, .unavailable:
      return .orange
    case .error:
      return .red
    case .disabled:
      return sync.isEnabled ? palette.accent : palette.ink3
    case .syncing, .synced, .pendingDownload:
      return palette.accent
    }
  }

  private var showsStatusRow: Bool {
    if sync.isEnabled { return true }
    switch sync.state {
    case .unavailable, .error:
      return true
    default:
      return false
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Button {
        sync.setEnabled(!sync.isEnabled)
      } label: {
        HStack(spacing: 8) {
          Image(systemName: symbolName)
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(symbolColor)
            .accessibilityHidden(true)
          Text("iCloud 同步")
            .font(.system(size: 13))
            .foregroundStyle(palette.ink)
          Spacer(minLength: 4)
          OwlPillToggle(isOn: sync.isEnabled, palette: palette)
        }
        .frame(minHeight: 32)
        .padding(.horizontal, 10)
        .padding(.vertical, 3)
        .owlTemplateSurface(reduceTransparency ? palette.card : palette.card.opacity(0.92), border: palette.ink.opacity(0.07))
      }
      .buttonStyle(.owlPlain)
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(sync.isEnabled ? [.isButton, .isSelected] : .isButton)
      .accessibilityLabel("iCloud 同步")
      .accessibilityValue(sync.isEnabled ? "on" : "off")
      .accessibilityIdentifier(OwlAccessibilityID.Templates.iCloudSyncToggle)

      if showsStatusRow {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
          statusView
          if sync.isEnabled {
            Spacer(minLength: 4)
            Button {
              Task { _ = await sync.syncNow() }
            } label: {
              HStack(spacing: 3) {
                Image(systemName: "arrow.triangle.2.circlepath")
                  .font(.system(size: 10, weight: .medium))
                Text("立即同步")
                  .font(.system(size: 11, weight: .medium))
              }
              .foregroundStyle(palette.accent)
            }
            .buttonStyle(.owlPlain)
            .disabled(sync.isSyncing)
            .accessibilityLabel("立即同步")
            .accessibilityIdentifier(OwlAccessibilityID.Templates.iCloudSyncNow)
          }
        }
        .padding(.horizontal, 4)
      }
    }
  }

  @ViewBuilder
  private var statusView: some View {
    switch sync.state {
    case .warning(let summary, let details, let lastSyncedAt):
      let text = lastSyncedAt.map { "\(summary) · \(Self.timeFormatter.string(from: $0))" } ?? summary
      Text(text)
        .font(.system(size: 11))
        .foregroundStyle(.orange)
        .lineLimit(2)
        .help(details.joined(separator: "\n"))
        .accessibilityValue(text)
        .accessibilityIdentifier(OwlAccessibilityID.Templates.iCloudSyncWarning)
    default:
      let text = statusText
      Text(text)
        .font(.system(size: 11))
        .foregroundStyle(statusColor)
        .lineLimit(2)
        .help(text)
        .accessibilityValue(text)
        .accessibilityIdentifier(OwlAccessibilityID.Templates.iCloudSyncStatus)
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

  private var statusColor: Color {
    switch sync.state {
    case .unavailable:
      return .orange
    case .error:
      return .red
    default:
      return palette.ink3
    }
  }
}

extension View {
  func owlTemplateSurface(_ fill: Color, border: Color, radius: CGFloat = 8) -> some View {
    background(RoundedRectangle(cornerRadius: radius, style: .continuous).fill(fill))
      .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
      .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(border, lineWidth: 1))
  }
}
