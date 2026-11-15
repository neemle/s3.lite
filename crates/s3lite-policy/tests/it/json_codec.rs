//! JSON encoding and decoding of policies and their parts (Go encoding/json semantics).
use crate::common::{policy, statement};
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;
use serde_json::json;

const READ_B: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;

fn marshal(p: &Policy) -> String {
    String::from_utf8(p.MarshalJSON().expect("marshal")).unwrap()
}

#[test]
fn policy_marshals_with_go_field_order_and_omitempty() {
    assert_eq!(marshal(&policy(READ_B)), READ_B);
    let mut p = policy(READ_B);
    p.ID = ID::from("pid");
    p.Statements[0].SID = ID::from("sid");
    assert_eq!(
        marshal(&p),
        r#"{"ID":"pid","Version":"2012-10-17","Statement":[{"Sid":"sid","Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#
    );
    // an absent statement list is the Go nil slice
    assert_eq!(marshal(&Policy::default()), r#"{"Version":"","Statement":null}"#);
}

#[test]
fn policy_marshals_every_statement_member() {
    let body = r#"{"Sid":"s","Effect":"Deny","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::x/*"],
        "Condition":{"StringEquals":{"aws:username":["al"]}}}"#;
    let p = Policy { Version: DefaultVersion.into(), Statements: vec![statement(body)], ..Default::default() };
    assert_eq!(
        marshal(&p),
        r#"{"Version":"2012-10-17","Statement":[{"Sid":"s","Effect":"Deny","NotAction":["s3:PutObject"],"NotResource":["arn:aws:s3:::x/*"],"Condition":{"StringEquals":{"aws:username":["al"]}}}]}"#
    );
}

#[test]
fn marshal_then_parse_round_trips() {
    let src = r#"{"ID":"p1","Version":"2012-10-17","Statement":[
        {"Sid":"a","Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::b","arn:aws:s3:::b/*"],
         "Condition":{"IpAddress":{"aws:SourceIp":["10.0.0.0/8","192.168.1.1/32"]},"Bool":{"aws:SecureTransport":["true"]},
         "NumericLessThan":{"s3:max-keys":[100]},"DateGreaterThan":{"aws:CurrentTime":["2020-01-01T00:00:00Z"]},
         "Null":{"s3:prefix":[false]},"StringLike":{"s3:prefix":["home/*"]}}},
        {"Effect":"Deny","NotAction":["s3:PutObject"],"Resource":["arn:aws:s3:::c/*"]}]}"#;
    let p = policy(src);
    let again = policy(&marshal(&p));
    assert!(p.Equals(&again), "{p:#?}\n{again:#?}");
    // serde goes through the same encoder
    let via_serde = serde_json::to_string(&p).unwrap();
    assert_eq!(via_serde, marshal(&p));
    let back: Policy = serde_json::from_str(&via_serde).unwrap();
    assert!(back.Equals(&p));
}

#[test]
fn marshal_errors_are_wrapped_like_go() {
    let bad_resource = Policy {
        Version: DefaultVersion.into(),
        Statements: vec![Statement {
            Effect: Allow,
            Actions: NewActionSet(GetObjectAction),
            Resources: NewResourceSet(NewResource("")),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        bad_resource.MarshalJSON().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.ResourceSet: json: error calling MarshalJSON for type *policy.Resource: invalid resource arn:aws:s3:::"
    );
    let empty_values = NewStringEqualsFunc("", NewKey(AWSUsername, ""), &[]).unwrap();
    let cond = Policy {
        Version: DefaultVersion.into(),
        Statements: vec![Statement {
            Effect: Allow,
            Actions: NewActionSet(GetObjectAction),
            Resources: NewResourceStrings(&["b/*"]),
            Conditions: NewFunctions(empty_values),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        cond.MarshalJSON().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *condition.Functions: json: error calling MarshalJSON for type condition.ValueSet: invalid value set map[]"
    );
    assert!(serde_json::to_string(&cond).is_err(), "serde reports the same failure");
    // an empty action set that is not omitted (bucket policies always write Action)
    let mut set = ActionSet::default();
    assert!(serde_json::to_string(&set).is_err());
    set.Add(GetObjectAction);
    assert_eq!(serde_json::to_string(&set).unwrap(), r#"["s3:GetObject"]"#);
}

#[test]
fn unmarshal_json_reads_without_validating() {
    let p = Policy::UnmarshalJSON(br#"{"Version":"nonsense","Statement":[{"Effect":"Whatever","Action":["bogus"]}]}"#).unwrap();
    assert_eq!(p.Version, "nonsense");
    assert_eq!(p.Statements[0].Effect, Effect("Whatever"));
    assert!(p.Validate().is_err());
}

#[test]
fn field_names_are_case_insensitive_and_nulls_are_tolerated() {
    let p = Policy::UnmarshalJSON(
        br#"{"version":"2012-10-17","STATEMENT":[{"effect":"Allow","ACTION":"s3:GetObject","resource":"arn:aws:s3:::b/*","sid":null}]}"#,
    )
    .unwrap();
    assert_eq!(p.Version, "2012-10-17");
    assert_eq!(p.Statements.len(), 1);
    assert_eq!(p.Statements[0].Effect, Allow);
    assert!(p.Statements[0].Actions.Contains(GetObjectAction));
    assert!(Policy::UnmarshalJSON(b"null").unwrap().IsEmpty());
    assert!(Policy::UnmarshalJSON(br#"{"Statement":null}"#).unwrap().IsEmpty());
    let null_stmt = Policy::UnmarshalJSON(br#"{"Statement":[null]}"#).unwrap();
    assert_eq!(null_stmt.Statements, vec![Statement::default()]);
}

#[test]
fn action_lists_are_lenient_sets() {
    let st = statement(r#"{"Effect":"Allow","Action":[1,true,null,"s3:GetObject","s3:GetObject",{"a":1},[2,"x"]]}"#);
    let got: Vec<&str> = st.Actions.iter().map(|a| a.0).collect();
    assert_eq!(got, vec!["1", "<nil>", "[2 x]", "map[a:1]", "s3:GetObject", "true"]);
    let one = statement(r#"{"Effect":"Allow","Action":"s3:GetObject"}"#);
    assert_eq!(one.Actions.ToSlice(), vec![GetObjectAction]);
    let none = statement(r#"{"Effect":"Allow","Action":null}"#);
    assert!(none.Actions.is_empty());
    let float = statement(r#"{"Effect":"Allow","Action":[1.5,1e21,100000,0.00001]}"#);
    let got: Vec<&str> = float.Actions.iter().map(|a| a.0).collect();
    assert_eq!(got, vec!["1.5", "100000", "1e+21", "1e-05"]);
}

#[test]
fn decode_errors_report_the_first_problem_with_its_path() {
    let e = Policy::UnmarshalJSON(br#"{"Statement":"x"}"#).unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal string into Go struct field subPolicy.Statement of type []policy.Statement");
    let e = Policy::UnmarshalJSON(br#"{"Statement":[1]}"#).unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal number into subPolicy.Statement.0 of type policy.Statement");
    let e = Policy::UnmarshalJSON(br#"{"Statement":[{"Effect":5}]}"#).unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal number into Go struct field subPolicy.Statement.0.Effect of type policy.Effect");
    let e = Policy::UnmarshalJSON(br#"{"Version":5}"#).unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal number into Go struct field subPolicy.Version of type string");
    let e = Policy::UnmarshalJSON(b"[]").unwrap_err().to_string();
    assert_eq!(e, "json: cannot unmarshal array into Go value of type policy.subPolicy");
    let e = Policy::UnmarshalJSON(br#"{"Statement":[{"Resource":["nonsense"]}]}"#).unwrap_err().to_string();
    assert_eq!(e, "invalid resource 'nonsense'");
    let e = Policy::UnmarshalJSON(br#"{"Statement":[{"Condition":{}}]}"#).unwrap_err().to_string();
    assert_eq!(e, "condition must not be empty");
    // the first error wins, later members are still decoded without a second report
    let e = Policy::UnmarshalJSON(br#"{"Version":5,"Statement":"x"}"#).unwrap_err().to_string();
    assert!(e.contains("subPolicy.Version"), "{e}");
    let e = Policy::UnmarshalJSON(b"{\"Version\"").unwrap_err().to_string();
    assert_eq!(e, "unexpected end of JSON input");
}

#[test]
fn serde_deserialisers_match_the_unmarshal_functions() {
    let p: Policy = serde_json::from_str(READ_B).unwrap();
    assert_eq!(p.Statements.len(), 1);
    assert!(serde_json::from_str::<Policy>(r#"{"Statement":"x"}"#).is_err());
    let st: Statement = serde_json::from_str(r#"{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}"#).unwrap();
    assert_eq!(st.Effect, Allow);
    assert!(serde_json::from_str::<Statement>("[]").is_err());
    let actions: ActionSet = serde_json::from_str(r#"["s3:GetObject","s3:PutObject"]"#).unwrap();
    assert_eq!(actions.len(), 2);
    let resources: ResourceSet = serde_json::from_str(r#"["arn:aws:s3:::b","arn:aws:s3:::c/*"]"#).unwrap();
    assert_eq!(resources.len(), 2);
    assert!(serde_json::from_str::<ResourceSet>(r#"["nonsense"]"#).is_err());
    let resource: Resource = serde_json::from_str(r#""arn:aws:s3:::b/*""#).unwrap();
    assert_eq!(resource, NewResource("b/*"));
    assert!(serde_json::from_str::<Resource>(r#""nonsense""#).is_err());
    assert_eq!(serde_json::to_string(&resource).unwrap(), r#""arn:aws:s3:::b/*""#);
    assert_eq!(serde_json::to_string(&resources).unwrap(), r#"["arn:aws:s3:::b","arn:aws:s3:::c/*"]"#);
    assert!(serde_json::to_string(&NewResource("")).is_err());
    assert!(serde_json::from_str::<ActionSet>("{").is_err());
    assert!(serde_json::from_str::<ResourceSet>("{").is_err());
    assert!(serde_json::from_str::<Principal>("{").is_err());
    assert!(serde_json::from_str::<Statement>("{").is_err());
}

#[test]
fn principals_decode_from_a_star_or_an_aws_member() {
    let star: Principal = serde_json::from_str(r#""*""#).unwrap();
    assert!(star.Equals(&NewPrincipal("*")));
    let one: Principal = serde_json::from_str(r#"{"AWS":"alice"}"#).unwrap();
    assert!(one.Equals(&NewPrincipal("alice")));
    let many: Principal = serde_json::from_str(r#"{"aws":["a","b","a"]}"#).unwrap();
    assert!(many.Equals(&NewPrincipal(["a", "b"])));
    let e = serde_json::from_str::<Principal>(r#""someone""#).unwrap_err().to_string();
    assert!(e.contains("invalid principal 'someone'"), "{e}");
    let e = serde_json::from_str::<Principal>("null").unwrap_err().to_string();
    assert!(e.contains("invalid principal ''"), "{e}");
    let e = serde_json::from_str::<Principal>("5").unwrap_err().to_string();
    assert!(e.contains("cannot unmarshal number into Go value of type string"), "{e}");
    assert_eq!(serde_json::to_string(&many).unwrap(), r#"{"AWS":["a","b"]}"#);
    assert!(serde_json::to_string(&Principal::default()).is_err(), "an empty principal cannot be encoded");
}

#[test]
fn bucket_policy_json_round_trip_and_errors() {
    let src = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    let bp = BucketPolicy::UnmarshalJSON(src.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(bp.MarshalJSON().unwrap()).unwrap(), src);
    assert_eq!(serde_json::to_string(&bp).unwrap(), src);
    let back: BucketPolicy = serde_json::from_str(src).unwrap();
    assert!(back.Equals(&bp));
    assert!(serde_json::from_str::<BucketPolicy>("[]").is_err());
    // decoding validates the policy
    let no_principal = r#"{"Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert_eq!(BucketPolicy::UnmarshalJSON(no_principal.as_bytes()).unwrap_err().to_string(), "invalid Principal {[]}");
    // encoding validates it as well
    let mut broken = bp.clone();
    broken.Statements[0].Principal = Principal::default();
    assert_eq!(
        broken.MarshalJSON().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.BucketPolicy: invalid Principal {[]}"
    );
    let mut empty_actions = bp.clone();
    empty_actions.Statements[0].Actions = ActionSet::default();
    empty_actions.Statements[0].NotActions = NewActionSet(PutObjectAction);
    // like Go, a NotAction-only bucket policy validates but cannot be encoded: "Action" is always written
    assert_eq!(
        empty_actions.MarshalJSON().unwrap_err().to_string(),
        "json: error calling MarshalJSON for type *policy.BucketPolicy: json: error calling MarshalJSON for type *policy.ActionSet: empty actions not allowed"
    );
    let mut bad_principal_enc = bp.clone();
    bad_principal_enc.Statements[0].Principal.AWS = Default::default();
    assert!(bad_principal_enc.MarshalJSON().is_err());
}

#[test]
fn decoded_json_matches_serde_value_semantics() {
    // the canonical JSON of a decoded policy is a faithful structure (checked structurally, not textually)
    let v: serde_json::Value = serde_json::from_str(&marshal(&policy(READ_B))).unwrap();
    assert_eq!(
        v,
        json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::b/*"]}]})
    );
}
