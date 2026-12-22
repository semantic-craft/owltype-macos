# Candidates

## Overview
The `sources/Candidates` module defines the observable SwiftUI candidate panel view-state, candidate identity tokens, AI/rerank layout transforms, and the shenda/provenance color themes (`OwlCandidatePanelState.swift`). It also provides a thread-safe monotonic snapshot ID generator and `@MainActor`-isolated composition snapshot registry and emitter (`OwlCompositionSnapshot.swift`) to track active compositions across async boundaries.

## Interface
- [OwlCandidatePanelState.swift:CandidatePanelState]: @Observable class holding composition state (preedit, cursor, selStart, selEnd, candidates, scrollRows, highlightedIndex, page, hasPrevPage, hasNextPage, isVertical, isScroll, schemaID, isExpanded), UI preferences (appearance, theme, fontSize, candidateFont, animationsEnabled, showPreedit, showPaging, candidateFormat, scrollRowLimit), computed properties (visibleScrollRows, isWubiSchema), and methods (animationsAllowed(reduceMotion:), showsCompactComment(for:), resetComposition())
- [OwlCandidatePanelState.swift:OwlScrollRow]: Identifiable, Sendable, Equatable struct pairing engine page number (id: Int) with [CandidateViewModel]
- [OwlCandidatePanelState.swift:OwlCandidateToken]: Hashable, Sendable, Codable struct storing sessionID, generation, Source (.engine | .ai), candidateID, and isAbsolute
- [OwlCandidatePanelState.swift:CandidateViewModel]: Identifiable, Sendable, Equatable struct representing a candidate row (id, label, text, comment, provenance, token)
- [OwlCandidatePanelState.swift:OwlAICandidateLayout]: enum providing pure mutation helpers applyAICandidate(into:activeAICandidates:activeAICandidateTicket:currentSessionID:currentGen:rawInput:page:pageSize:labels:) -> Int? and applyJevRerank(into:elevatedIndex:ticket:currentSessionID:currentGen:rawInput:page:labels:allLocalCandidates:) -> Bool
- [OwlCandidatePanelState.swift:owlColor]: helper function owlColor(hex: String) -> Color building an opaque sRGB SwiftUI Color from hex strings
- [OwlCandidatePanelState.swift:OwlCandidatePalette]: Sendable, Equatable struct defining 8 theme color tokens (accent, accentDeep, onAccent, card, card2, ink, ink2, ink3)
- [OwlCandidatePanelState.swift:OwlCandidateTheme]: Sendable, Equatable struct holding cornerRadius, light/dark OwlCandidatePalette, palette(for:), and static preset .shenda
- [OwlCandidatePanelState.swift:OwlProvenanceColor]: enum exposing static Color constants (personal, project, verified, ai)
- [OwlCandidatePanelState.swift:OwlProvenance]: String, Sendable, Equatable, CaseIterable enum (.personal, .project, .ai) with displayName, color, and needsConfirmation
- [OwlCompositionSnapshot.swift:OwlCompositionSnapshot]: Hashable, Sendable struct containing id: UInt64 and rawInput: String
- [OwlCompositionSnapshot.swift:OwlSnapshotIDGenerator]: @unchecked Sendable class with singleton shared and thread-safe next() -> UInt64
- [OwlCompositionSnapshot.swift:OwlSnapshotRegistry]: @MainActor class with singleton shared, private(set) var current: OwlCompositionSnapshot?, init(), and update(_:)
- [OwlCompositionSnapshot.swift:OwlSnapshotEmitter]: @MainActor class with singleton shared, init(), emitComposing(rawInput:), and emitCleared()

## Invariants
- [OwlCandidatePanelState.swift:CandidatePanelState.visibleScrollRows]: Retains all preceding pages (id < page) and truncates following pages (id > page) to prefix(scrollRowLimit), excluding id == page
- [OwlCandidatePanelState.swift:CandidatePanelState.animationsAllowed]: Animations are allowed only when both animationsEnabled is true and system reduceMotion is false
- [OwlCandidatePanelState.swift:CandidatePanelState.showsCompactComment]: Compact comments are shown only when candidateFormat.showsComment is true, schemaID has prefix "wubi" (isWubiSchema), and candidate.comment is non-nil and non-empty
- [OwlCandidatePanelState.swift:OwlAICandidateLayout.applyAICandidate]: Places only activeAICandidates.first on page == 0 when pageSize > 0 and activeAICandidateTicket matches currentSessionID, currentGen, and rawInput, targeting slotIndex = min(engineModels.count, pageSize - 1) with token source .ai
- [OwlCandidatePanelState.swift:OwlAICandidateLayout.applyJevRerank]: Promotes elevatedIndex (> 0) to index 0 only on page == 0 when ticket matches currentSessionID, currentGen, and rawInput; promotes from engineModels or allLocalCandidates (marking isAbsolute = true) and re-assigns sequential ids and labels to all entries
- [OwlCandidatePanelState.swift:OwlProvenance.needsConfirmation]: Returns true only when provenance is .ai
- [OwlCandidatePanelState.swift:owlColor]: Strips an optional leading '#' and parses hex via Scanner.scanHexInt64, yielding opaque black (0, 0, 0, 1.0) on malformed input
- [OwlCompositionSnapshot.swift:OwlSnapshotIDGenerator.next]: Guards value with os_unfair_lock_s and increments via wrapping addition (&+= 1), starting at 1 so 0 remains reserved as "no snapshot"
- [OwlCompositionSnapshot.swift:OwlSnapshotRegistry]: @MainActor-isolated; current can only be mutated via update(_:)
- [OwlCompositionSnapshot.swift:OwlSnapshotEmitter.emitCleared]: Guards on wasComposing so clearing an inactive composition is a no-op

## Side Effects
- [OwlCandidatePanelState.swift:CandidatePanelState.resetComposition]: Resets composition-scoped fields (preedit, cursor, selStart, selEnd, candidates, scrollRows, highlightedIndex, page, hasPrevPage, hasNextPage, isExpanded) on the CandidatePanelState instance
- [OwlCandidatePanelState.swift:OwlAICandidateLayout.applyAICandidate]: Mutates inout engineModels in place by overwriting at slotIndex or appending an AI CandidateViewModel
- [OwlCandidatePanelState.swift:OwlAICandidateLayout.applyJevRerank]: Mutates inout engineModels in place by removing/inserting the promoted candidate at index 0 and rewriting id/label on every element
- [OwlCompositionSnapshot.swift:OwlSnapshotIDGenerator.next]: Acquires/releases an os_unfair_lock_s and mutates the process-wide shared counter value
- [OwlCompositionSnapshot.swift:OwlSnapshotRegistry.update]: Mutates global singleton OwlSnapshotRegistry.shared.current on the MainActor
- [OwlCompositionSnapshot.swift:OwlSnapshotEmitter.emitComposing]: Increments OwlSnapshotIDGenerator.shared, updates OwlSnapshotRegistry.shared.current, and sets wasComposing = true on OwlSnapshotEmitter.shared
- [OwlCompositionSnapshot.swift:OwlSnapshotEmitter.emitCleared]: Clears OwlSnapshotRegistry.shared.current to nil and sets wasComposing = false when wasComposing is true

## Verification
- Run: `make test`
