//! The tables of the access hook: the plain policy action an operation is authorized with before it runs (the action the
//! old handler passed to `checkRequestAuthTypeWith` as its first step), and the API name the logs and statistics know the
//! operation by. An operation that authorizes inside, at the point its old handler did (existing tags, request tags,
//! versioned actions, per-object checks of a batch, several actions ...), is not listed here but in `SELF_AUTHORIZING`.
use s3lite_services::pkg::policy::{self, Action};

/// Operation (the s3s name) and an action that allows it; an operation listed more than once is allowed by any of its actions.
pub(crate) const PLAIN_ACTIONS: &[(&str, Action)] = &[
    ("CreateBucket", policy::CreateBucketAction),
    ("DeleteBucket", policy::DeleteBucketAction),
    ("HeadBucket", policy::HeadBucketAction),
    ("HeadBucket", policy::ListBucketAction),
    ("ListObjects", policy::ListBucketAction),
    ("ListObjectsV2", policy::ListBucketAction),
    ("ListObjectVersions", policy::ListBucketVersionsAction),
    ("ListMultipartUploads", policy::ListBucketMultipartUploadsAction),
    ("ListParts", policy::ListMultipartUploadPartsAction),
    ("GetBucketLocation", policy::GetBucketLocationAction),
    ("GetBucketPolicy", policy::GetBucketPolicyAction),
    ("PutBucketPolicy", policy::PutBucketPolicyAction),
    ("DeleteBucketPolicy", policy::DeleteBucketPolicyAction),
    ("GetBucketPolicyStatus", policy::GetBucketPolicyStatusAction),
    ("GetBucketLifecycleConfiguration", policy::GetBucketLifecycleAction),
    ("PutBucketLifecycleConfiguration", policy::PutBucketLifecycleAction),
    ("DeleteBucketLifecycle", policy::PutBucketLifecycleAction),
    ("GetBucketEncryption", policy::GetBucketEncryptionAction),
    ("PutBucketEncryption", policy::PutBucketEncryptionAction),
    ("DeleteBucketEncryption", policy::PutBucketEncryptionAction),
    ("GetObjectLockConfiguration", policy::GetBucketObjectLockConfigurationAction),
    ("PutObjectLockConfiguration", policy::PutBucketObjectLockConfigurationAction),
    ("GetBucketReplication", policy::GetReplicationConfigurationAction),
    ("PutBucketReplication", policy::PutReplicationConfigurationAction),
    ("DeleteBucketReplication", policy::PutReplicationConfigurationAction),
    ("GetBucketVersioning", policy::GetBucketVersioningAction),
    ("PutBucketVersioning", policy::PutBucketVersioningAction),
    ("GetBucketNotificationConfiguration", policy::GetBucketNotificationAction),
    ("PutBucketNotificationConfiguration", policy::PutBucketNotificationAction),
    ("GetBucketTagging", policy::GetBucketTaggingAction),
    ("DeleteBucketTagging", policy::PutBucketTaggingAction),
    ("GetBucketCors", policy::GetBucketCorsAction),
    ("PutBucketCors", policy::PutBucketCorsAction),
    ("DeleteBucketCors", policy::DeleteBucketCorsAction),
    // the dummy calls (ACL, website, accelerate, request payment, logging) need the bucket policy permissions
    ("GetBucketAcl", policy::GetBucketPolicyAction),
    ("PutBucketAcl", policy::PutBucketPolicyAction),
    ("GetBucketWebsite", policy::GetBucketPolicyAction),
    ("DeleteBucketWebsite", policy::PutBucketPolicyAction),
    ("GetBucketAccelerateConfiguration", policy::GetBucketPolicyAction),
    ("GetBucketRequestPayment", policy::GetBucketPolicyAction),
    ("GetBucketLogging", policy::GetBucketPolicyAction),
    ("PutObject", policy::PutObjectAction),
    ("UploadPart", policy::PutObjectAction),
    ("UploadPartCopy", policy::PutObjectAction),
    ("CompleteMultipartUpload", policy::PutObjectAction),
    ("AbortMultipartUpload", policy::AbortMultipartUploadAction),
    ("RestoreObject", policy::RestoreObjectAction),
    ("GetObjectRetention", policy::GetObjectRetentionAction),
    ("GetObjectLegalHold", policy::GetObjectLegalHoldAction),
    ("PutObjectLegalHold", policy::PutObjectLegalHoldAction),
];

/// The s3s operation name and the name of the old handler where the two differ.
pub(crate) const API_NAMES: &[(&str, &str)] = &[
    ("CreateBucket", "PutBucket"),
    ("CreateMultipartUpload", "NewMultipartUpload"),
    ("UploadPart", "PutObjectPart"),
    ("UploadPartCopy", "CopyObjectPart"),
    ("ListParts", "ListObjectParts"),
    ("ListObjects", "ListObjectsV1"),
    ("DeleteObjects", "DeleteMultipleObjects"),
    ("RestoreObject", "PostRestoreObject"),
    ("PostObject", "PostPolicyBucket"),
    ("GetObjectAcl", "GetObjectACL"),
    ("PutObjectAcl", "PutObjectACL"),
    ("GetBucketAcl", "GetBucketACL"),
    ("PutBucketAcl", "PutBucketACL"),
    ("GetObjectLockConfiguration", "GetBucketObjectLockConfig"),
    ("PutObjectLockConfiguration", "PutBucketObjectLockConfig"),
    ("GetBucketReplication", "GetBucketReplicationConfig"),
    ("PutBucketReplication", "PutBucketReplicationConfig"),
    ("DeleteBucketReplication", "DeleteBucketReplicationConfig"),
    ("GetBucketNotificationConfiguration", "GetBucketNotification"),
    ("PutBucketNotificationConfiguration", "PutBucketNotification"),
    ("GetBucketLifecycleConfiguration", "GetBucketLifecycle"),
    ("PutBucketLifecycleConfiguration", "PutBucketLifecycle"),
    ("GetBucketAccelerateConfiguration", "GetBucketAccelerate"),
];

/// The name the request log, the audit log and the API statistics know the operation by.
pub(crate) fn api_name(op: &str) -> &str {
    API_NAMES.iter().find(|(s3s, _)| *s3s == op).map_or(op, |(_, old)| old)
}

/// The actions any of which allows the operation (none: the operation is not served through the plain table).
pub(crate) fn actions_of(op: &str) -> Vec<Action> {
    PLAIN_ACTIONS.iter().filter(|(name, _)| *name == op).map(|(_, action)| *action).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_bucket_is_allowed_by_either_action() {
        assert_eq!(actions_of("HeadBucket"), vec![policy::HeadBucketAction, policy::ListBucketAction]);
        assert_eq!(actions_of("GetBucketLocation"), vec![policy::GetBucketLocationAction]);
    }

    #[test]
    fn an_operation_that_authorizes_inside_has_no_plain_action() {
        for op in ["GetObject", "HeadObject", "CopyObject", "DeleteObject", "DeleteObjects", "PutObjectTagging", "PutBucketTagging", "ListBuckets", "NoSuchOperation"] {
            assert!(actions_of(op).is_empty(), "{op}");
        }
    }

    #[test]
    fn the_api_names_are_the_ones_of_the_old_handlers() {
        assert_eq!(api_name("CreateBucket"), "PutBucket");
        assert_eq!(api_name("UploadPart"), "PutObjectPart");
        assert_eq!(api_name("GetObject"), "GetObject");
    }

    #[test]
    fn every_name_in_the_tables_is_listed_once_per_action() {
        for (i, (op, action)) in PLAIN_ACTIONS.iter().enumerate() {
            assert!(!PLAIN_ACTIONS[i + 1..].iter().any(|(o, a)| o == op && a == action), "{op} twice with one action");
        }
    }
}
