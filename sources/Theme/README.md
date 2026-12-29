# Theme

## Overview
`sources/Theme/OwlThemes.swift` defines nine static light/dark `OwlCandidateTheme` palettes and the `OwlSkin` catalog enum covering all nine shipping skins (including `.deepred` mapped to `.shenda`). It provides pure UI-only palette resolution, localized display names, selection swatches, and a serif `NSFont` helper without touching engine or persistence logic.

## Interface
- [OwlThemes.swift:OwlCandidateTheme.stanford] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 胡佛红.
- [OwlThemes.swift:OwlCandidateTheme.wuda] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 珞珈青.
- [OwlThemes.swift:OwlCandidateTheme.xiada] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 嘉庚蓝.
- [OwlThemes.swift:OwlCandidateTheme.illinois] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 香槟橙（藏蓝）.
- [OwlThemes.swift:OwlCandidateTheme.illinoisflame] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 香槟橙（燃橙）.
- [OwlThemes.swift:OwlCandidateTheme.nyu] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 纽约紫.
- [OwlThemes.swift:OwlCandidateTheme.yale] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 黑文蓝.
- [OwlThemes.swift:OwlCandidateTheme.harvard] Static immutable light/dark `OwlCandidateTheme` palette (`cornerRadius: 13`) for 怀德纳红.
- [OwlThemes.swift:OwlSkin] `String`-backed `CaseIterable`, `Identifiable`, `Sendable` enum enumerating the nine skins: `deepred`, `stanford`, `wuda`, `xiada`, `illinois`, `illinoisflame`, `nyu`, `yale`, `harvard`.
- [OwlThemes.swift:OwlSkin.id] Computed `String` identifier returning `rawValue`.
- [OwlThemes.swift:OwlSkin.displayName] Computed localized Chinese display name for each `OwlSkin` case.
- [OwlThemes.swift:OwlSkin.theme] Computed `OwlCandidateTheme` mapping `.deepred` to `.shenda` and the remaining eight cases to their corresponding static `OwlCandidateTheme` definitions.
- [OwlThemes.swift:OwlSkin.swatch] Computed AppKit `NSColor` swatch for each `OwlSkin` case.
- [OwlThemes.swift:NSFont.owlSerif] Uses the system serif design, falling back to the system font.
- [OwlThemes.swift:OwlNativePalette] Eight sRGB NSColor tokens chosen by effective NSAppearance. Settings converts them at its own boundary.

## Invariants
- [OwlThemes.swift:OwlCandidateTheme] The eight additional skins specify `cornerRadius: 13` and set `dark.accentDeep` to the exact hex color of `light.accent` (`8C1515`, `2A8367`, `1D4A8C`, `13294B`, `C24A00`, `57068C`, `00356B`, `A51C30`).
- [OwlThemes.swift:OwlCandidateTheme.illinois] Intentionally reverses the hue relationship between light and dark `accent` (`13294B` navy in light, `FF7A2E` orange in dark) while preserving `dark.accentDeep == light.accent`.
- [OwlThemes.swift:OwlSkin.swatch] Returns each skin's light `accent` hex color except `.illinois`, which overrides the swatch to `#FF5F05` instead of its light `accent` (`#13294B`).
- [OwlThemes.swift:OwlSkin.theme] Exhaustively maps all nine `CaseIterable` cases to resolved `OwlCandidateTheme` instances, delegating `.deepred` to `.shenda` defined here.

## Side Effects
- None

## Verification
- Run: `make test`
