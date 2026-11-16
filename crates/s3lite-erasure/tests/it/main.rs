//! Integration tests of s3lite-erasure (phase 1: coding, bitrot, quorum metadata, format.json): public contract only
//! (`s3lite_erasure::{cmd, env}` and the ports), real drives of `s3lite-xl-storage` on temporary directories, no root
//! crate.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod bitrot;
mod coding;
mod common;
mod format;
mod local_drives;
mod pipeline;
mod quorum;
