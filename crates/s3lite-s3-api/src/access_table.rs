//! The tables of the access hook: the plain policy action an operation is authorized with before it runs (the action the
//! old handler passed to `checkRequestAuthTypeWith` as its first step), and the API name the logs and statistics know the
//! operation by. An operation that authorizes inside, at the point its old handler did (existing tags, request tags,
//! versioned actions, per-object checks of a batch, several actions ...), is not listed here but in `SELF_AUTHORIZING`.
use s3lite_services::pkg::policy::{self, Action};

/// Operation (the s3s name) and an action that allows it; an operation listed more than once is allowed by any of its actions.
pub(crate) const PLAIN_ACTIONS: &[(&str, Action)] = &[
    ("CreateBucket", policy::CREATE_BUCKET_ACTION),
    ("DeleteBucket", policy::DELETE_BUCKET_ACTION),
    ("HeadBucket", policy::HEAD_BUCKET_ACTION),
    ("HeadBucket", policy::LIST_BUCKET_ACTION),
    ("ListObjects", policy::LIST_BUCKET_ACTION),
    ("ListObjectsV2", policy::LIST_BUCKET_ACTION),
    ("ListObjectVersions", policy::LIST_BUCKET_VERSIONS_ACTION),
    ("ListMultipartUploads", policy::LIST_BUCKET_MULTIPART_UPLOADS_ACTION),
    ("ListParts", policy::LIST_MULTIPART_UPLOAD_PARTS_ACTION),
    ("GetBucketLocation", policy::GET_BUCKET_LOCATION_ACTION),
    ("GetBucketPolicy", policy::GET_BUCKET_POLICY_ACTION),
    ("PutBucketPolicy", policy::PUT_BUCKET_POLICY_ACTION),
    ("DeleteBucketPolicy", policy::DELETE_BUCKET_POLICY_ACTION),
    ("GetBucketPolicyStatus", policy::GET_BUCKET_POLICY_STATUS_ACTION),
    ("GetBucketLifecycleConfiguration", policy::GET_BUCKET_LIFECYCLE_ACTION),
    ("PutBucketLifecycleConfiguration", policy::PUT_BUCKET_LIFECYCLE_ACTION),
    ("DeleteBucketLifecycle", policy::PUT_BUCKET_LIFECYCLE_ACTION),
    ("GetBucketEncryption", policy::GET_BUCKET_ENCRYPTION_ACTION),
    ("PutBucketEncryption", policy::PUT_BUCKET_ENCRYPTION_ACTION),
    ("DeleteBucketEncryption", policy::PUT_BUCKET_ENCRYPTION_ACTION),
    ("GetObjectLockConfiguration", policy::GET_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION),
    ("PutObjectLockConfiguration", policy::PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION),
    ("GetBucketReplication", policy::GET_REPLICATION_CONFIGURATION_ACTION),
    ("PutBucketReplication", policy::PUT_REPLICATION_CONFIGURATION_ACTION),
    ("DeleteBucketReplication", policy::PUT_REPLICATION_CONFIGURATION_ACTION),
    ("GetBucketVersioning", policy::GET_BUCKET_VERSIONING_ACTION),
    ("PutBucketVersioning", policy::PUT_BUCKET_VERSIONING_ACTION),
    ("GetBucketNotificationConfiguration", policy::GET_BUCKET_NOTIFICATION_ACTION),
    ("PutBucketNotificationConfiguration", policy::PUT_BUCKET_NOTIFICATION_ACTION),
    ("GetBucketTagging", policy::GET_BUCKET_TAGGING_ACTION),
    ("DeleteBucketTagging", policy::PUT_BUCKET_TAGGING_ACTION),
    ("GetBucketCors", policy::GET_BUCKET_CORS_ACTION),
    ("PutBucketCors", policy::PUT_BUCKET_CORS_ACTION),
    ("DeleteBucketCors", policy::DELETE_BUCKET_CORS_ACTION),
    // the dummy calls (ACL, website, accelerate, request payment, logging) need the bucket policy permissions
    ("GetBucketAcl", policy::GET_BUCKET_POLICY_ACTION),
    ("PutBucketAcl", policy::PUT_BUCKET_POLICY_ACTION),
    ("GetBucketWebsite", policy::GET_BUCKET_POLICY_ACTION),
    ("DeleteBucketWebsite", policy::PUT_BUCKET_POLICY_ACTION),
    ("GetBucketAccelerateConfiguration", policy::GET_BUCKET_POLICY_ACTION),
    ("GetBucketRequestPayment", policy::GET_BUCKET_POLICY_ACTION),
    ("GetBucketLogging", policy::GET_BUCKET_POLICY_ACTION),
    ("PutObject", policy::PUT_OBJECT_ACTION),
    ("UploadPart", policy::PUT_OBJECT_ACTION),
    ("UploadPartCopy", policy::PUT_OBJECT_ACTION),
    ("CompleteMultipartUpload", policy::PUT_OBJECT_ACTION),
    ("AbortMultipartUpload", policy::ABORT_MULTIPART_UPLOAD_ACTION),
    ("RestoreObject", policy::RESTORE_OBJECT_ACTION),
    ("GetObjectRetention", policy::GET_OBJECT_RETENTION_ACTION),
    ("GetObjectLegalHold", policy::GET_OBJECT_LEGAL_HOLD_ACTION),
    ("PutObjectLegalHold", policy::PUT_OBJECT_LEGAL_HOLD_ACTION),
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
        assert_eq!(actions_of("HeadBucket"), vec![policy::HEAD_BUCKET_ACTION, policy::LIST_BUCKET_ACTION]);
        assert_eq!(actions_of("GetBucketLocation"), vec![policy::GET_BUCKET_LOCATION_ACTION]);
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
            assert!(!PLAIN_ACTIONS[i + 1..].iter().any(|(other_operation, other_action)| other_operation == op && other_action == action), "{op} twice with one action");
        }
    }
}
