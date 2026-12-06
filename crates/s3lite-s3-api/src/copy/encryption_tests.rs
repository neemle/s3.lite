use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptDns, ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, archive_cleanup_queue, headers,
    request_with_metadata,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::{HeaderMap, Method};
use md5::{Digest, Md5};
use s3lite_services::cmd::{
    AppState, ObjectInfoEncRange, SealRequest, decrypt_object_meta_with, new_bucket_sse_config_sys,
    new_encrypt_metadata_with, new_tier_config_mgr,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, hash, kms};
use s3lite_services::sio;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo, PartInfo};
use s3s::dto::{CopyObjectInput, CopySource, UploadPartCopyInput};
use s3s::{S3, S3Request};
use std::io::{Cursor, Read};
use std::sync::Arc;

const DATA: &[u8] = b"encrypted archive record";
const BUCKET: &str = "records";
const SOURCE: &str = "source";
const TARGET: &str = "copy";
const PART_URI: &str = "/records/copy?partNumber=4&uploadId=upload-1";

fn copy_source() -> CopySource {
    CopySource::Bucket {
        bucket: BUCKET.into(),
        key: SOURCE.into(),
        version_id: None,
    }
}

fn copy_request<T>(
    api: &str,
    target: &str,
    uri: &str,
    input: T,
    request_headers: HeaderMap,
    script: ScriptedObjects,
) -> (S3Request<T>, Arc<ScriptedObjects>, &'static AppState) {
    let (mut request, objects, _) = request_with_metadata(
        api,
        (BUCKET, target),
        Method::PUT,
        uri,
        request_headers,
        input,
        script,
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
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    (request, objects, state)
}

fn source_info() -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: SOURCE.into(),
        size: DATA.len() as i64,
        e_tag: hex::encode(Md5::digest(DATA)),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    }
}

#[tokio::test]
async fn copy_object_refuses_replica_status_from_a_caller_without_replication_trust() {
    use s3lite_services::internal::http as xhttp;

    let (request, objects, _) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source"), (xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA")]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn copying_tags_denied_by_the_destination_policy_does_not_write_the_copy() {
    use s3lite_services::cmd::new_policy_sys_over;
    use s3lite_services::pkg::policy::parse_bucket_policy_config;

    let mut source = source_info();
    source.user_tags = "classification=internal".into();
    let (request, objects, state) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]), loaded_copy(source, TARGET),
    );
    let policy = parse_bucket_policy_config(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::records/source"},
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:PutObject","Resource":"arn:aws:s3:::records/copy",
         "Condition":{"StringEquals":{"s3:RequestObjectTag/classification":"public"}}}
    ]}"#.as_slice(), BUCKET).unwrap();
    state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata { policy: Some(policy), ..Default::default() })));
    state.buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn copying_with_unreadable_object_lock_configuration_releases_the_source_and_destination() {
    let (request, objects, state) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]), loaded_copy(source_info(), TARGET),
    );
    state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
        fail: Some("the bucket metadata lost read quorum".into()),
        ..Default::default()
    })));

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(
        s3lite_types::reloc::api_errors::ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION
    ).code());
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source", "prepare_copy_object"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn a_failed_copy_read_does_not_disclose_the_source_after_read_permission_is_revoked() {
    use s3lite_services::pkg::policy;
    use s3lite_types::cmd::InsufficientReadQuorum;

    let (request, objects, state) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]), loaded_copy(source_info(), TARGET),
    );
    *objects.object_read_error.lock() = Some(InsufficientReadQuorum::default().into());
    *objects.during_lookup.lock() = Some(Box::new(move || {
        state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
            only: Some(vec![policy::PUT_OBJECT_ACTION]), ..Default::default()
        })));
    }));

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn copy_does_not_expose_the_null_version_of_a_suspended_destination() {
    use s3lite_services::internal::bucket::versioning::Versioning;
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    let mut script = loaded_copy(source_info(), TARGET);
    script.written.version_id = NULL_VERSION_ID.into();
    let (request, objects, state) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]), script,
    );
    state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
        versioning: Some(Versioning { status: "Suspended".into(), ..Default::default() }),
        ..Default::default()
    })));

    let response = Adapter.copy_object(request).await.unwrap();

    assert!(!response.headers.contains_key("x-amz-version-id"));
    let writes = objects.copy_writes.lock();
    assert!(writes[0].options.version_suspended);
    assert_eq!(writes[0].bytes, DATA);
}

#[tokio::test]
async fn copying_an_explicit_source_version_onto_its_own_key_can_create_a_new_version() {
    use s3lite_services::internal::bucket::versioning::Versioning;

    const OLD: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    const NEW: &str = "85d64aef-fb95-4d9f-9ecf-627c4485d79f";
    let checksum = hash::new_checksum_from_data(hash::CHECKSUM_SHA256, DATA).unwrap().append_to(Vec::new(), None);
    let source = ObjectInfo { version_id: OLD.into(), checksum, ..source_info() };
    let mut script = loaded_copy(source, SOURCE);
    script.written.version_id = NEW.into();
    let mut input = input(SOURCE);
    input.copy_source = CopySource::Bucket { bucket: BUCKET.into(), key: SOURCE.into(), version_id: Some(OLD.into()) };
    let (request, objects, state) = copy_request(
        "CopyObject", SOURCE, "/records/source", input,
        headers(&[("x-amz-copy-source", &format!("/records/source?versionId={OLD}"))]), script,
    );
    state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
        versioning: Some(Versioning { status: "Enabled".into(), ..Default::default() }),
        ..Default::default()
    })));

    let response = Adapter.copy_object(request).await.unwrap();

    assert_eq!(response.output.copy_source_version_id.as_deref(), Some(OLD));
    assert_eq!(response.headers["x-amz-version-id"], NEW);
    let writes = objects.copy_writes.lock();
    assert!(writes[0].options.versioned);
    assert!(writes[0].metadata_only);
}

#[tokio::test]
async fn a_replica_metadata_copy_retries_an_unreadable_destination_and_preserves_newer_metadata() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::bucket::{object::lock::Retention, versioning};
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::s3_client::signer::SignRequest;
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::replication::{OBJECT_LOCK_RETENTION_TIMESTAMP, REPLICA_STATUS, TAGGING_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    use tower::ServiceExt as _;

    const VERSION: &str = "85d64aef-fb95-4d9f-9ecf-627c4485d79f";
    const RECENT: &str = "2025-09-23T00:00:00Z";
    const OLD: &str = "2025-09-22T00:00:00Z";
    const RETAIN_UNTIL: &str = "2039-09-23T00:00:00Z";
    let retention = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let tag_time = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let mut stored = source_info();
    stored.version_id = VERSION.into();
    stored.user_tags = "review=approved".into();
    stored.user_defined.extend([
        (retention.clone(), RECENT.into()),
        (tag_time.clone(), RECENT.into()),
        (xhttp::AMZ_OBJECT_LOCK_MODE.to_ascii_lowercase(), "GOVERNANCE".into()),
        (
            xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase(),
            RETAIN_UNTIL.into(),
        ),
    ]);
    stored.checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, DATA)
        .unwrap()
        .append_to(Vec::new(), None);
    let (_, objects, state) = copy_request(
        "CopyObject",
        SOURCE,
        "/records/source",
        (),
        HeaderMap::new(),
        ScriptedObjects {
            object: Some(stored.clone()),
            stored_object: Some(StoredObject {
                info: stored.clone(),
                data: DATA.to_vec(),
            }),
            written: stored,
            ..Default::default()
        },
    );
    let settings = Arc::new(ScriptMetadata {
        versioning: Some(versioning::Versioning {
            status: versioning::ENABLED.into(),
            ..Default::default()
        }),
        object_lock_retention: Some(Retention {
            lock_enabled: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    state.buckets.bucket_versioning_sys.svc_set(Some(settings.clone()));
    state.buckets.bucket_object_lock_sys.svc_set(Some(settings));
    let request = || signed_peer_request(
        state,
        SignRequest {
            method: "PUT".into(),
            host: "s3.example".into(),
            path: "/records/source".into(),
            query: vec![("versionId".into(), VERSION.into())],
            headers: vec![
                (
                    xhttp::AMZ_COPY_SOURCE.into(),
                    format!("/records/source?versionId={VERSION}"),
                ),
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
                (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
                (xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get().into(), OLD.into()),
                (xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get().into(), OLD.into()),
                (xhttp::AMZ_OBJECT_TAGGING.into(), "review=draft".into()),
                (xhttp::AMZ_TAG_DIRECTIVE.into(), "REPLACE".into()),
                (xhttp::AMZ_METADATA_DIRECTIVE.into(), "REPLACE".into()),
                ("x-amz-meta-project".into(), "report".into()),
            ],
        },
        bytes::Bytes::new(),
    );

    let service = crate::stack::build(state, crate::front::service(state));
    *objects.object_info_error.lock() = Some(InsufficientReadQuorum { bucket: "records".into(), object: SOURCE.into(), ..Default::default() }.into());

    let failed = service.clone().oneshot(request()).await.unwrap();

    assert_eq!(failed.status(), http::StatusCode::SERVICE_UNAVAILABLE);
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);

    let response = service.oneshot(request()).await.unwrap();
    let (head, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(head.status, http::StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(head.headers[xhttp::AMZ_VERSION_ID], VERSION);
    let writes = objects.copy_writes.lock();
    let [write] = writes.as_slice() else {
        panic!("expected one metadata update");
    };
    assert!(write.metadata_only);
    assert!(write.bytes.is_empty());
    assert!(write.options.replica_lock_reconcile);
    assert_eq!(write.options.version_id, VERSION);
    assert_eq!(write.metadata["X-Amz-Meta-Project"], "report");
    assert_eq!(write.metadata[&retention], RECENT);
    assert_eq!(
        write.metadata[&xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase()],
        RETAIN_UNTIL
    );
    assert_eq!(write.metadata[&tag_time], RECENT);
    assert_eq!(write.metadata[xhttp::AMZ_OBJECT_TAGGING], "review=approved");
    assert_eq!(
        write.metadata[&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICA_STATUS}")],
        "REPLICA"
    );
}

#[tokio::test]
async fn replica_copy_authorizes_the_newer_tags_it_preserves_on_the_destination() {
    use crate::doubles_tests::signed_request;
    use s3lite_services::cmd::{AuthCtx, iam_system, new_iam_handle};
    use s3lite_services::internal::{auth, bucket::versioning, http as xhttp};
    use s3lite_services::pkg::policy::Policy;
    use s3lite_services::s3_client::signer::SignRequest;
    use s3lite_types::reloc::{iam::{new_mapped_policy, new_policy_doc, new_user_identity}, replication::TAGGING_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    use tower::ServiceExt as _;

    const VERSION: &str = "85d64aef-fb95-4d9f-9ecf-627c4485d79f";
    let mut source = source_info();
    source.version_id = VERSION.into();
    source.user_tags = "review=draft".into();
    source.checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, DATA).unwrap().append_to(Vec::new(), None);
    let mut destination = source.clone();
    destination.user_tags = "review=approved".into();
    destination.user_defined.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"), "2025-09-23T00:00:00Z".into());
    let credentials = auth::create_credentials("metadata-replicator", "replicator-secret").unwrap();

    for (tags, expected) in [
        (r#"["draft","approved"]"#, http::StatusCode::OK),
        (r#""draft""#, http::StatusCode::FORBIDDEN),
    ] {
        let (_, objects, state) = copy_request(
            "CopyObject", SOURCE, "/records/source", (), HeaderMap::new(),
            ScriptedObjects {
                object: Some(destination.clone()),
                stored_object: Some(StoredObject { info: source.clone(), data: DATA.to_vec() }),
                written: destination.clone(),
                ..Default::default()
            },
        );
        state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
            versioning: Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }),
            ..Default::default()
        })));
        *state.iam.active_cred.write() = auth::create_credentials("test-root", "root-fixture-secret").unwrap();
        state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
        let iam = iam_system(&state.iam);
        iam.init_store(objects.clone(), None);
        let policy_json = r#"{"Version":"2012-10-17","Statement":[
            {"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:ReplicateObject"],"Resource":"arn:aws:s3:::records/source"},
            {"Effect":"Allow","Action":"s3:PutObject","Resource":"arn:aws:s3:::records/source",
             "Condition":{"StringEquals":{"s3:RequestObjectTag/review":ALLOWED_TAGS}}}] }"#;
        let policy_json = policy_json.replace("ALLOWED_TAGS", tags);
        let policy = Policy::unmarshal_json(policy_json.as_bytes()).unwrap();
        {
            let store = iam.store();
            let mut cache = store.lock().await;
            cache.iam_users_map.insert(credentials.access_key.clone(), new_user_identity(credentials.clone()));
            cache.iam_policy_docs_map.insert("copy-replica".into(), new_policy_doc(policy));
            cache.iam_user_policy_map.insert(credentials.access_key.clone(), new_mapped_policy("copy-replica"));
        }
        iam.config_loaded.cancel();
        let request = signed_request(SignRequest {
            method: "PUT".into(), host: "s3.example".into(), path: "/records/source".into(),
            query: vec![("versionId".into(), VERSION.into())],
            headers: vec![
                (xhttp::AMZ_COPY_SOURCE.into(), format!("/records/source?versionId={VERSION}")),
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
                (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
                (xhttp::AMZ_METADATA_DIRECTIVE.into(), "REPLACE".into()),
                (xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get().into(), "2025-09-22T00:00:00Z".into()),
            ],
        }, bytes::Bytes::new(), &credentials);

        let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

        let (head, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 4096).await.unwrap();
        assert_eq!(head.status, expected, "{}", String::from_utf8_lossy(&body));
        let calls = objects.asked();
        assert!(calls.iter().any(|call| call == "get_object_info records source"), "{calls:?}");
        let writes = objects.copy_writes.lock();
        if expected == http::StatusCode::OK {
            assert_eq!(writes[0].metadata[xhttp::AMZ_OBJECT_TAGGING], "review=approved");
        } else {
            assert!(writes.is_empty());
        }
    }
}

async fn seal_source(
    state: &'static AppState,
    kind: &'static dyn crypto::Type,
    key: &[u8],
) -> (ObjectInfo, crypto::ObjectKey) {
    let mut info = source_info();
    let object_key = new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(kind),
            key_id: "",
            key,
            bucket: BUCKET,
            object: SOURCE,
            crypto_ctx: Default::default(),
        },
        &mut info.user_defined,
    )
    .await
    .unwrap();
    info.size = info.encrypted_size();
    info.e_tag = hex::encode(object_key.seal_e_tag(&Md5::digest(DATA)));
    (info, object_key)
}

fn encrypt_source_bytes(object_key: &crypto::ObjectKey) -> Vec<u8> {
    let mut encrypted = Vec::new();
    let mut ciphertext: Box<dyn Read + Send> = sio::encrypt_reader(
        Cursor::new(DATA), sio::Config { key: object_key.0.to_vec(), ..Default::default() },
    ).unwrap();
    ciphertext.read_to_end(&mut encrypted).unwrap();
    encrypted
}

#[tokio::test]
async fn a_replica_with_an_invalid_sse_c_copy_key_cannot_rewrap_the_metadata() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_http::internal::http::ConnMeta;
    use s3lite_services::internal::{bucket::versioning, http as xhttp};
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    const VERSION: &str = "85d64aef-fb95-4d9f-9ecf-627c4485d79f";
    let key_service = Box::leak(Box::new(AppState::new()));
    let (mut stored, object_key) = seal_source(key_service, &crypto::SSEC, &[21; 32]).await;
    stored.version_id = VERSION.into();
    let mut headers = rotation_headers(&[19; 32], &[42; 32]);
    headers.insert(xhttp::AMZ_COPY_SOURCE, format!("/records/source?versionId={VERSION}").parse().unwrap());
    headers.insert(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get(), http::HeaderValue::from_static("true"));
    headers.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS, http::HeaderValue::from_static("REPLICA"));
    headers.insert(xhttp::AMZ_METADATA_DIRECTIVE, http::HeaderValue::from_static("REPLACE"));

    let (_, objects, state) = copy_request(
        "CopyObject", SOURCE, "/records/source", (), HeaderMap::new(),
        ScriptedObjects {
            object: Some(stored.clone()),
            stored_object: Some(StoredObject { info: stored.clone(), data: encrypt_source_bytes(&object_key) }),
            written: stored.clone(),
            ..Default::default()
        },
    );
    state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
        versioning: Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }),
        ..Default::default()
    })));
    state.cells.rt.is_tls.store(true, std::sync::atomic::Ordering::SeqCst);
    for (missing_key, expected_status, expected_code) in [
        (true, http::StatusCode::BAD_REQUEST, "InvalidArgument"),
        (false, http::StatusCode::FORBIDDEN, "AccessDenied"),
    ] {
        let mut sent = headers.clone();
        if missing_key {
            sent.remove(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY);
        }
        let mut request = signed_peer_request(state, SignRequest {
            method: "PUT".into(), host: "s3.example".into(), path: "/records/source".into(),
            query: vec![("versionId".into(), VERSION.into())],
            headers: sent.iter().map(|(name, value)| (name.as_str().into(), value.to_str().unwrap().into())).collect(),
        }, bytes::Bytes::new());
        let mut connection = ConnMeta::detached();
        connection.tls = Some(Default::default());
        request.extensions_mut().insert(connection);

        let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

        let (head, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 4096).await.unwrap();
        let xml = std::str::from_utf8(&body).unwrap();
        let code = xml.split_once("<Code>").and_then(|(_, tail)| tail.split_once("</Code>")).map(|(code, _)| code);
        assert_eq!(head.status, expected_status, "{code:?}; storage calls {:?}", objects.asked());
        assert_eq!(code, Some(expected_code));
        assert_eq!(std::mem::take(&mut *objects.calls.lock()), ["lock_objects 2", "get_object_n_info records source", "prepare_copy_object"]);
        assert!(objects.copy_writes.lock().is_empty());
    }
}

fn loaded_copy(source: ObjectInfo, target: &str) -> ScriptedObjects {
    let mut written = source.clone();
    written.name = target.into();
    ScriptedObjects {
        // The object layer gives callers the plaintext stream and the stored object's metadata.
        stored_object: Some(StoredObject {
            info: source,
            data: DATA.to_vec(),
        }),
        written,
        ..Default::default()
    }
}

fn input(target: &str) -> CopyObjectInput {
    CopyObjectInput::builder()
        .bucket(BUCKET.into())
        .key(target.into())
        .copy_source(copy_source())
        .build()
        .unwrap()
}

#[tokio::test]
async fn a_copy_whose_namespace_lock_times_out_does_not_open_or_write_the_object() {
    use s3lite_types::cmd::OperationTimedOut;

    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source_info(), TARGET),
    );
    *objects.lock_objects_error.lock() = Some(OperationTimedOut {}.into());

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "RequestTimeout");
    assert_eq!(error.status_code(), Some(http::StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(objects.asked(), ["lock_objects 2"]);
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn a_copy_with_an_invalid_source_bucket_is_refused_before_locking() {
    let mut input = input(TARGET);
    input.copy_source = CopySource::Bucket {
        bucket: "xy".into(),
        key: SOURCE.into(),
        version_id: None,
    };
    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input,
        headers(&[("x-amz-copy-source", "/xy/source")]),
        ScriptedObjects::default(),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidBucketName");
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn a_copy_that_loses_the_source_stream_never_commits_a_partial_destination() {
    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        ScriptedObjects {
            read_error_after: Some(4),
            ..loaded_copy(source_info(), TARGET)
        },
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InternalError");
    assert_eq!(objects.asked().last().unwrap(), "copy_object");
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_copy_refuses_a_compressed_source_without_a_logical_length() {
    use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

    let mut source = source_info();
    source.user_defined.insert(
        format!("{RESERVED_METADATA_PREFIX}compression"),
        COMPRESSION_ALGORITHM_V2.into(),
    );
    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source, TARGET),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteInvalidDecompressedSize");
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn a_cross_bucket_copy_only_requires_local_bucket_discovery_when_federation_is_enabled() {
    use s3lite_types::cmd::{BucketInfo, BucketNotFound};
    use std::sync::atomic::Ordering;

    for (dns_configured, federated, local_destination) in [
        (false, false, true),
        (true, false, true),
        (true, true, true),
        (true, true, false),
    ] {
        let mut source = source_info();
        source.bucket = "origin".into();
        let mut dto = input(TARGET);
        dto.copy_source = CopySource::Bucket { bucket: "origin".into(), key: SOURCE.into(), version_id: None };
        let (request, objects, state) = copy_request(
            "CopyObject",
            TARGET,
            "/records/copy",
            dto,
            headers(&[("x-amz-copy-source", "/origin/source")]),
            ScriptedObjects {
                bucket: local_destination.then(|| BucketInfo { name: BUCKET.into(), ..Default::default() }),
                ..loaded_copy(source, TARGET)
            },
        );
        let resolver = Arc::new(ScriptDns::default());
        if dns_configured {
            state.cells.cfg.dns_config.svc_set(Some(resolver.clone()));
        }
        state.cells.cfg.bucket_federation.store(federated, Ordering::SeqCst);
        if !local_destination {
            *objects.bucket_info_error.lock() = Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into());
        }

        let result = Adapter.copy_object(request).await;

        assert!(resolver.lookups.lock().is_empty());
        let calls = objects.asked();
        if local_destination {
            let response = result.unwrap();
            let checksum = hex::encode(Md5::digest(DATA));
            assert_eq!(response.headers[http::header::ETAG], format!("\"{checksum}\""));
            assert_eq!(response.output.copy_object_result.unwrap().e_tag.unwrap().value(), checksum);
            assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
            assert_eq!(calls.iter().any(|call| call == "get_bucket_info records"), federated);
            assert!(calls.iter().any(|call| call == "get_object_n_info origin source"));
        } else {
            assert_eq!(result.unwrap_err().code().as_str(), "NotImplemented");
            assert_eq!(calls, ["get_bucket_info records"]);
            assert!(objects.copy_writes.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn copy_rejects_bad_customer_encryption_and_checksum_headers_before_locking() {
    use s3lite_types::reloc::api_errors::{ERR_INVALID_CHECKSUM, ERR_MISSING_SSE_CUSTOMER_KEY};

    for (name, value, code) in [
        ("x-amz-server-side-encryption-customer-algorithm", "AES256", ERR_MISSING_SSE_CUSTOMER_KEY),
        ("x-amz-checksum-sha256", "not-base64", ERR_INVALID_CHECKSUM),
    ] {
        let (request, objects, _) = copy_request(
            "CopyObject",
            TARGET,
            "/records/copy",
            input(TARGET),
            headers(&[("x-amz-copy-source", "/records/source"), (name, value)]),
            loaded_copy(source_info(), TARGET),
        );

        let error = Adapter.copy_object(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(code).code());
        assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
        assert!(objects.asked().is_empty());
        assert!(objects.copy_writes.lock().is_empty());
    }
}

#[tokio::test]
async fn copy_cannot_combine_managed_encryption_and_a_destination_customer_key() {
    use s3lite_types::reloc::api_errors::ERR_INCOMPATIBLE_ENCRYPTION_METHOD;

    let customer_key = [39; 32];
    let (request, objects, _) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-server-side-encryption", "AES256"),
            ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(customer_key)),
            ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(customer_key))),
        ]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_INCOMPATIBLE_ENCRYPTION_METHOD).code());
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn copy_refuses_a_customer_key_for_an_unencrypted_source() {
    use s3lite_services::cmd::EncryptionError;

    let customer_key = [13; 32];
    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
            (
                "x-amz-copy-source-server-side-encryption-customer-key",
                &STANDARD.encode(customer_key),
            ),
            (
                "x-amz-copy-source-server-side-encryption-customer-key-md5",
                &STANDARD.encode(Md5::digest(customer_key)),
            ),
        ]),
        loaded_copy(source_info(), TARGET),
    );

    let expected = crate::errors::from_err(
        &s3lite_ctx::Ctx::background(),
        &EncryptionError::InvalidEncryptionParameters.into(),
    );
    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), expected.code());
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn copy_of_an_encrypted_source_requires_its_customer_key() {
    use s3lite_types::reloc::api_errors::ERR_SSE_ENCRYPTED_OBJECT;

    let state = Box::leak(Box::new(AppState::new()));
    let (source, _) = seal_source(state, &crypto::SSEC, &[17; 32]).await;
    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source, TARGET),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_SSE_ENCRYPTED_OBJECT).code());
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn a_destination_customer_key_cannot_stand_in_for_the_copy_source_key() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_SSE_CUSTOMER_ALGORITHM;

    let state = Box::leak(Box::new(AppState::new()));
    let customer_key = [17; 32];
    let (source, _) = seal_source(state, &crypto::SSEC, &customer_key).await;
    let (request, objects, _) = copy_request(
        "CopyObject", TARGET, "/records/copy", input(TARGET),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(customer_key)),
            ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(customer_key))),
        ]),
        loaded_copy(source, TARGET),
    );

    let failure = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(failure.code(), crate::errors::from_code(ERR_INVALID_SSE_CUSTOMER_ALGORITHM).code());
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn overwriting_an_archived_copy_queues_cleanup_of_the_previous_remote_object() {
    use s3lite_services::cmd::Jentry;
    use s3lite_services::internal::bucket::lifecycle;

    let mut previous = ObjectInfo {
        bucket: BUCKET.into(),
        name: TARGET.into(),
        ..Default::default()
    };
    previous.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    previous.transitioned_object.tier = "COLD".into();
    previous.transitioned_object.name = "previous-copy".into();
    previous.transitioned_object.version_id = "archive-revision".into();
    let mut script = loaded_copy(source_info(), TARGET);
    script.object = Some(previous);
    let (request, objects, state) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        script,
    );
    let mut cleanup = archive_cleanup_queue(state, objects.clone());

    Adapter.copy_object(request).await.unwrap();

    let queued = tokio::time::timeout(std::time::Duration::from_secs(5), cleanup.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let entry = queued.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!((entry.bucket.as_str(), entry.object.as_str()), (BUCKET, TARGET));
    assert_eq!(entry.remote_object, "previous-copy");
    assert_eq!(entry.remote_version_id, "archive-revision");
    assert_eq!(entry.tier_name, "COLD");
    assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
    assert_eq!(objects.object_info_versions.lock().len(), 1);
}

fn rotation_headers(previous: &[u8; 32], replacement: &[u8; 32]) -> HeaderMap {
    headers(&[
        ("x-amz-copy-source", "/records/source"),
        ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
        (
            "x-amz-copy-source-server-side-encryption-customer-key",
            &STANDARD.encode(previous),
        ),
        (
            "x-amz-copy-source-server-side-encryption-customer-key-md5",
            &STANDARD.encode(Md5::digest(previous)),
        ),
        ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
        (
            "x-amz-server-side-encryption-customer-key",
            &STANDARD.encode(replacement),
        ),
        ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(replacement))),
    ])
}

#[tokio::test]
async fn sse_c_self_copies_rewrite_data_when_rewrapping_would_keep_the_old_content() {
    use s3lite_services::internal::{bucket::versioning, http as xhttp};

    const VERSION: &str = "8ce4d4dd-6de6-4bd6-aa05-70529780eec4";
    let state = Box::leak(Box::new(AppState::new()));
    let previous = [21; 32];
    let replacement = [42; 32];
    let (stored, object_key) = seal_source(state, &crypto::SSEC, &previous).await;

    let mut checksum = rotation_headers(&previous, &replacement);
    checksum.insert(xhttp::AMZ_CHECKSUM_ALGO, http::HeaderValue::from_static("SHA256"));
    let mut named_version = rotation_headers(&previous, &replacement);
    named_version.insert(xhttp::AMZ_COPY_SOURCE, format!("/records/source?versionId={VERSION}").parse().unwrap());
    for (source, request_headers, expected_checksum) in [
        (ObjectInfo { legacy: true, ..stored.clone() }, rotation_headers(&previous, &replacement), hash::CHECKSUM_CRC64_NVME),
        (stored.clone(), checksum, hash::CHECKSUM_SHA256),
        (ObjectInfo { version_id: VERSION.into(), ..stored }, named_version, hash::CHECKSUM_CRC64_NVME),
    ] {
        let mut request_input = input(SOURCE);
        if !source.version_id.is_empty() {
            request_input.copy_source = CopySource::Bucket { bucket: BUCKET.into(), key: SOURCE.into(), version_id: Some(VERSION.into()) };
        }
        let (request, objects, state) = copy_request(
            "CopyObject", SOURCE, "/records/source", request_input, request_headers, loaded_copy(source, SOURCE),
        );
        state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
            versioning: Some(versioning::Versioning { status: versioning::SUSPENDED.into(), ..Default::default() }),
            ..Default::default()
        })));

        Adapter.copy_object(request).await.unwrap();

        let (metadata, ciphertext) = {
            let writes = objects.copy_writes.lock();
            let [write] = writes.as_slice() else { panic!("expected a copy of the data") };
            assert!(!write.metadata_only);
            assert_eq!(write.options.want_server_side_checksum_type, expected_checksum);
            (write.metadata.clone(), write.bytes.clone())
        };
        let key = decrypt_object_meta_with(state.host_ports(), &replacement, BUCKET, SOURCE, &metadata).await.unwrap();
        assert_ne!(key, object_key.0);
        let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(Cursor::new(ciphertext), sio::Config { key, ..Default::default() }).unwrap();
        let mut plaintext = Vec::new();
        reader.read_to_end(&mut plaintext).unwrap();
        assert_eq!(plaintext, DATA);
    }
}

#[tokio::test]
async fn a_self_copy_from_sse_c_without_destination_encryption_writes_plaintext() {
    use s3lite_services::internal::http as xhttp;

    let state = Box::leak(Box::new(AppState::new()));
    let customer_key = [21; 32];
    let (source, _) = seal_source(state, &crypto::SSEC, &customer_key).await;
    let mut headers = rotation_headers(&customer_key, &customer_key);
    for field in [
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
        xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
    ] {
        headers.remove(field);
    }
    let (request, objects, _) = copy_request(
        "CopyObject", SOURCE, "/records/source", input(SOURCE), headers, loaded_copy(source, SOURCE),
    );

    Adapter.copy_object(request).await.unwrap();

    let writes = objects.copy_writes.lock();
    let [write] = writes.as_slice() else { panic!("expected one copy") };
    assert!(!write.metadata_only);
    assert!(!crypto::is_encrypted(&write.metadata).1);
    assert_eq!(write.bytes, DATA);
}

#[tokio::test]
async fn sse_c_rotation_uses_the_storage_plan_before_rewrapping_or_rewriting_data() {
    use s3lite_services::internal::bucket::versioning;
    use s3lite_types::reloc::erasure::CopyObjectPlan;

    let state = Box::leak(Box::new(AppState::new()));
    let previous = [21; 32];
    let replacement = [42; 32];
    let (source, key) = seal_source(state, &crypto::SSEC, &previous).await;
    let replacement_digest = STANDARD.encode(Md5::digest(replacement));
    let request_headers = rotation_headers(&previous, &replacement);
    for rewrite in [false, true] {
        let mut source = source.clone();
        if rewrite {
            source.version_id = "8ce4d4dd-6de6-4bd6-aa05-70529780eec4".into();
        }
        let (request, objects, state) = copy_request(
            "CopyObject",
            SOURCE,
            "/records/source",
            input(SOURCE),
            request_headers.clone(),
            loaded_copy(source, SOURCE),
        );
        if rewrite {
            state
                .buckets
                .bucket_versioning_sys
                .svc_set(Some(Arc::new(ScriptMetadata {
                    versioning: Some(versioning::Versioning {
                        status: versioning::ENABLED.into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                })));
            *objects.copy_plan.lock() = Some(Ok(CopyObjectPlan {
                pool_idx: 1,
                rewrite: true,
            }));
        }

        let response = Adapter.copy_object(request).await.unwrap();

        assert_eq!(
            response.headers["x-amz-server-side-encryption-customer-key-md5"],
            replacement_digest
        );
        let (metadata, bytes) = {
            let writes = objects.copy_writes.lock();
            let [write] = writes.as_slice() else {
                panic!("expected one copy");
            };
            assert_eq!(write.metadata_only, !rewrite);
            assert_eq!(write.options.copy_plan.as_ref().unwrap().rewrite, rewrite);
            (write.metadata.clone(), write.bytes.clone())
        };
        let destination_key = decrypt_object_meta_with(state.host_ports(), &replacement, BUCKET, SOURCE, &metadata)
            .await
            .unwrap();
        if rewrite {
            assert_ne!(destination_key, key.0);
            let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
                Cursor::new(bytes),
                sio::Config {
                    key: destination_key,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut payload = Vec::new();
            reader.read_to_end(&mut payload).unwrap();
            assert_eq!(payload, DATA);
        } else {
            assert_eq!(destination_key, key.0);
            assert!(bytes.is_empty());
        }
        assert!(
            decrypt_object_meta_with(state.host_ports(), &previous, BUCKET, SOURCE, &metadata)
                .await
                .is_err()
        );
        assert!(
            !metadata
                .keys()
                .any(|name| name.eq_ignore_ascii_case("x-amz-server-side-encryption-customer-key"))
        );
    }

    let (request, objects, _) = copy_request(
        "CopyObject",
        SOURCE,
        "/records/source",
        input(SOURCE),
        request_headers,
        loaded_copy(source, SOURCE),
    );
    let failure = s3lite_types::cmd::InsufficientWriteQuorum::default();
    *objects.copy_plan.lock() = Some(Err(failure.into()));

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(http::StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(error.code().as_str(), "SlowDownWrite");
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(
        objects.asked(),
        ["lock_objects 2", "get_object_n_info records source", "prepare_copy_object"]
    );
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn a_copy_requiring_kms_keeps_the_destination_when_no_kms_is_available() {
    use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;

    let (request, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-server-side-encryption", "aws:kms"),
            ("x-amz-server-side-encryption-aws-kms-key-id", "archive-key"),
        ]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_KMS_NOT_CONFIGURED).code());
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn copying_sse_s3_content_can_remove_encryption_or_encrypt_with_the_destination_kms_key() {
    let state = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[37; 32]).unwrap());
    *state.cells.cfg.kms.write() = Some(kms.clone());
    let (source, _) = seal_source(state, &crypto::S3, &[]).await;
    let context = STANDARD.encode(br#"{"category":"archived"}"#);

    for encrypt in [false, true] {
        let mut request_headers = headers(&[("x-amz-copy-source", "/records/source")]);
        if encrypt {
            request_headers.extend(headers(&[
                ("x-amz-server-side-encryption", "aws:kms"),
                ("x-amz-server-side-encryption-aws-kms-key-id", "archive-key"),
                ("x-amz-server-side-encryption-context", &context),
            ]));
        }
        let (request, objects, state) = copy_request(
            "CopyObject",
            TARGET,
            "/records/copy",
            input(TARGET),
            request_headers,
            loaded_copy(source.clone(), TARGET),
        );
        *state.cells.cfg.kms.write() = Some(kms.clone());

        let response = Adapter.copy_object(request).await.unwrap();

        let (bytes, metadata) = {
            let writes = objects.copy_writes.lock();
            let [write] = writes.as_slice() else {
                panic!("expected one copy")
            };
            assert!(!write.metadata_only);
            (write.bytes.clone(), write.metadata.clone())
        };
        if encrypt {
            assert!(crypto::S3KMS.is_encrypted(&metadata));
            assert_eq!(response.headers["x-amz-server-side-encryption"], "aws:kms");
            assert_eq!(
                response.headers["x-amz-server-side-encryption-aws-kms-key-id"],
                "arn:aws:kms:archive-key"
            );
            let key = decrypt_object_meta_with(state.host_ports(), &[], BUCKET, TARGET, &metadata)
                .await
                .unwrap();
            let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
                Cursor::new(bytes),
                sio::Config {
                    key,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut plain = Vec::new();
            reader.read_to_end(&mut plain).unwrap();
            assert_eq!(plain, DATA);
        } else {
            assert!(!crypto::is_encrypted(&metadata).1);
            assert_eq!(bytes, DATA);
        }
    }
}

#[tokio::test]
async fn copying_kms_encrypted_data_recomputes_an_unreadable_stored_checksum() {
    use s3lite_services::cmd::metadata_encrypter;

    let fixture = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[37; 32]).unwrap());
    *fixture.cells.cfg.kms.write() = Some(kms.clone());
    let (mut source, key) = seal_source(fixture, &crypto::S3KMS, &[]).await;
    let stored = hash::new_checksum_from_data(hash::CHECKSUM_SHA256, DATA)
        .unwrap()
        .append_to(Vec::new(), None);
    source.checksum = metadata_encrypter(key)("object-checksum", &stored);
    source.checksum.pop(); // The checksum metadata is truncated while the object data is intact.
    let mut expected = hash::new_checksum_from_data(hash::CHECKSUM_CRC64_NVME, DATA).unwrap();
    let mut script = loaded_copy(source, TARGET);
    script.written.checksum = expected.append_to(Vec::new(), None);
    let (request, objects, state) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        script,
    );
    *state.cells.cfg.kms.write() = Some(kms);

    let response = Adapter.copy_object(request).await.unwrap();

    let writes = objects.copy_writes.lock();
    assert_eq!(writes[0].bytes, DATA);
    assert_eq!(writes[0].options.want_server_side_checksum_type, hash::CHECKSUM_CRC64_NVME);
    assert!(writes[0].options.want_checksum.is_none());
    assert!(!crypto::is_encrypted(&writes[0].metadata).1);
    assert_eq!(response.output.copy_object_result.unwrap().checksum_crc64nvme.as_deref(), Some(expected.encoded.as_str()));
}

fn part_input() -> UploadPartCopyInput {
    UploadPartCopyInput::builder()
        .bucket(BUCKET.into())
        .key(TARGET.into())
        .copy_source(copy_source())
        .part_number(4)
        .upload_id("upload-1".into())
        .build()
        .unwrap()
}

#[tokio::test]
async fn a_part_copy_refuses_an_upload_with_an_unrecognized_stored_checksum_algorithm() {
    let mut script = loaded_copy(source_info(), TARGET);
    script.upload.user_defined.insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "UNRECOGNIZED".into());
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(), headers(&[("x-amz-copy-source", "/records/source")]), script,
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    assert_eq!(objects.asked(), ["get_object_n_info records source", "get_multipart_info upload-1"]);
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn a_replication_principal_can_copy_a_part_with_a_replica_status_header() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (_, objects, state) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, (), HeaderMap::new(), loaded_copy(source_info(), TARGET),
    );
    let request = signed_peer_request(state, SignRequest {
        method: "PUT".into(), host: "s3.example".into(), path: "/records/copy".into(),
        query: vec![("partNumber".into(), "4".into()), ("uploadId".into(), "upload-1".into())],
        headers: vec![
            (xhttp::AMZ_COPY_SOURCE.into(), "/records/source".into()),
            (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
        ],
    }, bytes::Bytes::new());

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    let (head, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();
    assert_eq!(head.status, http::StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(objects.copied_parts.lock()[0].2.bytes, DATA);
}

#[tokio::test]
async fn upload_part_copy_rejects_a_malformed_checksum_before_reading_the_source() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_CHECKSUM;

    let (request, objects, _) = copy_request(
        "UploadPartCopy",
        TARGET,
        PART_URI,
        part_input(),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-checksum-sha256", "not-base64"),
        ]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_INVALID_CHECKSUM).code());
    assert!(objects.asked().is_empty());
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_refuses_a_malformed_source_version_before_opening_either_object() {
    let mut input = part_input();
    input.copy_source = CopySource::Bucket {
        bucket: BUCKET.into(), key: SOURCE.into(), version_id: Some("yesterday".into()),
    };
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, input,
        headers(&[("x-amz-copy-source", "/records/source?versionId=yesterday")]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchVersion);
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn upload_part_copy_checks_part_numbers_before_reading_the_source() {
    use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_PARTS, ERR_INVALID_PART};
    for (number, code) in [(0, ERR_INVALID_PART), (10_001, ERR_INVALID_MAX_PARTS)] {
        let mut input = part_input();
        input.part_number = number;
        let uri = format!("/records/copy?uploadId=upload-1&partNumber={number}");
        let (request, objects, _) = copy_request(
            "UploadPartCopy", TARGET, &uri, input, headers(&[("x-amz-copy-source", "/records/source")]),
            loaded_copy(source_info(), TARGET),
        );

        let error = Adapter.upload_part_copy(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(code).code());
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn upload_part_copy_does_not_open_the_source_for_an_untrusted_replica() {
    use s3lite_services::internal::http as xhttp;
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source"), (xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA")]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn upload_part_copy_checks_read_permission_before_opening_the_source() {
    use s3lite_services::pkg::policy;

    let (request, objects, state) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source_info(), TARGET),
    );
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::PUT_OBJECT_ACTION]),
        ..Default::default()
    })));

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn upload_part_copy_does_not_open_the_upload_when_the_source_loses_read_quorum() {
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;

    let script = loaded_copy(source_info(), TARGET);
    *script.object_read_error.lock() = Some(InsufficientReadQuorum::default().into());
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]), script,
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_SLOW_DOWN_READ).code());
    assert_eq!(objects.asked(), ["get_object_n_info records source"]);
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_needs_the_logical_length_of_a_compressed_source() {
    use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};

    let mut source = source_info();
    source.user_defined.insert(
        format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into(),
    );
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]), loaded_copy(source, TARGET),
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteInvalidDecompressedSize");
    assert_eq!(objects.asked(), ["get_object_n_info records source"]);
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_will_not_route_to_another_deployment_through_bucket_federation() {
    use s3lite_types::cmd::BucketNotFound;
    use std::sync::atomic::Ordering;

    let mut source = source_info();
    source.bucket = "origin".into();
    let mut input = part_input();
    input.copy_source = CopySource::Bucket { bucket: "origin".into(), key: SOURCE.into(), version_id: None };
    let (request, objects, state) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, input,
        headers(&[("x-amz-copy-source", "/origin/source")]), loaded_copy(source, TARGET),
    );
    let resolver = Arc::new(ScriptDns::default());
    state.cells.cfg.dns_config.svc_set(Some(resolver.clone()));
    state.cells.cfg.bucket_federation.store(true, Ordering::SeqCst);
    *objects.bucket_info_error.lock() = Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into());

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NotImplemented);
    assert_eq!(objects.asked(), ["get_object_n_info origin source", "get_bucket_info records"]);
    assert!(resolver.lookups.lock().is_empty());
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_cannot_open_an_sse_s3_upload_while_kms_is_unavailable() {
    use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;

    let config = AppState::new();
    *config.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[35; 32]).unwrap()));
    let mut script = loaded_copy(source_info(), TARGET);
    new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::S3), key_id: "", key: &[], bucket: BUCKET, object: TARGET,
            crypto_ctx: Default::default(),
        },
        &mut script.upload.user_defined,
    ).await.unwrap();
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]), script,
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_KMS_NOT_CONFIGURED).code());
    assert!(objects.asked().iter().any(|call| call.starts_with("get_multipart_info")));
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn a_large_multipart_object_can_only_be_copied_in_smaller_requests() {
    use s3lite_services::cmd::GLOBAL_MAX_OBJECT_SIZE;
    use s3s::S3ErrorCode;

    // Completion can assemble more than one request's worth of data. The copy
    // rejects the stored logical size before it consumes any source bytes.
    let mut source = source_info();
    source.size = GLOBAL_MAX_OBJECT_SIZE + 1;
    let (copy, objects, _) = copy_request(
        "CopyObject",
        TARGET,
        "/records/copy",
        input(TARGET),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source.clone(), TARGET),
    );

    let error = Adapter.copy_object(copy).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::EntityTooLarge);
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);

    let (copy_part, objects, _) = copy_request(
        "UploadPartCopy",
        TARGET,
        PART_URI,
        part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source, TARGET),
    );

    let error = Adapter.upload_part_copy(copy_part).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::EntityTooLarge);
    assert_eq!(objects.asked(), ["get_object_n_info records source"]);
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_refuses_a_range_extending_beyond_the_source() {
    let range = format!("bytes=0-{}", DATA.len());
    let (request, objects, _) = copy_request(
        "UploadPartCopy",
        TARGET,
        PART_URI,
        part_input(),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-copy-source-range", &range),
        ]),
        loaded_copy(source_info(), TARGET),
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidArgument");
    assert_eq!(error.message(), Some("Range specified is not valid for source object"));
    assert_eq!(objects.asked(), ["get_object_n_info records source"]);
    assert!(objects.copied_parts.lock().is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn upload_part_copy_reports_an_upload_removed_before_the_part_is_written() {
    use s3lite_types::cmd::InvalidUploadID;

    let (request, objects, _) = copy_request(
        "UploadPartCopy",
        TARGET,
        PART_URI,
        part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]),
        loaded_copy(source_info(), TARGET),
    );
    *objects.multipart_info_error.lock() = Some(InvalidUploadID {
        bucket: BUCKET.into(),
        object: TARGET.into(),
        upload_id: "upload-1".into(),
    }.into());

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "NoSuchUpload");
    assert_eq!(objects.asked(), ["get_object_n_info records source", "get_multipart_info upload-1"]);
    assert!(objects.copied_parts.lock().is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn upload_part_copy_reports_source_io_failure_while_the_part_is_being_stored() {
    let mut source = loaded_copy(source_info(), TARGET);
    source.read_error_after = Some(5);
    let (request, objects, _) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]), source,
    );

    let error = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert_eq!(objects.asked(), ["get_object_n_info records source", "get_multipart_info upload-1", "copy_object_part"]);
    assert!(objects.copied_parts.lock().is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copying_a_part_uses_the_uploads_encryption_and_compression() {
    use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};

    let state = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("multipart-copy-key", &[35; 32]).unwrap());
    *state.cells.cfg.kms.write() = Some(kms.clone());
    let data = DATA.repeat(512);
    let digest = Md5::digest(&data);
    for (compressed, explicit_encryption) in [(false, false), (true, false), (true, true)] {
        let mut upload = MultipartInfo::default();
        upload
            .user_defined
            .insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32".into());
        if compressed {
            upload.user_defined.insert(
                format!("{RESERVED_METADATA_PREFIX}compression"),
                COMPRESSION_ALGORITHM_V2.into(),
            );
        }
        let key = new_encrypt_metadata_with(
            state.host_ports(),
            SealRequest {
                kind: Some(&crypto::S3),
                key_id: "",
                key: &[],
                bucket: BUCKET,
                object: TARGET,
                crypto_ctx: Default::default(),
            },
            &mut upload.user_defined,
        )
        .await
        .unwrap();
        let source = ObjectInfo {
            size: data.len() as i64,
            e_tag: hex::encode(digest),
            ..source_info()
        };
        let script = ScriptedObjects {
            stored_object: Some(StoredObject {
                info: source,
                data: data.clone(),
            }),
            upload,
            part: PartInfo {
                e_tag: hex::encode(key.seal_e_tag(&digest)),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut request_headers = headers(&[("x-amz-copy-source", "/records/source")]);
        if explicit_encryption {
            request_headers.insert("x-amz-server-side-encryption", http::HeaderValue::from_static("AES256"));
        }
        let (request, objects, state) = copy_request(
            "UploadPartCopy",
            TARGET,
            PART_URI,
            part_input(),
            request_headers,
            script,
        );
        *state.cells.cfg.kms.write() = Some(kms.clone());

        let response = Adapter.upload_part_copy(request).await.unwrap();

        assert_eq!(response.headers["x-amz-server-side-encryption"], "AES256");
        assert_eq!(
            objects.asked(),
            [
                "get_object_n_info records source",
                "get_multipart_info upload-1",
                "copy_object_part"
            ]
        );
        let writes = objects.copied_parts.lock();
        let [(offset, length, write)] = writes.as_slice() else {
            panic!("expected a single copied part")
        };
        let stored_length = if compressed { -1 } else { data.len() as i64 };
        assert_eq!((*offset, *length), (0, stored_length));
        assert_eq!(write.options.index_cb.is_some(), compressed);
        let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
            Cursor::new(write.bytes.clone()),
            sio::Config {
                key: key.derive_part_key(4).to_vec(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut plain = Vec::new();
        reader.read_to_end(&mut plain).unwrap();
        if compressed {
            assert!(!plain.is_empty() && plain.len() < data.len());
        } else {
            assert_eq!(plain, data);
        }
    }
}

#[tokio::test]
async fn a_managed_multipart_upload_refuses_a_customer_key_on_a_part_copy() {
    use s3lite_types::reloc::api_errors::ERR_SSE_MULTIPART_ENCRYPTED;

    let config = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("multipart-copy-key", &[35; 32]).unwrap());
    *config.cells.cfg.kms.write() = Some(kms.clone());
    let mut script = loaded_copy(source_info(), TARGET);
    new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::S3), key_id: "", key: &[], bucket: BUCKET, object: TARGET, crypto_ctx: Default::default(),
        },
        &mut script.upload.user_defined,
    ).await.unwrap();
    let customer_key = [77; 32];
    let (request, objects, state) = copy_request(
        "UploadPartCopy", TARGET, PART_URI, part_input(),
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(customer_key)),
            ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(customer_key))),
        ]),
        script,
    );
    *state.cells.cfg.kms.write() = Some(kms);

    let failure = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(failure.code(), crate::errors::from_code(ERR_SSE_MULTIPART_ENCRYPTED).code());
    assert_eq!(objects.asked(), ["get_object_n_info records source", "get_multipart_info upload-1"]);
    assert!(objects.copied_parts.lock().is_empty());
}

#[tokio::test]
async fn copying_into_an_sse_c_upload_requires_the_upload_key() {
    let state = Box::leak(Box::new(AppState::new()));
    let mut script = loaded_copy(source_info(), TARGET);
    new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &[77; 32],
            bucket: BUCKET,
            object: TARGET,
            crypto_ctx: Default::default(),
        },
        &mut script.upload.user_defined,
    )
    .await
    .unwrap();
    let (request, objects, _) = copy_request(
        "UploadPartCopy",
        TARGET,
        PART_URI,
        part_input(),
        headers(&[("x-amz-copy-source", "/records/source")]),
        script,
    );

    let failure = Adapter.upload_part_copy(request).await.unwrap_err();

    assert_eq!(
        failure.code(),
        crate::errors::from_code(s3lite_types::reloc::api_errors::ERR_SSE_MULTIPART_ENCRYPTED).code()
    );
    assert_eq!(
        objects.asked(),
        ["get_object_n_info records source", "get_multipart_info upload-1"]
    );
    assert!(objects.copied_parts.lock().is_empty());
}
