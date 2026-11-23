//! Retention checks when the NTP server named by `S3LITE_NTP_SERVER` cannot be used: they fail closed.
//! The clock is read from the environment once per process, so the test runs itself again as a child process whose
//! environment names a server that answers with garbage.
use super::common::{at, s3_doc};
use super::ntp_clock::ScriptedServer;
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_bucket_rules::internal::bucket::lifecycle::{new_evaluator, Lifecycle, ObjectOpts};
use s3lite_bucket_rules::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, Retention, parse_object_lock_config,
    parse_object_lock_retention_headers, parse_object_retention, utc_now_ntp,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use std::collections::HashMap;
use std::process::Command;

const CHILD_MARKER: &str = "S3LITE_TEST_NTP_CHILD";
const TEST_NAME: &str = "clock_failure::retention_checks_fail_closed_when_the_ntp_server_is_unusable";

#[test]
fn retention_checks_fail_closed_when_the_ntp_server_is_unusable() {
    if std::env::var_os(CHILD_MARKER).is_some() {
        return checks_with_an_unusable_clock();
    }
    let server = ScriptedServer::answering(vec![0u8; 10]);
    let output = Command::new(std::env::current_exe().expect("the test binary"))
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env("S3LITE_NTP_SERVER", &server.address)
        .env(CHILD_MARKER, "1")
        .output()
        .expect("the test binary starts again");
    let report = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{report}");
    assert!(report.contains("1 passed"), "the child must have run the checks: {report}");
}

fn checks_with_an_unusable_clock() {
    assert!(utc_now_ntp().is_err(), "the server answers nonsense");

    let one_day = Retention { validity: chrono::Duration::days(1), ..Default::default() };
    assert!(one_day.retain(at(2001, 1, 1, 0, 0)), "without a clock the object stays retained");

    assert_default_retention_without_clock();
    assert_retention_document_without_clock();
    assert_retention_headers_without_clock();
    assert_object_counts_as_locked_without_clock();
}

fn assert_default_retention_without_clock() {
    let config = parse_object_lock_config(
        &mut s3_doc(
            "ObjectLockConfiguration",
            "<ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>30</Days></DefaultRetention></Rule>",
        )
        .as_bytes(),
    )
    .expect("a valid configuration");
    let retention = config.to_retention();
    assert!(retention.lock_enabled && retention.mode.valid(), "the mode is kept");
    assert_eq!(retention.validity, chrono::Duration::zero(), "no validity is derived without a clock");
}

fn assert_retention_document_without_clock() {
    let document = s3_doc("Retention", "<Mode>GOVERNANCE</Mode><RetainUntilDate>2999-01-01T00:00:00Z</RetainUntilDate>");
    let error = parse_object_retention(&mut document.as_bytes()).expect_err("no clock, no retention change");
    assert!(error.to_string().contains("must be in the future"), "{error}");
}

fn assert_retention_headers_without_clock() {
    let mut headers = HeaderMap::new();
    headers.insert(HeaderName::from_static("x-amz-object-lock-mode"), HeaderValue::from_static("COMPLIANCE"));
    headers.insert(
        HeaderName::from_static("x-amz-object-lock-retain-until-date"),
        HeaderValue::from_static("2999-01-01T00:00:00Z"),
    );
    let error = parse_object_lock_retention_headers(&headers, false).expect_err("no clock, no retention headers");
    assert!(error.to_string().contains("must be in the future"), "{error}");
}

fn assert_object_counts_as_locked_without_clock() {
    let evaluator = new_evaluator(Lifecycle::default()).with_lock_retention(Some(Retention { lock_enabled: true, ..Default::default() }));
    let retained_in_the_past = ObjectOpts {
        user_defined: HashMap::from([
            (AMZ_OBJECT_LOCK_MODE.to_string(), "GOVERNANCE".to_string()),
            (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_string(), "2001-01-01T00:00:00Z".to_string()),
        ]),
        ..Default::default()
    };
    assert!(evaluator.is_object_locked(&retained_in_the_past), "an unreadable clock counts as locked");
}
