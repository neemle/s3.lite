use super::*;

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
