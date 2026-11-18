//! Integration tests of s3lite-xl-storage: public contract only (`s3lite_xl_storage::{cmd, env}` and the `StorageAPI`
//! port), real drives on temporary directories, no root crate. The drives are opened with an installed test environment
//! (`common`), which records the engine hooks the drive calls.
mod bitrot;
mod common;
mod decorator;
mod diskid;
mod environment;
mod files;
mod healing;
mod hostile;
mod legacy;
mod oshelpers;
mod purged_markers;
mod renames;
mod versions;
mod volumes;
