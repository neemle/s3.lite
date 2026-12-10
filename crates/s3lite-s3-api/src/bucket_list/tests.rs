use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::s3::Adapter;
use http::Method;
use s3lite_services::cmd::{iam_system, new_iam_handle};
use s3lite_services::internal::auth::{self, Credentials};
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{new_mapped_policy, new_policy_doc, new_user_identity};
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

mod bucket_listing;
mod restricted_listing;
use bucket_listing::*;
