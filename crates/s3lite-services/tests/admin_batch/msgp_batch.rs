//! The MessagePack codecs of the batch job definitions, the job progress and the bucket metadata: a filled value
//! survives a round trip, every truncation of its encoding is refused, and keys a newer writer added are skipped.
use anyhow::Result;
use s3lite_batch::batch_authz::BatchJobSubmitter;
use s3lite_batch::batch_expire::{BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge};
use s3lite_batch::batch_handlers::{BatchJobPrefix, BatchJobRequest};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateCredentials, BatchJobReplicateFlags, BatchJobReplicateResourceType,
    BatchJobReplicateSource, BatchJobReplicateTarget, BatchJobReplicateV1, BatchReplicateFilter,
};
use s3lite_batch::batch_rotate::{
    BatchJobKeyRotateEncryption, BatchJobKeyRotateFlags, BatchJobKeyRotateV1, BatchKeyRotateFilter,
    BatchKeyRotateNotification, SSEKMS,
};
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_service_core::cmd::BucketMetadata;
use s3lite_types::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSnowball,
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
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::borrow::Cow;

trait Codec: Default {
    fn pack(&self) -> Result<Vec<u8>>;
    fn unpack<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>;
}

macro_rules! codec {
    ($($kind:ty),* $(,)?) => {$(
        impl Codec for $kind {
            fn pack(&self) -> Result<Vec<u8>> {
                self.marshal_msg(Vec::new())
            }
            fn unpack<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
                self.unmarshal_msg(bytes)
            }
        }
    )*};
}

codec!(
    BatchJobSubmitter,
    BatchJobExpire,
    BatchJobExpireFilter,
    BatchJobExpirePurge,
    BatchJobPrefix,
    BatchJobRequest,
    BatchJobInfo,
    BatchJobReplicateCredentials,
    BatchJobReplicateFlags,
    BatchJobReplicateSource,
    BatchJobReplicateTarget,
    BatchJobReplicateV1,
    BatchReplicateFilter,
    BatchJobKeyRotateEncryption,
    BatchJobKeyRotateFlags,
    BatchJobKeyRotateV1,
    BatchKeyRotateFilter,
    BatchKeyRotateNotification,
    BucketMetadata,
);

/// The encoding of the value, then what must hold of any codec: the round trip and the refusal of every truncation.
fn check_round_trip<Kind: Codec>(sample: &Kind) -> Vec<u8> {
    let packed = sample.pack().unwrap();
    let mut back = Kind::default();
    assert!(back.unpack(&packed).unwrap().is_empty(), "the whole encoding is read");
    assert_eq!(back.pack().unwrap(), packed, "the decoded value is encoded as the sample was");

    for cut in 0..packed.len() {
        assert!(Kind::default().unpack(&packed[..cut]).is_err(), "a cut at {cut} of {} is refused", packed.len());
    }
    packed
}

/// A codec of a map: besides the round trip, a key that is not known is skipped.
fn check_codec<Kind: Codec>(sample: Kind) {
    let packed = check_round_trip(&sample);
    let (entries, rest) = msgp::read_map_header_bytes(&packed).unwrap();
    let mut extended = msgp::append_map_header(Vec::new(), entries + 1);
    extended = msgp::append_string(extended, "keyOfALaterVersion");
    extended = msgp::append_array_header(extended, 1);
    extended = msgp::append_string(extended, "value");
    extended.extend_from_slice(rest);
    let mut skipped = Kind::default();
    assert!(skipped.unpack(&extended).unwrap().is_empty());
    assert_eq!(skipped.pack().unwrap(), packed, "the unknown key is skipped");
}

fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_unix(seconds, 0).unwrap()
}

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.into(), value: value.into(), ..Default::default() }
}

fn filled_prefix() -> BatchJobPrefix {
    BatchJobPrefix(vec!["first/".into(), "second/".into()])
}

fn filled_notification() -> BatchJobNotification {
    BatchJobNotification { endpoint: "https://notify.example".into(), token: "token".into(), ..Default::default() }
}

fn filled_retry() -> BatchJobRetry {
    BatchJobRetry { attempts: 3, delay: 5_000_000_000, ..Default::default() }
}

fn filled_credentials() -> BatchJobReplicateCredentials {
    BatchJobReplicateCredentials { access_key: "access".into(), secret_key: "secret".into(), session_token: "session".into() }
}

fn filled_replicate_filter() -> BatchReplicateFilter {
    BatchReplicateFilter {
        newer_than: s3lite_services::pkg::xtime::Duration(std::time::Duration::from_secs(60)),
        older_than: s3lite_services::pkg::xtime::Duration(std::time::Duration::from_secs(120)),
        created_after: moment(1_600_000_000),
        created_before: moment(1_700_000_000),
        tags: vec![pair("tag", "one"), pair("tag", "two")],
        metadata: vec![pair("meta", "one")],
    }
}

fn filled_replicate() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: "v1".into(),
        flags: BatchJobReplicateFlags { filter: filled_replicate_filter(), notify: filled_notification(), retry: filled_retry() },
        target: BatchJobReplicateTarget { type_: BATCH_JOB_REPLICATE_RESOURCE_S3, bucket: "target".into(), prefix: "p/".into(), endpoint: "https://target.example".into(), path: "on".into(), creds: filled_credentials() },
        source: BatchJobReplicateSource {
            type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE,
            bucket: "source".into(),
            prefix: filled_prefix(),
            endpoint: "https://source.example".into(),
            path: "off".into(),
            creds: filled_credentials(),
            snowball: BatchJobSnowball { disable: Some(true), batch: Some(10), in_memory: Some(false), compress: Some(true), smaller_than: Some("1MiB".into()), skip_errs: Some(false), ..Default::default() },
        },
        clnt: None,
    }
}

fn filled_expire_filter() -> BatchJobExpireFilter {
    BatchJobExpireFilter {
        older_than: s3lite_services::pkg::xtime::Duration(std::time::Duration::from_secs(3600)),
        created_before: Some(moment(1_700_000_000)),
        tags: vec![pair("tag", "value")],
        metadata: vec![pair("meta", "value")],
        type_: "object".into(),
        name: "*.log".into(),
        purge: BatchJobExpirePurge { retain_versions: 2, ..Default::default() },
        ..Default::default()
    }
}

fn filled_expire() -> BatchJobExpire {
    BatchJobExpire {
        api_version: "v1".into(),
        bucket: "bucket".into(),
        prefix: filled_prefix(),
        notification_cfg: filled_notification(),
        retry: filled_retry(),
        rules: vec![filled_expire_filter(), BatchJobExpireFilter::default()],
        ..Default::default()
    }
}

fn filled_rotate() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 {
        api_version: "v1".into(),
        flags: BatchJobKeyRotateFlags {
            filter: BatchKeyRotateFilter {
                newer_than: 1_000,
                older_than: 2_000,
                created_after: moment(1_600_000_000),
                created_before: moment(1_700_000_000),
                tags: vec![pair("tag", "value")],
                metadata: vec![pair("meta", "value")],
                kms_key_id: "key-1".into(),
            },
            notify: filled_notification(),
            retry: filled_retry(),
        },
        bucket: "bucket".into(),
        prefix: "prefix/".into(),
        encryption: BatchJobKeyRotateEncryption { type_: SSEKMS, key: "key-1".into(), context: "e30=".into() },
    }
}

fn filled_submitter() -> BatchJobSubmitter {
    BatchJobSubmitter { version: 1, type_: "user".into(), access_key: "alice".into(), parent_user: "parent".into(), updated_at: moment(1_700_000_000), revoked_before: moment(1_650_000_000), binding: vec![1, 2, 3, 4] }
}

#[test]
fn the_submitter_of_a_job_round_trips() {
    check_codec(filled_submitter());
}

#[test]
fn the_definitions_of_the_job_types_round_trip() {
    check_codec(filled_expire());
    check_codec(filled_expire_filter());
    check_codec(BatchJobExpirePurge { retain_versions: 7, ..Default::default() });
    check_round_trip(&filled_prefix());
    check_round_trip(&BatchJobPrefix::default());
    check_codec(filled_replicate());
    check_codec(filled_credentials());
    check_codec(BatchJobReplicateFlags { filter: filled_replicate_filter(), notify: filled_notification(), retry: filled_retry() });
    check_codec(filled_replicate().source);
    check_codec(filled_replicate().target);
    check_codec(filled_replicate_filter());
    check_codec(filled_rotate());
    check_codec(filled_rotate().encryption);
    check_codec(filled_rotate().flags);
    check_codec(filled_rotate().flags.filter);
    check_codec(BatchKeyRotateNotification { endpoint: "https://notify.example".into(), token: "token".into() });
}

#[test]
fn a_job_request_round_trips_with_every_kind_of_job_and_without() {
    for request in [
        BatchJobRequest { id: "job-1".into(), user: "alice".into(), started: moment(1_700_000_000), replicate: Some(filled_replicate()), ..Default::default() },
        BatchJobRequest { id: "job-2".into(), key_rotate: Some(filled_rotate()), ..Default::default() },
        BatchJobRequest { id: "job-3".into(), expire: Some(filled_expire()), ..Default::default() },
        BatchJobRequest::default(),
    ] {
        check_codec(request);
    }
}

#[test]
fn the_progress_of_a_job_round_trips_with_every_field_filled() {
    let info = BatchJobInfo {
        version: 1,
        job_id: "job-1".into(),
        job_type: "replicate".into(),
        start_time: moment(1_700_000_000),
        last_update: moment(1_700_000_100),
        retry_attempts: 2,
        attempts: 3,
        complete: true,
        failed: false,
        bucket: "bucket".into(),
        object: "key".into(),
        objects: 10,
        delete_markers: 1,
        objects_failed: 2,
        delete_markers_failed: 3,
        bytes_transferred: 1 << 20,
        bytes_failed: 4,
        versions_skipped_locked: 5,
        keys_refused: 6,
        failure_reason: "denied".into(),
        paused_reason: "waiting".into(),
        ..Default::default()
    };
    check_codec(info);
}

#[test]
fn the_resource_type_of_a_replication_job_is_a_valid_name_or_refused() {
    assert!(BATCH_JOB_REPLICATE_RESOURCE_REMOTE.ensure_valid().is_ok());
    assert!(BATCH_JOB_REPLICATE_RESOURCE_S3.ensure_valid().is_ok());
    assert!(BatchJobReplicateResourceType(Cow::Borrowed("ftp")).ensure_valid().is_err());
    assert!(BATCH_JOB_REPLICATE_RESOURCE_REMOTE.is_srv());
    assert!(!BATCH_JOB_REPLICATE_RESOURCE_S3.is_srv());
}

/// Bucket metadata with a name, a creation time and every document filled.
fn metadata_with_documents() -> BucketMetadata {
    BucketMetadata {
        name: "bucket".into(),
        created: moment(1_700_000_000),
        lock_enabled: true,
        policy_config_json: b"policy".to_vec(),
        notification_config_xml: b"notification".to_vec(),
        lifecycle_config_xml: b"lifecycle".to_vec(),
        object_lock_config_xml: b"lock".to_vec(),
        versioning_config_xml: b"versioning".to_vec(),
        encryption_config_xml: b"encryption".to_vec(),
        tagging_config_xml: b"tagging".to_vec(),
        quota_config_json: b"quota".to_vec(),
        replication_config_xml: b"replication".to_vec(),
        bucket_targets_config_json: b"targets".to_vec(),
        bucket_targets_config_meta_json: b"targets-meta".to_vec(),
        cors_config_xml: b"cors".to_vec(),
        ..Default::default()
    }
}

#[test]
fn the_metadata_of_a_bucket_round_trips_with_every_field_filled() {
    let metadata = BucketMetadata {
        policy_config_updated_at: moment(1_700_000_001),
        object_lock_config_updated_at: moment(1_700_000_002),
        encryption_config_updated_at: moment(1_700_000_003),
        tagging_config_updated_at: moment(1_700_000_004),
        quota_config_updated_at: moment(1_700_000_005),
        replication_config_updated_at: moment(1_700_000_006),
        versioning_config_updated_at: moment(1_700_000_007),
        lifecycle_config_updated_at: moment(1_700_000_008),
        notification_config_updated_at: moment(1_700_000_009),
        bucket_targets_config_updated_at: moment(1_700_000_010),
        bucket_targets_config_meta_updated_at: moment(1_700_000_011),
        cors_config_updated_at: moment(1_700_000_012),
        ..metadata_with_documents()
    };
    check_codec(metadata);
}
