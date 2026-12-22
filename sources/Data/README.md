# Data

## Overview
sources/Data/OwlEmojiData.swift defines the data model, category metadata, lookup APIs, and recent-picks store for Owltype's emoji and symbol panel. Category item retrieval, search, and recent-list deduplication/capping are delegated to OwlAppCore pure commands, while recent selections persist in OwlDefaults.standard.

## Interface
- [OwlEmojiData.swift:OwlGlyph] Struct (Identifiable, Hashable, Sendable) with fields char: String, keywords: String, wide: Bool, and computed id: String.
- [OwlEmojiData.swift:OwlEmojiCategory] String-backed enum (CaseIterable, Identifiable, Sendable) with cases .recent, .emoji, .symbol, .kaomoji, .punct and computed properties id, label, glyph.
- [OwlEmojiData.swift:OwlEmojiData] Enum exposing WireGlyph (Decodable), items(for:) -> [OwlGlyph], and search(_:) -> [OwlGlyph].
- [OwlEmojiData.swift:OwlEmojiRecents] Enum exposing current() -> [String], push(_:) -> [String] (@discardableResult), and glyphs() -> [OwlGlyph].

## Invariants
- [OwlEmojiData.swift:OwlGlyph.id] Uses char as Identifiable id; [OwlEmojiData.swift:OwlEmojiCategory.id] uses rawValue as Identifiable id.
- [OwlEmojiData.swift:OwlEmojiData.items] and [OwlEmojiData.swift:OwlEmojiData.search] require pure OwlAppCore dispatch ("emoji_category_items" with "category" rawValue; "emoji_search" with "query") decoding [WireGlyph].
- [OwlEmojiData.swift:OwlEmojiRecents.current] Falls back to a fixed 12-entry seed list when OwlDefaults.standard has no string array for key "OwlEmojiRecent".
- [OwlEmojiData.swift:OwlEmojiRecents.push] Passes current(), char, and cap = 14 to OwlAppCore.required(.pure, "emoji_push_recent", ...) and returns the resulting [String].
- [OwlEmojiData.swift:OwlEmojiRecents.glyphs] Maps stored strings to OwlGlyph with empty keywords ("") and wide inferred as $0.count > 3.

## Side Effects
- [OwlEmojiData.swift:OwlEmojiRecents.current] Reads stringArray(forKey: "OwlEmojiRecent") from OwlDefaults.standard.
- [OwlEmojiData.swift:OwlEmojiRecents.push] Writes updated [String] to OwlDefaults.standard for key "OwlEmojiRecent".
- [OwlEmojiData.swift:OwlEmojiData.items], [OwlEmojiData.swift:OwlEmojiData.search], and [OwlEmojiData.swift:OwlEmojiRecents.push] invoke OwlAppCore.required(.pure, ...) ("emoji_category_items", "emoji_search", "emoji_push_recent").

## Verification
- Run: `make test`
