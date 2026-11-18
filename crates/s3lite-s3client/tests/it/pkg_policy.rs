//! `pkg::policy`: canned policy names and the JSON data model (principal shapes, statements).
use s3lite_s3client::policy::*;
use s3lite_s3client::set::{create_string_set, StringSet};

#[test]
fn principal_accepts_string_object_and_null() {
    let star: User = serde_json::from_str(r#""*""#).unwrap();
    assert!(star.aws.includes("*") && star.canonical_user.is_blank());
    let object: User = serde_json::from_str(r#"{"AWS":["arn:a","arn:b"],"CanonicalUser":"cid"}"#).unwrap();
    assert_eq!(object.aws, create_string_set(vec!["arn:a", "arn:b"]));
    assert_eq!(object.canonical_user, create_string_set("cid"));
    let null: User = serde_json::from_str("null").unwrap();
    assert_eq!(null, User::default());
    assert!(serde_json::from_str::<User>("5").is_err());
    assert!(serde_json::from_str::<User>(r#"{"AWS":5}"#).is_err());
    assert!(serde_json::from_str::<User>(r#"{"CanonicalUser":5}"#).is_err());
    // serialisation drops empty parts
    assert_eq!(serde_json::to_string(&User::default()).unwrap(), "{}");
    assert_eq!(serde_json::to_string(&star).unwrap(), r#"{"AWS":["*"]}"#);
    assert_eq!(serde_json::to_string(&object).unwrap(), r#"{"AWS":["arn:a","arn:b"],"CanonicalUser":["cid"]}"#);
    let only_canonical = User { aws: StringSet::default(), canonical_user: create_string_set("cid") };
    assert_eq!(serde_json::to_string(&only_canonical).unwrap(), r#"{"CanonicalUser":["cid"]}"#);
}

#[test]
fn bucket_access_policy_round_trip() {
    let doc = r#"{"Version":"2012-10-17","Statement":[{"Action":["s3:GetObject"],"Effect":"Allow","Principal":{"AWS":["*"]},"Resource":"arn:aws:s3:::b/*","Sid":"s1","Condition":{"StringEquals":{"k":["v"]}}}]}"#;
    let p: BucketAccessPolicy = serde_json::from_str(doc).unwrap();
    assert_eq!(p.version, "2012-10-17");
    let state = &p.statements[0];
    assert_eq!(state.effect, "Allow");
    assert_eq!(state.sid, "s1");
    assert!(state.actions.includes("s3:GetObject"));
    assert!(state.resources.includes("arn:aws:s3:::b/*"));
    assert!(state.conditions["StringEquals"]["k"].includes("v"));
    // a single string resource is read as a set and written back as an array
    let back = serde_json::to_value(&p).unwrap();
    let expect = doc.replace("\"Resource\":\"arn:aws:s3:::b/*\"", "\"Resource\":[\"arn:aws:s3:::b/*\"]");
    assert_eq!(back, serde_json::from_str::<serde_json::Value>(&expect).unwrap());
    // an empty statement serialises without a Condition
    let empty = serde_json::to_string(&Statement::default()).unwrap();
    assert!(!empty.contains("Condition"));
    let e = Error("boom".into());
    assert_eq!(e.to_string(), "boom");
}
