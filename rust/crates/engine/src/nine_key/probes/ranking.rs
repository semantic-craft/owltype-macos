use super::*;

mod cached_rank_tests;
mod dominated_projection_tests;
mod english_cache_tests;
mod english_page_append_tests;
mod filter_projection_tests;
mod isolated_test;
mod leading_entry_refresh_tests;
mod leading_entry_tests;
mod syllable_count_tests;

#[cfg(debug_assertions)]
use crate::nine_key::scoring::KEY_EVALUATIONS;
