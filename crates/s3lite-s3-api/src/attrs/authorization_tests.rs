use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_services::cmd::new_policy_sys_over;
use s3lite_services::internal::bucket::versioning::Versioning;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

#[tokio::test]
async fn attribute_requests_honor_permissions_conditioned_on_the_stored_tags() {
    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":["s3:GetObject","s3:GetObjectAttributes","s3:GetObjectVersion","s3:GetObjectVersionAttributes"],
            "Resource":["arn:aws:s3:::records/*"],
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/audience":"customers"}}}]}"#
            .as_slice(),
        "records",
    )
    .unwrap();
    let version_id = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";
    for requested_version in [None, Some(version_id)] {
        for (tags, readable) in [("audience=customers", true), ("audience=internal", false)] {
            let input = GetObjectAttributesInput {
                bucket: "records".into(),
                key: "report".into(),
                object_attributes: vec![ObjectAttributes::from_static(ObjectAttributes::OBJECT_SIZE)],
                version_id: requested_version.map(str::to_owned),
                ..Default::default()
            };
            let uri = requested_version
                .map(|version| format!("/records/report?attributes&versionId={version}"))
                .unwrap_or_else(|| "/records/report?attributes".into());
            let (request, objects, _) = request_with_metadata(
                "GetObjectAttributes",
                ("records", "report"),
                Method::GET,
                &uri,
                HeaderMap::new(),
                input,
                ScriptedObjects {
                    object: Some(ObjectInfo {
                        bucket: "records".into(),
                        name: "report".into(),
                        size: 16,
                        version_id: version_id.into(),
                        user_tags: tags.into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                ScriptPolicy::default(),
                ScriptMetadata {
                    policy: Some(policy.clone()),
                    versioning: Some(Versioning {
                        status: "Enabled".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
            let state = Prepared::of(&request.extensions).state;
            state
                .buckets
                .policy_sys
                .svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

            let result = Adapter.get_object_attributes(request).await;

            if readable {
                let output = result.unwrap().output;
                assert_eq!(output.object_size, Some(16));
                assert_eq!(output.version_id.as_deref(), Some(version_id));
            } else {
                assert_eq!(result.unwrap_err().code(), &S3ErrorCode::AccessDenied);
            }
            assert_eq!(objects.asked(), ["get_object_info records report"]);
        }
    }
}
