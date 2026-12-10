//! The strict readers of policy documents: what they hand back and how they refuse a document.
use s3lite_bucket_types::{
    bytes_trim_space, parse_bucket_policy_strict_bytes, parse_policy_snapshot_bytes, parse_policy_strict_bytes, parse_session_policy_strict_bytes,
    validate_strict_iam_policy_wire, validate_strict_principal_wire, RawMessage,
};

const ALLOW_ALL: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;

fn raw(text: &str) -> RawMessage {
    Some(Box::new(s3lite_kernel::domain::kernel::json_text::JsonText::from_string(text.to_string()).unwrap()))
}

fn refusal(result: anyhow::Result<impl std::fmt::Debug>) -> String {
    result.expect_err("a refusal").to_string()
}

#[test]
fn the_blanks_around_a_document_are_cut_off() {
    assert_eq!(bytes_trim_space(b" \t{}\r\n "), b"{}");
    assert_eq!(bytes_trim_space(b"  "), b"");
}

#[test]
fn an_iam_policy_must_be_one_object_with_known_fields_only() {
    assert_eq!(validate_strict_iam_policy_wire(format!("  {ALLOW_ALL}\n").as_bytes()).unwrap(), ALLOW_ALL.as_bytes());
    assert!(refusal(validate_strict_iam_policy_wire(b"")).contains("must be a JSON object"));
    assert!(refusal(validate_strict_iam_policy_wire(b"[1]")).contains("must be a JSON object"));
    assert!(refusal(validate_strict_iam_policy_wire(br#"{"Version":"2012-10-17","Surprise":1}"#)).contains("unknown field"));
    assert!(refusal(validate_strict_iam_policy_wire(format!("{ALLOW_ALL} {{}}").as_bytes())).contains("unexpected trailing JSON data in policy"));
    assert!(!refusal(validate_strict_iam_policy_wire(format!("{ALLOW_ALL} garbage").as_bytes())).contains("unexpected trailing JSON data"), "a syntax error behind the document");
}

#[test]
fn the_policy_readers_parse_what_the_validation_lets_through() {
    assert!(parse_policy_snapshot_bytes(ALLOW_ALL.as_bytes()).is_ok());
    assert!(parse_policy_strict_bytes(ALLOW_ALL.as_bytes()).is_ok());
    assert!(parse_session_policy_strict_bytes(ALLOW_ALL.as_bytes()).is_ok());
    assert!(parse_policy_snapshot_bytes(b"nope").is_err() && parse_policy_strict_bytes(b"nope").is_err() && parse_session_policy_strict_bytes(b"nope").is_err());
    assert!(refusal(parse_policy_strict_bytes(br#"{"Version":"2012-10-17","Statement":[]}"#)).contains("empty policies are not allowed"));
    let unknown_action = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:Nope"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert!(parse_policy_strict_bytes(unknown_action).is_err() && parse_session_policy_strict_bytes(unknown_action).is_err());
}

#[test]
fn a_principal_is_an_object_with_a_value_or_not_an_object_at_all() {
    assert!(validate_strict_principal_wire(&None).is_ok());
    assert!(validate_strict_principal_wire(&raw(r#""*""#)).is_ok(), "a plain principal is no object");
    assert!(validate_strict_principal_wire(&raw(r#"{"AWS":"*"}"#)).is_ok());
    assert!(refusal(validate_strict_principal_wire(&raw(r#"{"AWS":"*","Other":1}"#))).contains("unknown field"));
}

#[test]
fn a_bucket_policy_is_checked_in_its_statements_too() {
    let policy = |principal: &str| format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{principal},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}}]}}"#);
    assert!(parse_bucket_policy_strict_bytes(policy(r#"{"AWS":"*"}"#).as_bytes(), "b").is_ok());
    assert!(refusal(parse_bucket_policy_strict_bytes(b"", "b")).contains("must be a JSON object"));
    assert!(refusal(parse_bucket_policy_strict_bytes(b"[]", "b")).contains("must be a JSON object"));
    assert!(refusal(parse_bucket_policy_strict_bytes(br#"{"Surprise":1}"#, "b")).contains("unknown field"));
    assert!(refusal(parse_bucket_policy_strict_bytes(format!("{} {{}}", policy(r#"{"AWS":"*"}"#)).as_bytes(), "b")).contains("unexpected trailing JSON data in bucket policy"));
    assert!(!refusal(parse_bucket_policy_strict_bytes(format!("{} garbage", policy(r#"{"AWS":"*"}"#)).as_bytes(), "b")).contains("unexpected trailing JSON data"));
    assert!(refusal(parse_bucket_policy_strict_bytes(policy(r#"{"AWS":"*","Other":1}"#).as_bytes(), "b")).contains("unknown field"), "a principal with a field of its own is refused with the statement");
}
