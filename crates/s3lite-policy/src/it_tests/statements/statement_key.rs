use crate::domain::policy::condition::*;
use crate::domain::policy::*;
use crate::it_tests::common::{args, invalid, statement};
use crate::it_tests::statements::statements_validation::allows;
use crate::it_tests::statements::constants::GET_IN_B;

#[test]
fn table_and_vectors_validation_errors() {
    let tbl = |extra: &str| format!(r#"{{"Effect":"Allow","Action":["s3tables:CreateTable"]{extra}}}"#);
    assert_eq!(invalid(&tbl("")), "Resource must not be empty");
    assert_eq!(
        invalid(&tbl(r#","Resource":["arn:aws:s3tables:::b/*"],"NotResource":["arn:aws:s3tables:::c/*"]"#)),
        "Resource and NotResource cannot be specified in the same statement"
    );
    assert_eq!(
        invalid(&tbl(r#","Resource":["arn:aws:s3:::b/*"]"#)),
        "resource 'arn:aws:s3:::b/*' type is not S3 Tables"
    );
    assert_eq!(
        invalid(&tbl(r#","Resource":["arn:aws:s3tables:::b/*"],"Condition":{"StringEquals":{"s3:prefix":["x"]}}"#)),
        "unsupported condition keys '[s3:prefix]' used for action 's3tables:CreateTable'"
    );
    let vec = |extra: &str| format!(r#"{{"Effect":"Allow","Action":["s3vectors:PutVectors"]{extra}}}"#);
    assert_eq!(invalid(&vec("")), "Resource must not be empty");
    assert_eq!(
        invalid(&vec(r#","Resource":["arn:aws:s3tables:::b/*"]"#)),
        "resource 'arn:aws:s3tables:::b/*' type is not S3"
    );
}

#[test]
fn statement_equality_and_clone() {
    let test_statement = statement(GET_IN_B);
    let other_statement = statement(GET_IN_B);
    assert!(test_statement.equals(&other_statement));
    assert_eq!(test_statement, other_statement);
    let other = statement(r#"{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!test_statement.equals(&other));
    let deny = statement(r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!test_statement.equals(&deny), "the effect is part of the identity");
    let with_cond = statement(
        r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"Bool":{"aws:SecureTransport":["true"]}}}"#,
    );
    assert!(!test_statement.equals(&with_cond));
    let not_res = statement(r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::b/*"]}"#);
    assert!(!test_statement.equals(&not_res));
    let not_act = statement(r#"{"Effect":"Allow","NotAction":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!test_statement.equals(&not_act));

    let mut different_not_actions = test_statement.clone();
    different_not_actions.not_actions.add_entry(Action("s3:PutObject"));
    assert!(!test_statement.equals(&different_not_actions), "NotAction participates when preceding fields match");
    let mut different_not_resources = test_statement.clone();
    different_not_resources.not_resources.add_entry(parse_resource("arn:aws:s3:::c/*").unwrap());
    assert!(!test_statement.equals(&different_not_resources), "NotResource participates when preceding fields match");
}

#[test]
fn legacy_toggle_is_off_by_default() {
    // the process-wide switch is only changed by tests/legacy_shim.rs (a separate process)
    let object_only = r#"{"Effect":"Allow","Action":["s3:PutBucketVersioning"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(object_only, &args(PUT_BUCKET_VERSIONING_ACTION, "b", "")));
}

#[test]
fn key_sets_of_a_statement_list_every_condition_key() {
    let state = statement(
        r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],
            "Condition":{"StringEquals":{"aws:username":["a"]},"Bool":{"aws:SecureTransport":["true"]}}}"#,
    );
    let keys = state.conditions.key_list();
    assert!(keys.includes(&AWS_USERNAME.to_key()));
    assert!(keys.includes(&AWS_SECURE_TRANSPORT.to_key()));
    assert_eq!(keys.to_slice().len(), 2);
}
