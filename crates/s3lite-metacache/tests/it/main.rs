//! Integration tests of s3lite-metacache: public contract only (`s3lite_metacache::{cmd, env, peer}`), in-memory
//! doubles for the environment hook and the remote peer, no disks and no network.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod cache;
mod codecs;
mod common;
mod entries;
mod env_hooks;
mod listing;
mod markers;
mod merge;
mod options;
mod reader_filter;
mod stream;
