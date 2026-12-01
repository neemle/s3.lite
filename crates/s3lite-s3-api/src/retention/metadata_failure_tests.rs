use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request_with_notifier, signed_peer_request};
use http::{HeaderMap, Method, StatusCode};
use s3lite_services::cmd::{new_bucket_metadata_sys, new_bucket_object_lock_sys_over};
use s3lite_services::s3_client::signer::SignRequest;
use s3lite_types::cmd::{BucketInfo, InsufficientReadQuorum};
use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;
use std::sync::Arc;
use tower::ServiceExt as _;

#[tokio::test]
async fn reading_retention_and_legal_hold_reports_a_bucket_metadata_quorum_failure() {
    for (api, subresource) in [("GetObjectRetention", "retention"), ("GetObjectLegalHold", "legal-hold")] {
        let (template, objects, _, notifier) = request_with_notifier(
            api,
            ("records", "archive"),
            Method::GET,
            &format!("/records/archive?{subresource}"),
            HeaderMap::new(),
            (),
            ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
            ScriptPolicy::default(),
            ScriptMetadata::default(),
            ScriptNotifier::default(),
        );
        *objects.object_read_error.lock() = Some(InsufficientReadQuorum::default().into());
        let state = Prepared::of(&template.extensions).state;
        let metadata = new_bucket_metadata_sys(state);
        metadata.rw_mutex.write().initialized = true;
        state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(metadata)));
        state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(
            new_bucket_object_lock_sys_over(&state.buckets.bucket_metadata_sys),
        )));
        let request = signed_peer_request(
            state,
            SignRequest {
                method: "GET".into(),
                host: "s3.example".into(),
                path: "/records/archive".into(),
                query: vec![(subresource.into(), String::new())],
                ..Default::default()
            },
            bytes::Bytes::new(),
        );

        let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        let xml = String::from_utf8_lossy(&body);
        let expected = crate::errors::from_code(ERR_SLOW_DOWN_READ);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{api}: {xml}");
        assert!(xml.contains(&format!("<Code>{}</Code>", expected.code().as_str())), "{xml}");
        assert_eq!(objects.asked(), ["get_object_n_info .s3lite.sys buckets/records/.metadata.bin"]);
        assert!(notifier.calls.lock().is_empty());
    }
}
