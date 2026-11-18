//! Integration tests of s3lite-erasure (phase 1: coding, bitrot, quorum metadata, format.json): public contract only
//! (`s3lite_erasure::{cmd, env}` and the ports), real drives of `s3lite-xl-storage` on temporary directories, no root
//! crate.
mod bitrot;
mod coding;
mod common;
mod format;
mod healing;
mod local_drives;
mod metadata;
mod pipeline;
mod quorum;
mod shards;
