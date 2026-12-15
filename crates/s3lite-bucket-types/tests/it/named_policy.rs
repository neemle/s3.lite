//! A named policy that a peer or an export hands over.

#[test]
fn a_named_policy_of_its_own_is_parsed_as_written_and_unknown_fields_are_refused() {
    let document = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::reports/*"]}]}"#;

    let named = s3lite_bucket_types::parse_named_policy("reports-reader", document).unwrap();
    let plain = s3lite_bucket_types::parse_policy_snapshot_bytes(document).unwrap();
    assert_eq!(serde_json::to_string(&named).unwrap(), serde_json::to_string(&plain).unwrap());
    assert!(serde_json::to_string(&named).unwrap().contains("arn:aws:s3:::reports/*"));

    let unknown = br#"{"Version":"2012-10-17","Statement":[],"Restriction":"tenant"}"#;
    assert!(s3lite_bucket_types::parse_named_policy("reports-reader", unknown).is_err());
}
