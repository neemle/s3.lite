use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use crate::golden_common::{TempDir, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};

/// An optional KMS used to decrypt the IAM and config files of an encrypted volume.
pub(super) type KmsRef<'a> = Option<&'a s3lite_api::internal::kms::KMS>;
