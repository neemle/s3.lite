//! PORT OF go-src/cmd/iam-revision-index.go (220 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::auth;

pub use s3lite_types::reloc::iam::{iamParentRevision, iamRevisionIndex, iamRevisionIndexState};

pub use s3lite_types::reloc::iam::iamMappingParentPath;

// iamRevisionIndex::parentRevision lives next to the type (s3lite-types reloc::iam).
