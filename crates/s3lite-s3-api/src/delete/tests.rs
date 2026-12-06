use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptDns, ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_services::cmd::new_tier_config_mgr;
use s3lite_services::internal::bucket::{object::lock::Retention, versioning::Versioning};
use s3lite_types::cmd::{ObjectNotFound, VersionNotFound};
use s3s::{S3, S3ErrorCode};
use std::collections::HashMap;

const BUCKET: &str = "records";
const KEY: &str = "archive";
const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";
const ETAG: &str = "5d41402abc4b2a76b9719d911017c592";

fn request(
    header: HeaderMap,
    objects: ScriptedObjects,
    locking: bool,
) -> (S3Request<DeleteObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    request_for_version(None, header, objects, locking)
}

fn request_for_version(
    version: Option<&str>,
    header: HeaderMap,
    objects: ScriptedObjects,
    locking: bool,
) -> (S3Request<DeleteObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let uri = match version {
        Some(version) => format!("/records/archive?versionId={version}"),
        None => "/records/archive".into(),
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "DeleteObject",
        (BUCKET, KEY),
        Method::DELETE,
        &uri,
        header,
        DeleteObjectInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            version_id: version.map(str::to_owned),
            ..Default::default()
        },
        objects,
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Retention {
                lock_enabled: locking,
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    (request, objects, notifier)
}

#[tokio::test]
async fn delete_refuses_a_malformed_version_id_before_it_can_mutate_the_key() {
    let (request, objects, notifier) = request_for_version(
        Some("yesterday"), HeaderMap::new(), ScriptedObjects::default(), false,
    );

    let error = Adapter.delete_object(request).await.unwrap_err();

    let expected = crate::errors::from_code(s3lite_types::reloc::api_errors::ERR_INVALID_VERSION_ID);
    assert_eq!(error.code(), expected.code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn delete_of_a_key_in_a_missing_bucket_returns_no_such_bucket() {
    use s3lite_types::cmd::BucketNotFound;

    let script = ScriptedObjects {
        delete_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into())),
        ..Default::default()
    };
    let (request, objects, notifier) = request(HeaderMap::new(), script, false);

    let error = Adapter.delete_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(objects.asked(), ["delete_object records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn deletion_waits_for_readable_versioning_and_object_lock_metadata() {
    for force in [false, true] {
        let headers = if force { headers(&[(xhttp::SRV_FORCE_DELETE.get(), "true")]) } else { HeaderMap::new() };
        let (request, objects, notifier) = request(headers, ScriptedObjects::default(), false);
        let state = Prepared::of(&request.extensions).state;
        let unavailable = Arc::new(ScriptMetadata { fail: Some("bucket metadata read quorum lost".into()), ..Default::default() });
        if force {
            state.buckets.bucket_object_lock_sys.svc_set(Some(unavailable));
        } else {
            state.buckets.bucket_versioning_sys.svc_set(Some(unavailable));
        }

        let error = Adapter.delete_object(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::InternalError);
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_pending_delete_marker_or_version_purge_updates_the_replication_target_stats() {
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::{current_replication_stats, new_replication_stats};
    use std::time::Duration;

    const TARGET: &str = "arn:s3lite:replication:us-east-1:peer:backup";
    for marker in [true, false] {
        let mut written = ObjectInfo {
            bucket: BUCKET.into(),
            name: KEY.into(),
            version_id: VERSION.into(),
            delete_marker: marker,
            ..Default::default()
        };
        if marker {
            written.replication_status = replication::PENDING.clone();
            written.replication_status_internal = format!("{TARGET}=PENDING;");
        } else {
            written.version_purge_status = replication::VERSION_PURGE_PENDING.clone();
            written.version_purge_status_internal = format!("{TARGET}=PENDING;");
            written.replication_status = replication::COMPLETED.clone();
            written.replication_status_internal = format!("{TARGET}=COMPLETED;");
        }
        let (request, objects, _) = request_for_version(
            (!marker).then_some(VERSION),
            HeaderMap::new(),
            ScriptedObjects {
                written,
                ..Default::default()
            },
            false,
        );
        let state = Prepared::of(&request.extensions).state;
        let background = Ctx::background().child();
        background.cancel();
        *state.repl.replication_stats.write() = Some(new_replication_stats(state, &background, objects.clone()));

        let response = Adapter.delete_object(request).await.unwrap();

        assert_eq!(response.output.delete_marker, marker.then_some(true));
        assert_eq!(response.output.version_id.as_deref(), Some(VERSION));
        assert_eq!(
            objects.single_deletes.lock()[0].version_id,
            if marker { "" } else { VERSION }
        );
        let stats = current_replication_stats(&state.repl);
        tokio::time::timeout(Duration::from_secs(2), async {
            while !stats.get_value(BUCKET).stats.contains_key(TARGET) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("replication scheduling must register the pending target");
    }
}

#[tokio::test]
async fn delete_returns_the_new_marker_and_announces_its_creation() {
    let objects = ScriptedObjects {
        written: ObjectInfo {
            bucket: BUCKET.into(),
            name: KEY.into(),
            version_id: VERSION.into(),
            delete_marker: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let (request, objects, notifier) = request(HeaderMap::new(), objects, false);

    let output = Adapter.delete_object(request).await.unwrap().output;

    assert_eq!(output.version_id.as_deref(), Some(VERSION));
    assert_eq!(output.delete_marker, Some(true));
    assert_eq!(objects.asked(), ["delete_object records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE_MARKER_CREATED)]
    );
}

#[tokio::test]
async fn delete_checks_dns_when_available_and_reports_a_failed_lookup_before_storage() {
    for (lookup_error, can_delete) in [
        (None, true),
        (Some(dns::DnsError::NotImplemented.into()), true),
        (Some(anyhow::anyhow!("bucket DNS is unavailable")), false),
    ] {
        let (mut request, objects, notifier) = request(
            HeaderMap::new(),
            ScriptedObjects {
                written: ObjectInfo { bucket: BUCKET.into(), name: KEY.into(), ..Default::default() },
                ..Default::default()
            },
            false,
        );
        let resolver = Arc::new(ScriptDns { lookup_error: parking_lot::Mutex::new(lookup_error), ..Default::default() });
        let prepared = request.extensions.get_mut::<Prepared>().unwrap();
        prepared.state.cells.cfg.dns_config.svc_set(Some(resolver.clone()));
        prepared.host = prepared.state.host_ports();

        let result = Adapter.delete_object(request).await;

        assert_eq!(*resolver.lookups.lock(), [BUCKET]);
        if can_delete {
            assert!(result.unwrap().output.delete_marker.is_none());
            assert_eq!(objects.asked(), ["delete_object records archive"]);
            assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]);
        } else {
            assert_eq!(result.unwrap_err().code(), &S3ErrorCode::InternalError);
            assert!(objects.asked().is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn deleting_an_unversioned_archived_object_queues_cleanup_of_its_remote_copy() {
    use crate::doubles_tests::archive_cleanup_queue;
    use s3lite_services::cmd::Jentry;
    use s3lite_services::internal::bucket::lifecycle;

    let mut object = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        ..Default::default()
    };
    object.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    object.transitioned_object.tier = "COLD".into();
    object.transitioned_object.name = "archive-object".into();
    object.transitioned_object.version_id = "archived-generation".into();
    let (request, objects, notifier) = request(
        HeaderMap::new(),
        ScriptedObjects {
            object: Some(object.clone()),
            written: object,
            ..Default::default()
        },
        false,
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .buckets
        .bucket_versioning_sys
        .svc_set(Some(Arc::new(ScriptMetadata {
            versioning: Some(Versioning::default()),
            ..Default::default()
        })));
    let mut queue = archive_cleanup_queue(state, objects.clone());

    let output = Adapter.delete_object(request).await.unwrap().output;

    assert_eq!((output.version_id, output.delete_marker), (None, None));
    let job = queue.try_recv().unwrap().unwrap();
    let entry = job.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!((entry.bucket.as_str(), entry.object.as_str()), (BUCKET, KEY));
    assert_eq!(entry.remote_object, "archive-object");
    assert_eq!(entry.remote_version_id, "archived-generation");
    assert_eq!(entry.tier_name, "COLD");
    assert!(queue.try_recv().is_err());
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn deleting_a_missing_key_is_a_no_op_unless_it_is_conditional() {
    for conditional in [false, true] {
        let objects = ScriptedObjects {
            delete_error: parking_lot::Mutex::new(Some(
                ObjectNotFound {
                    bucket: BUCKET.into(),
                    object: KEY.into(),
                    ..Default::default()
                }
                .into(),
            )),
            ..Default::default()
        };
        let header = if conditional {
            headers(&[("if-match", "*")])
        } else {
            HeaderMap::new()
        };
        let (request, objects, notifier) = request(header, objects, false);

        let reply = delete_object(request).await;

        if conditional {
            assert_eq!(reply.unwrap_err().code(), &S3ErrorCode::NoSuchKey);
            assert!(notifier.calls.lock().is_empty());
        } else {
            let output = reply.unwrap().output;
            assert_eq!((output.version_id, output.delete_marker), (None, None));
            assert_eq!(
                *notifier.calls.lock(),
                [format!("deliver_entry {}", event::OBJECT_REMOVED_NO_OP)]
            );
        }
        assert_eq!(objects.asked(), ["delete_object records archive"]);
    }
}

#[tokio::test]
async fn conditional_delete_checks_the_current_etag_in_storage() {
    let current_tag = format!("\"{ETAG}\"");
    for (wanted, matches) in [
        (current_tag.as_str(), true),
        ("\"41e5fa2789178f6ae588a58c4ef498d2\"", false),
    ] {
        let object = ObjectInfo {
            bucket: BUCKET.into(),
            name: KEY.into(),
            e_tag: ETAG.into(),
            ..Default::default()
        };
        let (request, objects, notifier) = request(
            headers(&[("if-match", wanted)]),
            ScriptedObjects {
                object: Some(object.clone()),
                written: object,
                ..Default::default()
            },
            false,
        );

        let reply = delete_object(request).await;

        if matches {
            assert!(reply.unwrap().output.delete_marker.is_none());
            assert_eq!(
                *notifier.calls.lock(),
                [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
            );
        } else {
            assert_eq!(reply.unwrap_err().code(), &S3ErrorCode::PreconditionFailed);
            assert!(notifier.calls.lock().is_empty());
        }
        assert_eq!(objects.asked(), ["delete_object records archive"]);
    }
}

#[tokio::test]
async fn force_delete_is_refused_on_a_bucket_with_object_lock() {
    let (request, objects, notifier) = request(
        headers(&[(xhttp::SRV_FORCE_DELETE.get(), "true")]),
        ScriptedObjects::default(),
        true,
    );

    let error = delete_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteAdminInvalidArgument");
    assert_eq!(
        error.message(),
        Some("force-delete is forbidden on Object Locking enabled buckets")
    );
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn force_delete_on_an_unlocked_bucket_passes_the_prefix_option_to_storage() {
    let (request, objects, notifier) = request(
        headers(&[(xhttp::SRV_FORCE_DELETE.get(), "true")]),
        ScriptedObjects::default(),
        false,
    );

    let output = Adapter.delete_object(request).await.unwrap().output;

    assert!(objects.single_deletes.lock()[0].delete_prefix);
    assert_eq!((output.version_id, output.delete_marker), (None, None));
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_conditional_delete_requires_a_live_object_even_for_if_match_star() {
    for deleted in [false, true] {
        let current = ObjectInfo {
            bucket: BUCKET.into(),
            name: KEY.into(),
            delete_marker: deleted,
            ..Default::default()
        };
        let (request, objects, notifier) = request(
            headers(&[("if-match", "*")]),
            ScriptedObjects {
                object: Some(current),
                ..Default::default()
            },
            false,
        );

        let response = Adapter.delete_object(request).await;

        if deleted {
            assert_eq!(response.unwrap_err().code(), &S3ErrorCode::PreconditionFailed);
        } else {
            assert!(response.is_ok());
        }
        assert_eq!(objects.asked(), ["delete_object records archive"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_repeated_delete_of_a_missing_named_version_is_a_noop() {
    let script = ScriptedObjects {
        delete_error: parking_lot::Mutex::new(Some(
            VersionNotFound {
                bucket: BUCKET.into(),
                object: KEY.into(),
                version_id: VERSION.into(),
                ..Default::default()
            }
            .into(),
        )),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(HeaderMap::new(), script, false);
    request.input.version_id = Some(VERSION.into());
    request.uri = format!("/records/archive?versionId={VERSION}").parse().unwrap();
    let head = crate::ctx::head_of(
        &request.method,
        &request.uri,
        &request.headers,
        &s3lite_http::internal::http::ConnMeta::detached(),
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    prepared.head = Arc::new(head);
    s3lite_services::internal::logger::request_info(&prepared.ctx).set_version_id(VERSION.into());

    let output = Adapter.delete_object(request).await.unwrap().output;

    assert_eq!((output.version_id, output.delete_marker), (None, None));
    assert_eq!(objects.single_deletes.lock()[0].version_id, VERSION);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_NO_OP)]
    );
}

#[tokio::test]
async fn deleting_requires_delete_permission_and_replication_checks_cannot_mutate_data() {
    let (denied, denied_objects, _) = request(HeaderMap::new(), ScriptedObjects::default(), false);
    let state = Prepared::of(&denied.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        allow: false,
        ..Default::default()
    })));

    assert_eq!(
        Adapter.delete_object(denied).await.unwrap_err().code(),
        &S3ErrorCode::AccessDenied
    );
    assert!(denied_objects.asked().is_empty());

    let (replica, replica_objects, notifier) = request(
        headers(&[(xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA")]),
        ScriptedObjects::default(), false,
    );

    assert_eq!(Adapter.delete_object(replica).await.unwrap_err().code(), &S3ErrorCode::AccessDenied);
    assert!(replica_objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());

    let (probe, probe_objects, _) = request(
        headers(&[(xhttp::SRV_SOURCE_REPLICATION_CHECK.get(), "true")]),
        ScriptedObjects::default(),
        false,
    );

    let error = Adapter.delete_object(probe).await.unwrap_err();

    assert_eq!(
        error.code(),
        crate::errors::from_code(ERR_REPLICATION_PERMISSION_CHECK_ERROR).code()
    );
    assert!(probe_objects.asked().is_empty());
}

struct BucketLookup(Option<dns::DnsError>);

#[async_trait::async_trait]
impl dns::Store for BucketLookup {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Vec<dns::SrvRecord>> {
        assert_eq!(bucket, BUCKET);
        self.0.map_or_else(|| Ok(Vec::new()), |error| Err(error.into()))
    }

    async fn put(&self, _: &str) -> anyhow::Result<()> {
        unreachable!("object deletion performs a bucket lookup")
    }

    async fn delete(&self, _: &str) -> anyhow::Result<()> {
        unreachable!("object deletion performs a bucket lookup")
    }

    async fn list_all(&self) -> anyhow::Result<HashMap<String, Vec<dns::SrvRecord>>> {
        unreachable!("object deletion performs a bucket lookup")
    }

    async fn delete_record(&self, _: dns::SrvRecord) -> anyhow::Result<()> {
        unreachable!("object deletion performs a bucket lookup")
    }

    async fn close(&self) -> anyhow::Result<()> {
        unreachable!("object deletion performs a bucket lookup")
    }

    fn string(&self) -> String {
        "bucket lookup".into()
    }
}

#[tokio::test]
async fn federation_requires_a_bucket_record_when_the_dns_provider_supports_lookup() {
    for lookup_error in [
        Some(dns::DnsError::NoEntriesFound),
        Some(dns::DnsError::NotImplemented),
        None,
    ] {
        let (request, objects, _) = request(HeaderMap::new(), ScriptedObjects::default(), false);
        let state = Prepared::of(&request.extensions).state;
        state
            .cells
            .cfg
            .dns_config
            .svc_set(Some(Arc::new(BucketLookup(lookup_error))));

        let result = Adapter.delete_object(request).await;

        if lookup_error == Some(dns::DnsError::NoEntriesFound) {
            assert_eq!(result.unwrap_err().code(), &S3ErrorCode::NoSuchBucket);
            assert!(objects.asked().is_empty());
        } else {
            assert!(result.is_ok());
            assert_eq!(objects.asked(), ["delete_object records archive"]);
        }
    }
}

#[tokio::test]
async fn an_authenticated_replica_marker_keeps_the_source_version_and_checks_for_protected_overwrites() {
    use axum::body::Body;
    use s3lite_services::cmd::new_iam_handle;
    use s3lite_services::internal::auth;
    use s3lite_services::s3_client::signer::{SignParams, SignRequest, sign_v4};
    use s3lite_time::Timestamp;
    use tower::ServiceExt as _;

    let (template, objects, notifier) = request(
        HeaderMap::new(),
        ScriptedObjects {
            written: ObjectInfo {
                bucket: BUCKET.into(),
                name: KEY.into(),
                version_id: VERSION.into(),
                delete_marker: true,
                ..Default::default()
            },
            ..Default::default()
        },
        true,
    );
    let state = Prepared::of(&template.extensions).state;
    let credentials = auth::create_credentials("test-peer", "test-peer-secret").unwrap();
    *state.iam.active_cred.write() = credentials.clone();
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    let now = Timestamp::now();
    let mut sign = SignRequest {
        method: "DELETE".into(),
        host: "s3.example".into(),
        path: "/records/archive".into(),
        query: vec![("versionId".into(), VERSION.into())],
        headers: vec![
            (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
            (xhttp::SRV_SOURCE_DELETE_MARKER.get().into(), "true".into()),
            (xhttp::SRV_SOURCE_M_TIME.get().into(), now.to_rfc3339_nano()),
            (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
            (xhttp::AMZ_CONTENT_SHA256.into(), "UNSIGNED-PAYLOAD".into()),
        ],
    };
    let signer = SignParams::new(&credentials.access_key, &credentials.secret_key, "", "us-east-1");
    sign_v4(&mut sign, &signer, "UNSIGNED-PAYLOAD", now);
    let mut request = http::Request::delete(format!("/records/archive?versionId={VERSION}")).header("host", &sign.host);
    for (name, value) in sign.headers {
        request = request.header(name, value);
    }
    let stack = crate::stack::build(state, crate::front::service(state));

    let response = stack.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();

    assert_eq!(response.status(), http::StatusCode::NO_CONTENT);
    assert_eq!(response.headers()["x-amz-version-id"], VERSION);
    assert_eq!(response.headers()["x-amz-delete-marker"], "true");
    let deletes = objects.single_deletes.lock();
    let [options] = deletes.as_slice() else {
        panic!("expected one replica deletion")
    };
    assert_eq!(options.version_id, VERSION);
    assert!(options.delete_marker);
    assert!(options.replication_request);
    assert!(options.refuse_locked_overwrite);
    assert_eq!(options.delete_replication.replica_status, *replication::REPLICA);
    assert!(!options.delete_replication.replica_time_stamp.is_zero());
    assert!(notifier.calls.lock().is_empty());
}

#[test]
fn a_replica_purge_keeps_the_named_version_for_retention_checks() {
    for delete_marker in [false, true] {
        let mut options = ObjectOptions {
            version_id: VERSION.into(),
            delete_marker,
            ..Default::default()
        };
        options.delete_replication.version_purge_status_internal = replication::VERSION_PURGE_PENDING.to_string();

        let checked_version = apply_replica(&mut options, true);

        assert_eq!(checked_version, VERSION);
        assert!(!options.refuse_locked_overwrite);
        assert_eq!(options.delete_replication.replica_status, *replication::REPLICA);
    }
}
