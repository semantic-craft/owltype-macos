//! The user journal `msime_user.db` and everything that writes learned state (user-dictionary.md, data-formats.md §6): ranking, fixed positions and pins, removal, pick pairs, typo learning, the personal n-gram store, replay into a generation, generation staging, reset, dictionary-state export and import, and the personal dictionary API. The journal gets the full v4 schema on every new connection and never branches on `user_version`: existing users are at v3.
//!
//! Two owners share this directory: `journal`, `ranking`, `positions`, `removal`, `picks`, `typo_profile` and `ngram_store` (learning) and `replay`, `generation`, `reset`, `state`, `personal` and `bundled` (administration). This file only wires them together.

#[path = "admin/bundled.rs"]
pub mod bundled;
#[path = "admin/generation/mod.rs"]
pub mod generation;
#[path = "learning/habits.rs"]
pub mod habits;
pub mod journal;
#[path = "sync/learning_clock/mod.rs"]
mod learning_clock;
#[path = "sync/learning_floor/mod.rs"]
mod learning_floor;
#[path = "sync/learning_sync/mod.rs"]
pub mod learning_sync;
pub use journal::ngram_store;
#[path = "admin/personal.rs"]
pub mod personal;
#[path = "learning/picks.rs"]
pub mod picks;
#[path = "sync/pin_state/mod.rs"]
pub(crate) mod pin_state;
#[path = "sync/position_state/mod.rs"]
pub(crate) mod position_state;
#[path = "learning/positions.rs"]
pub mod positions;
#[path = "learning/ranking.rs"]
pub mod ranking;
#[path = "learning/removal.rs"]
pub mod removal;
#[path = "admin/replay.rs"]
pub mod replay;
pub use generation::reset;
#[path = "admin/state/mod.rs"]
pub mod state;
#[path = "learning/typo_profile.rs"]
pub mod typo_profile;
#[path = "learning/wubi_learning.rs"]
pub(crate) mod wubi_learning;
