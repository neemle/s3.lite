use super::lock_object::{parse_object_lock_retention_headers_with_clock, parse_object_retention_with_clock};
use super::*;
use ::http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::io::{self, Read};

fn utc(text: &str) -> Timestamp {
    Timestamp(
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&chrono::Utc),
    )
}

fn config(rule: &str) -> String {
    format!("<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled>{rule}</ObjectLockConfiguration>")
}

fn default_retention(mode: &str, interval: &str) -> String {
    format!("<Rule><DefaultRetention><Mode>{mode}</Mode>{interval}</DefaultRetention></Rule>")
}

fn retention_xml(mode: &str, deadline: &str) -> String {
    format!("<Retention><Mode>{mode}</Mode><RetainUntilDate>{deadline}</RetainUntilDate></Retention>")
}

#[test]
fn bucket_default_retention_applies_calendar_days_and_years_and_preserves_config_on_clock_failure() {
    let now = utc("2024-02-29T10:00:00Z");
    let bare = parse_object_lock_config(&mut config("").as_bytes()).unwrap();
    assert!(bare.enabled());
    assert_eq!(bare.to_string(), "Enabled: true");
    assert_eq!(bare.to_retention().validity, chrono::Duration::zero());
    assert!(!Config::default().to_retention().lock_enabled);
    let days =
        parse_object_lock_config(&mut config(&default_retention("GOVERNANCE", "<Days>10</Days>")).as_bytes()).unwrap();
    assert_eq!(days.to_string(), "Enabled: true, Mode: GOVERNANCE, Days: 10");
    let retention = days.to_retention_with_clock(&|| Ok(now));
    assert!(retention.lock_enabled);
    assert_eq!(retention.mode, *RET_GOVERNANCE);
    assert_eq!(retention.validity, chrono::Duration::days(10));
    assert!(retention.retain_with_clock(now, &|| Ok(now)));
    assert!(!retention.retain_with_clock(now, &|| Ok(now + chrono::Duration::days(10))));
    assert!(retention.retain_with_clock(now, &|| Err(anyhow::anyhow!("retention clock unavailable"))));
    let years =
        parse_object_lock_config(&mut config(&default_retention("COMPLIANCE", "<Years>1</Years>")).as_bytes()).unwrap();
    assert_eq!(years.to_string(), "Enabled: true, Mode: COMPLIANCE, Years: 1");
    let retention = years.to_retention_with_clock(&|| Ok(now));
    assert_eq!(retention.validity, chrono::Duration::days(365));
    let unchanged = years.to_retention_with_clock(&|| Err(anyhow::anyhow!("retention clock unavailable")));
    assert!(unchanged.lock_enabled);
    assert_eq!(unchanged.mode, *RET_COMPLIANCE);
    assert_eq!(unchanged.validity, chrono::Duration::zero());
    assert_eq!(
        Config {
            rule: Some(ConfigRule::default()),
            ..Default::default()
        }
        .to_string(),
        "Enabled: false"
    );
    let unset_period = Config {
        rule: Some(ConfigRule::default()),
        ..years.clone()
    };
    assert_eq!(
        unset_period.to_retention_with_clock(&|| Ok(now)).validity,
        chrono::Duration::zero()
    );
    if crate::pkg::env::get_value(NTP_SERVER_ENV, "").is_empty() {
        let future = utc("2126-11-29T12:00:00Z");
        assert!(retention.retain(future));
    }
    let xml = quick_xml::se::to_string(&years).unwrap();
    assert!(xml.starts_with("<ObjectLockConfiguration>"));
    assert_eq!(
        parse_object_lock_config(&mut xml.as_bytes()).unwrap().to_string(),
        years.to_string()
    );
}

#[test]
fn bucket_default_retention_accepts_one_bounded_positive_interval() {
    for (mode, interval, diagnostic) in [
        ("AUDIT", "<Days>1</Days>", "unknown retention mode"),
        ("GOVERNANCE", "", "either Days or Years must be specified"),
        ("GOVERNANCE", "<Days>1</Days><Years>1</Years>", "not both"),
        ("GOVERNANCE", "<Days>0</Days>", "positive integer value for 'Days'"),
        ("GOVERNANCE", "<Days>36501</Days>", "too large for 'Days'"),
        ("COMPLIANCE", "<Years>0</Years>", "positive integer value for 'Years'"),
        ("COMPLIANCE", "<Years>101</Years>", "too large for 'Years'"),
    ] {
        let xml = config(&default_retention(mode, interval));
        let error = parse_object_lock_config(&mut xml.as_bytes()).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{xml}: {error}");
    }
    for interval in ["<Days>36500</Days>", "<Years>100</Years>"] {
        assert!(parse_object_lock_config(&mut config(&default_retention("COMPLIANCE", interval)).as_bytes()).is_ok());
    }
    let disabled =
        b"<ObjectLockConfiguration><ObjectLockEnabled>Disabled</ObjectLockEnabled></ObjectLockConfiguration>";
    assert!(
        parse_object_lock_config(&mut disabled.as_slice())
            .unwrap_err()
            .to_string()
            .contains("only 'Enabled'")
    );
    assert!(parse_object_lock_config(&mut b"<ObjectLockConfiguration><Rule>".as_slice()).is_err());
}

#[test]
fn object_retention_parses_a_clock_relative_deadline_and_preserves_typed_errors() {
    let now = utc("2026-11-30T12:00:00Z");
    let parse = |xml: &str| parse_object_retention_with_clock(&mut xml.as_bytes(), &|| Ok(now));
    let future = "2026-12-01T13:00:00+01:00";
    let ret = parse(&retention_xml("GOVERNANCE", future)).unwrap();
    assert_eq!(ret.mode, *RET_GOVERNANCE);
    assert_eq!(ret.retain_until_date.time, Some(utc("2026-12-01T12:00:00Z")));
    assert!(ret.to_string().starts_with("Mode: GOVERNANCE"));
    assert!(!ret.retain_until_date.is_zero());
    assert!(!ret.retain_until_date.before(now));
    let serialized = quick_xml::se::to_string(&ret).unwrap();
    assert_eq!(
        parse(&serialized).unwrap().retain_until_date.time,
        ret.retain_until_date.time
    );

    for (xml, expected) in [
        (
            retention_xml("AUDIT", future),
            ObjectLockError::UnknownWORMModeDirective,
        ),
        (
            retention_xml("GOVERNANCE", "bad-date"),
            ObjectLockError::InvalidRetentionDate,
        ),
        (
            retention_xml("COMPLIANCE", "2026-11-29T12:00:00Z"),
            ObjectLockError::PastObjectLockRetainDate,
        ),
        (
            "<Retention><Mode>COMPLIANCE</Mode></Retention>".into(),
            ObjectLockError::MalformedXML,
        ),
        (
            "<Retention><RetainUntilDate>2026-12-01T12:00:00Z</RetainUntilDate></Retention>".into(),
            ObjectLockError::MalformedXML,
        ),
    ] {
        let error = parse(&xml).unwrap_err().to_string();
        assert!(error.contains(&expected.to_string()), "{xml}: {error}");
    }
    let cleared = parse("<Retention/>").unwrap();
    assert!(cleared.retain_until_date.is_zero());
    assert!(cleared.retain_until_date.before(now));
    assert!(!quick_xml::se::to_string(&cleared).unwrap().contains("<Mode>"));
    assert_eq!(cleared.retain_until_date.marshal_xml(), None);
    let unavailable = parse_object_retention_with_clock(&mut retention_xml("GOVERNANCE", future).as_bytes(), &|| {
        Err(anyhow::anyhow!("retention clock unavailable"))
    })
    .unwrap_err();
    assert_eq!(
        unavailable.downcast_ref::<ObjectLockError>(),
        Some(&ObjectLockError::PastObjectLockRetainDate)
    );
    assert!(parse_object_retention(&mut b"<Retention><Mode>unknown</Mode></Retention>".as_slice()).is_err());

    let date: RetentionDate = serde_json::from_str(r#""2026-12-01T12:00:00Z""#).unwrap();
    assert_eq!(date.time, ret.retain_until_date.time);
    assert!(serde_json::from_str::<RetentionDate>("true").is_err());
    assert!(serde_json::from_str::<RetentionDate>(r#""bad-date""#).is_err());
    assert_eq!(serde_json::to_string(&RetentionDate::default()).unwrap(), r#""""#);
}

fn insert(headers: &mut HeaderMap, key: &str, value: &str) {
    headers.insert(
        HeaderName::from_bytes(key.as_bytes()).unwrap(),
        HeaderValue::from_str(value).unwrap(),
    );
}

#[test]
fn retention_and_legal_hold_headers_validate_pairs_and_bypass_intent() {
    let now = utc("2026-11-30T12:00:00Z");
    let mut headers = HeaderMap::new();
    assert!(!is_object_lock_requested(&headers));
    assert!(!is_object_lock_governance_bypass_set(&headers));
    assert!(parse_object_lock_legal_hold_headers(&headers).unwrap().is_blank());
    assert!(
        parse_object_lock_retention_headers(&headers, false)
            .unwrap_err()
            .is::<ObjectLockError>()
    );
    insert(&mut headers, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "yesterday");
    assert!(is_object_lock_retention_requested(&headers));
    assert!(is_object_lock_requested(&headers));
    insert(&mut headers, AMZ_OBJECT_LOCK_MODE, "audit");
    let parse = |headers: &HeaderMap, allow_past| {
        parse_object_lock_retention_headers_with_clock(headers, allow_past, &|| Ok(now))
    };
    assert_eq!(
        parse(&headers, false).unwrap_err().downcast_ref::<ObjectLockError>(),
        Some(&ObjectLockError::UnknownWORMModeDirective)
    );
    insert(&mut headers, AMZ_OBJECT_LOCK_MODE, "governance");
    assert_eq!(
        parse(&headers, false).unwrap_err().downcast_ref::<ObjectLockError>(),
        Some(&ObjectLockError::InvalidRetentionDate)
    );
    insert(&mut headers, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2026-11-29T12:00:00Z");
    assert_eq!(
        parse(&headers, false).unwrap_err().downcast_ref::<ObjectLockError>(),
        Some(&ObjectLockError::PastObjectLockRetainDate)
    );
    assert_eq!(parse(&headers, true).unwrap().0, *RET_GOVERNANCE);
    insert(&mut headers, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2026-11-30T12:00:00Z");
    assert_eq!(parse(&headers, false).unwrap().1.time, Some(now));
    let unavailable = parse_object_lock_retention_headers_with_clock(&headers, false, &|| {
        Err(anyhow::anyhow!("retention clock unavailable"))
    })
    .unwrap_err();
    assert_eq!(
        unavailable.downcast_ref::<ObjectLockError>(),
        Some(&ObjectLockError::PastObjectLockRetainDate)
    );
    headers.remove(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    assert!(is_object_lock_retention_requested(&headers));
    assert!(parse(&headers, false).unwrap_err().is::<ObjectLockError>());
    insert(&mut headers, AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE, "TrUe");
    assert!(is_object_lock_governance_bypass_set(&headers));
    insert(&mut headers, AMZ_OBJECT_LOCK_LEGAL_HOLD, "off");
    assert!(is_object_lock_legal_hold_requested(&headers));
    assert!(is_object_lock_requested(&headers));
    assert_eq!(
        parse_object_lock_legal_hold_headers(&headers)
            .unwrap()
            .status
            .to_string(),
        "OFF"
    );
    headers.insert(
        HeaderName::from_bytes(AMZ_OBJECT_LOCK_LEGAL_HOLD.as_bytes()).unwrap(),
        HeaderValue::from_bytes(&[0xff]).unwrap(),
    );
    assert!(
        parse_object_lock_legal_hold_headers(&headers)
            .unwrap_err()
            .is::<ObjectLockError>()
    );
}

#[test]
fn object_lock_metadata_prefers_lowercase_and_filters_all_case_variants() {
    let mut metadata = HashMap::from([
        (AMZ_OBJECT_LOCK_MODE.to_lowercase(), "GOVERNANCE".to_owned()),
        (AMZ_OBJECT_LOCK_MODE.to_owned(), "COMPLIANCE".to_owned()),
        (AMZ_OBJECT_LOCK_LEGAL_HOLD.to_uppercase(), "on".to_owned()),
        (
            AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_owned(),
            "2026-12-01T12:00:00Z".to_owned(),
        ),
        ("Content-Type".to_owned(), "text/csv".to_owned()),
    ]);
    assert_eq!(get_object_retention_meta(&metadata).mode, *RET_GOVERNANCE);
    assert_eq!(get_object_legal_hold_meta(&metadata).status, *LEGAL_HOLD_ON);
    assert_eq!(filter_object_lock_metadata(&metadata, false, false), metadata);
    assert_eq!(
        filter_object_lock_metadata(&metadata, true, true),
        HashMap::from([("Content-Type".into(), "text/csv".into())])
    );
    metadata.remove(&AMZ_OBJECT_LOCK_MODE.to_lowercase());
    assert_eq!(get_object_retention_meta(&metadata).mode, *RET_COMPLIANCE);
    metadata.insert(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.into(), "invalid".into());
    assert!(get_object_retention_meta(&metadata).retain_until_date.is_zero());
    metadata.remove(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    assert!(get_object_retention_meta(&metadata).retain_until_date.is_zero());
    metadata.insert(AMZ_OBJECT_LOCK_MODE.into(), "unknown".into());
    metadata.insert(AMZ_OBJECT_LOCK_LEGAL_HOLD.to_uppercase(), "unknown".into());
    let visible = filter_object_lock_metadata(&metadata, false, false);
    assert_eq!(visible.len(), 1);
    assert!(!get_object_retention_meta(&visible).mode.valid());
    assert!(get_object_legal_hold_meta(&visible).is_blank());
}

#[test]
fn legal_hold_xml_reads_old_and_current_root_names_and_rejects_bad_statuses() {
    for root in ["LegalHold", "ObjectLockLegalHold"] {
        let xml = format!("<?xml version=\"1.0\"?><{root}><Status>ON</Status></{root}>");
        let hold = parse_object_legal_hold(&mut xml.as_bytes()).unwrap();
        assert!(!hold.is_blank());
        assert_eq!(hold.status, *LEGAL_HOLD_ON);
        assert_eq!(
            quick_xml::se::to_string(&hold).unwrap(),
            "<LegalHold><Status>ON</Status></LegalHold>"
        );
    }
    assert_eq!(
        quick_xml::se::to_string(&ObjectLegalHold::default()).unwrap(),
        "<LegalHold/>"
    );
    for (xml, diagnostic) in [
        ("<Other></Other>", "expected element type <LegalHold>"),
        (
            "<LegalHold><Unexpected>ON</Unexpected></LegalHold>",
            "expected element type <Status>",
        ),
        ("<LegalHold><Status>UNKNOWN</Status></LegalHold>", "published schema"),
        ("<LegalHold><Status>ON</Unexpected></LegalHold>", "Unexpected"),
        ("<!-- unfinished", "syntax"),
    ] {
        let failure = parse_object_legal_hold(&mut xml.as_bytes()).unwrap_err().to_string();
        assert!(
            failure.to_lowercase().contains(&diagnostic.to_lowercase()),
            "{xml}: {failure}"
        );
    }
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("object lock configuration unavailable"))
        }
    }
    for error in [
        parse_object_legal_hold(&mut Unreadable).unwrap_err(),
        parse_object_retention(&mut Unreadable).unwrap_err(),
        parse_object_lock_config(&mut Unreadable).unwrap_err(),
    ] {
        assert_eq!(error.to_string(), "object lock configuration unavailable");
    }
}
