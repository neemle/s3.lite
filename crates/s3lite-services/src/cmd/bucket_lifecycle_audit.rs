//! PORT OF go-src/cmd/bucket-lifecycle-audit.go (93 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::bucket::lifecycle;

pub use s3lite_types::reloc::ilm::{lcEventSrc, lcEventSrc_None, lcEventSrc_Heal, lcEventSrc_Scanner, lcEventSrc_Decom, lcEventSrc_Rebal, lcEventSrc_s3HeadObject, lcEventSrc_s3GetObject, lcEventSrc_s3ListObjects, lcEventSrc_s3PutObject, lcEventSrc_s3CopyObject, lcEventSrc_s3CompleteMultipartUpload, lcAuditEvent, newLifecycleAuditEvent, _lcEventSrc_name, _lcEventSrc_index};
