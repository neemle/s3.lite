use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata, signed_peer_request};
use bytes::Bytes;
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::new_bucket_target_sys;
use s3lite_services::s3_client::signer::SignRequest;
use s3lite_types::cmd::BucketInfo;
use tower::ServiceExt as _;

#[tokio::test]
async fn deleting_bucket_replication_succeeds_when_no_remote_targets_are_registered() {
    let (template, objects, metadata) = request_with_metadata(
        "DeleteBucketReplication", ("records", ""), Method::DELETE, "/records?replication", headers(&[]), (),
        ScriptedObjects { bucket: Some(BucketInfo { name: "records".into(), ..Default::default() }), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, state)));
    let service = crate::stack::build(state, crate::front::service(state));

    for _ in 0..2 {
        let request = signed_peer_request(state, SignRequest {
            method: "DELETE".into(), host: "s3.example".into(), path: "/records".into(),
            query: vec![("replication".into(), String::new())], headers: Vec::new(),
        }, Bytes::new());
        let response = service.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT, "{}", String::from_utf8_lossy(&body));
        assert!(body.is_empty());
    }

    assert_eq!(objects.asked(), ["get_bucket_info records", "get_bucket_info records"]);
    let writes = metadata.written.lock();
    assert_eq!(writes.len(), 4);
    for pair in writes.chunks_exact(2) {
        assert_eq!(pair[0], ("records".into(), BUCKET_REPLICATION_CONFIG.into(), Vec::new()));
        assert_eq!(pair[1], ("records".into(), BUCKET_TARGETS_FILE.into(), Vec::new()));
    }
}
