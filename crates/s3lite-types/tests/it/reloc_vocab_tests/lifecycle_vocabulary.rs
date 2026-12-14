use s3lite_types::reloc::ilm::{
LC_EVENT_SRC_NONE, LC_EVENT_SRC_SCANNER, LcAuditEvent, MAX_RESTORE_OBJECT_REQUEST_SIZE,
SELECT_RESTORE_REQUEST, SelectParameters, new_lifecycle_audit_event, parse_restore_request,
};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_time::Timestamp;

#[test]
fn a_restore_request_is_read_with_its_select_parameters() {
    let xml = r#"<RestoreRequest><Type>SELECT</Type><Tier>Standard</Tier><Description>why</Description><SelectParameters><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV></CSV></OutputSerialization></SelectParameters><OutputLocation><S3><BucketName>out</BucketName><Prefix>p/</Prefix></S3></OutputLocation></RestoreRequest>"#;
    let request = parse_restore_request(xml.as_bytes()).unwrap();
    assert_eq!((request.days, request.type_.as_str()), (0, SELECT_RESTORE_REQUEST));
    assert!(!request.output_location.is_blank());
    assert_eq!(request.output_location.s3.bucket_name, "out");
    let parameters = request.select_parameters.as_ref().unwrap();
    assert!(!SelectParameters::is_blank(&request.select_parameters));
    assert_eq!((parameters.expression.as_str(), parameters.expression_type.as_str()), ("select * from s3object", "sql"), "the parameters reach the select through deref, the expression type is lower-cased");
    assert!(format!("{parameters:?}").contains("select * from s3object"));

}

#[test]
fn a_restore_request_without_select_parameters_or_with_a_bad_body() {
    let plain = parse_restore_request(&b"<RestoreRequest><Days>2</Days></RestoreRequest>"[..]).unwrap();
    assert!(plain.output_location.is_blank());
    assert!(SelectParameters::is_blank(&plain.select_parameters));
    assert_eq!(plain.days, 2);

    let mut too_long = b"<RestoreRequest><Days>2</Days>".to_vec();
    too_long.resize(MAX_RESTORE_OBJECT_REQUEST_SIZE as usize, b' ');
    too_long.extend_from_slice(b"</RestoreRequest>");
    assert!(parse_restore_request(&too_long).is_err(), "a body is read only up to the size limit, so its end tag is never seen");
    let broken = parse_restore_request(&b"<RestoreRequest><SelectParameters><Expression><x/></Expression></SelectParameters></RestoreRequest>"[..]);
    assert!(broken.is_err(), "select parameters of the wrong shape are refused");

    let invalid = parse_restore_request(&b"<RestoreRequest><SelectParameters><Expression></Expression><ExpressionType>NOT SQL</ExpressionType></SelectParameters></RestoreRequest>"[..]);
    assert!(invalid.is_err(), "select parameters that cannot be set up are refused");
}

#[test]
fn a_lifecycle_audit_event_tells_where_it_came_from_and_what_it_did() {
    let due = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let event = lifecycle::Event {
        action: lifecycle::TRANSITION_ACTION,
        rule_id: "rule".into(),
        due,
        noncurrent_days: 3,
        newer_noncurrent_versions: 2,
        storage_class: "COLD".into(),
    };
    let audit = new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, event);
    assert_eq!(audit.rule_id, "rule", "the event is reachable through deref");
    let tags = audit.tags();
    assert_eq!(tags["ilm-src"], "Scanner");
    assert_eq!(tags["ilm-action"], lifecycle::TRANSITION_ACTION.string());
    assert_eq!(tags["ilm-rule-id"], "rule");
    assert_eq!(tags["ilm-due"], "20231114T221320Z");
    assert_eq!(tags["ilm-tier"], "COLD");
    assert_eq!(tags["ilm-newer-noncurrent-versions"], "2");
    assert_eq!(tags["ilm-noncurrent-days"], "3");

    let bare = LcAuditEvent { source: LC_EVENT_SRC_NONE, event: lifecycle::Event { due: Timestamp::default(), ..Default::default() } }.tags();
    let mut names: Vec<&str> = bare.keys().map(String::as_str).collect();
    names.sort();
    assert_eq!(names, ["ilm-action", "ilm-rule-id"], "what is not set is not told");
}
