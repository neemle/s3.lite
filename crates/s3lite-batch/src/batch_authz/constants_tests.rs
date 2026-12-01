//! The condition keys a batch job always provides to an authorization plugin and the ones it may provide.
#![warn(unused_must_use)]
use super::*;
use crate::pkg::policy::condition;

#[test]
fn a_batch_job_provides_the_identity_time_version_and_tag_keys_of_a_request() {
    for key in [
        condition::AWS_CURRENT_TIME, condition::AWS_EPOCH_TIME, condition::AWS_PRINCIPAL_TYPE, condition::AWS_USER_ID,
        condition::AWS_USERNAME, condition::AWS_GROUPS, condition::S3_VERSION_ID, condition::EXISTING_OBJECT_TAG,
    ] {
        assert!(BATCH_SERVER_CONDITION_KEYS.contains_key(&key.to_key().string()), "{} is always provided by a job", key);
    }
    assert_eq!(BATCH_SERVER_CONDITION_KEYS.len(), 8, "a job provides nothing beyond the keys of the walk itself");
    assert_eq!(BATCH_AUTHZ_MARKER, "batch-job", "the marker a request cannot set for itself");
}

#[test]
fn a_job_may_supply_only_the_request_keys_it_can_know() {
    for key in [
        condition::S3_PREFIX, condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION, condition::S3_X_AMZ_SERVER_SIDE_ENCRYPTION_AWS_KMS_KEY_ID,
        condition::S3_OBJECT_LOCK_MODE, condition::S3_OBJECT_LOCK_RETAIN_UNTIL_DATE, condition::S3_OBJECT_LOCK_LEGAL_HOLD,
        condition::REQUEST_OBJECT_TAG_KEYS,
    ] {
        assert_eq!(BATCH_REQUEST_CONDITION_KEYS.get(&key.name()), Some(&key), "{} is supplied under its condition-value name", key);
    }
    assert_eq!(BATCH_REQUEST_CONDITION_KEYS.len(), 7, "every other request key is context the job does not have");
}