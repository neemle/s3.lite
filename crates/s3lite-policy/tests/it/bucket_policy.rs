//! Bucket policies: statements with principals, evaluation, validation and parsing.
use crate::common::{bool_func, cv, resource_strings};
use s3lite_policy::domain::policy::{
    ALLOW, ActionSet, BPStatement, BucketPolicy, BucketPolicyArgs, DENY, Effect, GET_OBJECT_ACTION,
    ID, LIST_BUCKET_ACTION, PUT_OBJECT_ACTION, Principal, ResourceSet, action, bucket_policy,
    condition, new_action_set, new_principal, parse_bucket_policy_config, principal, statement,
};
use base64::Engine as _;
use std::fmt::Write as _;

fn bp_args(account: &str, action: Action, bucket: &str, object: &str) -> BucketPolicyArgs {
    BucketPolicyArgs {
        account_name: account.to_string(),
        action: action,
        bucket_name: bucket.to_string(),
        object_name: object.to_string(),
        ..Default::default()
    }
}

fn parse(json: &str, bucket: &str) -> BucketPolicy {
    parse_bucket_policy_config(json.as_bytes(), bucket).unwrap_or_else(|error| panic!("rejected: {error}\n{json}"))
}

fn reject(json: &str, bucket: &str) -> String {
    match parse_bucket_policy_config(json.as_bytes(), bucket) {
        Ok(_) => panic!("accepted: {json}"),
        Err(error) => error.to_string(),
    }
}

const PUBLIC_READ: &str = r#"{"Version":"2012-10-17","Statement":[
    {"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;

fn stmt(effect: Effect, principal: Principal, actions: ActionSet, resources: ResourceSet) -> BPStatement {
    BPStatement { effect: effect, principal: principal, actions: actions, resources: resources, ..Default::default() }
}

#[test]
fn statement_checks_principal_action_resource_and_conditions() {
    let bp_statement = stmt(ALLOW, new_principal("alice"), new_action_set(GET_OBJECT_ACTION), resource_strings(&["b/*"]));
    assert!(bp_statement.is_allowed(&bp_args("alice", GET_OBJECT_ACTION, "b", "o")));
    assert!(bp_statement.is_allowed(&bp_args("alice", GET_OBJECT_ACTION, "b", "/o")), "a leading slash is kept as is");
    assert!(!bp_statement.is_allowed(&bp_args("bob", GET_OBJECT_ACTION, "b", "o")), "other principal");
    assert!(!bp_statement.is_allowed(&bp_args("alice", PUT_OBJECT_ACTION, "b", "o")), "other action");
    assert!(!bp_statement.is_allowed(&bp_args("alice", GET_OBJECT_ACTION, "c", "o")), "other bucket");
    // a bucket level request matches "b" against "b"
    let bucket_level = stmt(ALLOW, new_principal("*"), new_action_set(LIST_BUCKET_ACTION), resource_strings(&["b"]));
    assert!(bucket_level.is_allowed(&bp_args("x", LIST_BUCKET_ACTION, "b", "")));

    let deny = BPStatement { effect: DENY, ..bp_statement };
    assert!(!deny.is_allowed(&bp_args("alice", GET_OBJECT_ACTION, "b", "o")));
    assert!(deny.is_allowed(&bp_args("bob", GET_OBJECT_ACTION, "b", "o")));
}

#[test]
fn statement_not_action_not_resource_and_conditions() {
    let not_action = BPStatement {
        effect: ALLOW,
        principal: new_principal("*"),
        not_actions: new_action_set(PUT_OBJECT_ACTION),
        resources: resource_strings(&["b/*"]),
        ..Default::default()
    };
    assert!(not_action.is_allowed(&bp_args("x", GET_OBJECT_ACTION, "b", "o")));
    assert!(!not_action.is_allowed(&bp_args("x", PUT_OBJECT_ACTION, "b", "o")));

    let not_resource = BPStatement {
        effect: ALLOW,
        principal: new_principal("*"),
        actions: new_action_set(GET_OBJECT_ACTION),
        not_resources: resource_strings(&["b/private/*"]),
        ..Default::default()
    };
    assert!(not_resource.is_allowed(&bp_args("x", GET_OBJECT_ACTION, "b", "public/o")));
    assert!(!not_resource.is_allowed(&bp_args("x", GET_OBJECT_ACTION, "b", "private/o")));

    let mut with_cond = stmt(ALLOW, new_principal("*"), new_action_set(GET_OBJECT_ACTION), resource_strings(&["b/*"]));
    with_cond.conditions = condition::new_functions(condition::new_string_equals_func("", condition::new_key(condition::AWS_USERNAME, ""), &["al".to_string()]).unwrap());
    let mut bucket_policy_args = bp_args("x", GET_OBJECT_ACTION, "b", "o");
    assert!(!with_cond.is_allowed(&bucket_policy_args));
    bucket_policy_args.condition_values = cv(&[("username", &["al"])]);
    assert!(with_cond.is_allowed(&bucket_policy_args));
}

#[test]
fn statements_serialise_on_their_own() {
    let mut bp_statement = stmt(ALLOW, new_principal("alice"), new_action_set(GET_OBJECT_ACTION), resource_strings(&["b/*"]));
    assert_eq!(
        serde_json::to_string(&bp_statement).unwrap(),
        r#"{"Effect":"Allow","Principal":{"AWS":["alice"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#
    );
    // the serialiser does not validate: both Action and NotAction are written when both are set
    bp_statement.not_actions = new_action_set(PUT_OBJECT_ACTION);
    bp_statement.sid = ID::from("sid");
    assert_eq!(
        serde_json::to_string(&bp_statement).unwrap(),
        r#"{"Sid":"sid","Effect":"Allow","Principal":{"AWS":["alice"]},"Action":["s3:GetObject"],"NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#
    );
    let mut no_principal = bp_statement;
    no_principal.principal = Principal::default();
    assert_eq!(
        serde_json::to_string(&no_principal).unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.Principal: invalid principal {[]}"
    );
}

#[test]
fn policy_decision_order_is_deny_owner_allow() {
    let bp = parse(
        r#"{"Version":"2012-10-17","Statement":[
            {"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]},
            {"Effect":"Deny","Principal":{"AWS":["mallory"]},"Action":["s3:*"],"Resource":["arn:aws:s3:::b/*"]}]}"#,
        "b",
    );
    assert!(bp.is_allowed(&bp_args("alice", GET_OBJECT_ACTION, "b", "o")));
    assert!(!bp.is_allowed(&bp_args("mallory", GET_OBJECT_ACTION, "b", "o")), "an explicit deny wins");
    assert!(!bp.is_allowed(&bp_args("alice", PUT_OBJECT_ACTION, "b", "o")), "nothing allows a put");
    let mut owner = bp_args("owner", PUT_OBJECT_ACTION, "b", "o");
    owner.is_owner = true;
    assert!(bp.is_allowed(&owner), "the owner is allowed by default");
    let mut owner_denied = bp_args("mallory", GET_OBJECT_ACTION, "b", "o");
    owner_denied.is_owner = true;
    assert!(!bp.is_allowed(&owner_denied), "a deny beats ownership");
    assert!(!bp.is_blank());
    assert!(BucketPolicy::default().is_blank());
}

#[test]
fn parse_accepts_a_public_read_policy() {
    let bp = parse(PUBLIC_READ, "b");
    assert_eq!(bp.statements.len(), 1);
    assert!(bp.statements[0].principal.equals(&new_principal("*")));
    assert!(bp.is_allowed(&bp_args("anyone", GET_OBJECT_ACTION, "b", "o")));
    assert!(bp.ensure_valid("b").is_ok());
    assert!(bp.is_valid().is_ok());
}

#[test]
fn parse_rejects_malformed_documents() {
    for bad in ["", "   ", "[]", "\"x\"", "{} {}", "{"] {
        assert_eq!(reject(bad, "b"), "bucket policy document must be a JSON object", "input {bad:?}");
    }
    assert!(reject(r#"{"Statement":"x"}"#, "b").starts_with("json: cannot unmarshal string"));
    assert_eq!(reject(r#"{"Version":"1999-01-01","Statement":[]}"#, "b"), "invalid version '1999-01-01'");
    assert_eq!(reject(r#"{"Foo":1}"#, "b"), "json: unknown field \"Foo\"");
}

#[test]
fn decoding_reports_null_and_scalar_statements() {
    // a null statement decodes to an empty statement, which then fails validation
    let entry = BucketPolicy::unmarshal_json(br#"{"Statement":[null]}"#).unwrap_err().to_string();
    assert_eq!(entry, "invalid Effect ");
    let entry = BucketPolicy::unmarshal_json(br#"{"Statement":[5]}"#).unwrap_err().to_string();
    assert_eq!(entry, "json: cannot unmarshal number into subPolicy.Statement.0 of type policy.BPStatement");
    let entry = BucketPolicy::unmarshal_json(b"null").unwrap();
    assert!(entry.is_blank());
    let entry = BucketPolicy::unmarshal_json(b"[]").unwrap_err().to_string();
    assert_eq!(entry, "json: cannot unmarshal array into Go value of type policy.subPolicy");
}

#[test]
fn parse_rejects_invalid_statements() {
    let doc = |body: &str| format!(r#"{{"Version":"2012-10-17","Statement":[{body}]}}"#);
    assert_eq!(
        reject(&doc(r#"{"Effect":"Maybe","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#), "b"),
        "invalid Effect Maybe"
    );
    assert_eq!(
        reject(&doc(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#), "b"),
        "invalid Principal {[]}"
    );
    assert_eq!(reject(&doc(r#"{"Effect":"Allow","Principal":"*","Resource":["arn:aws:s3:::b/*"]}"#), "b"), "Action must not be empty");
    assert_eq!(
        reject(&doc(r#"{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#), "b"),
        "Action and NotAction cannot be specified in the same statement"
    );
    assert_eq!(reject(&doc(r#"{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"]}"#), "b"), "Resource must not be empty");
    assert_eq!(
        reject(
            &doc(r#"{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"],"NotResource":["arn:aws:s3:::c/*"]}"#),
            "b"
        ),
        "Resource and NotResource cannot be specified in the same statement"
    );
}

#[test]
fn parse_checks_resources_against_the_action_kind() {
    let doc = |action: &str, resource: &str| {
        format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["{action}"],"Resource":["{resource}"]}}]}}"#)
    };
    // an object action needs an object resource, a bucket action a bucket resource
    assert_eq!(
        reject(&doc("s3:GetObject", "arn:aws:s3:::b"), "b"),
        "unsupported Resource found [arn:aws:s3:::b] for action s3:GetObject"
    );
    assert_eq!(
        reject(&doc("s3:ListBucket", "arn:aws:s3:::b/*"), "b"),
        "unsupported Resource found [arn:aws:s3:::b/*] for action s3:ListBucket"
    );
    assert!(parse_bucket_policy_config(doc("s3:ListBucket", "arn:aws:s3:::b").as_bytes(), "b").is_ok());
    let not_resource = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::b"]}]}"#;
    assert_eq!(reject(not_resource, "b"), "unsupported Resource found [arn:aws:s3:::b] for action s3:GetObject");
    // the resources must belong to the bucket the policy is set on
    assert_eq!(reject(&doc("s3:GetObject", "arn:aws:s3:::other/*"), "b"), "bucket name does not match");
    let not_other = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"NotResource":["arn:aws:s3:::other/*"]}]}"#;
    assert_eq!(reject(not_other, "b"), "bucket name does not match");
}

#[test]
fn parse_checks_condition_keys_per_action() {
    let body = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],
        "Resource":["arn:aws:s3:::b/*"],"Condition":{"StringEquals":{"s3:prefix":["x"]}}}]}"#;
    assert_eq!(reject(body, "b"), "unsupported condition keys '[s3:prefix]' used for action 's3:GetObject'");
}

#[test]
fn duplicate_statements_are_dropped_and_equality_is_structural() {
    let doc = r#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]},
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"}]}"#;
    let bp = parse(doc, "b");
    assert_eq!(bp.statements.len(), 1);
    let mut again = bp;
    again.statements.push(again.statements[0].clone());
    again.remove_duplicate_statements();
    assert_eq!(again.statements.len(), 1);

    let bucket_policy = parse(PUBLIC_READ, "b");
    assert!(bucket_policy.equals(&bucket_policy.clone()));
    let mut other_id = bucket_policy.clone();
    other_id.id = ID::from("id");
    assert!(!bucket_policy.equals(&other_id));
    let mut other_version = bucket_policy.clone();
    other_version.version = String::new();
    assert!(!bucket_policy.equals(&other_version));
    let mut more = bucket_policy.clone();
    more.statements.push(more.statements[0].clone());
    assert!(!bucket_policy.equals(&more));
    let write = PUBLIC_READ.replace("GetObject", "PutObject");
    assert!(!bucket_policy.equals(&parse(&write, "b")));

    let statement = bucket_policy.statements[0].clone();
    assert!(statement.equals(&statement.clone()));
    for changed in [
        BPStatement { effect: DENY, ..statement.clone() },
        BPStatement { principal: new_principal("x"), ..statement.clone() },
        BPStatement { actions: new_action_set(PUT_OBJECT_ACTION), ..statement.clone() },
        BPStatement { not_actions: new_action_set(PUT_OBJECT_ACTION), ..statement.clone() },
        BPStatement { resources: resource_strings(&["c/*"]), ..statement.clone() },
        BPStatement { not_resources: resource_strings(&["c/*"]), ..statement.clone() },
        BPStatement {
            conditions: condition::new_functions(bool_func(condition::new_key(condition::AWS_SECURE_TRANSPORT, ""), true).unwrap()),
            ..statement.clone()
        },
    ] {
        assert!(!statement.equals(&changed));
    }
}

#[test]
fn bucket_policy_version_is_validated() {
    let mut bp = parse(PUBLIC_READ, "b");
    bp.version = "2008-10-17".into();
    assert_eq!(bp.is_valid().unwrap_err().to_string(), "invalid version '2008-10-17'");
    assert_eq!(bp.ensure_valid("b").unwrap_err().to_string(), "invalid version '2008-10-17'");
    bp.version = String::new();
    assert!(bp.is_valid().is_ok());
}
