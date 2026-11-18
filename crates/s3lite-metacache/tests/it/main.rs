//! Integration tests of s3lite-metacache: public contract only (`s3lite_metacache::{cmd, env, peer}`), in-memory
//! doubles for the environment hook and the remote peer, no disks and no network.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod cache;
mod codecs;
mod common;
mod drives;
mod entries;
mod host_hooks;
mod listing;
mod markers;
mod merge;
mod options;
mod raw;
mod reader_faults;
mod reader_filter;
mod stream;
mod writer_faults;
