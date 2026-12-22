# installer

## Overview
The `installer` directory houses the standalone installer interface, privileged system management driver, and shared installation infrastructure for Owltype.app. In `Shared`, `OwlBundleSwap` handles atomic bundle swapping and rollback, while `OwlSessionRestart` manages post-install user-session IME restart, TIS verification, and failure diagnosis. In `Sources`, it implements the standalone SwiftUI installer, a privileged system-install/repair/uninstall driver, a pure activation policy, and a TIS diagnostic probe.

## Subdirectories & Boundaries
- `Shared`: [`./Shared/README.md`](./Shared/README.md) - Implements atomic bundle swapping/rollback (`OwlBundleSwap`) and post-install user-session IME restart, TIS verification, and failure diagnosis (`OwlSessionRestart`).
- `Sources`: [`./Sources/README.md`](./Sources/README.md) - Standalone SwiftUI installer, privileged system-install/repair/uninstall driver, pure activation policy, and TIS diagnostic probe for Owltype.app.
