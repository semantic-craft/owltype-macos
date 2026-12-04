# Agent instructions

Automated gates (`scripts/gate.sh`, `swiftlint`, `scripts/check-business-boundary.py`, `scripts/msime_pin.py`) enforce code, lint, ABI, and resource invariants. Only non-mechanical operational rules live here:

- **Live host & external APIs**: Offline tests do not prove real macOS IMK/AX behavior, TCC/TIS consent, or live external LLM/ASR APIs. Validate any new external-API capability with one live call via `scripts/live-test.sh` before merging.
- **Live IME safety**: Never run `killall Owltype` / `pkill Owltype` or install an ad-hoc build into `/Library/Input Methods/Owltype.app`.
- **Post-publish local install**: After publishing an authorized release, immediately install the notarized PKG on this Mac via `scripts/install-release.sh` and verify the live process.
- **PR merge & tracker**: Issues/PRs live on GitHub (`semantic-craft/owltype-macos`); releases publish to `downloads.responsay.com`. There is no hosted CI—merge only with a passed local `scripts/gate.sh` receipt for the exact PR head (`scripts/merge-pr.py`).

For task-to-code and focused test navigation, see [domain.md](docs/agents/domain.md).
