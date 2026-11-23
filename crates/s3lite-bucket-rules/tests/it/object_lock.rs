//! Object lock: bucket configuration, object retention / legal hold documents and request headers.
use crate::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE, AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE,
    AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, Config, LEGAL_HOLD_OFF, LEGAL_HOLD_ON, RET_COMPLIANCE,
    RET_GOVERNANCE, is_object_lock_governance_bypass_set, is_object_lock_legal_hold_requested,
    is_object_lock_requested, is_object_lock_retention_requested, parse_legal_hold_status,
    parse_object_legal_hold, parse_object_lock_config, parse_object_lock_legal_hold_headers,
    parse_object_lock_retention_headers, parse_object_retention, parse_ret_mode,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use http::{HeaderMap, HeaderName, HeaderValue};

fn config(body: &str) -> anyhow::Result<Config> {
    let doc = s3_doc("ObjectLockConfiguration", body);
    parse_object_lock_config(&mut doc.as_bytes())
}

fn rule(retention: &str) -> String {
    format!(
        "<ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention>{retention}</DefaultRetention></Rule>"
    )
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut header_map = HeaderMap::new();
    for (k, value) in pairs {
        header_map.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    header_map
}

#[test]
fn a_bucket_default_retention_in_days_or_years_converts_to_a_validity() {
    let days = config(&rule("<Mode>GOVERNANCE</Mode><Days>30</Days>")).unwrap();
    assert!(days.enabled());
    let retention = days.to_retention();
    assert_eq!((retention.mode.0.as_str(), retention.lock_enabled, retention.validity.num_days()), ("GOVERNANCE", true, 30));
    let years = config(&rule("<Mode>COMPLIANCE</Mode><Years>2</Years>")).unwrap().to_retention();
    assert!((730..=731).contains(&years.validity.num_days()), "{:?}", years.validity);
    assert_eq!(years.mode.0, "COMPLIANCE");
}

#[test]
fn only_enabled_is_a_legal_object_lock_state_and_the_rule_is_optional() {
    let bare = config("<ObjectLockEnabled>Enabled</ObjectLockEnabled>").unwrap();
    assert!(bare.rule.is_none() && !bare.to_retention().mode.valid());
    assert!(config("<ObjectLockEnabled>Disabled</ObjectLockEnabled>").is_err());
    assert!(config("").is_err());
}

#[test]
fn default_retention_is_validated() {
    let cases = [
        ("<Mode>GOVERNANCE</Mode>", "either Days or Years"),
        ("<Mode>GOVERNANCE</Mode><Days>1</Days><Years>1</Years>", "not both"),
        ("<Mode>NONE</Mode><Days>1</Days>", "unknown retention mode"),
        ("<Mode>GOVERNANCE</Mode><Days>0</Days>", "positive integer"),
        ("<Mode>GOVERNANCE</Mode><Days>36501</Days>", "too large"),
        ("<Mode>GOVERNANCE</Mode><Years>101</Years>", "too large"),
    ];
    for (retention, needle) in cases {
        let error = config(&rule(retention)).expect_err(retention);
        assert!(error.to_string().contains(needle), "{retention}: {error}");
    }
    config(&rule("<Mode>GOVERNANCE</Mode><Days>36500</Days>")).unwrap();
    config(&rule("<Mode>COMPLIANCE</Mode><Years>100</Years>")).unwrap();
}

#[test]
fn the_config_display_is_the_audit_log_form() {
    let test_config = config(&rule("<Mode>COMPLIANCE</Mode><Years>1</Years>")).unwrap();
    assert_eq!(test_config.to_string(), "Enabled: true, Mode: COMPLIANCE, Years: 1");
}

#[test]
fn a_document_over_four_kib_is_cut_and_therefore_malformed() {
    let long = format!("<!-- {} -->{}", "x".repeat(5000), rule("<Mode>GOVERNANCE</Mode><Days>1</Days>"));
    assert!(config(&long).is_err());
}

#[test]
fn retention_modes_and_legal_hold_values() {
    assert!(RET_GOVERNANCE.valid() && RET_COMPLIANCE.valid() && !parse_ret_mode("forever").valid());
    assert_eq!(parse_ret_mode("governance"), *RET_GOVERNANCE, "header values are case-insensitive");
    assert!(LEGAL_HOLD_ON.valid() && LEGAL_HOLD_OFF.valid() && !parse_legal_hold_status("maybe").valid());
    assert_eq!(parse_legal_hold_status("off"), *LEGAL_HOLD_OFF);
}

fn retention_xml(mode: &str, until: &str) -> String {
    let date = if until.is_empty() { String::new() } else { format!("<RetainUntilDate>{until}</RetainUntilDate>") };
    s3_doc("Retention", &format!("<Mode>{mode}</Mode>{date}"))
}

#[test]
fn object_retention_documents_need_a_mode_and_a_future_date_together() {
    let ok = parse_object_retention(&mut retention_xml("COMPLIANCE", "2999-01-01T00:00:00Z").as_bytes()).unwrap();
    assert_eq!(ok.mode.0, "COMPLIANCE");
    assert!(!ok.retain_until_date.is_zero());
    let cases = [
        ("bad mode", retention_xml("FOREVER", "2999-01-01T00:00:00Z")),
        ("mode without date", retention_xml("GOVERNANCE", "")),
        ("date in the past", retention_xml("GOVERNANCE", "2001-01-01T00:00:00Z")),
        ("date without mode", s3_doc("Retention", "<RetainUntilDate>2999-01-01T00:00:00Z</RetainUntilDate>")),
    ];
    for (name, doc) in cases {
        assert!(parse_object_retention(&mut doc.as_bytes()).is_err(), "{name}");
    }
    let clearing = parse_object_retention(&mut s3_doc("Retention", "").as_bytes()).unwrap();
    assert!(clearing.mode.0.is_empty() && clearing.retain_until_date.is_zero(), "an empty document clears retention");
}

#[test]
fn legal_hold_documents_accept_on_and_off_only() {
    let hold = |status: &str| parse_object_legal_hold(&mut s3_doc("LegalHold", &format!("<Status>{status}</Status>")).as_bytes());
    assert_eq!(hold("ON").unwrap().status, *LEGAL_HOLD_ON);
    assert_eq!(hold("OFF").unwrap().status, *LEGAL_HOLD_OFF);
    assert!(hold("MAYBE").is_err() && hold("on").is_err());
}

#[test]
fn request_headers_are_detected_and_parsed() {
    let header_map = headers(&[(AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z")]);
    assert!(is_object_lock_retention_requested(&header_map) && is_object_lock_requested(&header_map) && !is_object_lock_legal_hold_requested(&header_map));
    let (mode, date) = parse_object_lock_retention_headers(&header_map, false).unwrap();
    assert_eq!(mode.0, "GOVERNANCE");
    assert!(!date.is_zero());
    assert!(is_object_lock_governance_bypass_set(&headers(&[(AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE, "TRUE")])));
    assert!(!is_object_lock_governance_bypass_set(&headers(&[(AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE, "false")])));
    assert!(is_object_lock_legal_hold_requested(&headers(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")])));
}

#[test]
fn bad_retention_headers_name_the_failure() {
    let past = headers(&[(AMZ_OBJECT_LOCK_MODE, "COMPLIANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2001-01-01T00:00:00Z")]);
    assert!(parse_object_lock_retention_headers(&past, false).is_err());
    assert!(parse_object_lock_retention_headers(&past, true).is_ok(), "heal and replication may carry past dates");
    let only_mode = headers(&[(AMZ_OBJECT_LOCK_MODE, "COMPLIANCE")]);
    assert!(parse_object_lock_retention_headers(&only_mode, false).is_err());
    let bad_mode = headers(&[(AMZ_OBJECT_LOCK_MODE, "NOPE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2999-01-01T00:00:00Z")]);
    assert!(parse_object_lock_retention_headers(&bad_mode, false).is_err());
    let bad_date = headers(&[(AMZ_OBJECT_LOCK_MODE, "COMPLIANCE"), (AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "tomorrow")]);
    assert!(parse_object_lock_retention_headers(&bad_date, false).is_err());
}

#[test]
fn legal_hold_headers_accept_on_and_off_only() {
    let on = parse_object_lock_legal_hold_headers(&headers(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")])).unwrap();
    assert_eq!(on.status, *LEGAL_HOLD_ON);
    assert!(parse_object_lock_legal_hold_headers(&headers(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "x")])).is_err());
    let lower = parse_object_lock_legal_hold_headers(&headers(&[(AMZ_OBJECT_LOCK_LEGAL_HOLD, "off")])).unwrap();
    assert_eq!(lower.status, *LEGAL_HOLD_OFF);
    assert!(parse_object_lock_legal_hold_headers(&HeaderMap::new()).unwrap().is_blank(), "no header, no legal hold");
}
