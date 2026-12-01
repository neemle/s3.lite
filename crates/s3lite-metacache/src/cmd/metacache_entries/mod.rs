//! PORT OF go-src/cmd/metacache-entries.go (1103 lines)

#![warn(unused_must_use)]

mod constants;
mod listing_set;
mod meta_cache_entry;
mod match_side;
mod merge_entry;
mod meta_cache_entries;
mod metadata_resolution_params;
mod resolve_scan;
mod meta_cache_entries_sorted;
mod list_scope;
mod object_listing;
mod resolver;
mod terminal_err;
mod merge_streams;
mod merge_hooks;
mod merge_plan;
mod duplicate_versions;
mod merger;
mod merger_merge;

#[cfg(test)]
#[path = "metadata_entries_tests.rs"]
mod metadata_entries_tests;
#[cfg(test)]
#[path = "listing_merge_tests.rs"]
mod listing_merge_tests;

pub use listing_set::ListingSet;
pub use meta_cache_entry::MetaCacheEntry;
pub use match_side::MatchSide;
pub use merge_entry::merge_entry_channels_with_resolver;
pub use meta_cache_entries::MetaCacheEntries;
pub use metadata_resolution_params::MetadataResolutionParams;
pub use meta_cache_entries_sorted::MetaCacheEntriesSorted;
pub use list_scope::ListScope;
pub use merge_streams::MergeStreams;
pub use merge_hooks::MergeHooks;

