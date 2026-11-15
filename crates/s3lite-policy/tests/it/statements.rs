//! Statement evaluation, validation and construction.
use crate::common::{args, args_cv, cv, invalid, statement};
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;

fn allows(body: &str, a: &Args) -> bool {
    statement(body).IsAllowed(a)
}

const GET_IN_B: &str = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#;

#[test]
fn allow_statement_matches_action_and_resource() {
    assert!(allows(GET_IN_B, &args(GetObjectAction, "b", "o")));
    assert!(allows(GET_IN_B, &args(GetObjectAction, "b", "/o")), "a leading slash of the object is not doubled");
    assert!(allows(GET_IN_B, &args(GetObjectAction, "b", "deep/er/o")));
    assert!(!allows(GET_IN_B, &args(GetObjectAction, "c", "o")), "other bucket");
    assert!(!allows(GET_IN_B, &args(PutObjectAction, "b", "o")), "other action");
}

#[test]
fn deny_statement_inverts_the_check() {
    let deny = r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(deny, &args(GetObjectAction, "b", "o")), "matching request is denied");
    assert!(allows(deny, &args(GetObjectAction, "c", "o")), "a deny that does not match does not deny");
    assert!(allows(deny, &args(PutObjectAction, "b", "o")));
}

#[test]
fn not_action_and_not_resource() {
    let not_action = r#"{"Effect":"Allow","NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(not_action, &args(GetObjectAction, "b", "o")));
    assert!(!allows(not_action, &args(PutObjectAction, "b", "o")));
    let not_resource = r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::secret/*"]}"#;
    assert!(allows(not_resource, &args(GetObjectAction, "b", "o")));
    assert!(!allows(not_resource, &args(GetObjectAction, "secret", "o")));
    // an Allow without Resource covers every resource
    let no_resource = r#"{"Effect":"Allow","Action":["s3:GetObject"]}"#;
    assert!(allows(no_resource, &args(GetObjectAction, "any", "thing")));
}

#[test]
fn conditions_are_part_of_the_check() {
    let body = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],
        "Condition":{"IpAddress":{"aws:SourceIp":["10.0.0.0/8"]}}}"#;
    assert!(allows(body, &args_cv(GetObjectAction, "b", "o", cv(&[("SourceIp", &["10.1.2.3"])]))));
    assert!(!allows(body, &args_cv(GetObjectAction, "b", "o", cv(&[("SourceIp", &["192.168.0.1"])]))));
    assert!(!allows(body, &args(GetObjectAction, "b", "o")), "no value, no match");
}

#[test]
fn resource_variables_use_the_request_conditions() {
    let body = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::home/${aws:username}/*"]}"#;
    assert!(allows(body, &args_cv(GetObjectAction, "home", "alice/f", cv(&[("username", &["alice"])]))));
    assert!(!allows(body, &args_cv(GetObjectAction, "home", "bob/f", cv(&[("username", &["alice"])]))));
}

#[test]
fn bucket_level_requests_get_a_trailing_slash() {
    // ListBucket is a bucket level action: the resource "b" matches "arn:aws:s3:::b" and "arn:aws:s3:::b/*"
    let list = r#"{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(allows(list, &args(ListBucketAction, "b", "")), "the historical bucket/ form is matched");
    let exact = r#"{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b"]}"#;
    assert!(allows(exact, &args(ListBucketAction, "b", "")));
    // the "/" sentinel: no bucket and no object
    let any = r#"{"Effect":"Allow","Action":["s3:ListAllMyBuckets"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(any, &args(ListAllMyBucketsAction, "", "")));
}

#[test]
fn sensitive_bucket_writes_are_not_granted_by_object_only_patterns() {
    // with the legacy shim off (the default) "bucket/*" no longer authorises PutBucketPolicy on the bucket itself
    let object_only = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(object_only, &args(PutBucketPolicyAction, "b", "")));
    let both = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b","arn:aws:s3:::b/*"]}"#;
    assert!(allows(both, &args(PutBucketPolicyAction, "b", "")));
    let star = r#"{"Effect":"Allow","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::*"]}"#;
    assert!(allows(star, &args(PutBucketPolicyAction, "b", "")));
    // a Deny keeps the historical form: the object-only pattern still denies the bucket write
    let deny = r#"{"Effect":"Deny","Action":["s3:PutBucketPolicy"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(deny, &args(PutBucketPolicyAction, "b", "")));
    // object level writes are unaffected
    assert!(allows(r#"{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#, &args(PutObjectAction, "b", "o")));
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
    assert!(allows(sts, &args(AssumeRoleAction, "other", "o")));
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
    assert!(allows(body, &args(GetObjectAction, "wh", "tbl/data/part-0")));
    assert!(!allows(body, &args(GetObjectAction, "other", "tbl/data/part-0")));
    assert!(!allows(body, &args(GetObjectAction, "", "tbl/data")), "no bucket: cannot be a table request");
    assert!(!allows(body, &args(GetObjectAction, "wh", "")), "no object: cannot be a table request");
    assert!(!allows(body, &args(ListBucketAction, "wh", "")));
    // a request that already names a table resource is used as is
    assert!(allows(body, &args(GetObjectAction, "bucket", "wh/table/t1")));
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
        let st = statement(body);
        assert!(st.Validate().is_ok(), "{body}: {:?}", st.Validate());
        assert!(st.ValidateStrict().is_ok(), "{body}: {:?}", st.ValidateStrict());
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
    assert!(statement(r#"{"Effect":"Allow","Action":["admin:Hea*"]}"#).Validate().is_ok());
    assert_eq!(
        invalid(r#"{"Effect":"Allow","Action":["admin:Hea*"],"Condition":{"StringEquals":{"aws:username":["a"]}}}"#),
        "unsupported condition keys '[aws:username]' used for action 'admin:Hea*'"
    );
    assert!(statement(r#"{"Effect":"Allow","Action":["admin:Heal"],"Condition":{"StringEquals":{"aws:username":["a"]}}}"#).Validate().is_ok());
}

#[test]
fn admin_strict_validation() {
    let both = r#"{"Effect":"Allow","Action":["admin:CreateUser"],"Resource":["arn:aws:s3:::a"],"NotResource":["arn:aws:s3:::b"]}"#;
    assert!(statement(both).Validate().is_ok(), "the lenient path accepts it");
    assert_eq!(
        statement(both).ValidateStrict().unwrap_err().to_string(),
        "Resource and NotResource cannot be specified in the same admin statement"
    );
    let bad_resource = r#"{"Effect":"Allow","Action":["admin:Heal"],"Resource":["arn:aws:s3tables:::b/*"]}"#;
    assert!(statement(bad_resource).Validate().is_ok());
    assert_eq!(
        statement(bad_resource).ValidateStrict().unwrap_err().to_string(),
        "resource 'arn:aws:s3tables:::b/*' type is not S3"
    );
    let bare = r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::"]}"#;
    assert!(statement(bare).ValidateStrict().unwrap_err().to_string().contains("an ARN prefix with no resource"));
    let not_bare = r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::"]}"#;
    assert!(statement(not_bare).ValidateStrict().is_err());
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
    let actions = NewActionSet(GetObjectAction);
    let resources = NewResourceStrings(&["b/*"]);
    let funcs = NewFunctions(());
    let st = NewStatement(ID::from("sid"), Allow, actions.clone(), resources.clone(), funcs.clone());
    assert_eq!((st.SID.String(), st.Effect), ("sid".to_string(), Allow));
    assert_eq!(st.Actions, actions);
    assert_eq!(st.Resources, resources);
    assert!(st.NotActions.is_empty() && st.NotResources.is_empty() && st.Conditions.is_empty());
    assert!(st.Validate().is_ok());
    assert!(st.IsAllowed(&args(GetObjectAction, "b", "o")));
    assert!(st.IsAllowedPtr(&args(GetObjectAction, "b", "o")));

    let nr = NewStatementWithNotResource(ID::default(), Deny, actions.clone(), resources.clone(), funcs.clone());
    assert!(nr.NotResources == resources && nr.Resources.is_empty());
    assert!(nr.Validate().is_ok());
    let na = NewStatementWithNotAction(ID::default(), Allow, actions.clone(), resources.clone(), funcs);
    assert!(na.NotActions == actions && na.Actions.is_empty());
    assert!(na.Validate().is_ok());
}

#[test]
fn statement_equality_and_clone() {
    let a = statement(GET_IN_B);
    let b = statement(GET_IN_B);
    assert!(a.Equals(&b));
    assert_eq!(a, b);
    assert_eq!(a.Clone(), a);
    let other = statement(r#"{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.Equals(&other));
    let deny = statement(r#"{"Effect":"Deny","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.Equals(&deny), "the effect is part of the identity");
    let with_cond = statement(
        r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"Condition":{"Bool":{"aws:SecureTransport":["true"]}}}"#,
    );
    assert!(!a.Equals(&with_cond));
    let not_res = statement(r#"{"Effect":"Allow","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.Equals(&not_res));
    let not_act = statement(r#"{"Effect":"Allow","NotAction":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#);
    assert!(!a.Equals(&not_act));
}

#[test]
fn legacy_toggle_is_off_by_default() {
    // the process-wide switch is only changed by tests/legacy_shim.rs (a separate process)
    let object_only = r#"{"Effect":"Allow","Action":["s3:PutBucketVersioning"],"Resource":["arn:aws:s3:::b/*"]}"#;
    assert!(!allows(object_only, &args(PutBucketVersioningAction, "b", "")));
}

#[test]
fn key_sets_of_a_statement_list_every_condition_key() {
    let st = statement(
        r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],
            "Condition":{"StringEquals":{"aws:username":["a"]},"Bool":{"aws:SecureTransport":["true"]}}}"#,
    );
    let keys = st.Conditions.Keys();
    assert!(keys.Contains(&AWSUsername.ToKey()));
    assert!(keys.Contains(&AWSSecureTransport.ToKey()));
    assert_eq!(keys.ToSlice().len(), 2);
}
