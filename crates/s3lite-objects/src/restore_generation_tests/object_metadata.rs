use std::sync::atomic::{AtomicUsize, Ordering};

use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_types::reloc::xl_consts::ReadOptions;

use super::*;

mod version_metadata_tests;
mod update_metadata_tests;
