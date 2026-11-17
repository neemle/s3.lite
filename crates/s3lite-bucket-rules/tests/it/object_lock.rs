//! Object lock: bucket configuration, object retention / legal hold documents and request headers.
use super::common::*;
use s3lite_bucket_rules::internal::bucket::object::lock::*;
use http::{HeaderMap, HeaderName, HeaderValue};

fn config(body: &str) -> anyhow::Result<Config> {
    let doc = s3_doc("ObjectLockConfiguration", body);
    ParseObjectLockConfig(&mut doc.as_bytes())
}

fn rule(retention: &str) -> String {
    format!(
        "<ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention>{retention}</DefaultRetention></Rule>"
    )
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
    }
    h
}

#[test]
fn a_bucket_default_retention_in_days_or_years_converts_to_a_validity() {
    let days = config(&rule("<Mode>GOVERNANCE</Mode><Days>30</Days>")).unwrap();
    assert!(days.Enabled());
    let r = days.ToRetention();
    assert_eq!((r.Mode.0.as_str(), r.LockEnabled, r.Validity.num_days()), ("GOVERNANCE", true, 30));
    let years = config(&rule("<Mode>COMPLIANCE</Mode><Years>2</Years>")).unwrap().ToRetention();
    assert!((730..=731).contains(&years.Validity.num_days()), "{:?}", years.Validity);
    assert_eq!(years.Mode.0, "COMPLIANCE");
}

#[test]
fn only_enabled_is_a_legal_object_lock_state_and_the_rule_is_optional() {
    let bare = config("<ObjectLockEnabled>Enabled</ObjectLockEnabled>").unwrap();
    assert!(bare.Rule.is_none() && !bare.ToRetention().Mode.Valid());
    assert!(config("<ObjectLockEnabled>Disabled</ObjectLockEnabled>").is_err());
    assert!(config("").is_err());
    assert_eq!(NewObjectLockConfig().ObjectLockEnabled, Enabled);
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
        let err = config(&rule(retention)).expect_err(retention);
        assert!(err.to_string().contains(needle), "{retention}: {err}");
    }
    config(&rule("<Mode>GOVERNANCE</Mode><Days>36500</Days>")).unwrap();
    config(&rule("<Mode>COMPLIANCE</Mode><Years>100</Years>")).unwrap();
}

#[test]
fn the_config_display_is_the_audit_log_form() {
    let c = config(&rule("<Mode>COMPLIANCE</Mode><Years>1</Years>")).unwrap();
    assert_eq!(c.to_string(), "Enabled: true, Mode: COMPLIANCE, Years: 1");
}

#[test]
fn a_document_over_four_kib_is_cut_and_therefore_malformed() {
    let long = format!("<!-- {} -->{}", "x".repeat(5000), rule("<Mode>GOVERNANCE</Mode><Days>1</Days>"));
    assert!(config(&long).is_err());
}

#[test]
fn retention_modes_and_legal_hold_values() {
    assert!(RetGovernance.Valid() && RetCompliance.Valid() && !parseRetMode("forever").Valid());
    assert_eq!(parseRetMode("governance"), *RetGovernance, "header values are case-insensitive");
    assert!(LegalHoldOn.Valid() && LegalHoldOff.Valid() && !parseLegalHoldStatus("maybe").Valid());
    assert_eq!(parseLegalHoldStatus("off"), *LegalHoldOff);
}

fn retention_xml(mode: &str, until: &str) -> String {
    let date = if until.is_empty() { String::new() } else { format!("<RetainUntilDate>{until}</RetainUntilDate>") };
    s3_doc("Retention", &format!("<Mode>{mode}</Mode>{date}"))
}

#[test]
fn object_retention_documents_need_a_mode_and_a_future_date_together() {
    let ok = ParseObjectRetention(&mut retention_xml("COMPLIANCE", "2999-01-01T00:00:00Z").as_bytes()).unwrap();
    assert_eq!(ok.Mode.0, "COMPLIANCE");
    assert!(!ok.RetainUntilDate.IsZero());
    let cases = [
        ("bad mode", retention_xml("FOREVER", "2999-01-01T00:00:00Z")),
        ("mode without date", retention_xml("GOVERNANCE", "")),
        ("date in the past", retention_xml("GOVERNANCE", "2001-01-01T00:00:00Z")),
        ("date without mode", s3_doc("Retention", "<RetainUntilDate>2999-01-01T00:00:00Z</RetainUntilDate>")),
    ];
    for (name, doc) in cases {
        assert!(ParseObjectRetention(&mut doc.as_bytes()).is_err(), "{name}");
    }
    let clearing = ParseObjectRetention(&mut s3_doc("Retention", "").as_bytes()).unwrap();
    assert!(clearing.Mode.0.is_empty() && clearing.RetainUntilDate.IsZero(), "an empty document clears retention");
}

#[test]
fn legal_hold_documents_accept_on_and_off_only() {
    let hold = |s: &str| ParseObjectLegalHold(&mut s3_doc("LegalHold", &format!("<Status>{s}</Status>")).as_bytes());
    assert_eq!(hold("ON").unwrap().Status, *LegalHoldOn);
    assert_eq!(hold("OFF").unwrap().Status, *LegalHoldOff);
    assert!(hold("MAYBE").is_err() && hold("on").is_err());
}

#[test]
fn request_headers_are_detected_and_parsed() {
    let h = headers(&[(AmzObjectLockMode, "GOVERNANCE"), (AmzObjectLockRetainUntilDate, "2999-01-01T00:00:00Z")]);
    assert!(IsObjectLockRetentionRequested(&h) && IsObjectLockRequested(&h) && !IsObjectLockLegalHoldRequested(&h));
    let (mode, date) = ParseObjectLockRetentionHeaders(&h, false).unwrap();
    assert_eq!(mode.0, "GOVERNANCE");
    assert!(!date.IsZero());
    assert!(IsObjectLockGovernanceBypassSet(&headers(&[(AmzObjectLockBypassRetGovernance, "TRUE")])));
    assert!(!IsObjectLockGovernanceBypassSet(&headers(&[(AmzObjectLockBypassRetGovernance, "false")])));
    assert!(IsObjectLockLegalHoldRequested(&headers(&[(AmzObjectLockLegalHold, "ON")])));
}

#[test]
fn bad_retention_headers_name_the_failure() {
    let past = headers(&[(AmzObjectLockMode, "COMPLIANCE"), (AmzObjectLockRetainUntilDate, "2001-01-01T00:00:00Z")]);
    assert!(ParseObjectLockRetentionHeaders(&past, false).is_err());
    assert!(ParseObjectLockRetentionHeaders(&past, true).is_ok(), "heal and replication may carry past dates");
    let only_mode = headers(&[(AmzObjectLockMode, "COMPLIANCE")]);
    assert!(ParseObjectLockRetentionHeaders(&only_mode, false).is_err());
    let bad_mode = headers(&[(AmzObjectLockMode, "NOPE"), (AmzObjectLockRetainUntilDate, "2999-01-01T00:00:00Z")]);
    assert!(ParseObjectLockRetentionHeaders(&bad_mode, false).is_err());
    let bad_date = headers(&[(AmzObjectLockMode, "COMPLIANCE"), (AmzObjectLockRetainUntilDate, "tomorrow")]);
    assert!(ParseObjectLockRetentionHeaders(&bad_date, false).is_err());
}

#[test]
fn legal_hold_headers_accept_on_and_off_only() {
    let on = ParseObjectLockLegalHoldHeaders(&headers(&[(AmzObjectLockLegalHold, "ON")])).unwrap();
    assert_eq!(on.Status, *LegalHoldOn);
    assert!(ParseObjectLockLegalHoldHeaders(&headers(&[(AmzObjectLockLegalHold, "x")])).is_err());
    let lower = ParseObjectLockLegalHoldHeaders(&headers(&[(AmzObjectLockLegalHold, "off")])).unwrap();
    assert_eq!(lower.Status, *LegalHoldOff);
    assert!(ParseObjectLockLegalHoldHeaders(&HeaderMap::new()).unwrap().IsEmpty(), "no header, no legal hold");
}
