use std::collections::HashMap;
use std::sync::LazyLock;
use crate::pkg::policy::condition;
use crate::batch_authz::batch_job_authz_error::BatchJobAuthzError;

pub(crate) const BATCH_JOB_SUBMITTER_VERSION: i64 = 1;

pub(crate) const BATCH_SUBMITTER_USER: &str = "user";

pub(crate) const BATCH_SUBMITTER_TEMPORARY: &str = "temporary";

pub(crate) const BATCH_SUBMITTER_SERVICE: &str = "service-account";

pub(crate) static ERR_BATCH_JOB_RESUBMIT: LazyLock<BatchJobAuthzError> = LazyLock::new(|| BatchJobAuthzError { reason: "the batch job does not record who submitted it; submit it again".to_string() });

pub(crate) static ERR_BATCH_JOB_CHANGED: LazyLock<BatchJobAuthzError> = LazyLock::new(|| BatchJobAuthzError { reason: "the credential that submitted the batch job has changed since submission; submit it again".to_string() });

pub(crate) static ERR_BATCH_JOB_INVALID: LazyLock<BatchJobAuthzError> = LazyLock::new(|| BatchJobAuthzError { reason: "the credential that submitted the batch job is no longer valid".to_string() });

// batchAuthzMarker marks the condition values of a batch job for an
// authorization plugin. Requests cannot set s3:authType.
pub const BATCH_AUTHZ_MARKER: &str = "batch-job";

// Condition keys a batch job always provides, as a request would: identity,
// time, the addressed version and the stored tags. Keys a request takes from
// itself are provided only when the job sets them (see batchAuthzRequest
// values); every other key is request context the job does not have.
pub static BATCH_SERVER_CONDITION_KEYS: LazyLock<HashMap<String, bool>> = LazyLock::new(|| {
    let mut keys = HashMap::new();
    keys.insert(condition::AWS_CURRENT_TIME.to_key().string(), true);
    keys.insert(condition::AWS_EPOCH_TIME.to_key().string(), true);
    keys.insert(condition::AWS_PRINCIPAL_TYPE.to_key().string(), true);
    keys.insert(condition::AWS_USER_ID.to_key().string(), true);
    keys.insert(condition::AWS_USERNAME.to_key().string(), true);
    keys.insert(condition::AWS_GROUPS.to_key().string(), true);
    keys.insert(condition::S3_VERSION_ID.to_key().string(), true);
    keys.insert(condition::EXISTING_OBJECT_TAG.to_key().string(), true);
    keys
});

// Request keys a job may supply, by the name they have in condition values.
pub(crate) static BATCH_REQUEST_CONDITION_KEYS: LazyLock<HashMap<String, condition::KeyName>> = LazyLock::new(|| {
    let mut keys = HashMap::new();
    keys.insert(condition::S3_PREFIX.name(), condition::S3_PREFIX);
    keys.insert(condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION.name(), condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION);
    keys.insert(condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION_AWS_KMS_KEY_ID.name(), condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION_AWS_KMS_KEY_ID);
    keys.insert(condition::S3_OBJECT_LOCK_MODE.name(), condition::S3_OBJECT_LOCK_MODE);
    keys.insert(condition::S3_OBJECT_LOCK_RETAIN_UNTIL_DATE.name(), condition::S3_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    keys.insert(condition::S3_OBJECT_LOCK_LEGAL_HOLD.name(), condition::S3_OBJECT_LOCK_LEGAL_HOLD);
    keys.insert(condition::REQUEST_OBJECT_TAG_KEYS.name(), condition::REQUEST_OBJECT_TAG_KEYS);
    keys
});

pub static ERR_BATCH_JOB_SECTIONS: LazyLock<BatchJobAuthzError> = LazyLock::new(|| BatchJobAuthzError { reason: "a batch job must define exactly one job type".to_string() });
#[cfg(test)]
#[path = "constants_tests.rs"]
mod constants_tests;
