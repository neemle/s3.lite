//! PORT OF go-src/cmd/iam-revision-index.go (220 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::auth;
use crate::vendor::time;

pub use s3lite_types::reloc::iam::{iamParentRevision, iamRevisionIndex, iamRevisionIndexState};

pub use s3lite_types::reloc::iam::iamMappingParentPath;

// iamRevisionIndex::parentRevision lives next to the type (s3lite-types reloc::iam).
