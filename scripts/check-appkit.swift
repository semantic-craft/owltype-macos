import Foundation
import SwiftParser
import SwiftSyntax

// The toolchain parser handles nested comments, raw strings, interpolation,
// escaped identifiers and declarations in inactive conditional branches.
final class Boundary: SyntaxVisitor {
  private let hosting: Set<String> = ["NSHostingView", "NSHostingController", "UIHostingController"]
  private(set) var violations: [TokenSyntax] = []

  private func name(_ token: TokenSyntax) -> String {
    token.text.trimmingCharacters(in: CharacterSet(charactersIn: "`"))
  }

  override func visit(_ node: ImportDeclSyntax) -> SyntaxVisitorContinueKind {
    for component in node.path where name(component.name) == "SwiftUI" {
      violations.append(component.name)
    }
    return .visitChildren
  }

  override func visit(_ token: TokenSyntax) -> SyntaxVisitorContinueKind {
    if case .identifier = token.tokenKind, hosting.contains(name(token)) {
      violations.append(token)
    }
    return .skipChildren
  }

  static func scan(_ source: String) -> [TokenSyntax] {
    let visitor = Boundary(viewMode: .sourceAccurate)
    visitor.walk(Parser.parse(source: source))
    return visitor.violations
  }
}

func linksFramework(_ source: String) -> Bool {
  source.range(of: #"\bSwiftUI\.framework\b|(?:-(?:weak_)?framework|\blinkedFramework\s*\()[\s,\\"'\-]+(?:-Xlinker[\s,\\"']+)?SwiftUI\b"#,
               options: .regularExpression) != nil
}

for sample in ["import SwiftUI", "import/*comment*/SwiftUI", "import\nSwiftUI",
               "@_exported import SwiftUI", "@testable import `SwiftUI`", "@preconcurrency import SwiftUI",
               "import struct SwiftUI.Color", "#if false\nimport enum SwiftUI.Edge\n#endif",
               "NSHostingView(rootView: view)", "AppKit.NSHostingController.self", "typealias C = UIHostingController"] {
  precondition(!Boundary.scan(sample).isEmpty, sample)
}
precondition(Boundary.scan("""
  /// import SwiftUI
  /* NSHostingView /* nested */ import SwiftUI */
  let note = #"UIHostingController"#
  """).isEmpty)
for sample in ["SwiftUI.framework", "-framework SwiftUI", #""-framework", "SwiftUI""#, #".linkedFramework("SwiftUI")"#,
               "-Xlinker -framework -Xlinker SwiftUI", #""-Xlinker", "-weak_framework", "-Xlinker", "SwiftUI""#] {
  precondition(linksFramework(sample), sample)
}
precondition(!linksFramework("-Xlinker -framework -Xlinker SwiftUIExtras"))

var failed = false
let files = FileHandle.standardInput.readDataToEndOfFile().split(separator: 0)
precondition(!files.isEmpty, "empty AppKit source list")
for file in files {
  let path = String(decoding: file, as: UTF8.self)
  let source = try String(contentsOfFile: path, encoding: .utf8)
  if path.hasSuffix(".swift") {
    for token in Boundary.scan(source) {
      let line = 1 + source.utf8.prefix(token.positionAfterSkippingLeadingTrivia.utf8Offset).filter { $0 == 10 }.count
      print("\(path):\(line): forbidden AppKit boundary reference: \(token.text)")
      failed = true
    }
  }
  if (!path.hasSuffix(".swift") || path.hasSuffix("Package.swift")) && linksFramework(source) {
    print("\(path): SwiftUI framework linkage is forbidden")
    failed = true
  }
}
exit(failed ? 1 : 0)
