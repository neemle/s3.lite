//! Gaps of the data scanner, the heal of a drive, the MRF queue and the key rotation: what the scanner chooses for an
//! object (lifecycle action, heal, replication), what it reports, what a queued partial write heals, and what a rotation
//! of keys leaves. Every test builds a real node (`s3lite_testkit::services_server::TestServer`).
#![recursion_limit = "512"]
mod prelude;
mod support;

mod drive_heal;
mod drive_heal_gaps;
mod expiry_workers;
mod lifecycle_actions;
mod mrf_queue;
mod rotate_gaps;
mod scan_cycle;
mod scan_heal;
mod trace_gaps;
