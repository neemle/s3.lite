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

mod job_back_tests;
mod job_marshaled_tests;
