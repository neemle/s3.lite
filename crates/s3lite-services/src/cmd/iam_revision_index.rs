//! PORT OF go-src/cmd/iam-revision-index.go (220 lines)
#![warn(unused_must_use)]

pub use s3lite_types::reloc::iam::{IamParentRevision, IamRevisionIndex, IamRevisionIndexState};

pub use s3lite_types::reloc::iam::iam_mapping_parent_path;

// iamRevisionIndex::parentRevision lives next to the type (s3lite-types reloc::iam).
