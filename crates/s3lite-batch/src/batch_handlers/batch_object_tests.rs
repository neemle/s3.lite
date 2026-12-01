//! What a batch job shows of itself, and the Object Lock and tags a pull copies with a version.
#![warn(unused_must_use)]
use super::*;
use s3lite_time::Timestamp;
use crate::{BatchJobExpire, BatchJobKeyRotateV1, BatchJobReplicateV1};
use crate::AppState;
use std::sync::Arc;

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn at(seconds_from_now: i64) -> Timestamp {
    Timestamp::from_secs_nanos(chrono::Utc::now().timestamp() + seconds_from_now, 0)
}

fn lock_enabled() -> objectlock::Retention {
    objectlock::Retention { lock_enabled: true, ..Default::default() }
}

#[test]
fn the_time_since_a_moment_never_runs_backwards() {
    let since = batch_time_since(at(-60));
    assert!(since >= Duration::from_secs(59) && since <= Duration::from_secs(61), "{since:?}");
    assert_eq!(batch_time_since(at(600)), Duration::ZERO, "a moment in the future is zero, not a negative duration");
}

#[test]
fn a_secret_of_a_job_definition_is_replaced_before_the_job_is_shown() {
    let mut secret = "hunter2".to_string();
    redact(&mut secret);
    assert_eq!(secret, REDACTED_TEXT);

    let mut absent = String::new();
    redact(&mut absent);
    assert_eq!(absent, "", "a secret the job never had is not shown as redacted text");
}

#[test]
fn the_object_lock_headers_are_taken_out_of_the_metadata_of_a_pull() {
    let mut metadata = map(&[("x-amz-object-lock-mode", "GOVERNANCE"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00.000Z"), ("X-Amz-Object-Lock-Legal-Hold", "ON"), ("content-type", "image/jpeg")]);
    let headers = take_object_lock_headers(&mut metadata);

    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_LOCK_MODE), "GOVERNANCE");
    assert_eq!(xhttp::hdr::get(&headers, xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD), "ON");
    assert_eq!(headers.len(), 3, "the three lock headers, whatever case they were written in");
    assert_eq!(metadata.keys().collect::<Vec<_>>(), vec!["content-type"], "the rest of the metadata stays where it was");
}

#[test]
fn a_bucket_without_object_lock_keeps_no_lock_metadata_of_the_source() {
    let mut metadata = map(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2030-01-01T00:00:00.000Z"), ("x-amz-object-lock-legal-hold", "ON")]);
    let copied = pull_object_lock_of(objectlock::Retention::default(), &mut metadata).unwrap();

    assert!(!copied.retention && !copied.legal_hold);
    assert!(metadata.is_empty(), "the lock headers of the source are taken out and mean nothing here");
}

#[test]
fn a_retention_copied_from_the_source_is_written_with_the_clock_of_the_destination() {
    let until = at(7 * 24 * 3600);
    let written = amztime::iso8601_format(until);
    let mut metadata = map(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", written.as_str())]);
    let copied = pull_object_lock_of(lock_enabled(), &mut metadata).unwrap();

    assert!(copied.retention);
    assert_eq!(metadata.get("x-amz-object-lock-mode").map(String::as_str), Some("COMPLIANCE"), "the header is written back in the lower case the drives keep it in");
    assert_eq!(metadata.get("x-amz-object-lock-retain-until-date").map(String::as_str), Some(written.as_str()));
}

#[test]
fn a_retention_of_the_source_that_has_expired_is_still_copied() {
    let written = amztime::iso8601_format(at(-3600));
    let mut metadata = map(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", written.as_str())]);
    let copied = pull_object_lock_of(lock_enabled(), &mut metadata).unwrap();
    assert!(copied.retention, "a retention that ran out between the source and the destination is the source's, not an invalid request");
}

#[test]
fn a_retention_that_names_a_mode_without_a_date_is_refused() {
    let mut metadata = map(&[("x-amz-object-lock-mode", "GOVERNANCE")]);
    let error = pull_object_lock_of(lock_enabled(), &mut metadata).err().expect("a retention the pull refuses");
    assert!(s3lite_errkit::has(&error, &objectlock::ObjectLockError::ObjectLockInvalidHeaders), "{error}");
}

#[test]
fn a_retention_mode_that_is_neither_governance_nor_compliance_is_refused() {
    let written = amztime::iso8601_format(at(3600));
    let mut metadata = map(&[("x-amz-object-lock-mode", "WORM"), ("x-amz-object-lock-retain-until-date", written.as_str())]);
    let error = pull_object_lock_of(lock_enabled(), &mut metadata).err().expect("a retention the pull refuses");
    assert!(s3lite_errkit::has(&error, &objectlock::ObjectLockError::UnknownWORMModeDirective), "{error}");
}

#[test]
fn a_version_without_a_retention_takes_the_default_retention_of_the_destination() {
    let mut metadata = map(&[("content-type", "image/jpeg")]);
    let config = objectlock::Retention { mode: objectlock::RetMode("GOVERNANCE".to_string()), validity: chrono::Duration::days(7), lock_enabled: true };
    let copied = pull_object_lock_of(config, &mut metadata).unwrap();

    assert!(!copied.retention, "the default retention of the destination is not copied from a source");
    assert_eq!(metadata.get("x-amz-object-lock-mode").map(String::as_str), Some("GOVERNANCE"));
    let until = metadata.get("x-amz-object-lock-retain-until-date").expect("the default retention is dated").clone();
    let dated = amztime::iso8601_parse(&until).expect("an ISO 8601 date");
    let delta = dated.signed_duration_since(chrono::Utc::now() + chrono::Duration::days(7)).num_seconds().abs();
    assert!(delta <= 2, "{until} is not now plus the validity of the bucket");
}

#[test]
fn a_lock_enabled_bucket_without_a_default_retention_writes_none() {
    let mut metadata = map(&[("content-type", "image/jpeg")]);
    let copied = pull_object_lock_of(lock_enabled(), &mut metadata).unwrap();
    assert!(!copied.retention);
    assert!(!metadata.contains_key("x-amz-object-lock-retain-until-date"), "no mode and no validity is no retention at all");
}

#[test]
fn a_legal_hold_of_the_source_is_written_with_its_status() {
    let mut metadata = map(&[("x-amz-object-lock-legal-hold", "ON")]);
    let copied = pull_object_lock_of(lock_enabled(), &mut metadata).unwrap();
    assert!(!copied.retention, "a legal hold is not a retention");
    assert!(copied.legal_hold);
    assert_eq!(metadata.get("x-amz-object-lock-legal-hold").map(String::as_str), Some("ON"));
}

#[test]
fn a_legal_hold_that_is_not_on_or_off_is_refused() {
    let mut metadata = map(&[("x-amz-object-lock-legal-hold", "MAYBE")]);
    let error = pull_object_lock_of(lock_enabled(), &mut metadata).err().expect("a retention the pull refuses");
    assert!(s3lite_errkit::has(&error, &objectlock::ObjectLockError::UnknownWORMModeDirective), "{error}");
}
fn multi_map(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    pairs.iter().map(|(key, value)| (key.to_string(), vec![value.to_string()])).collect()
}

#[test]
fn a_request_value_key_is_the_header_it_carries_without_the_amz_prefix() {
    assert_eq!(condition_key(xhttp::AMZ_OBJECT_LOCK_MODE), "object-lock-mode");
    assert_eq!(condition_key("Content-Type"), "content-type");
}

#[test]
fn the_lock_values_a_pull_writes_are_only_the_ones_it_copied() {
    let metadata = map(&[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2030-01-01T00:00:00.000Z"), ("x-amz-object-lock-legal-hold", "ON")]);
    let headers = CaseInsensitiveMap(&metadata);

    let mut values = HashMap::new();
    add_lock_values(&mut values, &headers, CopiedLock { retention: true, legal_hold: true });
    assert_eq!(values.get("object-lock-mode").map(Vec::as_slice), Some(&["GOVERNANCE".to_string()][..]));
    assert_eq!(values.get("object-lock-retain-until-date").map(Vec::as_slice), Some(&["2030-01-01T00:00:00.000Z".to_string()][..]));
    assert_eq!(values.get("object-lock-legal-hold").map(Vec::as_slice), Some(&["ON".to_string()][..]));

    let mut none = HashMap::new();
    add_lock_values(&mut none, &headers, CopiedLock::default());
    assert!(none.is_empty(), "a pull that copied no lock supplies no lock condition value");
}

#[test]
fn the_tags_a_pull_writes_become_request_object_tag_values() {
    let mut values = HashMap::new();
    add_tag_values(&mut values, "owner=me&class=secret");

    assert_eq!(values.get("RequestObjectTag/class").map(Vec::as_slice), Some(&["secret".to_string()][..]));
    assert_eq!(values.get("RequestObjectTag/owner").map(Vec::as_slice), Some(&["me".to_string()][..]));
    let mut keys = values.get("RequestObjectTagKeys").expect("the keys of the tags are listed on their own").clone();
    keys.sort();
    assert_eq!(keys, vec!["class".to_string(), "owner".to_string()]);
}

#[test]
fn a_tag_text_that_does_not_parse_adds_no_values() {
    let mut values = HashMap::new();
    add_tag_values(&mut values, "class=secret&class=open");
    assert!(values.is_empty(), "the same tag key twice is not a tag set at all");
}

#[test]
fn the_writes_of_a_pull_are_its_put_plus_a_permission_for_everything_it_copies() {
    let user_defined = map(&[("x-amz-tagging", "class=secret"), ("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2030-01-01T00:00:00.000Z"), ("x-amz-object-lock-legal-hold", "ON")]);
    let write = PullWrite { bucket: "dst", object: "a.jpg", version_id: "v1", keeps_version: true, user_defined: &user_defined, copied_lock: CopiedLock { retention: true, legal_hold: true } };
    let requests = pull_authz_requests(&write);

    assert_eq!(requests.iter().map(|request| request.action).collect::<Vec<_>>(), vec![policy::PUT_OBJECT_ACTION, policy::REPLICATE_OBJECT_ACTION, policy::PUT_OBJECT_TAGGING_ACTION, policy::PUT_OBJECT_RETENTION_ACTION, policy::PUT_OBJECT_LEGAL_HOLD_ACTION]);
    for request in &requests {
        assert_eq!((request.bucket.as_str(), request.object.as_str(), request.version_id.as_str()), ("dst", "a.jpg", "v1"), "every write of the pull addresses the same version");
        assert!(request.tags_unknown, "a pull does not read the destination version it may replace");
        assert_eq!(request.tags, "", "so it claims no current tag of it");
    }
    let put = &requests[0];
    assert_eq!(put.values.get("object-lock-mode").map(Vec::as_slice), Some(&["GOVERNANCE".to_string()][..]));
    assert_eq!(put.values.get("RequestObjectTag/class").map(Vec::as_slice), Some(&["secret".to_string()][..]));
    assert!(!put.values.contains_key("s3:x-amz-server-side-encryption"), "a pull does not encrypt what it writes");
}

#[test]
fn a_plain_pull_asks_only_for_the_put_of_the_version() {
    let user_defined = map(&[("content-type", "image/jpeg"), ("x-amz-tagging", "")]);
    let write = PullWrite { bucket: "dst", object: "a.jpg", version_id: "", keeps_version: false, user_defined: &user_defined, copied_lock: CopiedLock::default() };
    let requests = pull_authz_requests(&write);

    assert_eq!(requests.len(), 1, "no version to keep, no tags, no lock: one write");
    assert_eq!(requests[0].action, policy::PUT_OBJECT_ACTION);
    assert!(requests[0].values.is_empty(), "an empty tag header is no tag");
}

#[test]
fn the_etag_of_a_multipart_upload_names_the_number_of_its_parts() {
    assert_eq!(multipart_part_count("d41d8cd98f00b204e9800998ecf8427e-3").unwrap(), Some(3));
    assert_eq!(multipart_part_count("d41d8cd98f00b204e9800998ecf8427e").unwrap(), None, "an object written in one part has no part count");
    assert_eq!(multipart_part_count("").unwrap(), None);
    assert_eq!(multipart_part_count("a-b-c").unwrap(), None, "an etag that is not hash-parts names no count");
    let error = multipart_part_count("d41d8cd98f00b204e9800998ecf8427e-x").unwrap_err().to_string();
    assert!(error.contains("invalid digit"), "{error}");
}

#[test]
fn the_info_read_from_an_s3_endpoint_becomes_the_info_a_batch_job_acts_on() {
    let client = s3c::ObjectInfo {
        e_tag: "\"abc-3\"".to_string(),
        key: "the-source-key".to_string(),
        last_modified: at(-100),
        size: 42,
        content_type: "image/jpeg".to_string(),
        expires: at(1000),
        metadata: multi_map(&[("Content-Encoding", "gzip"), ("x-amz-meta-owner", "me")]),
        user_metadata: map(&[("owner", "me")]),
        user_tags: map(&[("class", "secret")]),
        storage_class: "STANDARD".to_string(),
        is_latest: true,
        is_delete_marker: false,
        version_id: "v1".to_string(),
        replication_status: "COMPLETED".to_string(),
        ..Default::default()
    };
    let info = to_object_info("photos", "a.jpg", client);

    assert_eq!((info.bucket.as_str(), info.name.as_str()), ("photos", "a.jpg"), "the key of the endpoint is the one the job asked for, not the one it was listed under");
    assert_eq!((info.size, info.e_tag.as_str(), info.version_id.as_str()), (42, "\"abc-3\"", "v1"));
    assert!(info.is_latest && !info.delete_marker, "the flags of the listing are kept");
    assert_eq!((info.mod_time, info.expires), (at(-100), at(1000)));
    assert_eq!((info.content_type.as_str(), info.content_encoding.as_str()), ("image/jpeg", "gzip"));
    assert_eq!((info.storage_class.as_str(), info.replication_status_internal.as_str()), ("STANDARD", "COMPLETED"));
    assert_eq!(info.user_tags, "class=secret");
    assert_eq!(info.user_defined.get(xhttp::AMZ_STORAGE_CLASS).map(String::as_str), Some("STANDARD"), "the storage class is kept as a header the rewrite writes");
    assert_eq!(info.user_defined.get("x-amz-meta-owner").map(String::as_str), Some("me"));
    assert_eq!(info.user_defined.get("owner").map(String::as_str), Some("me"), "and the stripped user metadata with it");
}

#[test]
fn the_json_of_a_job_record_leaves_out_the_fields_the_api_never_shows() {
    let record = BatchJobInfo { job_id: "job-1".to_string(), job_type: "replicate".to_string(), bucket: "photos".to_string(), object: "a.jpg".to_string(), version: 3, objects: 7, ..Default::default() };
    let fields = serde_json::from_slice::<serde_json::Value>(&batch_job_info_json(&record)).expect("the record is json").as_object().expect("an object").clone();

    assert_eq!(fields.get("jobID").and_then(serde_json::Value::as_str), Some("job-1"));
    assert_eq!(fields.get("objects").and_then(serde_json::Value::as_i64), Some(7));
    for hidden in ["Version", "Bucket", "Object", "mu"] {
        assert!(!fields.contains_key(hidden), "{hidden} is not shown outside the server");
    }
}

#[test]
fn the_record_of_a_job_lives_under_the_batch_jobs_prefix() {
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    assert_eq!(get_job_path(&job), path_join(&[BATCH_JOB_PREFIX, "job-1"]));
}

#[test]
fn a_failed_step_is_logged_and_handed_back_as_it_is() {
    let ctx = Ctx::default();
    assert_eq!(logged(&ctx, Ok(7)).unwrap(), 7);
    assert_eq!(logged::<()>(&ctx, Err(anyhow!("the drive is gone"))).unwrap_err().to_string(), "the drive is gone", "logging does not change the error");
}

#[test]
fn a_job_starts_its_progress_at_the_version_of_its_kind() {
    assert_eq!(first_progress_version(&BatchJobRequest { replicate: Some(BatchJobReplicateV1::default()), ..Default::default() }), BATCH_REPL_VERSION_V1 as i64);
    assert_eq!(first_progress_version(&BatchJobRequest { key_rotate: Some(BatchJobKeyRotateV1::default()), ..Default::default() }), BATCH_KEY_ROTATE_VERSION_V1 as i64);
    assert_eq!(first_progress_version(&BatchJobRequest { expire: Some(BatchJobExpire::default()), ..Default::default() }), BATCH_EXPIRE_VERSION_V1 as i64);
    assert_eq!(first_progress_version(&BatchJobRequest::default()), BATCH_EXPIRE_VERSION_V1 as i64, "a job of no kind never reads a report: its report path fails first");
}

#[test]
fn the_header_of_a_report_file_is_named_by_its_file_name() {
    assert_eq!(report_header_of("batch-jobs/reports/job-1/batch-replicate.bin").unwrap(), (BATCH_REPL_FORMAT, BATCH_REPL_VERSION_V1));
    assert_eq!(report_header_of("batch-jobs/reports/job-1/batch-rotate.bin").unwrap(), (BATCH_KEY_ROTATION_FORMAT as u16, BATCH_KEY_ROTATE_VERSION_V1 as u16));
    assert_eq!(report_header_of("batch-jobs/reports/job-1/batch-expire.bin").unwrap(), (BATCH_EXPIRE_FORMAT as u16, BATCH_EXPIRE_VERSION_V1 as u16));

    assert_eq!(report_header_of("batch-jobs/reports/job-1/notes.txt").unwrap_err().to_string(), "no supported batch job request specified");
    assert_eq!(report_header_of("").unwrap_err().to_string(), "no supported batch job request specified");
}

#[test]
fn a_retention_that_names_a_date_without_a_mode_is_refused() {
    let written = amztime::iso8601_format(at(7 * 24 * 3600));
    let mut metadata = map(&[("x-amz-object-lock-retain-until-date", written.as_str())]);
    let error = pull_object_lock_of(lock_enabled(), &mut metadata).err().expect("a retention the pull refuses");
    assert!(s3lite_errkit::has(&error, &objectlock::ObjectLockError::ObjectLockInvalidHeaders), "{error}");
}

// The far end of a report call that refuses the request instead of answering it.
struct Refusing;

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for Refusing {
    async fn round_trip_streaming(&self, _: http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>) -> anyhow::Result<http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>> {
        Err(anyhow!("the endpoint refused the report call"))
    }
}

#[tokio::test]
async fn an_endpoint_that_refuses_the_report_call_fails_the_call() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.repl.set_instance_transport(Arc::new(Refusing));
    let info = BatchJobInfo { job_id: "job-1".to_string(), ..Default::default() };

    let outcome = notify_endpoint(&app.repl, &Ctx::background(), &info, "https://target.example.com/notify", "Bearer report-token").await;
    let error = outcome.err().expect("an endpoint that refuses the call has not reported the job");
    assert_eq!(error.to_string(), "the endpoint refused the report call", "the failure of the call is what the caller learns, not a status the endpoint never sent");
}
