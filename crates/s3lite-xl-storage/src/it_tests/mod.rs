//! Integration tests of s3lite-xl-storage: public contract only (`crate::{cmd, env}` and the `StorageAPI`
//! port), real drives on temporary directories, no root crate. The drives are opened with an installed test environment
//! (`common`), which records the engine hooks the drive calls.
pub(crate) mod bitrot;
pub(crate) mod checks;
pub(crate) mod common;
pub(crate) mod decorator;
pub(crate) mod diskid;
pub(crate) mod edges;
pub(crate) mod environment;
pub(crate) mod files;
pub(crate) mod healing;
pub(crate) mod hostile;
pub(crate) mod lifecycle;
pub(crate) mod legacy;
pub(crate) mod oshelpers;
pub(crate) mod oslayer;
pub(crate) mod paths;
pub(crate) mod purged_markers;
pub(crate) mod renames;
pub(crate) mod versions;
pub(crate) mod volumes;
