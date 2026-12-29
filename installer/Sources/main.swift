// Standalone fresh TIS diagnostics remain available before AppKit starts.

import Foundation

if CommandLine.arguments.dropFirst().contains("--tis-probe") {
    print(InstallerTISProbe.output())
    exit(0)
}

MainActor.assumeIsolated { OwltypeInstallerApp.main() }
