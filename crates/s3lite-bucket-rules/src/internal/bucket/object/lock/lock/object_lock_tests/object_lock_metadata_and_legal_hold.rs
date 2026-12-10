use super::*;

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
