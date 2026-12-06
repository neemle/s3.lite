use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_notifier,
};
use crate::s3::Adapter;
use bytes::Bytes;
use futures::StreamExt;
use http::StatusCode;
use http::{Method, Request, Response};
use http_body_util::BodyExt as _;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};
use s3lite_services::admin_types::{BucketTarget, Credentials};
use s3lite_services::cmd::{TargetClient, current_replication_stats, new_bucket_target_sys, new_replication_stats};
use s3lite_services::internal::{bucket::replication, event};
use s3lite_services::s3_client as client;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound, with_object_info};
use s3s::dto::{
    DeleteObjectTaggingInput, GetObjectInput, GetObjectTaggingInput, HeadObjectInput, PutObjectTaggingInput, Tag,
    Tagging,
};
use s3s::{S3, S3ErrorCode, S3Request};
use std::sync::Arc;

const PEER: &str = "replica.example:9000";
const ARN: &str = "arn:s3lite:replication:us-east-1:peer-id:replica-records";
const PAYLOAD: &[u8] = b"replicated record";
const ETAG: &str = "4a72f9621dbe453fa134889ba7e13cb6";
const ACCESS_KEY: &str = "fixture-replication";
const SECRET_KEY: &str = "fixture-secret";

struct Replica {
    calls: parking_lot::Mutex<Vec<Method>>,
    metadata_copies: parking_lot::Mutex<Vec<http::HeaderMap>>,
    head_status: StatusCode,
    version: Option<&'static str>,
    get_failure: parking_lot::Mutex<Option<(StatusCode, &'static str)>>,
    get_content_range: parking_lot::Mutex<Option<(&'static str, &'static [u8])>>,
    tag_read_status: parking_lot::Mutex<StatusCode>,
}

#[async_trait::async_trait]
impl RoundTripper for Replica {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        self.calls.lock().push(request.method().clone());
        assert_eq!(request.uri().path(), "/replica-records/archive");
        if request.method() == Method::PUT && request.headers().contains_key("x-amz-copy-source") {
            let (head, body) = request.into_parts();
            assert!(body.collect().await?.to_bytes().is_empty());
            self.metadata_copies.lock().push(head.headers);
            return Ok(Response::builder()
                .header("content-type", "application/xml")
                .body(full_body(Bytes::from(format!(
                    "<CopyObjectResult><LastModified>2023-11-14T22:13:20Z</LastModified><ETag>\"{ETAG}\"</ETag></CopyObjectResult>"
                ))))?);
        }
        if let Some(version) = self.version {
            let wanted = format!("versionId={version}");
            assert!(request.uri().query().unwrap_or_default().split('&').any(|pair| pair == wanted));
        }
        if request
            .uri()
            .query()
            .is_some_and(|query| query.split('&').any(|part| part == "tagging" || part == "tagging="))
        {
            return self.tagging(request).await;
        }
        if request.method() == Method::PUT {
            let (head, body) = request.into_parts();
            let body = body.collect().await?.to_bytes();
            assert_eq!(body.as_ref(), PAYLOAD);
            assert_eq!(head.headers["x-s3lite-source-replication-request"], "true");
            return Ok(Response::builder().header("etag", format!("\"{ETAG}\""))
                .body(full_body(Bytes::new()))?);
        }
        if request.method() == Method::HEAD && self.head_status != StatusCode::OK {
            return Ok(Response::builder()
                .status(self.head_status)
                .body(full_body(Bytes::new()))
                .unwrap());
        }
        let body = match *request.method() {
            Method::HEAD => Bytes::new(),
            Method::GET => {
                assert_eq!(request.headers()["if-match"].to_str().unwrap().trim_matches('"'), ETAG);
                let failure = *self.get_failure.lock();
                if let Some((status, code)) = failure {
                    let body = format!("<Error><Code>{code}</Code><Message>Replica read failed</Message></Error>");
                    return Ok(Response::builder()
                        .status(status)
                        .header("content-type", "application/xml")
                        .body(full_body(Bytes::from(body)))?);
                }
                if let Some((range, bytes)) = *self.get_content_range.lock() {
                    return Ok(Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header("content-range", range)
                        .header("content-length", bytes.len())
                        .header("etag", format!("\"{ETAG}\""))
                        .header("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT")
                        .body(full_body(Bytes::from_static(bytes)))?);
                }
                Bytes::from_static(PAYLOAD)
            }
            ref method => panic!("unexpected replica request {method}"),
        };
        let mut response = Response::builder()
            .header("content-type", "text/plain")
            .header("content-length", PAYLOAD.len())
            .header("etag", format!("\"{ETAG}\""))
            .header("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT");
        if let Some(version) = self.version {
            response = response.header("x-amz-version-id", version);
        }
        Ok(response.body(full_body(body)).unwrap())
    }
}

#[tokio::test]
async fn a_put_selected_for_synchronous_replication_copies_the_new_version() {
    use s3lite_services::cmd::{new_bucket_sse_config_sys, new_tier_config_mgr};
    use s3lite_services::internal::bucket::{bandwidth, object::lock::Retention, versioning::Versioning};
    use s3s::dto::{PutObjectInput, StreamingBlob};

    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let input = PutObjectInput {
        bucket: "records".into(), key: "archive".into(), content_length: Some(PAYLOAD.len() as i64),
        body: Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD))), ..Default::default()
    };
    let local = ObjectInfo {
        bucket: "records".into(), name: "archive".into(), size: PAYLOAD.len() as i64,
        e_tag: ETAG.into(), version_id: VERSION.into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = replica_request(
        "PutObject", Method::PUT, input, StatusCode::NOT_FOUND, None, Some(local),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
        versioning: Some(Versioning { status: "Enabled".into(), ..Default::default() }), ..Default::default()
    })));
    state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
        object_lock_retention: Some(Retention::default()), ..Default::default()
    })));
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys))));
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_monitor.svc_set(Some(bandwidth::new_monitor(background.to_token(), 1)));

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.headers["x-amz-version-id"], VERSION);
    assert_eq!(*replica.calls.lock(), [Method::PUT]);
    assert_eq!(objects.put_writes.lock()[0].bytes, PAYLOAD);
    assert_eq!(*notifier.calls.lock(), [
        format!("deliver_entry {}", event::OBJECT_REPLICATION_COMPLETE),
        format!("deliver_entry {}", event::OBJECT_CREATED_PUT),
    ]);
}

impl Replica {
    async fn tagging(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.headers()["x-s3lite-source-proxy-request"], "true");
        let (status, xml) = match *request.method() {
            Method::GET if *self.tag_read_status.lock() == StatusCode::NOT_FOUND => (
                StatusCode::NOT_FOUND,
                "<Error><Code>NoSuchKey</Code><Message>The object does not exist</Message></Error>",
            ),
            Method::GET => (
                StatusCode::OK,
                "<Tagging><TagSet><Tag><Key>state</Key><Value>archived</Value></Tag></TagSet></Tagging>",
            ),
            Method::PUT => {
                let bytes = request.into_body().collect().await?.to_bytes();
                let stored = client::pkg::tags::parse_object_xml(bytes.as_ref())?;
                assert_eq!(stored.string(), "state=complete");
                (StatusCode::OK, "")
            }
            Method::DELETE => (StatusCode::NO_CONTENT, ""),
            ref method => panic!("unexpected method for replica tags: {method}"),
        };
        Ok(Response::builder()
            .status(status)
            .header("content-type", "application/xml")
            .body(full_body(Bytes::from_static(xml.as_bytes())))?)
    }
}

fn with_replica<T>(
    api: &str,
    method: Method,
    input: T,
    head_status: StatusCode,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>, Arc<Replica>) {
    with_replica_on_version(api, method, input, head_status, None)
}

fn with_replica_on_version<T>(
    api: &str,
    method: Method,
    input: T,
    head_status: StatusCode,
    version: Option<&'static str>,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>, Arc<Replica>) {
    replica_request(api, method, input, head_status, version, None)
}

fn replica_request<T>(
    api: &str,
    method: Method,
    input: T,
    head_status: StatusCode,
    version: Option<&'static str>,
    local: Option<ObjectInfo>,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>, Arc<Replica>) {
    let config = format!(
        "<ReplicationConfiguration><Role>{ARN}</Role><Rule><ID>replicate</ID><Status>Enabled</Status>\
        <Priority>1</Priority><Filter><Prefix/></Filter><Destination><Bucket>{ARN}</Bucket></Destination>\
        </Rule></ReplicationConfiguration>"
    );
    let config = replication::parse_config(&mut config.as_bytes()).unwrap();
    assert_eq!(
        config.filter_target_arns(&replication::ObjectOpts {
            name: "archive".into(),
            ..Default::default()
        }),
        [ARN]
    );
    let uri = version.map_or_else(|| "/records/archive".to_owned(), |version| format!("/records/archive?versionId={version}"));
    let synchronous = local.is_some();
    let stored_object = match &local {
        Some(info) => StoredObject { info: info.clone(), data: PAYLOAD.to_vec() },
        None => StoredObject {
            info: ObjectInfo { bucket: "records".into(), name: "other".into(), ..Default::default() },
            data: Vec::new(),
        },
    };
    let (request, objects, _, notifier) = request_with_notifier(
        api,
        ("records", "archive"),
        method,
        &uri,
        headers(&[]),
        input,
        ScriptedObjects {
            stored_object: Some(stored_object),
            written: local.clone().unwrap_or_default(),
            object: local,
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            replication: Some(config),
            versioning: version.map(|_| s3lite_services::internal::bucket::versioning::Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    let replica = Arc::new(Replica {
        calls: Default::default(),
        metadata_copies: Default::default(),
        head_status,
        version,
        get_failure: Default::default(),
        get_content_range: Default::default(),
        tag_read_status: parking_lot::Mutex::new(StatusCode::OK),
    });
    let transport: Arc<dyn RoundTripper> = replica.clone();
    let client = client::new(
        PEER,
        client::Options {
            creds: client::credentials::new_static_v4(ACCESS_KEY, SECRET_KEY, ""),
            region: "us-east-1".into(),
            transport: Some(transport),
            secure: synchronous,
            ..Default::default()
        },
    )
    .unwrap();
    let background = Ctx::background().child();
    background.cancel();
    let registry = new_bucket_target_sys(background.clone(), state);
    registry.init_hc(&format!("{}://{PEER}", if synchronous { "https" } else { "http" }).parse().unwrap());
    registry.targets_map.lock().insert(
        "records".into(),
        vec![BucketTarget {
            source_bucket: "records".into(),
            target_bucket: "replica-records".into(),
            endpoint: PEER.into(),
            arn: ARN.into(),
            secure: synchronous,
            credentials: Credentials {
                access_key: ACCESS_KEY.into(),
                secret_key: SECRET_KEY.into(),
                ..Default::default()
            },
            ..Default::default()
        }],
    );
    registry.arn_remotes_map.lock().entry(ARN.into()).or_default().client = Some(Arc::new(TargetClient {
        client,
        health_check_duration: std::time::Duration::from_secs(30),
        bucket: "replica-records".into(),
        replicate_sync: synchronous,
        storage_class: String::new(),
        disable_proxy: false,
        arn: ARN.into(),
        reset_id: String::new(),
        endpoint: PEER.into(),
        secure: synchronous,
    }));
    *state.repl.bucket_target_sys.write() = Some(registry);
    *state.repl.replication_stats.write() = Some(new_replication_stats(state, &background, objects.clone()));
    (request, objects, notifier, replica)
}

#[tokio::test]
async fn a_locally_missing_object_is_read_from_the_replication_peer_with_the_etag_it_reported() {
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::OK);
    let response = Adapter.get_object(request).await.unwrap_or_else(|error| {
        panic!(
            "replicated read failed: {error:?}; peer requests: {:?}",
            *replica.calls.lock()
        )
    });

    assert_eq!(response.output.content_length, Some(PAYLOAD.len() as i64));
    assert_eq!(response.headers["etag"].to_str().unwrap().trim_matches('"'), ETAG);
    let mut bytes = Vec::new();
    let mut stream = response.output.body.unwrap();
    while let Some(chunk) = stream.next().await {
        bytes.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(bytes, PAYLOAD);
    assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::GET]);
    assert_eq!(objects.asked(), ["get_object_n_info records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]
    );
}

#[tokio::test]
async fn head_of_a_locally_missing_object_reads_peer_metadata_without_opening_its_body() {
    let input = HeadObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("HeadObject", Method::HEAD, input, StatusCode::OK);

    let response = Adapter.head_object(request).await.unwrap();

    assert_eq!(response.output.content_length, Some(PAYLOAD.len() as i64));
    assert_eq!(response.headers["etag"].to_str().unwrap().trim_matches('"'), ETAG);
    assert_eq!(*replica.calls.lock(), [Method::HEAD]);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_HEAD)]
    );
}

#[tokio::test]
async fn head_of_an_unavailable_version_uses_the_same_version_on_the_peer() {
    use s3lite_types::cmd::{InsufficientReadQuorum, VersionNotFound};

    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    for failure in [
        anyhow::Error::new(VersionNotFound { bucket: "records".into(), object: "archive".into(), version_id: VERSION.into(), ..Default::default() }),
        anyhow::Error::new(InsufficientReadQuorum::default()),
    ] {
        let input = HeadObjectInput {
            bucket: "records".into(), key: "archive".into(), version_id: Some(VERSION.into()),
            ..Default::default()
        };
        let (request, objects, notifier, replica) = with_replica_on_version("HeadObject", Method::HEAD, input, StatusCode::OK, Some(VERSION));
        *objects.object_info_error.lock() = Some(failure);

        let response = Adapter.head_object(request).await.unwrap();

        assert_eq!(response.headers["x-amz-version-id"], VERSION);
        assert_eq!(response.output.content_length, Some(PAYLOAD.len() as i64));
        assert_eq!(*replica.calls.lock(), [Method::HEAD]);
        assert_eq!(objects.asked(), ["get_object_info records archive"]);
        assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_HEAD)]);
    }
}

#[tokio::test]
async fn a_read_of_an_object_missing_at_both_sites_returns_no_such_key() {
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::NOT_FOUND);

    let response = Adapter.get_object(request).await;

    assert_eq!(response.err().unwrap().code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(*replica.calls.lock(), [Method::HEAD]);
    assert_eq!(objects.asked(), ["get_object_n_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn get_uses_a_replica_when_the_local_copy_has_insufficient_read_quorum() {
    use s3lite_types::cmd::InsufficientReadQuorum;

    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::OK);
    *objects.object_read_error.lock() = Some(InsufficientReadQuorum {
        bucket: "records".into(),
        object: "archive".into(),
        ..Default::default()
    }.into());

    let response = Adapter.get_object(request).await.unwrap();

    assert_eq!(response.output.content_length, Some(PAYLOAD.len() as i64));
    let mut body = response.output.body.unwrap();
    assert_eq!(body.next().await.unwrap().unwrap().as_ref(), PAYLOAD);
    assert!(body.next().await.is_none());
    assert_eq!(objects.asked(), ["get_object_n_info records archive"]);
    assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::GET]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]);
}

#[tokio::test]
async fn a_replica_get_reads_the_requested_version_when_it_is_missing_locally() {
    use s3lite_types::cmd::VersionNotFound;

    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        version_id: Some(VERSION.into()),
        ..Default::default()
    };
    let (request, objects, notifier, replica) =
        with_replica_on_version("GetObject", Method::GET, input, StatusCode::OK, Some(VERSION));
    *objects.object_read_error.lock() = Some(VersionNotFound {
        bucket: "records".into(),
        object: "archive".into(),
        version_id: VERSION.into(),
        ..Default::default()
    }.into());

    let response = Adapter.get_object(request).await.unwrap();

    assert_eq!(response.headers["x-amz-version-id"], VERSION);
    let mut body = response.output.body.unwrap();
    assert_eq!(body.next().await.unwrap().unwrap().as_ref(), PAYLOAD);
    assert!(body.next().await.is_none());
    assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::GET]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]);
}

#[tokio::test]
async fn a_local_delete_marker_does_not_fall_back_to_an_older_replica() {
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::OK);
    let marker = ObjectInfo {
        bucket: "records".into(),
        name: "archive".into(),
        version_id: "9e08b11b-5946-485b-bad8-7b639db4dce9".into(),
        delete_marker: true,
        is_latest: true,
        ..Default::default()
    };
    *objects.object_read_error.lock() = Some(with_object_info(
        marker.clone(),
        ObjectNotFound {
            bucket: "records".into(),
            object: "archive".into(),
            ..Default::default()
        }
        .into(),
    ));

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    let headers = error.headers().unwrap();
    assert_eq!(headers["x-amz-delete-marker"], "true");
    assert_eq!(headers["x-amz-version-id"], marker.version_id);
    assert!(replica.calls.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_replica_that_cannot_report_a_total_size_does_not_open_a_range_response() {
    let input = GetObjectInput { bucket: "records".into(), key: "archive".into(), ..Default::default() };
    let (mut request, _, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::OK);
    request.headers = headers(&[("range", "bytes=0-3")]);
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).headers = request.headers.clone();
    *replica.get_content_range.lock() = Some(("bytes 0-3/*", &PAYLOAD[..4]));

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::GET]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn range_rejection_at_the_replica_is_returned_without_reading_the_replica_body() {
    let input = GetObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (mut request, _, notifier, replica) =
        with_replica("GetObject", Method::GET, input, StatusCode::RANGE_NOT_SATISFIABLE);
    let range = headers(&[("range", "bytes=40-60")]);
    request.headers.extend(range.clone());
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).headers.extend(range);

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InvalidRange);
    assert_eq!(error.status_code(), Some(StatusCode::RANGE_NOT_SATISFIABLE));
    assert_eq!(*replica.calls.lock(), [Method::HEAD]);
    assert!(notifier.calls.lock().is_empty());

    let input = HeadObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (mut request, _, notifier, replica) =
        with_replica("HeadObject", Method::HEAD, input, StatusCode::RANGE_NOT_SATISFIABLE);
    let range = headers(&[("range", "bytes=40-60")]);
    request.headers.extend(range.clone());
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).headers.extend(range);

    let error = Adapter.head_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InvalidRange);
    assert_eq!(error.status_code(), Some(StatusCode::RANGE_NOT_SATISFIABLE));
    assert_eq!(*replica.calls.lock(), [Method::HEAD]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn replica_body_failures_are_counted_without_sending_a_success_event() {
    for (status, code) in [
        (StatusCode::NOT_FOUND, "NoSuchBucket"),
        (StatusCode::NOT_FOUND, "NoSuchKey"),
        (StatusCode::PRECONDITION_FAILED, "PreconditionFailed"),
        (StatusCode::RANGE_NOT_SATISFIABLE, "InvalidRange"),
        (StatusCode::FORBIDDEN, "AccessDenied"),
    ] {
        let input = GetObjectInput {
            bucket: "records".into(),
            key: "archive".into(),
            ..Default::default()
        };
        let (request, _, notifier, replica) = with_replica("GetObject", Method::GET, input, StatusCode::OK);
        let state = Prepared::of(&request.extensions).state;
        *replica.get_failure.lock() = Some((status, code));

        let error = Adapter.get_object(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
        assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::GET]);
        assert!(notifier.calls.lock().is_empty());
        let stats = current_replication_stats(&state.repl).get_proxy_stats("records");
        assert_eq!((stats.get_total, stats.get_failed_total), (1, 1));
    }
}

#[tokio::test]
async fn read_permission_revoked_during_local_lookup_prevents_get_and_head_proxying() {
    fn revoke_during_lookup<T>(request: &S3Request<T>, objects: &ScriptedObjects) {
        let state = Prepared::of(&request.extensions).state;
        *objects.during_lookup.lock() = Some(Box::new(move || {
            state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
                allow: false,
                ..Default::default()
            })));
        }));
    }

    let (get, objects, notifier, replica) = with_replica(
        "GetObject", Method::GET,
        GetObjectInput { bucket: "records".into(), key: "archive".into(), ..Default::default() },
        StatusCode::OK,
    );
    revoke_during_lookup(&get, &objects);

    let error = Adapter.get_object(get).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_n_info records archive"]);
    assert!(replica.calls.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());

    let (head, objects, notifier, replica) = with_replica(
        "HeadObject", Method::HEAD,
        HeadObjectInput { bucket: "records".into(), key: "archive".into(), ..Default::default() },
        StatusCode::OK,
    );
    revoke_during_lookup(&head, &objects);

    let error = Adapter.head_object(head).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(replica.calls.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn get_object_tagging_reads_the_replica_when_the_local_object_is_absent() {
    let input = GetObjectTaggingInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) = with_replica("GetObjectTagging", Method::GET, input, StatusCode::OK);
    *objects.tag_read_error.lock() = Some(
        ObjectNotFound {
            bucket: "records".into(),
            object: "archive".into(),
            ..Default::default()
        }
        .into(),
    );
    let state = Prepared::of(&request.extensions).state;

    let response = Adapter.get_object_tagging(request).await.unwrap();

    assert_eq!(
        response.output.tag_set,
        [Tag {
            key: Some("state".into()),
            value: Some("archived".into())
        }]
    );
    assert_eq!(response.headers["x-s3lite-tagging-proxied"], "true");
    assert_eq!(*replica.calls.lock(), [Method::GET]);
    assert_eq!(objects.asked(), ["get_object_tags records archive"]);
    assert!(notifier.calls.lock().is_empty());
    assert_eq!(
        current_replication_stats(&state.repl)
            .get_proxy_stats("records")
            .get_tag_total,
        1
    );
}

#[tokio::test]
async fn a_missing_tagged_object_on_both_sites_returns_no_such_key() {
    let input = GetObjectTaggingInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, _, replica) = with_replica("GetObjectTagging", Method::GET, input, StatusCode::OK);
    *objects.tag_read_error.lock() = Some(
        ObjectNotFound {
            bucket: "records".into(),
            object: "archive".into(),
            ..Default::default()
        }
        .into(),
    );
    *replica.tag_read_status.lock() = StatusCode::NOT_FOUND;
    let state = Prepared::of(&request.extensions).state;

    let error = Adapter.get_object_tagging(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_tags records archive"]);
    assert_eq!(*replica.calls.lock(), [Method::GET]);
    let stats = current_replication_stats(&state.repl).get_proxy_stats("records");
    assert_eq!((stats.get_tag_total, stats.get_tag_failed_total), (1, 1));
}

#[tokio::test]
async fn a_caller_without_get_tagging_permission_cannot_send_the_read_to_a_replica() {
    let input = GetObjectTaggingInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, _, replica) = with_replica("GetObjectTagging", Method::GET, input, StatusCode::OK);
    *objects.tag_read_error.lock() = Some(
        ObjectNotFound {
            bucket: "records".into(),
            object: "archive".into(),
            ..Default::default()
        }
        .into(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        allow: false,
        ..Default::default()
    })));

    let error = Adapter.get_object_tagging(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_tags records archive"]);
    assert!(replica.calls.lock().is_empty());
    assert_eq!(
        current_replication_stats(&state.repl)
            .get_proxy_stats("records")
            .get_tag_total,
        0
    );
}

#[tokio::test]
async fn tag_conditioned_access_is_denied_when_the_replica_has_a_different_tag() {
    use s3lite_services::cmd::{get_replication_config, new_policy_sys_over};
    use s3lite_services::pkg::policy;

    async fn restrict_to_published<T>(request: &S3Request<T>) {
        let prepared = Prepared::of(&request.extensions);
        let buckets = &prepared.state.buckets;
        let replication = get_replication_config(buckets, &prepared.ctx, "records").await.unwrap();
        let document = br#"{"Version":"2012-10-17","Statement":[{
            "Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":["s3:GetObjectTagging","s3:DeleteObjectTagging"],
            "Resource":"arn:aws:s3:::records/archive",
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/state":"published"}}
        }]}"#;
        let policy = policy::parse_bucket_policy_config(document.as_slice(), "records").unwrap();
        buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
            replication,
            policy: Some(policy),
            ..Default::default()
        })));
        buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&buckets.bucket_metadata_sys))));
    }

    let input = GetObjectTaggingInput { bucket: "records".into(), key: "archive".into(), ..Default::default() };
    let (get, objects, notifier, replica) = with_replica("GetObjectTagging", Method::GET, input, StatusCode::OK);
    *objects.tag_read_error.lock() = Some(ObjectNotFound { bucket: "records".into(), object: "archive".into(), ..Default::default() }.into());
    restrict_to_published(&get).await;

    let error = Adapter.get_object_tagging(get).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(*replica.calls.lock(), [Method::GET]);
    assert_eq!(objects.asked(), ["get_object_tags records archive"]);
    assert!(notifier.calls.lock().is_empty());

    let input = DeleteObjectTaggingInput { bucket: "records".into(), key: "archive".into(), ..Default::default() };
    let (delete, objects, notifier, replica) = with_replica("DeleteObjectTagging", Method::DELETE, input, StatusCode::OK);
    restrict_to_published(&delete).await;

    let error = Adapter.delete_object_tagging(delete).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(*replica.calls.lock(), [Method::GET]);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(objects.tag_options.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_lost_local_object_is_tagged_on_the_replica_and_emits_the_proxied_response() {
    let input = PutObjectTaggingInput::builder()
        .bucket("records".into())
        .key("archive".into())
        .tagging(Tagging {
            tag_set: vec![Tag {
                key: Some("state".into()),
                value: Some("complete".into()),
            }],
        })
        .build()
        .unwrap();
    let (request, objects, notifier, replica) = with_replica("PutObjectTagging", Method::PUT, input, StatusCode::OK);

    let response = Adapter.put_object_tagging(request).await.unwrap();

    assert_eq!(response.headers["x-s3lite-tagging-proxied"], "true");
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(*replica.calls.lock(), [Method::GET, Method::PUT]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_PUT_TAGGING)]
    );
}

#[tokio::test]
async fn tagging_a_local_version_stamps_pending_and_brings_the_replica_tags_up_to_date() {
    use s3lite_services::internal::http as xhttp;
    use s3lite_types::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, TAGGING_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let local = ObjectInfo {
        bucket: "records".into(),
        name: "archive".into(),
        version_id: VERSION.into(),
        size: PAYLOAD.len() as i64,
        e_tag: ETAG.into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        content_type: "text/plain".into(),
        user_tags: "state=complete".into(),
        ..Default::default()
    };
    let input = PutObjectTaggingInput::builder()
        .bucket("records".into())
        .key("archive".into())
        .version_id(Some(VERSION.into()))
        .tagging(Tagging { tag_set: vec![Tag { key: Some("state".into()), value: Some("complete".into()) }] })
        .build()
        .unwrap();
    let (put, objects, notifier, replica) = replica_request(
        "PutObjectTagging", Method::PUT, input, StatusCode::OK, Some(VERSION), Some(local),
    );

    let response = Adapter.put_object_tagging(put).await.unwrap();

    assert_eq!(response.output.version_id.as_deref(), Some(VERSION));
    assert_eq!(*replica.calls.lock(), [Method::HEAD, Method::PUT]);
    let copies = replica.metadata_copies.lock();
    let [copy] = copies.as_slice() else { panic!("expected one metadata copy") };
    assert_eq!(copy[xhttp::AMZ_OBJECT_TAGGING], "state=complete");
    assert_eq!(copy[xhttp::AMZ_TAG_DIRECTIVE], "REPLACE");
    assert_eq!(copy[xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()], "true");
    assert!(copy[xhttp::AMZ_COPY_SOURCE].to_str().unwrap().contains(VERSION));
    let stamp = |name| format!("{RESERVED_METADATA_PREFIX_LOWER}{name}");
    let writes = objects.tag_options.lock();
    assert_eq!(writes[0].version_id, VERSION);
    assert_eq!(writes[0].user_defined[&stamp(TAGGING_TIMESTAMP)], writes[0].user_defined[&stamp(REPLICATION_TIMESTAMP)]);
    assert!(writes[0].user_defined[&stamp(REPLICATION_STATUS)].contains(&format!("{ARN}=PENDING")));
    let status = objects.updated_object_metadata.lock();
    assert_eq!(status.len(), 1);
    assert!(status[0].user_defined[&stamp(REPLICATION_STATUS)].contains(&format!("{ARN}=COMPLETED")));
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REPLICATION_COMPLETE), format!("deliver_entry {}", event::OBJECT_CREATED_PUT_TAGGING)]
    );
}

#[tokio::test]
async fn delete_tagging_reads_the_replica_before_asking_it_to_remove_the_tags() {
    let input = DeleteObjectTaggingInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) =
        with_replica("DeleteObjectTagging", Method::DELETE, input, StatusCode::OK);

    let response = Adapter.delete_object_tagging(request).await.unwrap();

    assert_eq!(response.headers["x-s3lite-tagging-proxied"], "true");
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(*replica.calls.lock(), [Method::GET, Method::DELETE]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_DELETE_TAGGING)]
    );
}

#[tokio::test]
async fn deleting_tags_without_permission_does_not_contact_the_replication_peer() {
    use s3lite_services::pkg::policy;

    let input = DeleteObjectTaggingInput { bucket: "records".into(), key: "archive".into(), ..Default::default() };
    let (request, objects, notifier, replica) = with_replica("DeleteObjectTagging", Method::DELETE, input, StatusCode::OK);
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::GET_OBJECT_TAGGING_ACTION]),
        ..Default::default()
    })));

    let error = Adapter.delete_object_tagging(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(replica.calls.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn delete_tagging_counts_a_remote_miss_and_leaves_all_copies_alone() {
    let input = DeleteObjectTaggingInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (request, objects, notifier, replica) =
        with_replica("DeleteObjectTagging", Method::DELETE, input, StatusCode::OK);
    *replica.tag_read_status.lock() = StatusCode::NOT_FOUND;
    let state = Prepared::of(&request.extensions).state;

    let error = Adapter.delete_object_tagging(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(*replica.calls.lock(), [Method::GET]);
    assert!(notifier.calls.lock().is_empty());
    let stats = current_replication_stats(&state.repl).get_proxy_stats("records");
    assert_eq!((stats.rmv_tag_total, stats.rmv_tag_failed_total), (1, 1));
}
