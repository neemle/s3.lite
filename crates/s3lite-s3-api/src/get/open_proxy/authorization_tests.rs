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
    let reader = Read::begin(Cx::of(&request), ("records", "report"), request.credentials.is_none()).await.unwrap();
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

#[tokio::test]
async fn a_bodyless_replica_range_error_uses_the_s3_invalid_range_code() {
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
        crate::doubles_tests::headers(&[("range", "bytes=40-60")]),
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let reader = Read::begin(Cx::of(&request), ("records", "report"), request.credentials.is_none()).await.unwrap();
    let local = anyhow::Error::new(s3lite_types::cmd::ObjectNotFound {
        bucket: "records".into(),
        object: "report".into(),
        ..Default::default()
    });
    let remote = s3lite_services::s3_client::ErrorResponse {
        code: "416 Range Not Satisfiable".into(),
        status_code: 416,
        ..Default::default()
    };
    let proxy = ProxyResult { err: Some(Arc::new(remote.into())), ..Default::default() };

    let error = refuse(&reader, &Gate::default(), (&local, None), &proxy).await;

    assert_eq!(error.code(), &S3ErrorCode::InvalidRange);
    assert_eq!(error.status_code(), Some(http::StatusCode::RANGE_NOT_SATISFIABLE));
}
