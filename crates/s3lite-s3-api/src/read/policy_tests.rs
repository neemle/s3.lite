use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_services::cmd::new_policy_sys_over;
use s3lite_services::pkg::policy::parse_bucket_policy_config;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::HeadObjectInput;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

#[tokio::test]
async fn an_authenticated_reader_does_not_use_anonymous_list_permissions() {
    use crate::ctx::Cx;
    use crate::read::Read;
    use s3lite_services::internal::auth;

    let (request, _, _) = request_with_metadata(
        "HeadObject", ("records", "report"), Method::HEAD, "/records/report", HeaderMap::new(), (),
        ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let context = Cx::of(&request);
    let credentials = auth::create_credentials("records-owner", "records-owner-secret").unwrap();
    *context.state.iam.active_cred.write() = credentials.clone();
    context.state.iam.iam_sys.svc_set(Some(s3lite_services::cmd::new_iam_handle(context.auth())));
    context.info().cred.set(credentials);
    context.info().owner.set(true);

    let reader = Read::open(context, ("records", "report"), false).await.unwrap();

    assert!(!reader.anonymous_may_list().await);
}

#[tokio::test]
async fn head_honors_read_permission_conditioned_on_the_stored_tag() {
    let policy = parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":["s3:GetObject"],"Resource":["arn:aws:s3:::records/*"],
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/audience":"customers"}}}]}"#
            .as_slice(),
        "records",
    )
    .unwrap();
    for (tags, readable) in [("audience=customers", true), ("audience=internal", false)] {
        let input = HeadObjectInput {
            bucket: "records".into(),
            key: "report".into(),
            ..Default::default()
        };
        let (request, objects, _) = request_with_metadata(
            "HeadObject",
            ("records", "report"),
            Method::HEAD,
            "/records/report",
            HeaderMap::new(),
            input,
            ScriptedObjects {
                object: Some(ObjectInfo {
                    bucket: "records".into(),
                    name: "report".into(),
                    size: 16,
                    user_tags: tags.into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ScriptPolicy::default(),
            ScriptMetadata {
                policy: Some(policy.clone()),
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        state
            .buckets
            .policy_sys
            .svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

        let response = Adapter.head_object(request).await;

        if readable {
            assert_eq!(response.unwrap().output.content_length, Some(16));
        } else {
            assert_eq!(response.unwrap_err().code(), &S3ErrorCode::AccessDenied);
        }
        assert_eq!(objects.asked(), ["get_object_info records report"]);
    }
}
