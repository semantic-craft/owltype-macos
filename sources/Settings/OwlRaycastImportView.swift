import AppKit

final class OwlRaycastImportView: OwlSettingsPageView {
  private let preview: OwlRaycastImport.Preview
  private let onImport: (OwlRaycastImport.Preview) throws -> Void
  private var failure = ""
  private let validation = OwlForm.note("")
  private weak var confirm: NSButton?

  init(preview: OwlRaycastImport.Preview, onImport: @escaping (OwlRaycastImport.Preview) throws -> Void) {
    self.preview = preview
    self.onImport = onImport
    super.init()
    reload()
  }

  func updateBaseline(_ library: OwlTemplateLibrary) {
    preview.updateBaseline(library)
    reload()
  }

  private func validate() {
    let message = preview.validationMessage
    validation.stringValue = message ?? failure
    confirm?.isEnabled = !preview.assessment.selectedIndices.isEmpty && message == nil
  }

  private func reload() {
    let review = preview.assessment
    let count = review.selectedIndices.count
    let invalid = preview.rows.filter { !$0.fieldErrors.isEmpty }.count
    let submit = OwlForm.button("导入所选 \(count) 项", OwlAccessibilityID.Templates.raycastImportConfirm) { [weak self] in
      guard let self else { return }
      do {
        try onImport(preview)
        dismissSheet()
      } catch {
        failure = error.localizedDescription
        validate()
      }
    }
    let cancel = OwlForm.button("取消", OwlAccessibilityID.Templates.raycastImportCancel) { [weak self] in self?.dismissSheet() }
    confirm = submit
    validation.removeFromSuperview()
    validation.textColor = .systemRed
    validate()
    var cards: [NSView] = [OwlForm.card("导入 Raycast 模板", [
      OwlForm.label("共 \(preview.rows.count) 项 · 重复 \(review.duplicates.count) · 字段错误 \(invalid) · 冲突 \(review.conflicts.count)"),
      OwlForm.note("只导入 name、text 和 keyword，保留 Markdown 原文。所选条目中 \(review.pendingCount) 项须核对后才能执行。"),
      OwlForm.toggle("为合法符号触发词自动启用展开", preview.enableAutomatic, OwlAccessibilityID.Templates.raycastImportAutomatic) { [weak self] in
        self?.preview.setAutomatic($0)
        self?.reload()
      },
      validation,
      OwlForm.sheetActions(cancel: cancel, confirm: submit)
    ])]
    for (index, row) in preview.rows.enumerated() {
      let duplicate = review.duplicates[index]
      var fields: [NSView] = [
        OwlForm.toggle("\(row.number). " + (row.originalTitle.isEmpty ? "（空标题）" : row.originalTitle),
                       row.selected, enabled: row.entry != nil && duplicate == nil) { [weak self] in
          self?.preview.select($0, at: index)
          self?.reload()
        }
      ]
      if let duplicate { fields.append(OwlForm.note(duplicate == .identical ? "完全重复，跳过" : "来源已导入，保留本地修改")) }
      fields += row.fieldErrors.map { OwlForm.note($0) }
      if !row.unsupportedKeys.isEmpty { fields.append(OwlForm.note("不导入字段：" + row.unsupportedKeys.joined(separator: "、"))) }
      if let entry = row.entry, duplicate == nil {
        fields.append(OwlForm.note("来源 keyword：" + (entry.importSource?.originalKeyword ?? "（未设置）")))
        if entry.isPendingReview {
          fields += row.syntaxIssues.map { OwlForm.note($0.location(in: entry.body) + "：" + $0.message) }
          fields.append(OwlForm.button("按字面保留：转为普通文本") { [weak self] in
            self?.preview.convertToPlainText(at: index)
            self?.reload()
          })
        }
        let conflict = OwlForm.note(review.conflicts[index] == nil ? "" : "触发词冲突，请改词、仅搜索或取消勾选。")
        fields.append(OwlForm.field("触发词（可改词）", entry.trigger ?? "") { [weak self] in
          guard let self else { return }
          preview.changeTrigger(at: index, to: $0)
          conflict.stringValue = preview.assessment.conflicts[index] == nil ? "" : "触发词冲突，请改词、仅搜索或取消勾选。"
          validate()
        })
        fields.append(conflict)
        fields.append(OwlForm.button("仅搜索并清空触发词") { [weak self] in
          self?.preview.makeSearchOnly(at: index)
          self?.reload()
        })
        fields.append(OwlForm.toggle("主动启用候选确认（仅小写字母数字编码）", entry.invocationMode == .candidate,
                                     enabled: !entry.isPendingReview) { [weak self] in
          self?.preview.candidate($0, at: index)
          self?.reload()
        })
      }
      if let body = row.originalBody {
        let original = OwlForm.note(body)
        original.isSelectable = true
        fields.append(original)
      }
      cards.append(OwlForm.card("", fields))
    }
    displayCards(cards)
  }
}
