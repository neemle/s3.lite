//! Integration tests of s3lite-erasure (phase 1: coding, bitrot, quorum metadata, format.json): public contract only
//! (`crate::{cmd, env}` and the ports), real drives of `s3lite-xl-storage` on temporary directories, no root
//! crate.
pub(crate) mod bitrot;
pub(crate) mod coding;
pub(crate) mod common;
pub(crate) mod format;
pub(crate) mod healing;
pub(crate) mod local_drives;
pub(crate) mod metadata;
pub(crate) mod pipeline;
pub(crate) mod quorum;
pub(crate) mod shards;
