//! Integration tests of s3lite-ports: public contract only (`crate::{ports, cmd}`), in-memory test doubles of the
//! port traits (`common`), no root crate.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
pub(crate) mod common;
pub(crate) mod object_safety;
pub(crate) mod helpers;
pub(crate) mod object_options;
pub(crate) mod object_layer;
pub(crate) mod warm_backend;
pub(crate) mod codecs;
pub(crate) mod healing_tracker;
pub(crate) mod iam_cache;
pub(crate) mod iam_groups;
pub(crate) mod local_drives;
pub(crate) mod hub_facts;
pub(crate) mod locking;
