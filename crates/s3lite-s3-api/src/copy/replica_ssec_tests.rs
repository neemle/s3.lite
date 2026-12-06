use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, request_with_metadata, signed_peer_request,
};
use http::{HeaderMap, Method, StatusCode};
use md5::{Digest, Md5};
use s3lite_services::cmd::{
    AppState, SealRequest, metadata_encrypter, new_bucket_sse_config_sys, new_encrypt_metadata_with,
    new_tier_config_mgr,
};
use s3lite_services::internal::bucket::{encryption, versioning::Versioning};
use s3lite_services::internal::{crypto, hash, http as xhttp};
use s3lite_services::s3_client::signer::SignRequest;
use s3lite_services::sio;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use std::collections::BTreeSet;
use std::io::{Cursor, Read};
use std::sync::Arc;
use tower::ServiceExt as _;

const BUCKET: &str = "records";
const KEY: &str = "archive";
const PATH: &str = "/records/archive";
const VERSION: &str = "85d64aef-fb95-4d9f-9ecf-627c4485d79f";
const OTHER_VERSION: &str = "ce150629-10d3-49a7-bf92-d3eaf8cbdaf8";
const DATA: &[u8] = b"replicated archive record";
const SEAL_FIELDS: [&str; 3] = [crypto::META_ALGORITHM, crypto::META_IV, crypto::META_SEALED_KEY_SSEC];

async fn source(encrypted: bool) -> StoredObject {
    let checksum = hash::new_checksum_from_data(hash::CHECKSUM_SHA256, DATA)
        .unwrap()
        .append_to(Vec::new(), None);
    let mut info = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        size: DATA.len() as i64,
        version_id: VERSION.into(),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        e_tag: hex::encode(Md5::digest(DATA)),
        checksum,
        ..Default::default()
    };
    if !encrypted {
        return StoredObject {
            info,
            data: DATA.to_vec(),
        };
    }
    let state = AppState::new();
    let key = new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &[27; 32],
            bucket: BUCKET,
            object: KEY,
            crypto_ctx: Default::default(),
        },
        &mut info.user_defined,
    )
    .await
    .unwrap();
    let mut stream: Box<dyn Read + Send> = sio::encrypt_reader(
        Cursor::new(DATA),
        sio::Config {
            key: key.0.to_vec(),
            ..Default::default()
        },
    )
    .unwrap();
    let mut data = Vec::new();
    stream.read_to_end(&mut data).unwrap();
    info.size = data.len() as i64;
    info.e_tag = hex::encode(key.seal_e_tag(&Md5::digest(DATA)));
    info.checksum = metadata_encrypter(key)("object-checksum", &info.checksum);
    StoredObject { info, data }
}

async fn replace(
    source: StoredObject,
    version: &str,
    default_encryption: bool,
) -> (StatusCode, String, Arc<ScriptedObjects>) {
    let (head, xml, objects) = replace_with(source, version, default_encryption, &[], None).await;
    (head.status, xml, objects)
}

async fn replace_with(
    source: StoredObject,
    version: &str,
    default_encryption: bool,
    extra_headers: &[(&str, &str)],
    copy_plan_error: Option<anyhow::Error>,
) -> (http::response::Parts, String, Arc<ScriptedObjects>) {
    let etag = source.info.e_tag.clone();
    let mod_time = source.info.mod_time.to_rfc3339_nano();
    let source_path = format!("/{BUCKET}/{}?versionId={}", source.info.name, source.info.version_id);
    let mut destination = source.info.clone();
    destination.name = KEY.into();
    destination.version_id = version.into();
    let sse = default_encryption.then(|| {
        encryption::parse_bucket_sse_config(br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault>
            <SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#.as_slice()).unwrap()
    });
    let (template, objects, _) = request_with_metadata(
        "CopyObject",
        (BUCKET, KEY),
        Method::PUT,
        PATH,
        HeaderMap::new(),
        (),
        ScriptedObjects {
            object: Some(destination.clone()),
            stored_object: Some(source),
            written: destination,
            copy_plan: parking_lot::Mutex::new(copy_plan_error.map(Err)),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Default::default()),
            sse,
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    let buckets = &state.buckets;
    buckets
        .bucket_sse_config_sys
        .svc_set(Some(Arc::new(*new_bucket_sse_config_sys(&buckets.bucket_metadata_sys))));
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    let mut request = SignRequest {
        method: "PUT".into(),
        host: "s3.example".into(),
        path: PATH.into(),
        query: (!version.is_empty())
            .then(|| ("versionId".into(), version.into()))
            .into_iter()
            .collect(),
        headers: vec![
            (xhttp::AMZ_COPY_SOURCE.into(), source_path),
            (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
            (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
            (xhttp::AMZ_METADATA_DIRECTIVE.into(), "REPLACE".into()),
            (xhttp::AMZ_OBJECT_TAGGING.into(), String::new()),
            (xhttp::AMZ_TAG_DIRECTIVE.into(), "REPLACE".into()),
            (xhttp::SRV_SOURCE_E_TAG.get().into(), etag),
            (xhttp::SRV_SOURCE_M_TIME.get().into(), mod_time),
            ("x-amz-meta-project".into(), "archive".into()),
        ],
    };
    for (name, value) in extra_headers {
        request.set_header(name, value);
    }
    let request = signed_peer_request(state, request, bytes::Bytes::new());

    let response = crate::stack::build(state, crate::front::service(state))
        .oneshot(request)
        .await
        .unwrap();
    let (head, body) = response.into_parts();
    let xml = axum::body::to_bytes(body, 4096).await.unwrap();
    (head, String::from_utf8(xml.to_vec()).unwrap(), objects)
}

#[tokio::test]
async fn a_metadata_only_sse_c_replica_preserves_the_original_bytes_checksum_and_seal() {
    let (status, xml, plain) = replace(source(false).await, VERSION, false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(xml.contains("<CopyObjectResult>"));
    let plain_keys: BTreeSet<_> = {
        let writes = plain.copy_writes.lock();
        let [write] = writes.as_slice() else {
            panic!("expected one metadata update")
        };
        assert!(write.metadata_only && write.bytes.is_empty());
        assert_eq!(write.metadata["X-Amz-Meta-Project"], "archive");
        write.metadata.keys().cloned().collect()
    };

    for bucket_default in [false, true] {
        let stored = source(true).await;
        let expected = stored.info.clone();
        let encrypted_bytes = stored.data.clone();

        let (status, xml, objects) = replace(stored, VERSION, bucket_default).await;

        assert_eq!(
            status,
            StatusCode::OK,
            "expected a metadata-only replica update to succeed"
        );
        assert!(xml.contains("<CopyObjectResult>"));
        let writes = objects.copy_writes.lock();
        let [write] = writes.as_slice() else {
            panic!("expected one metadata update")
        };
        assert!(
            write.metadata_only && write.bytes.is_empty(),
            "the storage operation must leave ciphertext in place"
        );
        assert!(
            objects.stored_object.as_ref().unwrap().data == encrypted_bytes,
            "the original ciphertext changed"
        );
        assert!(
            write.checksum == expected.checksum,
            "the existing sealed checksum changed"
        );
        assert!(!write.options.want_server_side_checksum_type.is_set());
        assert!(write.options.want_checksum.is_none());
        for field in SEAL_FIELDS {
            assert!(
                write.metadata.get(field) == expected.user_defined.get(field),
                "the stored seal field {field} changed"
            );
        }
        let expected_keys: BTreeSet<_> = plain_keys
            .iter()
            .cloned()
            .chain(SEAL_FIELDS.map(str::to_owned))
            .collect();
        assert_eq!(write.metadata.keys().cloned().collect::<BTreeSet<_>>(), expected_keys);
    }
}

#[tokio::test]
async fn a_replica_replacement_from_a_different_version_still_uses_the_data_path() {
    let mut unencrypted = source(false).await;
    unencrypted.info.name = "draft".into();
    let (status, xml, plain) = replace(unencrypted, OTHER_VERSION, false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(xml.contains("<CopyObjectResult>"));
    {
        let writes = plain.copy_writes.lock();
        let [write] = writes.as_slice() else {
            panic!("expected one copy")
        };
        assert_eq!(write.options.version_id, OTHER_VERSION);
        assert!(!write.metadata_only && write.bytes == DATA);
    }

    let (status, xml, objects) = replace(source(true).await, OTHER_VERSION, false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(xml.contains("<Code>ExcessData</Code>"));
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn a_replica_cannot_keep_legacy_ciphertext_or_reuse_it_for_a_new_version() {
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    let mut legacy = source(true).await;
    legacy.info.legacy = true;
    legacy.info.version_id = NULL_VERSION_ID.into();
    for (object, destination) in [(legacy, NULL_VERSION_ID), (source(true).await, "")] {
        let (status, xml, objects) = replace(object, destination, false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(xml.contains("<Code>ExcessData</Code>"));
        assert!(objects.copy_writes.lock().is_empty());
    }
}

#[tokio::test]
async fn a_replica_metadata_update_propagates_a_failure_to_find_the_owner_of_the_version() {
    let (head, xml, objects) = replace_with(
        source(true).await,
        VERSION,
        false,
        &[],
        Some(s3lite_types::cmd::InsufficientReadQuorum::default().into()),
    )
    .await;

    assert_eq!(head.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(xml.contains("<Code>SlowDownRead</Code>"));
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn explicit_destination_encryption_still_requires_a_data_copy() {
    let (head, xml, objects) = replace_with(
        source(true).await,
        VERSION,
        false,
        &[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")],
        None,
    )
    .await;

    assert_eq!(head.status, StatusCode::NOT_IMPLEMENTED);
    assert!(xml.contains("<Code>NotImplemented</Code>"));
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn a_metadata_copy_of_a_stored_version_without_a_digest_omits_the_etag() {
    use s3lite_types::cmd::{NoDecrypter, new_file_info};

    let mut stored = source(true).await;
    let mut file = new_file_info(KEY, 2, 1);
    file.erasure.index = 1;
    file.version_id = VERSION.into();
    file.size = stored.info.size;
    file.mod_time = stored.info.mod_time;
    file.metadata = stored.info.user_defined;
    assert!(file.is_valid());
    stored.info = file.to_object_info(&NoDecrypter, BUCKET, KEY, true);

    let (head, xml, objects) = replace_with(stored, VERSION, false, &[], None).await;

    assert_eq!(head.status, StatusCode::OK);
    assert!(!head.headers.contains_key(http::header::ETAG));
    assert!(!xml.contains("<ETag>"));
    assert!(objects.copy_writes.lock()[0].metadata_only);
}

#[tokio::test]
async fn a_replica_can_replace_tags_while_copying_the_source_metadata() {
    let mut stored = source(false).await;
    stored
        .info
        .user_defined
        .insert("x-amz-meta-project".into(), "original".into());

    let (head, xml, objects) = replace_with(
        stored,
        VERSION,
        false,
        &[
            (xhttp::AMZ_METADATA_DIRECTIVE, "COPY"),
            (xhttp::AMZ_OBJECT_TAGGING, "review=approved"),
            (xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get(), "2025-09-22T00:00:00Z"),
        ],
        None,
    )
    .await;

    assert_eq!(head.status, StatusCode::OK);
    assert!(xml.contains("<CopyObjectResult>"));
    let writes = objects.copy_writes.lock();
    let [write] = writes.as_slice() else {
        panic!("expected one metadata write")
    };
    assert!(write.metadata_only && write.bytes.is_empty());
    assert_eq!(write.metadata["x-amz-meta-project"], "original");
    assert_eq!(write.metadata[xhttp::AMZ_OBJECT_TAGGING], "review=approved");
}
