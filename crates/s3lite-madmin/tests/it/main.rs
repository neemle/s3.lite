//! Integration tests of s3lite-madmin: public contract only (`s3lite_madmin::*`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod client;
mod collectors;
mod dto_roundtrip;
mod encrypt;
mod fake;
mod heal_users;
mod helpers;
mod metrics;
mod msgp;
mod newtypes;
mod panics;
mod small_logic;
mod sr_json_diff;
