//! The paging limits of ListParts, the sizes and ETags of the parts and the shaping of both listings.
use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::{Duration, SystemTime};

mod parts_listing;
mod uploads_listing;
use parts_listing::*;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use s3lite_types::cmd::{ListMultipartsInfo, ListPartsInfo, MultipartInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_UPLOADS, ERR_INVALID_PART_NUMBER_MARKER};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::S3ErrorCode;
use std::sync::Arc;
