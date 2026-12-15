//! Integration tests of s3lite-admin-types: public contract only (`s3lite_admin_types::*`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod collectors;
mod dto_roundtrip;
mod edge_cases;
mod heal_users;
mod helpers;
mod metrics;
mod msgp;
mod newtypes;
mod refusals;
mod small_logic;
mod sr_json_diff;
