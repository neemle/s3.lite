//! JSON encoding and decoding of policies and their parts (Go encoding/json semantics).
use crate::it_tests::common::{policy, resource_strings, statement};
use crate::domain::policy::condition::*;
use crate::domain::policy::*;
use serde_json::json;

const READ_B: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;

fn marshal(policy: &Policy) -> String {
    String::from_utf8(policy.marshal_json().expect("marshal")).unwrap()
}

#[test]
fn policy_marshals_with_go_field_order_and_omitempty() {
    assert_eq!(marshal(&policy(READ_B)), READ_B);
    let mut test_policy = policy(READ_B);
    test_policy.id = ID::from("pid");
    test_policy.statements[0].sid = ID::from("sid");
    assert_eq!(
        marshal(&test_policy),
        r#"{"ID":"pid","Version":"2012-10-17","Statement":[{"Sid":"sid","Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#
    );
    // an absent statement list is the Go nil slice
    assert_eq!(marshal(&Policy::default()), r#"{"Version":"","Statement":null}"#);
}

#[test]
fn policy_marshals_every_statement_member() {
    let body = r#"{"Sid":"s","Effect":"Deny","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::x/*"],
        "Condition":{"StringEquals":{"aws:username":["al"]}}}"#;
    let policy = Policy { version: DEFAULT_VERSION.into(), statements: vec![statement(body)], ..Default::default() };
    assert_eq!(
        marshal(&policy),
        r#"{"Version":"2012-10-17","Statement":[{"Sid":"s","Effect":"Deny","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::x/*"],"Condition":{"StringEquals":{"aws:username":["al"]}}}]}"#
    );
}

#[test]
fn strict_unit_action_set_json_preserves_multiple_sorted_actions() {
    let actions = new_action_set([PUT_OBJECT_ACTION, GET_OBJECT_ACTION]);
    assert_eq!(
        serde_json::to_string(&actions).unwrap(),
        r#"["s3:GetObject","s3:PutObject"]"#
    );
    let decoded: ActionSet = serde_json::from_str(r#"["s3:PutObject","s3:GetObject"]"#).unwrap();
    assert_eq!(decoded, actions);
}

#[test]
fn marshal_then_parse_round_trips() {
    let source = r#"{"ID":"p1","Version":"2012-10-17","Statement":[
        {"Sid":"a","Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b","arn:aws:s3:::b/*"],
         "Condition":{"IpAddress":{"aws:SourceIp":["10.0.0.0/8","192.168.1.1/32"]},"Bool":{"aws:SecureTransport":["true"]},
         "NumericLessThan":{"s3:max-keys":[100]},"DateGreaterThan":{"aws:CurrentTime":["2020-01-01T00:00:00Z"]},
         "Null":{"s3:prefix":[false]},"StringLike":{"s3:prefix":["home/*"]}}},
        {"Effect":"Deny","NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::c/*"]}]}"#;
    let test_policy = policy(source);
    let again = policy(&marshal(&test_policy));
    assert!(test_policy.equals(&again), "{test_policy:#?}\n{again:#?}");
    // serde goes through the same encoder
    let via_serde = serde_json::to_string(&test_policy).unwrap();
    assert_eq!(via_serde, marshal(&test_policy));
    let back: Policy = serde_json::from_str(&via_serde).unwrap();
    assert!(back.equals(&test_policy));
}

#[test]
fn marshal_errors_are_wrapped_like_go() {
    let bad_resource = Policy {
        version: DEFAULT_VERSION.into(),
        statements: vec![Statement {
            effect: ALLOW,
            actions: new_action_set(GET_OBJECT_ACTION),
            resources: new_resource_set(new_resource("")),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        bad_resource.marshal_json().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.ResourceSet: json: error calling MarshalJSON for type *policy.Resource: invalid resource arn:aws:s3:::"
    );
    let empty_values = new_string_equals_func("", new_key(AWS_USERNAME, ""), &[]).unwrap();
    let cond = Policy {
        version: DEFAULT_VERSION.into(),
        statements: vec![Statement {
            effect: ALLOW,
            actions: new_action_set(GET_OBJECT_ACTION),
            resources: resource_strings(&["b/*"]),
            conditions: new_functions(empty_values),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        cond.marshal_json().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *condition.Functions: json: error calling MarshalJSON for type condition.ValueSet: invalid value set map[]"
    );
    assert!(serde_json::to_string(&cond).is_err(), "serde reports the same failure");
    // an empty action set that is not omitted (bucket policies always write Action)
    let mut set = ActionSet::default();
    assert!(serde_json::to_string(&set).is_err());
    set.add_entry(GET_OBJECT_ACTION);
    assert_eq!(serde_json::to_string(&set).unwrap(), r#"["s3:GetObject"]"#);
}

#[test]
fn unmarshal_json_reads_without_validating() {
    let test_unmarshal_json = Policy::unmarshal_json(br#"{"Version":"nonsense","Statement":[{"Effect":"Whatever","Action":["bogus"]}]}"#).unwrap();
    assert_eq!(test_unmarshal_json.version, "nonsense");
    assert_eq!(test_unmarshal_json.statements[0].effect, Effect("Whatever"));
    assert!(test_unmarshal_json.ensure_valid().is_err());
}

#[test]
fn strict_unit_decoder_reports_non_string_policy_id() {
    let error = Policy::unmarshal_json(br#"{"ID":7,"Version":"2012-10-17","Statement":[]}"#).unwrap_err();
    assert!(error.to_string().contains("cannot unmarshal number"), "{error}");
}

#[test]
fn field_names_are_case_insensitive_and_nulls_are_tolerated() {
    let test_unmarshal_json = Policy::unmarshal_json(
        br#"{"version":"2012-10-17","STATEMENT":[{"effect":"Allow","ACTION":"s3:GetObject","resource":"arn:aws:s3:::b/*","sid":null}]}"#,
    )
    .unwrap();
    assert_eq!(test_unmarshal_json.version, "2012-10-17");
    assert_eq!(test_unmarshal_json.statements.len(), 1);
    assert_eq!(test_unmarshal_json.statements[0].effect, ALLOW);
    assert!(test_unmarshal_json.statements[0].actions.includes(GET_OBJECT_ACTION));
    assert!(Policy::unmarshal_json(b"null").unwrap().is_blank());
    assert!(Policy::unmarshal_json(br#"{"Statement":null}"#).unwrap().is_blank());
    let null_stmt = Policy::unmarshal_json(br#"{"Statement":[null]}"#).unwrap();
    assert_eq!(null_stmt.statements, vec![Statement::default()]);
}

#[test]
fn statements_with_unwritable_parts_cannot_be_serialised() {
    let unwritable_resources = ResourceSet(std::iter::once(Resource::default()).collect());
    let empty_condition = new_functions(new_ip_address_func(new_key(AWS_SOURCE_IP, ""), Vec::new()).unwrap());
    let statement = |resources: ResourceSet, not_resources: ResourceSet, conditions: Functions| Statement {
        effect: ALLOW,
        actions: new_action_set(GET_OBJECT_ACTION),
        resources,
        not_resources,
        conditions,
        ..Default::default()
    };
    let error = |statement: &Statement| serde_json::to_string(statement).unwrap_err().to_string();
    let none = ResourceSet::default;
    assert!(error(&statement(unwritable_resources.clone(), none(), Functions::default())).contains("invalid resource"));
    assert!(error(&statement(none(), unwritable_resources.clone(), Functions::default())).contains("invalid resource"));
    assert!(error(&statement(none(), none(), empty_condition.clone())).contains("invalid value set map[]"));
    let bucket_statement = |resources: ResourceSet, not_resources: ResourceSet, conditions: Functions| BPStatement {
        effect: ALLOW,
        principal: new_principal("*"),
        actions: new_action_set(GET_OBJECT_ACTION),
        resources,
        not_resources,
        conditions,
        ..Default::default()
    };
    let bucket_error = |statement: &BPStatement| serde_json::to_string(statement).unwrap_err().to_string();
    assert!(bucket_error(&bucket_statement(unwritable_resources.clone(), none(), Functions::default())).contains("invalid resource"));
    assert!(bucket_error(&bucket_statement(resource_strings(&["b/*"]), unwritable_resources, Functions::default())).contains("invalid resource"));
    assert!(bucket_error(&bucket_statement(resource_strings(&["b/*"]), none(), empty_condition)).contains("invalid value set map[]"));
}

#[test]
fn a_null_sid_leaves_the_bucket_statement_without_one() {
    let doc = br#"{"Version":"2012-10-17","Statement":[{"Sid":null,"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"}]}"#;
    let policy = BucketPolicy::unmarshal_json(doc).unwrap();
    assert_eq!(policy.statements.len(), 1);
    assert!(policy.statements[0].sid.is_empty());
}

#[test]
fn action_lists_are_lenient_sets() {
    let state = statement(r#"{"Effect":"Allow","Action":[1,true,null,"s3:GetObject","s3:GetObject",{"a":1},[2,"x"]]}"#);
    let got: Vec<&str> = state.actions.iter().map(|action| action.0).collect();
    assert_eq!(got, vec!["1", "<nil>", "[2 x]", "map[a:1]", "s3:GetObject", "true"]);
    let one = statement(r#"{"Effect":"Allow","Action":"s3:GetObject"}"#);
    assert_eq!(one.actions.to_slice(), vec![GET_OBJECT_ACTION]);
    let none = statement(r#"{"Effect":"Allow","Action":null}"#);
    assert!(none.actions.is_empty());
    let float = statement(r#"{"Effect":"Allow","Action":[1.5,1e21,100000,0.00001]}"#);
    let got: Vec<&str> = float.actions.iter().map(|action| action.0).collect();
    assert_eq!(got, vec!["1.5", "100000", "1e+21", "1e-05"]);
}

#[test]
fn decode_errors_report_the_first_problem_with_its_path() {
    let error = Policy::unmarshal_json(br#"{"Statement":"x"}"#).unwrap_err().to_string();
    assert_eq!(error, "json: cannot unmarshal string into Go struct field subPolicy.Statement of type []policy.Statement");
    let error = Policy::unmarshal_json(br#"{"Statement":[1]}"#).unwrap_err().to_string();
    assert_eq!(error, "json: cannot unmarshal number into subPolicy.Statement.0 of type policy.Statement");
    let error = Policy::unmarshal_json(br#"{"Statement":[{"Effect":5}]}"#).unwrap_err().to_string();
    assert_eq!(error, "json: cannot unmarshal number into Go struct field subPolicy.Statement.0.Effect of type policy.Effect");
    let error = Policy::unmarshal_json(br#"{"Version":5}"#).unwrap_err().to_string();
    assert_eq!(error, "json: cannot unmarshal number into Go struct field subPolicy.Version of type string");
    let error = Policy::unmarshal_json(b"[]").unwrap_err().to_string();
    assert_eq!(error, "json: cannot unmarshal array into Go value of type policy.subPolicy");
    let error = Policy::unmarshal_json(br#"{"Statement":[{"Resource":["nonsense"]}]}"#).unwrap_err().to_string();
    assert_eq!(error, "invalid resource 'nonsense'");
    let error = Policy::unmarshal_json(br#"{"Statement":[{"Condition":{}}]}"#).unwrap_err().to_string();
    assert_eq!(error, "condition must not be empty");
    // the first error wins, later members are still decoded without a second report
    let error = Policy::unmarshal_json(br#"{"Version":5,"Statement":"x"}"#).unwrap_err().to_string();
    assert!(error.contains("subPolicy.Version"), "{error}");
    let error = Policy::unmarshal_json(b"{\"Version\"").unwrap_err().to_string();
    assert_eq!(error, "unexpected end of JSON input");
}

#[test]
fn serde_deserialisers_match_the_unmarshal_functions() {
    let parsed: Policy = serde_json::from_str(READ_B).unwrap();
    assert_eq!(parsed.statements.len(), 1);
    assert!(serde_json::from_str::<Policy>(r#"{"Statement":"x"}"#).is_err());
    let state: Statement = serde_json::from_str(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#).unwrap();
    assert_eq!(state.effect, ALLOW);
    assert!(serde_json::from_str::<Statement>("[]").is_err());
    let actions: ActionSet = serde_json::from_str(r#"["s3:GetObject","s3:PutObject"]"#).unwrap();
    assert_eq!(actions.len(), 2);
    let resources: ResourceSet = serde_json::from_str(r#"["arn:aws:s3:::b","arn:aws:s3:::c/*"]"#).unwrap();
    assert_eq!(resources.len(), 2);
    assert!(serde_json::from_str::<ResourceSet>(r#"["nonsense"]"#).is_err());
    let resource: Resource = serde_json::from_str(r#""arn:aws:s3:::b/*""#).unwrap();
    assert_eq!(resource, new_resource("b/*"));
    assert!(serde_json::from_str::<Resource>(r#""nonsense""#).is_err());
    assert_eq!(serde_json::to_string(&resource).unwrap(), r#""arn:aws:s3:::b/*""#);
    assert_eq!(serde_json::to_string(&resources).unwrap(), r#"["arn:aws:s3:::b","arn:aws:s3:::c/*"]"#);
    assert!(serde_json::to_string(&new_resource("")).is_err());
    assert!(serde_json::from_str::<ActionSet>("{").is_err());
    assert!(serde_json::from_str::<ResourceSet>("{").is_err());
    assert!(serde_json::from_str::<Principal>("{").is_err());
    assert!(serde_json::from_str::<Statement>("{").is_err());
}

#[test]
fn principals_decode_from_a_star_or_an_aws_member() {
    let star: Principal = serde_json::from_str(r#""*""#).unwrap();
    assert!(star.equals(&new_principal("*")));
    let one: Principal = serde_json::from_str(r#"{"AWS":"alice"}"#).unwrap();
    assert!(one.equals(&new_principal("alice")));
    let many: Principal = serde_json::from_str(r#"{"aws":["a","b","a"]}"#).unwrap();
    assert!(many.equals(&new_principal(["a", "b"])));
    let error = serde_json::from_str::<Principal>(r#""someone""#).unwrap_err().to_string();
    assert!(error.contains("invalid principal 'someone'"), "{error}");
    let error = serde_json::from_str::<Principal>("null").unwrap_err().to_string();
    assert!(error.contains("invalid principal ''"), "{error}");
    let error = serde_json::from_str::<Principal>("5").unwrap_err().to_string();
    assert!(error.contains("cannot unmarshal number into Go value of type string"), "{error}");
    assert_eq!(serde_json::to_string(&many).unwrap(), r#"{"AWS":["a","b"]}"#);
    assert!(serde_json::to_string(&Principal::default()).is_err(), "an empty principal cannot be encoded");
}

#[test]
fn bucket_policy_json_round_trip_and_errors() {
    let source = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    let bp = BucketPolicy::unmarshal_json(source.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(bp.marshal_json().unwrap()).unwrap(), source);
    assert_eq!(serde_json::to_string(&bp).unwrap(), source);
    let back: BucketPolicy = serde_json::from_str(source).unwrap();
    assert!(back.equals(&bp));
    assert!(serde_json::from_str::<BucketPolicy>("[]").is_err());
    // decoding validates the policy
    let no_principal = r#"{"Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert_eq!(BucketPolicy::unmarshal_json(no_principal.as_bytes()).unwrap_err().to_string(), "invalid Principal {[]}");
    // encoding validates it as well
    let mut broken = bp.clone();
    broken.statements[0].principal = Principal::default();
    assert_eq!(
        broken.marshal_json().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.BucketPolicy: invalid Principal {[]}"
    );
    let mut empty_actions = bp.clone();
    empty_actions.statements[0].actions = ActionSet::default();
    empty_actions.statements[0].not_actions = new_action_set(PUT_OBJECT_ACTION);
    // like Go, a NotAction-only bucket policy validates but cannot be encoded: "Action" is always written
    assert_eq!(
        empty_actions.marshal_json().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.BucketPolicy: json: error calling MarshalJSON for type *policy.ActionSet: empty actions not allowed"
    );
    let mut bad_principal_enc = bp;
    bad_principal_enc.statements[0].principal.aws = Default::default();
    assert!(bad_principal_enc.marshal_json().is_err());
}

#[test]
fn decoded_json_matches_serde_value_semantics() {
    // the canonical JSON of a decoded policy is a faithful structure (checked structurally, not textually)
    let parsed: serde_json::Value = serde_json::from_str(&marshal(&policy(READ_B))).unwrap();
    assert_eq!(
        parsed,
        json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b/*"]}]})
    );
}
