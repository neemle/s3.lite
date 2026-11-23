//! Object lock: retention and legal hold as stored in object metadata, request headers, documents and bucket defaults.
use crate::common::{at, s3_doc};
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_bucket_rules::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, Config,
    ConfigRule, DefaultRetention, LEGAL_HOLD_OFF, LEGAL_HOLD_ON, LegalHoldStatus, ObjectLegalHold,
    ObjectLockError, ObjectRetention, RET_COMPLIANCE, RET_GOVERNANCE, RetMode, Retention,
    RetentionDate, filter_object_lock_metadata, get_object_legal_hold_meta,
    get_object_retention_meta, is_object_lock_governance_bypass_set,
    is_object_lock_legal_hold_requested, is_object_lock_requested,
    is_object_lock_retention_requested, parse_legal_hold_status, parse_object_legal_hold,
    parse_object_lock_config, parse_object_lock_legal_hold_headers,
    parse_object_lock_retention_headers, parse_object_retention, parse_ret_mode,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (key, value) in pairs {
        map.insert(HeaderName::from_bytes(key.as_bytes()).expect("a header name"), HeaderValue::from_str(value).expect("a header value"));
    }
    map
}

#[test]
fn every_failure_has_its_documented_message() {
    let messages = [
        (ObjectLockError::MalformedBucketObjectConfig, "invalid bucket object lock config"),
        (ObjectLockError::InvalidRetentionDate, "date must be provided in ISO 8601 format"),
        (ObjectLockError::PastObjectLockRetainDate, "the retain until date must be in the future"),
        (ObjectLockError::UnknownWORMModeDirective, "unknown WORM mode directive"),
        (
            ObjectLockError::ObjectLockMissingContentMD5,
            "content-MD5 HTTP header is required for Put Object requests with Object Lock parameters",
        ),
        (
            ObjectLockError::ObjectLockInvalidHeaders,
            "x-amz-object-lock-retain-until-date and x-amz-object-lock-mode must both be supplied",
        ),
        (
            ObjectLockError::MalformedXML,
            "the XML you provided was not well-formed or did not validate against our published schema",
        ),
    ];
    for (error, message) in messages {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn modes_and_hold_states_print_and_parse_case_insensitively() {
    assert_eq!((RET_GOVERNANCE.to_string(), RET_COMPLIANCE.to_string()), ("GOVERNANCE".to_string(), "COMPLIANCE".to_string()));
    assert_eq!((LEGAL_HOLD_ON.to_string(), LEGAL_HOLD_OFF.to_string()), ("ON".to_string(), "OFF".to_string()));
    assert_eq!(parse_ret_mode("governance"), *RET_GOVERNANCE);
    assert_eq!(parse_ret_mode("Compliance"), *RET_COMPLIANCE);
    assert_eq!(parse_legal_hold_status("on"), *LEGAL_HOLD_ON);
    assert_eq!(parse_legal_hold_status("Off"), *LEGAL_HOLD_OFF);
    assert_eq!(parse_ret_mode("x"), RetMode::default());
    assert_eq!(parse_legal_hold_status("x"), LegalHoldStatus::default());
}

#[test]
fn a_bucket_default_retention_keeps_objects_for_its_validity() {
    let one_day = Retention { validity: chrono::Duration::days(1), ..Default::default() };
    assert!(one_day.retain(Timestamp::now()), "created just now");
    assert!(!one_day.retain(at(2001, 1, 1, 0, 0)), "created long ago");
}

#[test]
fn a_bucket_configuration_prints_for_the_audit_log() {
    let default_retention = |mode: &str, days: Option<u64>, years: Option<u64>| ConfigRule {
        default_retention: DefaultRetention { mode: RetMode(mode.into()), days, years },
    };
    let config = |enabled: &str, rule: Option<ConfigRule>| Config { object_lock_enabled: enabled.into(), rule, ..Default::default() };
    let cases = [
        (config("Enabled", None), "Enabled: true"),
        (config("Disabled", None), "Enabled: false"),
        (config("Enabled", Some(default_retention("GOVERNANCE", Some(30), None))), "Enabled: true, Mode: GOVERNANCE, Days: 30"),
        (config("Enabled", Some(default_retention("COMPLIANCE", None, Some(2)))), "Enabled: true, Mode: COMPLIANCE, Years: 2"),
        (config("Enabled", Some(default_retention("", None, Some(5)))), "Enabled: true, Years: 5"),
    ];
    for (config, text) in cases {
        assert_eq!(config.to_string(), text);
    }
}

#[test]
fn default_retention_periods_must_be_positive() {
    let document = |retention: &str| {
        let body = format!("<ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention>{retention}</DefaultRetention></Rule>");
        parse_object_lock_config(&mut s3_doc("ObjectLockConfiguration", &body).as_bytes())
    };
    let error = document("<Mode>GOVERNANCE</Mode><Years>0</Years>").expect_err("zero years");
    assert!(error.to_string().contains("positive integer value for 'Years'"), "{error}");
    let error = document("<Mode>GOVERNANCE</Mode><Days>0</Days>").expect_err("zero days");
    assert!(error.to_string().contains("positive integer value for 'Days'"), "{error}");
    document("<Mode>COMPLIANCE</Mode><Years>1</Years>").expect("one year");
}

#[test]
fn retention_documents_are_checked_against_the_clock_and_the_mode() {
    let document = |body: &str| parse_object_retention(&mut s3_doc("Retention", body).as_bytes());
    let future = "<RetainUntilDate>2999-01-01T00:00:00Z</RetainUntilDate>";
    let cases = [
        (format!("<Mode>BOGUS</Mode>{future}"), "unknown WORM mode"),
        ("<Mode>GOVERNANCE</Mode>".to_string(), "not well-formed"),
        (future.to_string(), "not well-formed"),
        ("<Mode>GOVERNANCE</Mode><RetainUntilDate>2001-01-01T00:00:00Z</RetainUntilDate>".to_string(), "must be in the future"),
        ("<Mode>GOVERNANCE</Mode><RetainUntilDate>tomorrow</RetainUntilDate>".to_string(), "ISO 8601"),
    ];
    for (body, needle) in cases {
        let error = document(&body).expect_err(&body);
        assert!(error.to_string().contains(needle), "{body}: {error}");
    }
    let retention = document(&format!("<Mode>COMPLIANCE</Mode>{future}")).expect("a valid retention");
    assert_eq!(retention.mode, *RET_COMPLIANCE);
    assert_eq!(retention.retain_until_date.time, Some(at(2999, 1, 1, 0, 0)));
    assert!(retention.to_string().starts_with("Mode: COMPLIANCE, RetainUntilDate: Some("), "{retention}");
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("reset"))
        }
    }
    assert!(parse_object_retention(&mut Broken).is_err());
}

#[test]
fn retention_dates_compare_parse_and_print() {
    let date = RetentionDate { time: Some(at(2024, 1, 1, 0, 0)) };
    assert_retention_dates_compare(&date);
    assert_retention_dates_parse(&date);
    assert_lock_documents_print(date);
}

fn assert_retention_dates_compare(date: &RetentionDate) {
    assert!(!date.is_zero() && date.before(at(2025, 1, 1, 0, 0)) && !date.before(at(2023, 1, 1, 0, 0)));
    assert!(RetentionDate::default().is_zero() && RetentionDate::default().before(at(2023, 1, 1, 0, 0)));
}

fn assert_retention_dates_parse(date: &RetentionDate) {
    let mut parsed = RetentionDate::default();
    parsed.unmarshal_xml("2024-01-01T00:00:00Z").expect("a date");
    assert_eq!(parsed.time, date.time);
    assert!(parsed.unmarshal_xml("junk").is_err());
    assert_eq!(parsed.time, date.time, "a failed parse keeps the old value");
    assert!(parsed.marshal_xml().expect("a date prints").starts_with("2024-01-01T00:00:00"));
    assert_eq!(RetentionDate::default().marshal_xml(), None);
}

fn assert_lock_documents_print(date: RetentionDate) {
    let retention = ObjectRetention { mode: RET_GOVERNANCE.clone(), retain_until_date: date, ..Default::default() };
    let text = quick_xml::se::to_string(&retention).expect("serialize");
    assert!(text.contains("<Mode>GOVERNANCE</Mode>") && text.contains("<RetainUntilDate>2024-01-01T00:00:00"), "{text}");
    let empty = quick_xml::se::to_string(&ObjectRetention::default()).expect("serialize");
    assert!(empty.contains("RetainUntilDate") && !empty.contains("<Mode>"), "{empty}");
    let hold = quick_xml::se::to_string(&ObjectLegalHold { status: LEGAL_HOLD_ON.clone(), ..Default::default() }).expect("serialize");
    assert!(hold.contains("<Status>ON</Status>"), "{hold}");
    assert!(!quick_xml::se::to_string(&ObjectLegalHold::default()).expect("serialize").contains("<Status>"));
}

#[test]
fn request_headers_tell_which_lock_parameters_are_present() {
    let mode = headers(&[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]);
    let until = headers(&[(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z")]);
    let hold = headers(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]);
    let none = HeaderMap::new();
    for (map, retention, legal_hold) in [(&mode, true, false), (&until, true, false), (&hold, false, true), (&none, false, false)] {
        assert_eq!(is_object_lock_retention_requested(map), retention);
        assert_eq!(is_object_lock_legal_hold_requested(map), legal_hold);
        assert_eq!(is_object_lock_requested(map), retention || legal_hold);
    }
}

#[test]
fn both_retention_headers_are_required() {
    let missing = [
        headers(&[]),
        headers(&[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]),
        headers(&[(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z")]),
    ];
    for map in missing {
        let error = parse_object_lock_retention_headers(&map, false).expect_err("one header is not enough");
        assert!(error.to_string().contains("must both be supplied"), "{error}");
    }
}

#[test]
fn headers_that_are_not_text_count_as_empty() {
    let mut map = HeaderMap::new();
    map.insert(HeaderName::from_static("x-amz-bypass-governance-retention"), HeaderValue::from_bytes(b"\xff").expect("opaque bytes"));
    assert!(!is_object_lock_governance_bypass_set(&map));
    map.insert(HeaderName::from_static("x-amz-object-lock-legal-hold"), HeaderValue::from_bytes(b"\xff").expect("opaque bytes"));
    assert!(parse_object_lock_legal_hold_headers(&map).is_err(), "an unreadable value is not ON or OFF");
}

#[test]
fn retention_is_read_from_metadata_whatever_the_key_case() {
    let exact = metadata(&[(AMZ_OBJECT_LOCK_MODE, "governance"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z")]);
    let lower = metadata(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", "2999-01-01T00:00:00Z")]);
    let shouting = metadata(&[("X-AMZ-OBJECT-LOCK-MODE", "COMPLIANCE"), ("X-AMZ-OBJECT-LOCK-RETAIN-UNTIL-DATE", "2999-01-01T00:00:00Z")]);
    for (map, mode) in [(&exact, &*RET_GOVERNANCE), (&lower, &*RET_COMPLIANCE), (&shouting, &*RET_COMPLIANCE)] {
        let retention = get_object_retention_meta(map);
        assert_eq!(&retention.mode, mode);
        assert_eq!(retention.retain_until_date.time, Some(at(2999, 1, 1, 0, 0)));
        assert_eq!(retention.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");
    }
    let no_date = get_object_retention_meta(&metadata(&[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]));
    assert!(no_date.mode.valid() && no_date.retain_until_date.is_zero());
    let bad_date = get_object_retention_meta(&metadata(&[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "junk")]));
    assert!(bad_date.retain_until_date.is_zero());
    let nothing = get_object_retention_meta(&metadata(&[]));
    assert!(!nothing.mode.valid() && nothing.xmlns.is_empty());
}

#[test]
fn legal_hold_is_read_from_metadata() {
    assert_eq!(get_object_legal_hold_meta(&metadata(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "on")])).status, *LEGAL_HOLD_ON);
    assert_eq!(get_object_legal_hold_meta(&metadata(&[("x-amz-object-lock-legal-hold", "OFF")])).status, *LEGAL_HOLD_OFF);
    assert!(!get_object_legal_hold_meta(&metadata(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "perhaps")])).status.valid());
    assert!(get_object_legal_hold_meta(&metadata(&[])).is_blank());
}

#[test]
fn lock_metadata_is_filtered_for_readers_without_the_permission() {
    let stored = metadata(&[
        (AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"),
        (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z"),
        (AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
        ("x-amz-meta-a", "1"),
    ]);
    let keys = |filter_retention: bool, filter_legal_hold: bool| {
        let mut keys: Vec<String> = filter_object_lock_metadata(&stored, filter_retention, filter_legal_hold).into_keys().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(false, false).len(), 4, "nothing is filtered");
    assert_eq!(keys(true, false), vec![AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "x-amz-meta-a".to_string()]);
    assert_eq!(
        keys(false, true),
        vec![AMZ_OBJECT_LOCK_MODE.to_string(), AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_string(), "x-amz-meta-a".to_string()]
    );
    assert_eq!(keys(true, true), vec!["x-amz-meta-a".to_string()]);
    let invalid = metadata(&[("X-AMZ-OBJECT-LOCK-MODE", "NONE"), (AMZ_OBJECT_LOCK_LEGAL_HOLD, "perhaps"), ("x-amz-meta-a", "1")]);
    let kept: Vec<String> = filter_object_lock_metadata(&invalid, false, false).into_keys().collect();
    assert_eq!(kept, vec!["x-amz-meta-a".to_string()], "values that are no lock state are dropped, whatever the key case");
    assert_eq!(stored.len(), 4, "the input is not modified");
}

#[test]
fn legal_hold_documents_are_read_element_by_element() {
    let document = |body: &str| parse_object_legal_hold(&mut s3_doc("LegalHold", body).as_bytes());
    assert_eq!(document("<Status>ON</Status>").expect("on").status, *LEGAL_HOLD_ON);
    assert_eq!(parse_object_legal_hold(&mut &b"<ObjectLockLegalHold><Status>OFF</Status></ObjectLockLegalHold>"[..]).expect("off").status, *LEGAL_HOLD_OFF);
    for (reader, needle) in [
        (s3_doc("LegalHold", "<Bogus>x</Bogus>"), "expected element type <Status> but have <Bogus>"),
        (s3_doc("Other", "<Status>ON</Status>"), "expected element type <LegalHold>/<ObjectLockLegalHold> but have <Other>"),
        (s3_doc("LegalHold", "<Status>MAYBE</Status>"), "not well-formed"),
        ("<LegalHold><Status>ON".to_string(), ""),
        ("<LegalHold></Other>".to_string(), ""),
    ] {
        let error = parse_object_legal_hold(&mut reader.as_bytes()).expect_err(&reader);
        assert!(error.to_string().contains(needle), "{reader}: {error}");
    }
}

#[test]
fn a_retention_date_element_must_hold_text() {
    let document = s3_doc("Retention", "<Mode>GOVERNANCE</Mode><RetainUntilDate><x/></RetainUntilDate>");
    assert!(parse_object_retention(&mut document.as_bytes()).is_err());
}
