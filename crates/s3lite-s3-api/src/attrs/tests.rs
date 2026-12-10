//! GetObjectAttributes: the actions a request is authorized for, how the stored part sizes relate to the uploaded bytes,
//! and how a stored part becomes the part the answer reports.
use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::S3;
use std::sync::Arc;

mod attribute_reads;
mod attribute_disclosure;
use attribute_reads::*;
