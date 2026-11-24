//! The object layer of a node of two pools, driven through a scenario once for each drive call of one kind, with that call
//! failing: every error arm behind a drive operation of the pool, set, listing and healing code is taken once.
#[allow(dead_code, unused_imports)]
#[path = "../pools_gaps/fixture.rs"]
mod fixture;
mod scenarios;
mod states;
mod layouts;
mod cache_listing;
mod outages;
mod locked;
mod cache_blips;
#[allow(dead_code, unused_imports)]
#[path = "../pools_gaps/warm.rs"]
mod warm;
mod tiered;
mod options_matrix;
mod listing_matrix;
mod heal_matrix;
mod copy_matrix;
