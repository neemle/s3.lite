use super::Job;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{
    AppState, GLOBAL_MAX_OBJECT_SIZE, ObjectInfoEncRange, SealRequest, new_bucket_sse_config_sys,
    new_encrypt_metadata_with,
};
use s3lite_services::internal::crypto;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::{CopyObjectInput, CopySource};
use std::sync::Arc;

#[tokio::test]
async fn an_invalid_local_copy_destination_is_not_locked() {
    let key = "archive//report";
    let input = CopyObjectInput::builder()
        .bucket("records".into())
        .key(key.into())
        .copy_source(CopySource::Bucket { bucket: "records".into(), key: "source".into(), version_id: None })
        .build()
        .unwrap();
    let (request, objects, _) = request_with_metadata(
        "CopyObject", ("records", key), Method::PUT, "/records/archive//report",
        headers(&[("x-amz-copy-source", "/records/source")]), input,
        ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys))));
    let job = Job::prepare(&request).await.unwrap();

    let lock = job.lock().await.unwrap();
    drop(lock);

    assert_eq!(objects.asked(), ["lock_objects 1"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn a_metadata_only_sse_c_copy_accepts_an_object_at_the_logical_size_limit() {
    let sealing_state = Box::leak(Box::new(AppState::new()));
    let current_key = [17; 32];
    let new_key = [92; 32];
    let mut source = ObjectInfo {
        bucket: "records".into(),
        name: "archive".into(),
        size: GLOBAL_MAX_OBJECT_SIZE,
        ..Default::default()
    };
    let key = new_encrypt_metadata_with(
        sealing_state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &current_key,
            bucket: "records",
            object: "archive",
            crypto_ctx: Default::default(),
        },
        &mut source.user_defined,
    )
    .await
    .unwrap();
    source.e_tag = hex::encode(key.seal_e_tag(&[7; 16]));
    source.size = source.encrypted_size();
    assert!(source.size > GLOBAL_MAX_OBJECT_SIZE);
    assert_eq!(source.get_actual_size().unwrap(), GLOBAL_MAX_OBJECT_SIZE);
    let input = CopyObjectInput::builder()
        .bucket("records".into())
        .key("archive".into())
        .copy_source(CopySource::Bucket {
            bucket: "records".into(),
            key: "archive".into(),
            version_id: None,
        })
        .build()
        .unwrap();
    let (mut request, _, _) = request_with_metadata(
        "CopyObject",
        ("records", "archive"),
        Method::PUT,
        "/records/archive",
        headers(&[
            ("x-amz-copy-source", "/records/archive"),
            ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
            (
                "x-amz-copy-source-server-side-encryption-customer-key",
                &STANDARD.encode(current_key),
            ),
            (
                "x-amz-copy-source-server-side-encryption-customer-key-md5",
                &STANDARD.encode(Md5::digest(current_key)),
            ),
            ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(new_key)),
            (
                "x-amz-server-side-encryption-customer-key-md5",
                &STANDARD.encode(Md5::digest(new_key)),
            ),
        ]),
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;
    let state = prepared.state;
    state
        .buckets
        .bucket_sse_config_sys
        .svc_set(Some(Arc::new(*new_bucket_sse_config_sys(
            &state.buckets.bucket_metadata_sys,
        ))));
    let mut copy = Job::prepare(&request).await.unwrap();
    copy.info = source;

    copy.admit().await.unwrap();

    assert_eq!(copy.actual, GLOBAL_MAX_OBJECT_SIZE);
    assert!(copy.info.metadata_only);
}
