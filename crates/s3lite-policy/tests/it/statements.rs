//! Statement evaluation, validation and construction.
use crate::common::{args, args_cv, cv, invalid, statement};
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;

fn allows(body: &str, a: &Args) -> bool {
    statement(body).is_allowed(a)
}

const GET_IN_B: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#;

#[test]
fn allow_statement_matches_action_and_resource() {
    assert!(allows(GET_IN_B, &args(GET_OBJECT_ACTION, "b", "o")));
    assert!(allows(GET_IN_B, &args(GET_OBJECT_ACTION, "b", "/o")), "a leading slash of the object is not doubled");
    assert!(allows(GET_IN_B, &args(GET_OBJECT_ACTION, "b", "deep/er/o")));
    assert!(!allows(GET_IN_B, &args(GET_OBJECT_ACTION, "c", "o")), "other bucket");
    assert!(!allows(GET_IN_B, &args(PUT_OBJECT_ACTION, "b", "o")), "other action");
}

#[test]
fn deny_statement_inverts_the_check() {
    let deny = r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(deny, &args(GET_OBJECT_ACTION, "b", "o")), "matching request is denied");
    assert!(allows(deny, &args(GET_OBJECT_ACTION, "c", "o")), "a deny that does not match does not deny");
    assert!(allows(deny, &args(PUT_OBJECT_ACTION, "b", "o")));
}

#[test]
fn not_action_and_not_resource() {
    let not_action = r#"{"Effect":"Allow","NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(not_action, &args(GET_OBJECT_ACTION, "b", "o")));
    assert!(!allows(not_action, &args(PUT_OBJECT_ACTION, "b", "o")));
    let not_resource = r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::secret/*"]}"#;
    assert!(allows(not_resource, &args(GET_OBJECT_ACTION, "b", "o")));
    assert!(!allows(not_resource, &args(GET_OBJECT_ACTION, "secret", "o")));
    // an Allow without Resource covers every resource
    let no_resource = r#"{"Effect":"Allow","Action":["s3:GetObject"]}"#;
    assert!(allows(no_resource, &args(GET_OBJECT_ACTION, "any", "thing")));
}

#[test]
fn conditions_are_part_of_the_check() {
    let body = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],
        "Condition":{"IpAddress":{"aws:SourceIp":["10.0.0.0/8"]}}}"#;
    assert!(allows(body, &args_cv(GET_OBJECT_ACTION, "b", "o", cv(&[("SourceIp", &["10.1.2.3"])]))));
    assert!(!allows(body, &args_cv(GET_OBJECT_ACTION, "b", "o", cv(&[("SourceIp", &["192.168.0.1"])]))));
    assert!(!allows(body, &args(GET_OBJECT_ACTION, "b", "o")), "no value, no match");
}

#[test]
fn resource_variables_use_the_request_conditions() {
    let body = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::home/${aws:username}/*"]}"#;
    assert!(allows(body, &args_cv(GET_OBJECT_ACTION, "home", "alice/f", cv(&[("username", &["alice"])]))));
    assert!(!allows(body, &args_cv(GET_OBJECT_ACTION, "home", "bob/f", cv(&[("username", &["alice"])]))));
}

#[test]
fn bucket_level_requests_get_a_trailing_slash() {
    // ListBucket is a bucket level action: the resource "b" matches "arn:aws:s3:::b" and "arn:aws:s3:::b/*"
    let list = r#"{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(allows(list, &args(LIST_BUCKET_ACTION, "b", "")), "the historical bucket/ form is matched");
    let exact = r#"{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b"]}"#;
    assert!(allows(exact, &args(LIST_BUCKET_ACTION, "b", "")));
    // the "/" sentinel: no bucket and no object
    let any = r#"{"Effect":"Allow","Action":["s3:ListAllMyBuckets"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(any, &args(LIST_ALL_MY_BUCKETS_ACTION, "", "")));
}

#[test]
fn sensitive_bucket_writes_are_not_granted_by_object_only_patterns() {
    // with the legacy shim off (the default) "bucket/*" no longer authorises PutBucketPolicy on the bucket itself
    let object_only = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(object_only, &args(PUT_BUCKET_POLICY_ACTION, "b", "")));
    let both = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b","arn:aws:s3:::b/*"]}"#;
    assert!(allows(both, &args(PUT_BUCKET_POLICY_ACTION, "b", "")));
    let star = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(star, &args(PUT_BUCKET_POLICY_ACTION, "b", "")));
    // a Deny keeps the historical form: the object-only pattern still denies the bucket write
    let deny = r#"{"Effect":"Deny","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(deny, &args(PUT_BUCKET_POLICY_ACTION, "b", "")));
    // object level writes are unaffected
    assert!(allows(r#"{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#, &args(PUT_OBJECT_ACTION, "b", "o")));
}

#[test]
fn admin_statements_ignore_resources_unless_bucket_scoped() {
    let admin = r#"{"Effect":"Allow","Action":["admin:CreateUser"],"Resource":["arn:aws:s3:::irrelevant/*"]}"#;
    assert!(allows(admin, &args(Action("admin:CreateUser"), "", "")));
    let heal = r#"{"Effect":"Allow","Action":["admin:Heal"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(allows(heal, &args(Action("admin:Heal"), "b", "o")));
    assert!(!allows(heal, &args(Action("admin:Heal"), "c", "o")), "bucket scoped admin actions honour the resource");
}

#[test]
fn sts_statements_ignore_resources() {
    let sts = r#"{"Effect":"Allow","Action":["sts:AssumeRole"],"Resource":["arn:aws:s3:::x/*"]}"#;
    assert!(allows(sts, &args(ASSUME_ROLE_ACTION, "other", "o")));
}

#[test]
fn kms_statements_use_the_slash_sentinel_and_key_resources() {
    let kms = r#"{"Effect":"Allow","Action":["kms:CreateKey"],"Resource":["arn:minio:kms:::key-*"]}"#;
    // no resource at all: the statement is evaluated through its conditions only
    assert!(allows(kms, &args(Action("kms:CreateKey"), "", "")));
    assert!(allows(kms, &args(Action("kms:CreateKey"), "key-1", "")));
    assert!(!allows(kms, &args(Action("kms:CreateKey"), "other", "")));
    let no_res = r#"{"Effect":"Allow","Action":["kms:*"]}"#;
    assert!(allows(no_res, &args(Action("kms:Status"), "anything", "")));
    let cond = r#"{"Effect":"Allow","Action":["kms:*"],"Condition":{"StringEquals":{"aws:username":["alice"]}}}"#;
    assert!(allows(cond, &args_cv(Action("kms:Status"), "", "", cv(&[("username", &["alice"])]))));
    assert!(!allows(cond, &args_cv(Action("kms:Status"), "", "", cv(&[("username", &["bob"])]))));
}

#[test]
fn table_statements_map_data_path_requests_to_table_resources() {
    let body = r#"{"Effect":"Allow","Action":["s3tables:GetTableData"],"Resource":["arn:aws:s3tables:::bucket/wh/table/*"]}"#;
    // a plain S3 read of an object below the table is implicitly covered
    assert!(allows(body, &args(GET_OBJECT_ACTION, "wh", "tbl/data/part-0")));
    assert!(!allows(body, &args(GET_OBJECT_ACTION, "other", "tbl/data/part-0")));
    assert!(!allows(body, &args(GET_OBJECT_ACTION, "", "tbl/data")), "no bucket: cannot be a table request");
    assert!(!allows(body, &args(GET_OBJECT_ACTION, "wh", "")), "no object: cannot be a table request");
    assert!(!allows(body, &args(LIST_BUCKET_ACTION, "wh", "")));
    // a request that already names a table resource is used as is
    assert!(allows(body, &args(GET_OBJECT_ACTION, "bucket", "wh/table/t1")));
    assert!(allows(body, &args(Action("s3tables:GetTableData"), "bucket", "wh/table/t1")));
}

#[test]
fn vectors_statements_are_recognised() {
    let body = r#"{"Effect":"Allow","Action":["s3vectors:PutVectors"],"Resource":["arn:aws:s3:::vb/*"]}"#;
    assert!(allows(body, &args(Action("s3vectors:PutVectors"), "vb", "idx")));
}

#[test]
fn a_valid_statement_of_every_namespace_validates() {
    for body in [
        GET_IN_B,
        r#"{"Effect":"Deny","NotAction":["s3:GetObject"],"Resource":["arn:aws:s3:::b"]}"#,
        r#"{"Effect":"Allow","Action":["admin:CreateUser"]}"#,
        r#"{"Effect":"Allow","Action":["admin:Heal"],"Resource":["arn:aws:s3:::b/*"]}"#,
        r#"{"Effect":"Allow","Action":["sts:AssumeRole"]}"#,
        r#"{"Effect":"Allow","Action":["kms:*"],"Resource":["arn:minio:kms:::k"]}"#,
        r#"{"Effect":"Allow","Action":["s3tables:GetTable"],"Resource":["arn:aws:s3tables:::bucket/wh/table/t"]}"#,
        r#"{"Effect":"Allow","Action":["s3vectors:PutVectors"],"Resource":["arn:aws:s3:::vb/*"]}"#,
    ] {
        let state = statement(body);
        assert!(state.ensure_valid().is_ok(), "{body}: {:?}", state.ensure_valid());
        assert!(state.validate_strict().is_ok(), "{body}: {:?}", state.validate_strict());
    }
}

#[test]
fn basic_validation_errors() {
    assert_eq!(invalid(r#"{"Effect":"Maybe","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#), "invalid Effect Maybe");
    assert_eq!(invalid(r#"{"Effect":"Allow","Resource":["arn:aws:s3:::b/*"]}"#), "Action must not be empty");
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#),
        "Action and NotAction cannot be specified in the same statement"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:GetObject","admin:Heal"],"Resource":["arn:aws:s3:::b/*"]}"#),
        "mixing action types in the same statement is not allowed"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","NotAction":["s3:GetObject","sts:AssumeRole"],"Resource":["arn:aws:s3:::b/*"]}"#),
        "mixing action types in the same statement is not allowed"
    );
}

#[test]
fn s3_validation_errors() {
    assert_eq!(invalid(r#"{"Effect":"Allow","Action":["s3:GetObject"]}"#), "Resource must not be empty");
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"NotResource":["arn:aws:s3:::c/*"]}"#),
        "Resource and NotResource cannot be specified in the same statement"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3tables:::b/*"]}"#),
        "resource 'arn:aws:s3tables:::b/*' type is not S3"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:Bogus"],"Resource":["arn:aws:s3:::b/*"]}"#),
        "unsupported action 's3:Bogus'"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"s3:prefix":["x"]}}}"#),
        "unsupported condition keys '[s3:prefix]' used for action 's3:GetObject'"
    );
}

#[test]
fn admin_validation_errors() {
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["admin:Heal"],"Condition":{"StringEquals":{"s3:prefix":["x"]}}}"#),
        "unsupported condition keys '[s3:prefix]' used for action 'admin:Heal'"
    );
    // a wildcard admin action is a valid action but has no condition key entry of its own: any key is unsupported
    assert!(statement(r#"{"Effect":"Allow","Action":["admin:Hea*"]}"#).ensure_valid().is_ok());
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["admin:Hea*"],"Condition":{"StringEquals":{"aws:username":["a"]}}}"#),
        "unsupported condition keys '[aws:username]' used for action 'admin:Hea*'"
    );
    assert!(statement(r#"{"Effect":"Allow","Action":["admin:Heal"],"Condition":{"StringEquals":{"aws:username":["a"]}}}"#).ensure_valid().is_ok());
}

#[test]
fn admin_strict_validation() {
    let both = r#"{"Effect":"Allow","Action":["admin:CreateUser"],"Resource":["arn:aws:s3:::a"],"NotResource":["arn:aws:s3:::b"]}"#;
    assert!(statement(both).ensure_valid().is_ok(), "the lenient path accepts it");
    assert_eq!(
        statement(both).validate_strict().unwrap_err().to_string(),
        "Resource and NotResource cannot be specified in the same admin statement"
    );
    let bad_resource = r#"{"Effect":"Allow","Action":["admin:Heal"],"Resource":["arn:aws:s3tables:::b/*"]}"#;
    assert!(statement(bad_resource).ensure_valid().is_ok());
    assert_eq!(
        statement(bad_resource).validate_strict().unwrap_err().to_string(),
        "resource 'arn:aws:s3tables:::b/*' type is not S3"
    );
    let bare = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::"]}"#;
    assert!(statement(bare).validate_strict().unwrap_err().to_string().contains("an ARN prefix with no resource"));
    let not_bare = r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::"]}"#;
    assert!(statement(not_bare).validate_strict().is_err());
}

#[test]
fn sts_and_kms_validation_errors() {
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["sts:AssumeRole"],"Condition":{"StringEquals":{"s3:prefix":["x"]}}}"#),
        "unsupported condition keys '[s3:prefix]' used for action 'sts:AssumeRole'"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["kms:*"],"Resource":["arn:aws:s3:::b"]}"#),
        "resource 'arn:aws:s3:::b' type is not KMS"
    );
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["kms:*"],"NotResource":["arn:aws:s3:::b"]}"#),
        "resource 'arn:aws:s3:::b' type is not KMS"
    );
}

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
fn constructors_fill_the_matching_fields() {
    let actions = new_action_set(GET_OBJECT_ACTION);
    let resources = new_resource_strings(&["b/*"]);
    let funcs = new_functions(());
    let state = new_statement(ID::from("sid"), ALLOW, actions.clone(), resources.clone(), funcs.clone());
    assert_eq!((state.sid.string(), state.effect), ("sid".to_string(), ALLOW));
    assert_eq!(state.actions, actions);
    assert_eq!(state.resources, resources);
    assert!(state.not_actions.is_empty() && state.not_resources.is_empty() && state.conditions.is_empty());
    assert!(state.ensure_valid().is_ok());
    assert!(state.is_allowed(&args(GET_OBJECT_ACTION, "b", "o")));
    assert!(state.is_allowed_ptr(&args(GET_OBJECT_ACTION, "b", "o")));

    let nr = new_statement_with_not_resource(ID::default(), DENY, actions.clone(), resources.clone(), funcs.clone());
    assert!(nr.not_resources == resources && nr.resources.is_empty());
    assert!(nr.ensure_valid().is_ok());
    let na = new_statement_with_not_action(ID::default(), ALLOW, actions.clone(), resources, funcs);
    assert!(na.not_actions == actions && na.actions.is_empty());
    assert!(na.ensure_valid().is_ok());
}

#[test]
fn statement_equality_and_clone() {
    let a = statement(GET_IN_B);
    let b = statement(GET_IN_B);
    assert!(a.equals(&b));
    assert_eq!(a, b);
    assert_eq!(a.duplicate(), a);
    let other = statement(r#"{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.equals(&other));
    let deny = statement(r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.equals(&deny), "the effect is part of the identity");
    let with_cond = statement(
        r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"Bool":{"aws:SecureTransport":["true"]}}}"#,
    );
    assert!(!a.equals(&with_cond));
    let not_res = statement(r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.equals(&not_res));
    let not_act = statement(r#"{"Effect":"Allow","NotAction":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.equals(&not_act));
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
