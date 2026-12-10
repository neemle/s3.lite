use super::*;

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
