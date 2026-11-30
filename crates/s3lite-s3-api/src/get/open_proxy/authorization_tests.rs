use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use http::Method;
use s3lite_services::cmd::new_policy_sys_over;
use s3s::S3ErrorCode;

#[tokio::test]
async fn a_proxied_read_is_authorized_against_the_tags_of_the_served_copy() {
    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[
            {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::records/*"]},
            {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::records/*"],
             "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"internal"}}}]}"#.as_slice(),
        "records",
    ).unwrap();
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "report".into(),
        ..Default::default()
    };
    let (request, _, _) = request_with_metadata(
        "GetObject",
        ("records", "report"),
        Method::GET,
        "/records/report",
        HeaderMap::new(),
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata {
            policy: Some(policy),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .buckets
        .policy_sys
        .svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));
    let reader = Read::begin(&request, "records", "report").await.unwrap();
    let gate = Arc::new(Gate::default());
    let local = ObjectInfo {
        user_tags: "classification=customer".into(),
        ..Default::default()
    };
    assert!(!precondition_fn(&reader, gate.clone())(local).await);
    let served = ObjectInfo {
        user_tags: "classification=internal".into(),
        ..Default::default()
    };

    let error = admit(&reader, &gate, &served, true).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
}
