//! Integration tests of s3lite-admin-types: public contract only (`crate::*`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
pub(crate) mod collectors;
pub(crate) mod dto_roundtrip;
pub(crate) mod edge_cases;
pub(crate) mod heal_users;
pub(crate) mod helpers;
pub(crate) mod metrics;
pub(crate) mod msgp;
pub(crate) mod newtypes;
pub(crate) mod small_logic;
pub(crate) mod sr_json_diff;
