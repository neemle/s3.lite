use s3lite_types::reloc::ilm::parse_restore_request;

#[test]
fn a_restore_request_is_read_from_xml() {
    let request = parse_restore_request(&b"<RestoreRequest><Days>3</Days><Tier>Standard</Tier></RestoreRequest>"[..]).unwrap();
    assert_eq!((request.days, request.tier.as_str()), (3, "Standard"));
    assert!(parse_restore_request(&b"not xml"[..]).is_err());
}
