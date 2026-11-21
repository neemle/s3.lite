//! Gaps of the healing of linked sites that `tests/site` leaves: the deletions of IAM entities that a site replays to its
//! peer, and the paths of the healing of a bucket (lock, purge, a peer that refuses). The sites are those of `tests/site`.
#![recursion_limit = "512"]
#[path = "../site/fixture.rs"]
#[allow(dead_code, unused_imports, reason = "the fixture of tests/site, of which only a part is used here")]
mod fixture;
#[path = "../site/heal_support.rs"]
mod heal_support;
mod bucket_heal;
mod iam_deletions;
