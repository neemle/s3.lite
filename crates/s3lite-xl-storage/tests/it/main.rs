//! Integration tests of s3lite-xl-storage: public contract only (`s3lite_xl_storage::{cmd, env}` and the `StorageAPI`
//! port), real drives on temporary directories, no root crate. The drives are opened with an installed test environment
//! (`common`), which records the engine hooks the drive calls.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod bitrot;
mod common;
mod diskid;
mod environment;
mod files;
mod healing;
mod hostile;
mod oshelpers;
mod purged_markers;
mod versions;
mod volumes;
