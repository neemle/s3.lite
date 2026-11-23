//! The configuration files of a bucket that sites replicate: which files are ordered by source time, how a document is
//! validated and compared, and which of two states wins.
use s3lite_bucket_meta::bucket_metadata_replication::canonical_bucket_policy_json;
use s3lite_service_core::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_VERSIONING_CONFIG, BucketConfigFile, BucketConfigState, BucketMetadata,
    ENABLED_BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG, apply_bucket_config,
    bucket_config_payload, bucket_config_update_only, canonical_bucket_policy,
    compare_bucket_config_states, effective_bucket_versioning, is_replicated_bucket_config,
    local_bucket_config_updated_at, new_bucket_config_state, rebase_bucket_config_defaults,
    replicated_bucket_config,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use std::time::Duration;

fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

const POLICY: &str = r#"{"Version":"2012-10-17","ID":"policy-1","Statement":[
    {"Sid":"first","Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:PutObject","s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"s3:x-amz-server-side-encryption":["AES256","aws:kms"]}}},
    {"Effect":"Deny","Principal":"*","NotAction":["s3:ListBucket"],"NotResource":["arn:aws:s3:::b/secret"]}]}"#;

const POLICY_REORDERED: &str = r#"{"Version":"2012-10-17","ID":"policy-1","Statement":[
    {"Effect":"Deny","Principal":"*","NotAction":["s3:ListBucket"],"NotResource":["arn:aws:s3:::b/secret"]},
    {"Sid":"first","Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject","s3:PutObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"s3:x-amz-server-side-encryption":["aws:kms","AES256"]}}}]}"#;

const TAGGING: &str = r#"<Tagging><TagSet><Tag><Key>a</Key><Value>b</Value></Tag></TagSet></Tagging>"#;
const LOCK_ENABLED: &str = r#"<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#;
const VERSIONING_ENABLED: &str = r#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>"#;
const VERSIONING_SUSPENDED: &str = r#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Suspended</Status></VersioningConfiguration>"#;

#[test]
fn the_files_with_a_source_time_order_are_the_six_replicated_ones() {
    for file in [OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE] {
        assert!(is_replicated_bucket_config(file), "{file}");
        let mut metadata = BucketMetadata::default();
        let (data, at) = replicated_bucket_config(&mut metadata, file);
        assert!(data.is_some() && at.is_some(), "{file}");
    }
    for file in [BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_REPLICATION_CONFIG, "something-else"] {
        assert!(!is_replicated_bucket_config(file), "{file}");
        let mut metadata = BucketMetadata::default();
        let (data, at) = replicated_bucket_config(&mut metadata, file);
        assert!(data.is_none() && at.is_none(), "{file}");
    }
    assert!(bucket_config_update_only(BUCKET_VERSIONING_CONFIG) && bucket_config_update_only(OBJECT_LOCK_CONFIG));
    assert!(!bucket_config_update_only(BUCKET_POLICY_CONFIG));
}

#[test]
fn the_fields_a_file_names_are_the_ones_the_metadata_keeps_it_in() {
    let mut metadata = BucketMetadata::default();
    *replicated_bucket_config(&mut metadata, BUCKET_POLICY_CONFIG).0.unwrap() = b"policy".to_vec();
    *replicated_bucket_config(&mut metadata, BUCKET_POLICY_CONFIG).1.unwrap() = moment(1);
    *replicated_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG).0.unwrap() = b"tags".to_vec();
    *replicated_bucket_config(&mut metadata, BUCKET_SSE_CONFIG).0.unwrap() = b"sse".to_vec();
    *replicated_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE).0.unwrap() = b"quota".to_vec();
    *replicated_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG).0.unwrap() = b"versioning".to_vec();
    *replicated_bucket_config(&mut metadata, OBJECT_LOCK_CONFIG).0.unwrap() = b"lock".to_vec();
    assert_eq!(metadata.policy_config_json, b"policy");
    assert_eq!(metadata.policy_config_updated_at, moment(1));
    assert_eq!((metadata.tagging_config_xml.as_slice(), metadata.encryption_config_xml.as_slice(), metadata.quota_config_json.as_slice()), (&b"tags"[..], &b"sse"[..], &b"quota"[..]));
    assert_eq!((metadata.versioning_config_xml.as_slice(), metadata.object_lock_config_xml.as_slice()), (&b"versioning"[..], &b"lock"[..]));
}

#[test]
fn a_bucket_with_object_lock_always_keeps_versioning_enabled() {
    assert_eq!(effective_bucket_versioning(VERSIONING_SUSPENDED.as_bytes(), false), VERSIONING_SUSPENDED.as_bytes());
    assert_eq!(effective_bucket_versioning(VERSIONING_ENABLED.as_bytes(), true), VERSIONING_ENABLED.as_bytes());
    assert_eq!(effective_bucket_versioning(VERSIONING_SUSPENDED.as_bytes(), true), ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
    assert_eq!(effective_bucket_versioning(b"not xml", true), ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
    assert_eq!(effective_bucket_versioning(b"", true), ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
}

#[test]
fn json_is_put_in_a_canonical_form_with_arrays_sorted_and_scalars_kept() {
    assert_eq!(canonical_bucket_policy_json(b"  \n ").unwrap(), None);
    assert_eq!(canonical_bucket_policy_json(b" 12 ").unwrap(), Some(b"12".to_vec()));
    assert_eq!(canonical_bucket_policy_json(b"\"text\"").unwrap(), Some(b"\"text\"".to_vec()));
    assert_eq!(canonical_bucket_policy_json(b"null").unwrap(), Some(b"null".to_vec()));
    assert!(canonical_bucket_policy_json(b"nope").is_err());
    assert!(canonical_bucket_policy_json(b"{\"a\": ").is_err());
    assert!(canonical_bucket_policy_json(b"[1, ").is_err());
    let object = canonical_bucket_policy_json(br#"{"b": [3, 1, 2], "a": {"y": ["z", "x"], "x": null}, "big": 12345678901234567890}"#).unwrap().unwrap();
    assert_eq!(String::from_utf8(object).unwrap(), r#"{"a":{"x":null,"y":["x","z"]},"b":[1,2,3],"big":12345678901234567890}"#);
    let array = canonical_bucket_policy_json(br#"[{"b":1},{"a":2},"s",1]"#).unwrap().unwrap();
    assert_eq!(String::from_utf8(array).unwrap(), r#"["s",1,{"a":2},{"b":1}]"#);
}

#[test]
fn a_policy_has_the_same_canonical_form_whatever_the_order_of_its_sets() {
    let first = policy::parse_bucket_policy_config(POLICY.as_bytes(), "b").unwrap();
    let second = policy::parse_bucket_policy_config(POLICY_REORDERED.as_bytes(), "b").unwrap();
    let canonical = canonical_bucket_policy(&first).unwrap().unwrap();
    assert_eq!(canonical_bucket_policy(&second).unwrap().unwrap(), canonical);
    let text = String::from_utf8(canonical).unwrap();
    for part in ["\"ID\":\"policy-1\"", "\"Sid\":\"first\"", "\"NotAction\"", "\"NotResource\"", "\"Condition\"", "\"Resource\""] {
        assert!(text.contains(part), "{part} in {text}");
    }
    let blank = policy::BucketPolicy::default();
    assert!(canonical_bucket_policy(&blank).unwrap().is_none());
    let without_id = policy::parse_bucket_policy_config(&br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#[..], "b").unwrap();
    let text = String::from_utf8(canonical_bucket_policy(&without_id).unwrap().unwrap()).unwrap();
    assert!(!text.contains("\"ID\"") && !text.contains("\"Sid\"") && !text.contains("NotAction"), "{text}");
}

#[test]
fn a_document_is_validated_the_way_the_save_of_the_metadata_validates_it() {
    // an empty document is a deletion
    for file in [BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_TAGGING_CONFIG, BUCKET_SSE_CONFIG, OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG] {
        assert_eq!(bucket_config_payload("b", file, Vec::new(), false).unwrap(), (Vec::new(), Vec::new()), "{file}");
    }
    // policy: an explicit null is a tombstone, a blank policy is a deletion, a bad one is refused
    assert_eq!(bucket_config_payload("b", BUCKET_POLICY_CONFIG, b" null ".to_vec(), false).unwrap(), (Vec::new(), Vec::new()));
    let (data, key) = bucket_config_payload("b", BUCKET_POLICY_CONFIG, POLICY.as_bytes().to_vec(), false).unwrap();
    assert_eq!(data, POLICY.as_bytes());
    assert_eq!(key, bucket_config_payload("b", BUCKET_POLICY_CONFIG, POLICY_REORDERED.as_bytes().to_vec(), false).unwrap().1, "reordered sets share the comparison key");
    assert!(bucket_config_payload("b", BUCKET_POLICY_CONFIG, b"{broken".to_vec(), false).is_err());
    assert_eq!(bucket_config_payload("b", BUCKET_POLICY_CONFIG, br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec(), false).unwrap(), (Vec::new(), Vec::new()));
}

#[test]
fn a_quota_and_the_xml_documents_are_validated_the_way_the_save_of_the_metadata_validates_them() {
    // quota
    let (data, key) = bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":10,"quotatype":"hard"}"#.to_vec(), false).unwrap();
    assert!(!data.is_empty() && !key.is_empty());
    assert!(bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":10,"quotatype":"fifo"}"#.to_vec(), false).is_err());
    // the xml documents
    assert_eq!(bucket_config_payload("b", BUCKET_TAGGING_CONFIG, TAGGING.as_bytes().to_vec(), false).unwrap().0, TAGGING.as_bytes());
    assert!(bucket_config_payload("b", BUCKET_TAGGING_CONFIG, b"<Tagging>".to_vec(), false).is_err());
    assert!(bucket_config_payload("b", BUCKET_SSE_CONFIG, b"<x/>".to_vec(), false).is_err());
    assert_eq!(bucket_config_payload("b", OBJECT_LOCK_CONFIG, LOCK_ENABLED.as_bytes().to_vec(), false).unwrap().1, LOCK_ENABLED.as_bytes());
    assert!(bucket_config_payload("b", OBJECT_LOCK_CONFIG, b"<x/>".to_vec(), false).is_err());
}

#[test]
fn the_versioning_document_and_any_other_file_are_validated_the_way_the_save_of_the_metadata_validates_them() {
    // versioning of a bucket with object lock stays enabled; a suspended document of a bucket without lock stays as it is
    assert_eq!(bucket_config_payload("b", BUCKET_VERSIONING_CONFIG, VERSIONING_SUSPENDED.as_bytes().to_vec(), true).unwrap().0, ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
    assert_eq!(bucket_config_payload("b", BUCKET_VERSIONING_CONFIG, VERSIONING_SUSPENDED.as_bytes().to_vec(), false).unwrap().0, VERSIONING_SUSPENDED.as_bytes());
    assert!(bucket_config_payload("b", BUCKET_VERSIONING_CONFIG, b"junk".to_vec(), false).is_err());
    // any other file is kept as it came
    assert_eq!(bucket_config_payload("b", "other.xml", b"data".to_vec(), false).unwrap(), (b"data".to_vec(), b"data".to_vec()));
}

fn file(name: &str) -> BucketConfigFile<'_> {
    BucketConfigFile { bucket: "b", file: name, lock_enabled: false }
}

/// The state of a file of the bucket created at the moment 1000.
fn state(data: &[u8], at: Timestamp, name: &str) -> BucketConfigState {
    new_bucket_config_state(file(name), data.to_vec(), at, moment(1_000)).unwrap()
}

#[test]
fn a_state_is_valid_from_the_creation_of_the_bucket_and_real_when_it_came_after_it() {
    let created = moment(1_000);
    let after = state(b"data", moment(2_000), "other.xml");
    assert!(after.valid && after.real && after.candidate());
    assert_eq!(after.at, moment(2_000));

    // no source time: the creation of the bucket stands in, which is a baseline and not a change
    let baseline = state(b"data", Timestamp::zero(), "other.xml");
    assert_eq!(baseline.at, created);
    assert!(baseline.valid && !baseline.real && baseline.candidate(), "a baseline with content is a candidate");
    let empty_baseline = state(b"", Timestamp::zero(), "other.xml");
    assert!(!empty_baseline.candidate());
}

#[test]
fn a_state_is_not_valid_before_the_creation_of_the_bucket_and_a_deletion_is_not_always_a_change() {
    let created = moment(1_000);

    // before the bucket existed: not valid
    let early = state(b"data", moment(500), "other.xml");
    assert!(!early.valid && !early.real && !early.candidate());

    // a bucket without a known creation is never valid
    let unknown = new_bucket_config_state(file("other.xml"), b"data".to_vec(), moment(2_000), Timestamp::zero()).unwrap();
    assert!(!unknown.valid);

    // a deletion of versioning or object lock is no change
    let deletion = state(b"", moment(2_000), OBJECT_LOCK_CONFIG);
    assert!(deletion.valid && !deletion.real);
    let policy_deletion = state(b"", moment(2_000), BUCKET_POLICY_CONFIG);
    assert!(policy_deletion.real && policy_deletion.candidate(), "a deleted policy is a real change");

    assert!(new_bucket_config_state(file(BUCKET_POLICY_CONFIG), b"{broken".to_vec(), moment(2_000), created).is_err());
}

fn config_state(data: &[u8], key: &[u8], at: i64, real: bool, valid: bool) -> BucketConfigState {
    BucketConfigState { data: data.to_vec(), key: key.to_vec(), at: moment(at), real, valid }
}

#[test]
fn of_two_states_the_valid_real_later_one_wins_and_at_equal_times_a_deletion_wins() {
    let sign = |left: &BucketConfigState, right: &BucketConfigState| compare_bucket_config_states(left, right).signum();
    let valid = config_state(b"a", b"a", 10, true, true);
    let invalid = config_state(b"b", b"b", 99, true, false);
    assert_eq!(sign(&valid, &invalid), 1);
    assert_eq!(sign(&invalid, &valid), -1);

    let baseline = config_state(b"a", b"a", 99, false, true);
    assert_eq!(sign(&valid, &baseline), 1, "a real change beats a baseline whatever its time");

    let later = config_state(b"a", b"a", 20, true, true);
    assert_eq!(sign(&later, &valid), 1);
    assert_eq!(sign(&valid, &later), -1);

    let deletion = config_state(b"", b"", 10, true, true);
    assert_eq!(sign(&deletion, &valid), 1, "a deletion at the same time prevents the resurrection");
    assert_eq!(sign(&valid, &deletion), -1);

    // two baselines or equal real states are told apart by their comparison key
    assert_eq!(sign(&config_state(b"a", b"b", 1, false, true), &config_state(b"a", b"a", 2, false, true)), 1);
    assert_eq!(sign(&valid, &valid.clone()), 0);
}

#[test]
fn a_local_update_is_stamped_after_the_creation_of_the_bucket_and_after_the_last_update_of_the_file() {
    let mut metadata = BucketMetadata { created: moment(1_000), ..Default::default() };
    assert_eq!(local_bucket_config_updated_at(&metadata, BUCKET_POLICY_CONFIG, moment(5_000)), moment(5_000));
    // the clock is behind the creation: one nanosecond after it
    assert_eq!(local_bucket_config_updated_at(&metadata, BUCKET_POLICY_CONFIG, moment(10)), moment(1_000) + Duration::from_nanos(1));
    // the clock is behind the last update of the file
    metadata.policy_config_updated_at = moment(8_000);
    assert_eq!(local_bucket_config_updated_at(metadata.clone(), BUCKET_POLICY_CONFIG, moment(5_000)), moment(8_000) + Duration::from_nanos(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_is_applied_only_when_it_beats_what_the_bucket_has() {
    let mut metadata = BucketMetadata { name: "b".into(), created: moment(1_000), ..Default::default() };
    // a change that is no candidate: before the creation
    assert!(!apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, TAGGING, moment(500)).unwrap());
    // the deletion of versioning is never applied
    assert!(!apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, b"", moment(2_000)).unwrap());
    // the first document wins against the baseline and sets its time
    assert!(apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, TAGGING, moment(2_000)).unwrap());
    assert_eq!(metadata.tagging_config_xml, TAGGING.as_bytes());
    assert_eq!(metadata.tagging_config_updated_at, moment(2_000));
    // the same state again, and an older one, change nothing
    assert!(!apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, TAGGING, moment(2_000)).unwrap());
    let other = r#"<Tagging><TagSet><Tag><Key>c</Key><Value>d</Value></Tag></TagSet></Tagging>"#;
    assert!(!apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, other, moment(1_500)).unwrap());
    assert_eq!(metadata.tagging_config_xml, TAGGING.as_bytes());
    // a later one replaces it, a later deletion removes it
    assert!(apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, other, moment(3_000)).unwrap());
    assert!(apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, b"", moment(4_000)).unwrap());
    assert!(metadata.tagging_config_xml.is_empty());
    // a document that does not parse is an error
    assert!(apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, b"<Tagging>", moment(5_000)).is_err());
    // the object lock of the metadata decides how versioning is normalized
    metadata.object_lock_config_xml = LOCK_ENABLED.as_bytes().to_vec();
    assert!(apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, VERSIONING_SUSPENDED, moment(6_000)).unwrap());
    assert_eq!(metadata.versioning_config_xml, ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
}

#[test]
fn adopting_an_existing_bucket_moves_the_baseline_times_and_keeps_the_real_ones() {
    let old_created = moment(1_000);
    let mut metadata = BucketMetadata { created: old_created, ..Default::default() };
    rebase_bucket_config_defaults(&mut metadata, old_created);
    assert!(metadata.policy_config_updated_at.is_zero(), "nothing moves while the creation is the same");

    metadata.policy_config_updated_at = old_created;
    metadata.tagging_config_updated_at = moment(5_000);
    metadata.created = moment(2_000);
    rebase_bucket_config_defaults(&mut metadata, old_created);
    assert_eq!(metadata.policy_config_updated_at, moment(2_000), "a baseline follows the creation");
    assert_eq!(metadata.tagging_config_updated_at, moment(5_000), "a real source time is kept");
    assert_eq!(metadata.quota_config_updated_at, moment(2_000), "an unset time becomes the creation");
}
