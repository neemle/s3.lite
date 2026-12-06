use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata, signed_peer_request};
use bytes::Bytes;
use http::{Method, StatusCode};
use md5::{Digest, Md5};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{
    AppState, SealRequest, VALID_SSE_REPLICATION_HEADERS, current_replication_stats,
    new_bucket_sse_config_sys, new_encrypt_metadata_with, new_replication_stats, new_tier_config_mgr,
};
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_services::s3_client::signer::SignRequest;
use s3lite_services::sio;
use s3lite_types::cmd::ObjectInfo;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use tower::ServiceExt as _;

#[tokio::test]
async fn a_raw_customer_encrypted_replica_counts_the_original_bytes() {
    let payload = vec![b'a'; 16 << 10];
    let source = Box::leak(Box::new(AppState::new()));
    let mut seal = HashMap::new();
    let key = new_encrypt_metadata_with(
        source.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &[29; 32],
            bucket: "records", object: "archive", crypto_ctx: Default::default(),
        },
        &mut seal,
    ).await.unwrap();
    let mut encrypted: Box<dyn Read + Send> = sio::encrypt_reader(
        Cursor::new(payload.clone()), sio::Config { key: key.0.to_vec(), ..Default::default() },
    ).unwrap();
    let mut ciphertext = Vec::new();
    encrypted.read_to_end(&mut ciphertext).unwrap();
    let etag = hex::encode(key.seal_e_tag(&Md5::digest(&payload)));

    let (template, objects, _) = request_with_metadata(
        "PutObject", ("records", "archive"), Method::PUT, "/records/archive", headers(&[]), (),
        ScriptedObjects {
            written: ObjectInfo {
                bucket: "records".into(), name: "archive".into(), size: ciphertext.len() as i64,
                e_tag: etag.clone(), user_defined: seal.clone(), ..Default::default()
            },
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata { object_lock_retention: Some(Default::default()), ..Default::default() },
    );
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    *state.repl.replication_stats.write() = Some(new_replication_stats(state, &background, objects.clone()));
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    state.cells.cfg.compress_config.write().enabled = true;

    let mut replica_headers: Vec<_> = VALID_SSE_REPLICATION_HEADERS.iter()
        .filter_map(|(key, header)| seal.get(key).map(|value| (header.clone(), value.clone())))
        .collect();
    replica_headers.extend([
        (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
        (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
        (xhttp::SRV_SOURCE_E_TAG.get().into(), etag),
        (xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE.get().into(), payload.len().to_string()),
    ]);
    let request = signed_peer_request(state, SignRequest {
        method: "PUT".into(), host: "s3.example".into(), path: "/records/archive".into(),
        query: Vec::new(), headers: replica_headers,
    }, Bytes::from(ciphertext));

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(objects.asked(), ["put_object archive"]);
    let stats = current_replication_stats(&state.repl).get_value("records");
    assert_eq!(stats.replica_count, 1);
    assert_eq!(stats.replica_size, payload.len() as i64);
}
