//! The authorization actions of the bucket configuration operations. The old handlers authorized with the action of
//! the operation on the bucket (no object); deleting a lifecycle, encryption or replication configuration needs the
//! action that puts it.
use s3lite_services::pkg::policy::{self, Action};

pub(crate) fn action_of(op: &str) -> Option<Action> {
    Some(match op {
        "PutBucketPolicy" => policy::PutBucketPolicyAction,
        "GetBucketPolicy" => policy::GetBucketPolicyAction,
        "DeleteBucketPolicy" => policy::DeleteBucketPolicyAction,
        "GetBucketPolicyStatus" => policy::GetBucketPolicyStatusAction,
        "PutBucketLifecycleConfiguration" | "DeleteBucketLifecycle" => policy::PutBucketLifecycleAction,
        "GetBucketLifecycleConfiguration" => policy::GetBucketLifecycleAction,
        "PutBucketEncryption" | "DeleteBucketEncryption" => policy::PutBucketEncryptionAction,
        "GetBucketEncryption" => policy::GetBucketEncryptionAction,
        "PutObjectLockConfiguration" => policy::PutBucketObjectLockConfigurationAction,
        "GetObjectLockConfiguration" => policy::GetBucketObjectLockConfigurationAction,
        "PutBucketReplication" | "DeleteBucketReplication" => policy::PutReplicationConfigurationAction,
        "GetBucketReplication" => policy::GetReplicationConfigurationAction,
        "PutBucketNotificationConfiguration" => policy::PutBucketNotificationAction,
        "GetBucketNotificationConfiguration" => policy::GetBucketNotificationAction,
        "PutBucketCors" => policy::PutBucketCorsAction,
        "GetBucketCors" => policy::GetBucketCorsAction,
        "DeleteBucketCors" => policy::DeleteBucketCorsAction,
        _ => return None,
    })
}
