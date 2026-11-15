//! Bucket policies: statements with principals, evaluation, validation and parsing.
use crate::common::cv;
use s3lite_policy::domain::policy::*;

fn bp_args(account: &str, action: Action, bucket: &str, object: &str) -> BucketPolicyArgs {
    BucketPolicyArgs {
        AccountName: account.to_string(),
        Action: action,
        BucketName: bucket.to_string(),
        ObjectName: object.to_string(),
        ..Default::default()
    }
}

fn parse(json: &str, bucket: &str) -> BucketPolicy {
    ParseBucketPolicyConfig(json.as_bytes(), bucket).unwrap_or_else(|e| panic!("rejected: {e}\n{json}"))
}

fn reject(json: &str, bucket: &str) -> String {
    match ParseBucketPolicyConfig(json.as_bytes(), bucket) {
        Ok(_) => panic!("accepted: {json}"),
        Err(e) => e.to_string(),
    }
}

const PUBLIC_READ: &str = r#"{"Version":"2012-10-17","Statement":[
    {"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;

fn stmt(effect: Effect, principal: Principal, actions: ActionSet, resources: ResourceSet) -> BPStatement {
    BPStatement { Effect: effect, Principal: principal, Actions: actions, Resources: resources, ..Default::default() }
}

#[test]
fn statement_checks_principal_action_resource_and_conditions() {
    let s = stmt(Allow, NewPrincipal("alice"), NewActionSet(GetObjectAction), NewResourceStrings(&["b/*"]));
    assert!(s.IsAllowed(&bp_args("alice", GetObjectAction, "b", "o")));
    assert!(s.IsAllowed(&bp_args("alice", GetObjectAction, "b", "/o")), "a leading slash is kept as is");
    assert!(!s.IsAllowed(&bp_args("bob", GetObjectAction, "b", "o")), "other principal");
    assert!(!s.IsAllowed(&bp_args("alice", PutObjectAction, "b", "o")), "other action");
    assert!(!s.IsAllowed(&bp_args("alice", GetObjectAction, "c", "o")), "other bucket");
    // a bucket level request matches "b" against "b"
    let bucket_level = stmt(Allow, NewPrincipal("*"), NewActionSet(ListBucketAction), NewResourceStrings(&["b"]));
    assert!(bucket_level.IsAllowed(&bp_args("x", ListBucketAction, "b", "")));

    let deny = BPStatement { Effect: Deny, ..s.clone() };
    assert!(!deny.IsAllowed(&bp_args("alice", GetObjectAction, "b", "o")));
    assert!(deny.IsAllowed(&bp_args("bob", GetObjectAction, "b", "o")));
}

#[test]
fn statement_not_action_not_resource_and_conditions() {
    let not_action = BPStatement {
        Effect: Allow,
        Principal: NewPrincipal("*"),
        NotActions: NewActionSet(PutObjectAction),
        Resources: NewResourceStrings(&["b/*"]),
        ..Default::default()
    };
    assert!(not_action.IsAllowed(&bp_args("x", GetObjectAction, "b", "o")));
    assert!(!not_action.IsAllowed(&bp_args("x", PutObjectAction, "b", "o")));

    let not_resource = BPStatement {
        Effect: Allow,
        Principal: NewPrincipal("*"),
        Actions: NewActionSet(GetObjectAction),
        NotResources: NewResourceStrings(&["b/private/*"]),
        ..Default::default()
    };
    assert!(not_resource.IsAllowed(&bp_args("x", GetObjectAction, "b", "public/o")));
    assert!(!not_resource.IsAllowed(&bp_args("x", GetObjectAction, "b", "private/o")));

    let mut with_cond = stmt(Allow, NewPrincipal("*"), NewActionSet(GetObjectAction), NewResourceStrings(&["b/*"]));
    with_cond.Conditions = condition::NewFunctions(condition::NewStringEqualsFunc("", condition::NewKey(condition::AWSUsername, ""), &["al".to_string()]).unwrap());
    let mut a = bp_args("x", GetObjectAction, "b", "o");
    assert!(!with_cond.IsAllowed(&a));
    a.ConditionValues = cv(&[("username", &["al"])]);
    assert!(with_cond.IsAllowed(&a));
}

#[test]
fn statements_serialise_on_their_own() {
    let mut s = stmt(Allow, NewPrincipal("alice"), NewActionSet(GetObjectAction), NewResourceStrings(&["b/*"]));
    assert_eq!(
        serde_json::to_string(&s).unwrap(),
        r#"{"Effect":"Allow","Principal":{"AWS":["alice"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#
    );
    // the serialiser does not validate: both Action and NotAction are written when both are set
    s.NotActions = NewActionSet(PutObjectAction);
    s.SID = ID::from("sid");
    assert_eq!(
        serde_json::to_string(&s).unwrap(),
        r#"{"Sid":"sid","Effect":"Allow","Principal":{"AWS":["alice"]},"Action":["s3:GetObject"],"NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}"#
    );
    let mut no_principal = s.clone();
    no_principal.Principal = Principal::default();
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
    assert!(bp.IsAllowed(&bp_args("alice", GetObjectAction, "b", "o")));
    assert!(!bp.IsAllowed(&bp_args("mallory", GetObjectAction, "b", "o")), "an explicit deny wins");
    assert!(!bp.IsAllowed(&bp_args("alice", PutObjectAction, "b", "o")), "nothing allows a put");
    let mut owner = bp_args("owner", PutObjectAction, "b", "o");
    owner.IsOwner = true;
    assert!(bp.IsAllowed(&owner), "the owner is allowed by default");
    let mut owner_denied = bp_args("mallory", GetObjectAction, "b", "o");
    owner_denied.IsOwner = true;
    assert!(!bp.IsAllowed(&owner_denied), "a deny beats ownership");
    assert!(!bp.IsEmpty());
    assert!(BucketPolicy::default().IsEmpty());
}

#[test]
fn parse_accepts_a_public_read_policy() {
    let bp = parse(PUBLIC_READ, "b");
    assert_eq!(bp.Statements.len(), 1);
    assert!(bp.Statements[0].Principal.Equals(&NewPrincipal("*")));
    assert!(bp.IsAllowed(&bp_args("anyone", GetObjectAction, "b", "o")));
    assert!(bp.Validate("b").is_ok());
    assert!(bp.isValid().is_ok());
    assert_eq!(bp.Clone(), bp);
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
    let e = BucketPolicy::UnmarshalJSON(br#"{"Statement":[null]}"#).unwrap_err().to_string();
    assert_eq!(e, "invalid Effect ");
    let e = BucketPolicy::UnmarshalJSON(br#"{"Statement":[5]}"#).unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal number into subPolicy.Statement.0 of type policy.BPStatement");
    let e = BucketPolicy::UnmarshalJSON(b"null").unwrap();
    assert!(e.IsEmpty());
    let e = BucketPolicy::UnmarshalJSON(b"[]").unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal array into Go value of type policy.subPolicy");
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
    assert!(ParseBucketPolicyConfig(doc("s3:ListBucket", "arn:aws:s3:::b").as_bytes(), "b").is_ok());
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
    assert_eq!(bp.Statements.len(), 1);
    let mut again = bp.clone();
    again.Statements.push(again.Statements[0].clone());
    again.dropDuplicateStatements();
    assert_eq!(again.Statements.len(), 1);

    let a = parse(PUBLIC_READ, "b");
    assert!(a.Equals(&a.clone()));
    let mut other_id = a.clone();
    other_id.ID = ID::from("id");
    assert!(!a.Equals(&other_id));
    let mut other_version = a.clone();
    other_version.Version = String::new();
    assert!(!a.Equals(&other_version));
    let mut more = a.clone();
    more.Statements.push(more.Statements[0].clone());
    assert!(!a.Equals(&more));
    let write = PUBLIC_READ.replace("GetObject", "PutObject");
    assert!(!a.Equals(&parse(&write, "b")));

    let s = a.Statements[0].clone();
    assert!(s.Equals(&s.Clone()));
    for changed in [
        BPStatement { Effect: Deny, ..s.clone() },
        BPStatement { Principal: NewPrincipal("x"), ..s.clone() },
        BPStatement { Actions: NewActionSet(PutObjectAction), ..s.clone() },
        BPStatement { NotActions: NewActionSet(PutObjectAction), ..s.clone() },
        BPStatement { Resources: NewResourceStrings(&["c/*"]), ..s.clone() },
        BPStatement { NotResources: NewResourceStrings(&["c/*"]), ..s.clone() },
        BPStatement {
            Conditions: condition::NewFunctions(condition::NewBoolFunc(condition::NewKey(condition::AWSSecureTransport, ""), true).unwrap()),
            ..s.clone()
        },
    ] {
        assert!(!s.Equals(&changed));
    }
}

#[test]
fn bucket_policy_version_is_validated() {
    let mut bp = parse(PUBLIC_READ, "b");
    bp.Version = "2008-10-17".into();
    assert_eq!(bp.isValid().unwrap_err().to_string(), "invalid version '2008-10-17'");
    assert_eq!(bp.Validate("b").unwrap_err().to_string(), "invalid version '2008-10-17'");
    bp.Version = String::new();
    assert!(bp.isValid().is_ok());
}
