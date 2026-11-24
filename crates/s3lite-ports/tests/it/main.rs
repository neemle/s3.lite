//! Integration tests of s3lite-ports: public contract only (`s3lite_ports::{ports, cmd}`), in-memory test doubles of the
//! port traits (`common`), no root crate.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod common;
mod object_safety;
mod helpers;
mod object_options;
mod object_layer;
mod warm_backend;
mod codecs;
mod healing_tracker;
mod iam_cache;
mod iam_groups;
mod local_drives;
mod hub_facts;
mod locking;
