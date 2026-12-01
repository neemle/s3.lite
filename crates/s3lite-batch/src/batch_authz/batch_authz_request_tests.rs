//! The condition keys a batch job answers for itself, and the ones only a request has.
#![warn(unused_must_use)]
use super::*;

#[test]
fn a_job_supplies_the_keys_of_its_identity_and_of_the_version_it_acts_on() {
    let supplied = BatchAuthzRequest { bucket: "photos".to_string(), ..Default::default() }.supplied_condition_keys();
    for key in [condition::AWS_CURRENT_TIME, condition::AWS_EPOCH_TIME, condition::AWS_PRINCIPAL_TYPE, condition::AWS_USER_ID, condition::AWS_USERNAME, condition::AWS_GROUPS, condition::S3_VERSION_ID, condition::EXISTING_OBJECT_TAG] {
        assert!(supplied.contains_key(&key.to_key().string()), "{} is there for every job", key.string());
    }
    assert!(!supplied.contains_key(&condition::S3_PREFIX.to_key().string()), "a listing prefix is a value the job must give itself");
}

#[test]
fn a_job_that_never_read_the_version_it_acts_on_has_no_stored_tags() {
    let supplied = BatchAuthzRequest { bucket: "photos".to_string(), tags_unknown: true, ..Default::default() }.supplied_condition_keys();
    assert!(!supplied.contains_key(&condition::EXISTING_OBJECT_TAG.to_key().string()), "the tags of a version nobody read are a key with no value behind it");
    assert!(supplied.contains_key(&condition::S3_VERSION_ID.to_key().string()), "the version the job addresses is still its own");
}

#[test]
fn a_value_the_job_supplies_marks_its_condition_key_as_answered() {
    let values = HashMap::from([(condition::S3_PREFIX.name(), vec!["a/".to_string()]), (condition::S3_OBJECT_LOCK_MODE.name(), vec!["COMPLIANCE".to_string()])]);
    let supplied = BatchAuthzRequest { bucket: "photos".to_string(), values, ..Default::default() }.supplied_condition_keys();
    assert!(supplied.contains_key(&condition::S3_PREFIX.to_key().string()));
    assert!(supplied.contains_key(&condition::S3_OBJECT_LOCK_MODE.to_key().string()));
}

#[test]
fn every_tag_a_job_writes_answers_the_one_request_tag_key() {
    let values = HashMap::from([
        (format!("{}/env", condition::REQUEST_OBJECT_TAG.name()), vec!["test".to_string()]),
        (format!("{}/team", condition::REQUEST_OBJECT_TAG.name()), vec!["ops".to_string()]),
    ]);
    let supplied = BatchAuthzRequest { values, ..Default::default() }.supplied_condition_keys();
    assert!(supplied.contains_key(&condition::REQUEST_OBJECT_TAG.to_key().string()), "the tags of the write are one key, not one per tag");
}

#[test]
fn the_tag_keys_a_job_lists_are_answered_by_their_own_name() {
    let values = HashMap::from([(condition::REQUEST_OBJECT_TAG_KEYS.name(), vec!["env".to_string()])]);
    let supplied = BatchAuthzRequest { values, ..Default::default() }.supplied_condition_keys();
    assert!(supplied.contains_key(&condition::REQUEST_OBJECT_TAG_KEYS.to_key().string()));
}

#[test]
fn a_value_that_is_no_condition_key_supplies_nothing() {
    let values = HashMap::from([("s3:nonsense".to_string(), vec!["x".to_string()]), ("nonsense-key".to_string(), vec!["a/".to_string()])]);
    let supplied = BatchAuthzRequest { values, ..Default::default() }.supplied_condition_keys();
    assert!(!supplied.contains_key("s3:nonsense"), "an unknown name is not a condition key");
    assert_eq!(supplied.len(), BATCH_SERVER_CONDITION_KEYS.len(), "only the keys of the job itself are left");
}