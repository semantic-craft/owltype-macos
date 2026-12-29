# runtime

## Overview
`../runtime.rs` owns the engine, context, and cached state. `dispatch.rs` routes actions to shortcut, punctuation, paging, and selection handlers. `refresh.rs` rebuilds candidate state with scoring, online rows, and translations. `view.rs` and `presentation.rs` expose the resulting state to the host. `preferences.rs` applies runtime settings.

`jianpin_slash.rs` preserves and restores the runtime's host-highlighted candidate seat across Shuangpin postfix `/` conversion into SuperJianpin mode. Because the underlying engine is unaware of runtime-side highlighting, reordering, and injected rows, this module records the pre-conversion highlight before `/` dispatch and restores it on backspace undo or `//` escape before committing with `/`.

## Interface
- `pub(crate) struct SlashHighlight` storing private pre-conversion `origin`, `seat`, `text`, and `code` fields for slash-to-SuperJianpin highlight preservation [jianpin_slash.rs:SlashHighlight]
- `Runtime<E: InputEngine>` `pub(super)` lifecycle methods `jianpin_slash_from`, `jianpin_slash_escapes`, `settle_jianpin_slash`, and `escape_jianpin_slash` [jianpin_slash.rs:Runtime::jianpin_slash_from] [jianpin_slash.rs:Runtime::jianpin_slash_escapes] [jianpin_slash.rs:Runtime::settle_jianpin_slash] [jianpin_slash.rs:Runtime::escape_jianpin_slash]

## Invariants
- Capture guard: `jianpin_slash_from` records a `SlashHighlight` only for `Action::Punctuation(b'/')` or `Action::Character { value: b'/', .. }` when `self.cached.local_mode == "none"`, `self.cached.editing_text` is non-empty, and `self.cached.spelling_symbols.contains('/')` [jianpin_slash.rs:Runtime::jianpin_slash_from] [jianpin_slash.rs:is_slash]
- Active-conversion check: `jianpin_slash_escapes` and `settle_jianpin_slash` match a converted state only when `self.cached.local_mode == "super_jianpin"` (`SUPER_JIANPIN`) and `self.cached.editing_text.strip_prefix('J') == Some(saved.origin.as_str())`, with `jianpin_slash_escapes` also requiring `self.cached.spelling_symbols.contains('/')` [jianpin_slash.rs:SUPER_JIANPIN] [jianpin_slash.rs:Runtime::jianpin_slash_escapes] [jianpin_slash.rs:Runtime::settle_jianpin_slash]
- Undo and cleanup: `settle_jianpin_slash` restores the highlight on `undo && self.cached.local_mode == "none"` only if `self.cached.editing_text == saved.origin`, and clears `self.jianpin_slash` whenever `self.cached.local_mode != "super_jianpin"` [jianpin_slash.rs:Runtime::settle_jianpin_slash]
- Highlight restoration: `restore_jianpin_slash_highlight` restores `saved.seat.min(self.visible_len().saturating_sub(1))` if `self.cached.candidates.get(saved.seat) == Some(&saved.text)`, otherwise delegates to `self.keep_highlight_on_same_candidate` [jianpin_slash.rs:Runtime::restore_jianpin_slash_highlight]

## Side Effects
- Mutates `Runtime` in-memory state (`self.jianpin_slash` and `self.highlighted`) when settling conversions, undoing via backspace, or escaping `//` [jianpin_slash.rs:Runtime::settle_jianpin_slash] [jianpin_slash.rs:Runtime::escape_jianpin_slash] [jianpin_slash.rs:Runtime::restore_jianpin_slash_highlight]
- Sends `Command::Backspace` to `self.engine`, calls `self.refresh()`, and commits via `self.finish_with_punctuation(b'/')` in `escape_jianpin_slash` [jianpin_slash.rs:Runtime::escape_jianpin_slash]

## Verification
- Run: `cargo test --manifest-path rust/Cargo.toml -p msime-input-runtime`
