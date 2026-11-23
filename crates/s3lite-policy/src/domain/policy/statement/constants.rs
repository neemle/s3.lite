use crate::domain::policy::condition;
use crate::domain::policy::action::{
    IAM_ACTION_CONDITION_KEY_MAP, STSAction, TableAction, VectorsAction, admin_action_keys,
    is_sensitive_bucket_mutation, kms_action_is_valid, sts_action_keys, table_action_keys,
    vectors_action_keys,
};
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::policy::Args;
use crate::domain::policy::resource::{ResourceSet, is_table_resource_string};
use crate::domain::policy::types::{ALLOW, Action, AdminAction, Effect, ID, errorf};
use crate::prelude::Result;
use std::sync::LazyLock;

/// legacyBucketResourceMatch, when true, restores the historical behavior in which a bucket-level request (empty
/// object name) is matched against policy resources as "bucket/", so an object-only pattern such as
/// "arn:aws:s3:::bucket/*" also matches bucket-level actions. It is read once from
/// S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH=on.
pub(super) static LEGACY_BUCKET_RESOURCE_MATCH: LazyLock<bool> =
    LazyLock::new(|| s3lite_kernel::pkg::envname::var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH").is_some_and(|mode| mode == "on"));
