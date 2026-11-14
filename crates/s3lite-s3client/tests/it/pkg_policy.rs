//! `pkg::policy`: canned policy names and the JSON data model (principal shapes, statements).
use s3lite_s3client::policy::*;
use s3lite_s3client::set::{CreateStringSet, StringSet};

#[test]
fn canned_policies() {
    for p in [BucketPolicyNone, BucketPolicyReadOnly, BucketPolicyReadWrite, BucketPolicyWriteOnly] {
        assert!(p.IsValidBucketPolicy(), "{}", p);
    }
    assert!(!BucketPolicy::default().IsValidBucketPolicy());
    assert!(!BucketPolicy::from("custom").IsValidBucketPolicy());
    assert_eq!(BucketPolicyReadOnly.String(), "readonly");
    assert_eq!(format!("{}", BucketPolicyWriteOnly), "writeonly");
    assert_eq!(BucketPolicy::from("readwrite".to_string()), BucketPolicyReadWrite);
    assert_eq!(serde_json::to_string(&BucketPolicyNone).unwrap(), r#""none""#);
    assert_eq!(serde_json::from_str::<BucketPolicy>(r#""readonly""#).unwrap(), BucketPolicyReadOnly);
}

#[test]
fn principal_accepts_string_object_and_null() {
    let star: User = serde_json::from_str(r#""*""#).unwrap();
    assert!(star.AWS.Contains("*") && star.CanonicalUser.IsEmpty());
    let obj: User = serde_json::from_str(r#"{"AWS":["arn:a","arn:b"],"CanonicalUser":"cid"}"#).unwrap();
    assert_eq!(obj.AWS, CreateStringSet(vec!["arn:a", "arn:b"]));
    assert_eq!(obj.CanonicalUser, CreateStringSet("cid"));
    let null: User = serde_json::from_str("null").unwrap();
    assert_eq!(null, User::default());
    assert!(serde_json::from_str::<User>("5").is_err());
    assert!(serde_json::from_str::<User>(r#"{"AWS":5}"#).is_err());
    assert!(serde_json::from_str::<User>(r#"{"CanonicalUser":5}"#).is_err());
    // serialisation drops empty parts
    assert_eq!(serde_json::to_string(&User::default()).unwrap(), "{}");
    assert_eq!(serde_json::to_string(&star).unwrap(), r#"{"AWS":["*"]}"#);
    assert_eq!(serde_json::to_string(&obj).unwrap(), r#"{"AWS":["arn:a","arn:b"],"CanonicalUser":["cid"]}"#);
    let only_canonical = User { AWS: StringSet::default(), CanonicalUser: CreateStringSet("cid") };
    assert_eq!(serde_json::to_string(&only_canonical).unwrap(), r#"{"CanonicalUser":["cid"]}"#);
}

#[test]
fn bucket_access_policy_round_trip() {
    let doc = r#"{"Version":"2012-10-17","Statement":[{"Action":["s3:GetObject"],"Effect":"Allow","Principal":{"AWS":["*"]},"Resource":"arn:aws:s3:::b/*","Sid":"s1","Condition":{"StringEquals":{"k":["v"]}}}]}"#;
    let p: BucketAccessPolicy = serde_json::from_str(doc).unwrap();
    assert_eq!(p.Version, "2012-10-17");
    let st = &p.Statements[0];
    assert_eq!(st.Effect, "Allow");
    assert_eq!(st.Sid, "s1");
    assert!(st.Actions.Contains("s3:GetObject"));
    assert!(st.Resources.Contains("arn:aws:s3:::b/*"));
    assert!(st.Conditions["StringEquals"]["k"].Contains("v"));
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
