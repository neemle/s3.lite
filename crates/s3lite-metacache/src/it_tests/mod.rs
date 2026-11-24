//! Integration tests of s3lite-metacache: public contract only (`crate::{cmd, env, peer}`), in-memory
//! doubles for the environment hook and the remote peer, no disks and no network.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
pub(crate) mod cache;
pub(crate) mod codecs;
pub(crate) mod common;
pub(crate) mod drives;
pub(crate) mod entries;
pub(crate) mod host_hooks;
pub(crate) mod listing;
pub(crate) mod markers;
pub(crate) mod merge;
pub(crate) mod options;
pub(crate) mod raw;
pub(crate) mod reader_faults;
pub(crate) mod reader_filter;
pub(crate) mod stream;
pub(crate) mod writer_faults;
