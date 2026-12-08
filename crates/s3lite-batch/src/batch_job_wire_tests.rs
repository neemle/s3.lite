//! The msgpack record of a batch job: what the job pool writes under the batch prefix and reads back when a job is resumed.
#![warn(unused_must_use)]

use crate::pkg::xtime;
use crate::{
    BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge, BatchJobInfo, BatchJobKeyRotateEncryption,
    BatchJobKeyRotateFlags, BatchJobKeyRotateV1, BatchJobKV, BatchJobNotification, BatchJobPrefix,
    BatchJobReplicateCredentials, BatchJobReplicateFlags, BatchJobReplicateResourceType, BatchJobReplicateSource,
    BatchJobReplicateTarget, BatchJobReplicateV1, BatchJobRequest, BatchJobRetry, BatchJobSnowball, BatchJobSubmitter,
    BatchKeyRotateFilter, BatchKeyRotationType, BatchReplicateFilter,
    batch_job_replicate_resource_remote, BATCH_JOB_REPLICATE_RESOURCE_S3,
};
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::borrow::Cow;
use std::time::Duration;

/// The credentials a job was submitted with, as the submitter record holds them.
fn submitter() -> BatchJobSubmitter {
    BatchJobSubmitter {
        version: 2,
        type_: "iam-policy".to_string(),
        access_key: "jobsubmitter".to_string(),
        parent_user: "admin".to_string(),
        updated_at: Timestamp::from_secs_nanos(1_700_000_000, 500),
        revoked_before: Timestamp::from_secs_nanos(1_600_000_000, 0),
        binding: vec![0x01, 0x02, 0xfe, 0xff],
    }
}

/// The replication job definition of the batch YAML example, with every field set.
fn replicate_job() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: "v1".to_string(),
        source: BatchJobReplicateSource {
            type_: batch_job_replicate_resource_remote(),
            bucket: "source-bucket".to_string(),
            prefix: BatchJobPrefix(vec!["spark/".to_string(), "logs/".to_string()]),
            endpoint: "https://play.min.io".to_string(),
            path: "on".to_string(),
            creds: BatchJobReplicateCredentials {
                access_key: "s3literoot".to_string(),
                secret_key: "s3literoot".to_string(),
                session_token: "session-token".to_string(),
            },
            snowball: BatchJobSnowball {
                disable: Some(false),
                batch: Some(100),
                in_memory: Some(true),
                compress: Some(true),
                smaller_than: Some("5MiB".to_string()),
                skip_errs: Some(false),
                ..Default::default()
            },
        },
        target: BatchJobReplicateTarget {
            type_: BATCH_JOB_REPLICATE_RESOURCE_S3.clone(),
            bucket: "target-bucket".to_string(),
            prefix: "in/".to_string(),
            endpoint: "https://s3.example.com".to_string(),
            path: "auto".to_string(),
            creds: BatchJobReplicateCredentials { access_key: "AKIAEXAMPLE".to_string(), secret_key: "secret".to_string(), ..Default::default() },
        },
        flags: BatchJobReplicateFlags {
            filter: BatchReplicateFilter {
                newer_than: xtime::Duration(Duration::from_secs(60)),
                older_than: xtime::Duration(Duration::from_secs(3_600)),
                created_after: Timestamp::from_secs_nanos(1_700_000_000, 0),
                created_before: Timestamp::from_secs_nanos(1_800_000_000, 0),
                tags: vec![BatchJobKV { key: "name".to_string(), value: "pick*".to_string(), ..Default::default() }],
                metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "image/*".to_string(), ..Default::default() }],
            },
            notify: BatchJobNotification { endpoint: "https://notify.example.com".to_string(), token: "Bearer token".to_string(), ..Default::default() },
            retry: BatchJobRetry { attempts: 3, delay: 250_000_000, ..Default::default() },
        },
        ..Default::default()
    }
}

/// The key rotation job definition with every field set.
fn key_rotate_job() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 {
        api_version: "v1".to_string(),
        bucket: "sealed".to_string(),
        prefix: "contracts/".to_string(),
        encryption: BatchJobKeyRotateEncryption {
            type_: BatchKeyRotationType(Cow::Borrowed("sse-kms")),
            key: "alias/rotate".to_string(),
            context: "tenant=7".to_string(),
        },
        flags: BatchJobKeyRotateFlags {
            filter: BatchKeyRotateFilter {
                newer_than: 60_000_000_000,
                older_than: 3_600_000_000_000,
                created_after: Timestamp::from_secs_nanos(1_700_000_000, 0),
                created_before: Timestamp::from_secs_nanos(1_800_000_000, 0),
                tags: vec![BatchJobKV { key: "class".to_string(), value: "secret".to_string(), ..Default::default() }],
                metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "application/*".to_string(), ..Default::default() }],
                kms_key_id: "rotate".to_string(),
            },
            notify: BatchJobNotification { endpoint: "https://notify.example.com".to_string(), token: "Bearer token".to_string(), ..Default::default() },
            retry: BatchJobRetry { attempts: 2, delay: 500_000_000, ..Default::default() },
        },
    }
}

/// The expire job definition with two rules: one regular version filter and one delete-marker purge.
fn expire_job() -> BatchJobExpire {
    let object_rule: BatchJobExpireFilter = serde_json::from_str(
        r#"{"olderThan":252000000000000,"createdBefore":"2026-01-02T15:04:05Z","tags":[{"key":"name","value":"pick*"}],
            "metadata":[{"key":"content-type","value":"image/*"}],"size":{"lessThan":10485760,"greaterThan":1048576},
            "type":"object","name":"photo*","purge":{"retainVersions":5}}"#,
    )
    .unwrap();
    let marker_rule = BatchJobExpireFilter {
        type_: "deleted".to_string(),
        name: "photo*".to_string(),
        older_than: xtime::Duration(Duration::from_secs(36_000)),
        purge: BatchJobExpirePurge { retain_versions: 0, ..Default::default() },
        ..Default::default()
    };
    BatchJobExpire {
        api_version: "v1".to_string(),
        bucket: "photos".to_string(),
        prefix: BatchJobPrefix(vec!["2024/".to_string()]),
        notification_cfg: BatchJobNotification { endpoint: "https://notify.example.com".to_string(), ..Default::default() },
        retry: BatchJobRetry { attempts: 10, delay: 500_000_000, ..Default::default() },
        rules: vec![object_rule, marker_rule],
        ..Default::default()
    }
}

#[test]
fn a_replicate_job_definition_is_marshaled_and_read_back_with_every_field() {
    let job = replicate_job();
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobReplicateV1::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty(), "the whole record must be consumed");

    assert_eq!(read.api_version, "v1");
    assert_eq!(read.source.type_, batch_job_replicate_resource_remote());
    assert_eq!(read.source.bucket, "source-bucket");
    assert_eq!(read.source.prefix.prefixes(), vec!["spark/".to_string(), "logs/".to_string()]);
    assert_eq!(read.source.endpoint, "https://play.min.io");
    assert_eq!(read.source.path, "on");
    assert_eq!(read.source.creds.access_key, "s3literoot");
    assert_eq!(read.source.creds.secret_key, "s3literoot");
    assert_eq!(read.source.creds.session_token, "session-token");
    assert_eq!(read.source.snowball.batch, Some(100));
    assert_eq!(read.source.snowball.smaller_than.as_deref(), Some("5MiB"));
    assert_eq!(read.source.snowball.compress, Some(true));
    assert_eq!(read.target.type_, BATCH_JOB_REPLICATE_RESOURCE_S3);
    assert_eq!(read.target.bucket, "target-bucket");
    assert_eq!(read.target.prefix, "in/");
    assert_eq!(read.target.endpoint, "https://s3.example.com");
    assert_eq!(read.target.path, "auto");
    assert_eq!(read.target.creds.access_key, "AKIAEXAMPLE");
    assert!(read.target.creds.session_token.is_empty(), "an unset session token stays unset");
    assert_eq!(read.flags.filter.newer_than.std_duration(), Duration::from_secs(60));
    assert_eq!(read.flags.filter.older_than.std_duration(), Duration::from_secs(3_600));
    assert_eq!(read.flags.filter.created_after, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.flags.filter.created_before, Timestamp::from_secs_nanos(1_800_000_000, 0));
    assert_eq!(read.flags.filter.tags[0].key, "name");
    assert_eq!(read.flags.filter.tags[0].value, "pick*");
    assert_eq!(read.flags.filter.metadata[0].key, "content-type");
    assert_eq!(read.flags.notify.endpoint, "https://notify.example.com");
    assert_eq!(read.flags.notify.token, "Bearer token");
    assert_eq!(read.flags.retry.attempts, 3);
    assert_eq!(read.flags.retry.delay, 250_000_000);
    assert!(read.clnt.is_none(), "the client of a job is never on the wire");
}

#[test]
fn a_replicate_job_definition_without_credentials_reads_back_empty() {
    let mut job = replicate_job();
    job.source.creds = BatchJobReplicateCredentials::default();
    job.target.creds = BatchJobReplicateCredentials::default();
    job.source.snowball = BatchJobSnowball::default();
    job.flags = BatchJobReplicateFlags::default();
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobReplicateV1::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(read.source.creds.empty(), "a local source keeps no credentials");
    assert!(read.target.creds.empty());
    assert!(read.source.snowball.disable.is_none() && read.source.snowball.batch.is_none());
    assert_eq!(read.flags.filter.tags.len(), 0);
    assert_eq!(read.flags.retry.attempts, 0);
}

#[test]
fn a_key_rotate_job_definition_is_marshaled_and_read_back_with_every_field() {
    let job = key_rotate_job();
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobKeyRotateV1::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());

    assert_eq!(read.api_version, "v1");
    assert_eq!(read.bucket, "sealed");
    assert_eq!(read.prefix, "contracts/");
    assert_eq!(read.encryption.type_, BatchKeyRotationType(Cow::Borrowed("sse-kms")));
    assert_eq!(read.encryption.key, "alias/rotate");
    assert_eq!(read.encryption.context, "tenant=7");
    assert_eq!(read.flags.filter.newer_than, 60_000_000_000);
    assert_eq!(read.flags.filter.older_than, 3_600_000_000_000);
    assert_eq!(read.flags.filter.created_after, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.flags.filter.created_before, Timestamp::from_secs_nanos(1_800_000_000, 0));
    assert_eq!(read.flags.filter.kms_key_id, "rotate");
    assert_eq!(read.flags.filter.tags[0].key, "class");
    assert_eq!(read.flags.filter.metadata[0].value, "application/*");
    assert_eq!(read.flags.notify.endpoint, "https://notify.example.com");
    assert_eq!(read.flags.notify.token, "Bearer token");
    assert_eq!(read.flags.retry.attempts, 2);
    assert_eq!(read.flags.retry.delay, 500_000_000);
}

#[test]
fn an_expire_job_definition_is_marshaled_and_read_back_with_every_rule() {
    let job = expire_job();
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobExpire::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());

    assert_eq!(read.api_version, "v1");
    assert_eq!(read.bucket, "photos");
    assert_eq!(read.prefix.prefixes(), vec!["2024/".to_string()]);
    assert_eq!(read.notification_cfg.endpoint, "https://notify.example.com");
    assert_eq!(read.retry.attempts, 10);
    assert_eq!(read.retry.delay, 500_000_000);
    assert_eq!(read.rules.len(), 2);
    let object_rule = &read.rules[0];
    assert_eq!(object_rule.type_, "object");
    assert_eq!(object_rule.name, "photo*");
    assert_eq!(object_rule.older_than.std_duration(), Duration::from_secs(252_000));
    assert_eq!(object_rule.created_before, Some(Timestamp::from_secs_nanos(1_767_366_245, 0)));
    assert_eq!(object_rule.tags[0].value, "pick*");
    assert_eq!(object_rule.metadata[0].key, "content-type");
    assert!(object_rule.size.in_range(2_000_000), "a version between the bounds is in range");
    assert!(!object_rule.size.in_range(20_000_000), "a version above lessThan is out of range");
    assert_eq!(object_rule.purge.retain_versions, 5);
    let marker_rule = &read.rules[1];
    assert_eq!(marker_rule.type_, "deleted");
    assert_eq!(marker_rule.older_than.std_duration(), Duration::from_secs(36_000));
    assert!(marker_rule.created_before.is_none(), "a rule without createdBefore keeps none");
    assert!(marker_rule.tags.is_empty() && marker_rule.metadata.is_empty());
    assert_eq!(marker_rule.purge.retain_versions, 0);
}

#[test]
fn an_expire_job_definition_without_rules_reads_back_without_any() {
    let job = BatchJobExpire { api_version: "v1".to_string(), bucket: "photos".to_string(), ..Default::default() };
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobExpire::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.bucket, "photos");
    assert!(read.rules.is_empty());
    assert!(read.prefix.0.is_empty());
    assert_eq!(read.retry.attempts, 0);
}

#[test]
fn the_progress_of_a_batch_job_is_marshaled_and_read_back_with_every_counter() {
    let info = BatchJobInfo {
        version: 1,
        job_id: "01JDQ0EXAMPLE".to_string(),
        job_type: "batch-replicate".to_string(),
        start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        last_update: Timestamp::from_secs_nanos(1_700_000_600, 250),
        retry_attempts: 2,
        attempts: 3,
        complete: true,
        failed: false,
        bucket: "source-bucket".to_string(),
        object: "spark/part-0.parquet".to_string(),
        objects: 4_000,
        delete_markers: 12,
        objects_failed: 5,
        delete_markers_failed: 1,
        bytes_transferred: 1_000_000_000,
        bytes_failed: 2_048,
        versions_skipped_locked: 7,
        keys_refused: 3,
        failure_reason: "the submitter is gone".to_string(),
        paused_reason: "pool stopped".to_string(),
        ..Default::default()
    };
    let bytes = info.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobInfo::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());

    assert_eq!(read.version, 1);
    assert_eq!(read.job_id, "01JDQ0EXAMPLE");
    assert_eq!(read.job_type, "batch-replicate");
    assert_eq!(read.start_time, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.last_update, Timestamp::from_secs_nanos(1_700_000_600, 250));
    assert_eq!(read.retry_attempts, 2);
    assert_eq!(read.attempts, 3);
    assert!(read.complete && !read.failed);
    assert_eq!(read.bucket, "source-bucket");
    assert_eq!(read.object, "spark/part-0.parquet");
    assert_eq!(read.objects, 4_000);
    assert_eq!(read.delete_markers, 12);
    assert_eq!(read.objects_failed, 5);
    assert_eq!(read.delete_markers_failed, 1);
    assert_eq!(read.bytes_transferred, 1_000_000_000);
    assert_eq!(read.bytes_failed, 2_048);
    assert_eq!(read.versions_skipped_locked, 7);
    assert_eq!(read.keys_refused, 3);
    assert_eq!(read.failure_reason, "the submitter is gone");
    assert_eq!(read.paused_reason, "pool stopped");
}

#[test]
fn a_batch_job_progress_without_a_reason_reads_back_without_one() {
    let info = BatchJobInfo { job_id: "01JDQ0EXAMPLE".to_string(), attempts: 1, ..Default::default() };
    let bytes = info.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobInfo::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.job_id, "01JDQ0EXAMPLE");
    assert_eq!(read.attempts, 1);
    assert!(read.failure_reason.is_empty() && read.paused_reason.is_empty());
    assert!(!read.complete && !read.failed);
    assert_eq!(read.objects, 0);
}

#[test]
fn the_submitter_binding_of_a_job_is_marshaled_and_read_back() {
    let bytes = submitter().marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobSubmitter::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.version, 2);
    assert_eq!(read.type_, "iam-policy");
    assert_eq!(read.access_key, "jobsubmitter");
    assert_eq!(read.parent_user, "admin");
    assert_eq!(read.updated_at, Timestamp::from_secs_nanos(1_700_000_000, 500));
    assert_eq!(read.revoked_before, Timestamp::from_secs_nanos(1_600_000_000, 0));
    assert_eq!(read.binding, vec![0x01, 0x02, 0xfe, 0xff]);
}

#[test]
fn a_submitter_record_written_by_a_newer_release_is_read_and_its_unknown_key_skipped() {
    // The wire form is a map: a key this release does not know is skipped, so a job written by a newer
    // server still resumes. Written here the way the codec writes it.
    let mut bytes = msgp::append_map_header(Vec::new(), 3);
    bytes = msgp::append_string(bytes, "ak");
    bytes = msgp::append_string(bytes, "jobsubmitter");
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "written elsewhere");
    bytes = msgp::append_string(bytes, "pu");
    bytes = msgp::append_string(bytes, "admin");
    let mut read = BatchJobSubmitter::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.access_key, "jobsubmitter");
    assert_eq!(read.parent_user, "admin");
    assert!(read.binding.is_empty(), "a field the record does not carry stays at its default");
}

#[test]
fn a_batch_job_request_of_every_kind_is_marshaled_and_read_back() {
    let job = BatchJobRequest {
        id: "01JDQ0EXAMPLE".to_string(),
        user: "admin".to_string(),
        started: Timestamp::from_secs_nanos(1_700_000_000, 0),
        replicate: Some(replicate_job()),
        key_rotate: Some(key_rotate_job()),
        expire: Some(expire_job()),
        submitter: Some(std::sync::Arc::new(submitter())),
        ..Default::default()
    };
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobRequest::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());

    assert_eq!(read.id, "01JDQ0EXAMPLE");
    assert_eq!(read.user, "admin");
    assert_eq!(read.started, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.replicate.as_ref().unwrap().target.bucket, "target-bucket");
    assert_eq!(read.key_rotate.as_ref().unwrap().encryption.key, "alias/rotate");
    assert_eq!(read.expire.as_ref().unwrap().rules.len(), 2);
    let submitter = read.submitter.as_ref().expect("the submitter binding is persisted with the job");
    assert_eq!(submitter.access_key, "jobsubmitter");
    assert_eq!(submitter.binding, vec![0x01, 0x02, 0xfe, 0xff]);
}

#[test]
fn a_batch_job_request_without_a_job_kind_reads_back_without_one() {
    let job = BatchJobRequest { id: "01JDQ0EXAMPLE".to_string(), user: "admin".to_string(), ..Default::default() };
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobRequest::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.id, "01JDQ0EXAMPLE");
    assert!(read.replicate.is_none() && read.key_rotate.is_none() && read.expire.is_none());
    assert!(read.submitter.is_none(), "a job queued by an earlier release has no binding");
}

#[test]
fn a_damaged_batch_job_record_is_refused_with_the_field_it_stopped_in() {
    let bytes = replicate_job().marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobReplicateV1::default();
    let error = read.unmarshal_msg(&bytes[..bytes.len() / 2]).unwrap_err();
    assert!(error.to_string().contains(" at "), "the load says which field was being read: {error}");
}

#[test]
fn a_batch_job_prefix_is_marshaled_as_an_array_and_read_back() {
    let prefix = BatchJobPrefix(vec!["a/".to_string(), "b/c/".to_string()]);
    let bytes = prefix.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobPrefix::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.prefixes(), vec!["a/".to_string(), "b/c/".to_string()]);
}

#[test]
fn a_batch_job_prefix_reads_from_one_string_or_a_list_of_them() {
    let one: BatchJobPrefix = serde_json::from_str(r#""spark/""#).unwrap();
    assert_eq!(one.prefixes(), vec!["spark/".to_string()]);
    let many: BatchJobPrefix = serde_json::from_str(r#"["spark/","logs/"]"#).unwrap();
    assert_eq!(many.prefixes(), vec!["spark/".to_string(), "logs/".to_string()]);
}

#[test]
fn a_replicate_resource_type_is_only_valid_when_it_is_known() {
    assert!(batch_job_replicate_resource_remote().ensure_valid().is_ok());
    assert!(BATCH_JOB_REPLICATE_RESOURCE_S3.ensure_valid().is_ok());
    assert!(BatchJobReplicateResourceType(Cow::Borrowed("swift")).ensure_valid().is_err());
    assert!(batch_job_replicate_resource_remote().is_srv());
    assert!(!BATCH_JOB_REPLICATE_RESOURCE_S3.is_srv());
}

#[test]
fn every_part_of_a_replicate_job_marshaled_on_its_own_reads_back() {
    let job = replicate_job();

    let bytes = job.source.creds.marshal_msg(Vec::new()).expect("the credentials are a record of their own");
    let mut creds = BatchJobReplicateCredentials::default();
    assert!(creds.unmarshal_msg(&bytes).expect("the record of the credentials is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((creds.access_key.as_str(), creds.secret_key.as_str(), creds.session_token.as_str()), ("s3literoot", "s3literoot", "session-token"), "a credential record keeps all three parts");

    let bytes = job.target.marshal_msg(Vec::new()).expect("the target is a record of its own");
    let mut target = BatchJobReplicateTarget::default();
    assert!(target.unmarshal_msg(&bytes).expect("the record of the target is read back").is_empty(), "the whole record must be consumed");
    assert_eq!(target.type_, BATCH_JOB_REPLICATE_RESOURCE_S3, "the kind of the far end is kept");
    assert_eq!((target.bucket.as_str(), target.prefix.as_str(), target.endpoint.as_str(), target.path.as_str()), ("target-bucket", "in/", "https://s3.example.com", "auto"), "the target is read back with everything the job said about it");
    assert_eq!(target.creds.access_key, "AKIAEXAMPLE", "the credentials travel inside the record of the side they belong to");

    let bytes = job.source.marshal_msg(Vec::new()).expect("the source is a record of its own");
    let mut source = BatchJobReplicateSource::default();
    assert!(source.unmarshal_msg(&bytes).expect("the record of the source is read back").is_empty(), "the whole record must be consumed");
    assert_eq!(source.type_, batch_job_replicate_resource_remote(), "the kind of the source is kept");
    assert_eq!(source.prefix.prefixes(), vec!["spark/".to_string(), "logs/".to_string()], "a source may name several prefixes");
    assert_eq!((source.snowball.batch, source.snowball.compress), (Some(100), Some(true)), "the snowball options of the source are kept with it");

    let bytes = job.flags.marshal_msg(Vec::new()).expect("the flags are a record of their own");
    let mut flags = BatchJobReplicateFlags::default();
    assert!(flags.unmarshal_msg(&bytes).expect("the record of the flags is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((flags.retry.attempts, flags.retry.delay), (3, 250_000_000), "what the job retries and how long it waits");
    assert_eq!(flags.filter.tags[0].value, "pick*", "the filter of the job is kept with it");
    assert_eq!(flags.notify.token, "Bearer token", "the token of the notification endpoint is kept with it");

    let bytes = job.flags.filter.marshal_msg(Vec::new()).expect("the filter of a job is a record of its own");
    let mut filter = BatchReplicateFilter::default();
    assert!(filter.unmarshal_msg(&bytes).expect("the record of the filter is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((filter.newer_than.0, filter.older_than.0), (Duration::from_secs(60), Duration::from_secs(3_600)), "the age window of the filter is kept");
    assert_eq!((filter.created_after, filter.created_before), (Timestamp::from_secs_nanos(1_700_000_000, 0), Timestamp::from_secs_nanos(1_800_000_000, 0)), "the creation window of the filter is kept");
    assert_eq!((filter.tags[0].key.as_str(), filter.tags[0].value.as_str()), ("name", "pick*"), "a tag the filter selects on is kept with it");
    assert_eq!((filter.metadata[0].key.as_str(), filter.metadata[0].value.as_str()), ("content-type", "image/*"), "a metadata entry the filter selects on is kept with it");
}

// --- a rule record written on its own, the way a job record writes its rules ---

#[test]
fn an_expire_rule_marshaled_on_its_own_reads_back_with_every_filter() {
    let rule = BatchJobExpireFilter {
        older_than: xtime::Duration(Duration::from_secs(30 * 24 * 3_600)),
        created_before: Some(Timestamp::from_secs_nanos(1_700_000_000, 0)),
        tags: vec![BatchJobKV { key: "archive".to_string(), value: "yes".to_string(), ..Default::default() }],
        metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "text/plain".to_string(), ..Default::default() }],
        size: serde_json::from_str(r#"{"greaterThan":"1000B","lessThan":"5000B"}"#).expect("a size window of a rule"),
        type_: "object".to_string(),
        name: "small-texts".to_string(),
        purge: BatchJobExpirePurge { retain_versions: 2, ..Default::default() },
        ..Default::default()
    };

    let bytes = rule.marshal_msg(Vec::new()).expect("a rule record encodes without failing");
    let mut read = BatchJobExpireFilter::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record is complete").is_empty(), "the whole record was consumed");
    assert_eq!(read.older_than.0, Duration::from_secs(30 * 24 * 3_600), "the age a version must reach is kept");
    assert_eq!(read.created_before, Some(Timestamp::from_secs_nanos(1_700_000_000, 0)), "the cut-off date is kept");
    assert_eq!(read.tags.len(), 1);
    assert_eq!(read.tags[0].key, "archive");
    assert_eq!(read.metadata[0].value, "text/plain");
    assert!(read.size.in_range(2_000) && !read.size.in_range(10) && !read.size.in_range(9_000), "the size window of the rule reads back");
    assert_eq!((read.type_.as_str(), read.name.as_str()), ("object", "small-texts"), "the kind and the name of the rule are kept");
    assert_eq!(read.purge.retain_versions, 2, "the rule keeps how many versions it leaves");
}

#[test]
fn a_purge_rule_marshaled_on_its_own_keeps_the_versions_it_retains() {
    let purge = BatchJobExpirePurge { retain_versions: 3, ..Default::default() };

    let bytes = purge.marshal_msg(Vec::new()).expect("a purge record encodes without failing");
    let mut read = BatchJobExpirePurge::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record is complete").is_empty(), "the whole record was consumed");
    assert_eq!(read.retain_versions, 3, "the number of versions a purge leaves behind is the whole content of the record");
}
