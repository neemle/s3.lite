use super::*;
use crate::cfg_common::to_xml;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, archive_cleanup_queue, headers,
    request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest as _, Md5};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{Jentry, new_tier_config_mgr};
use s3lite_services::internal::bucket::{lifecycle, object::lock::Retention, versioning::Versioning};
use s3lite_services::internal::event;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound, VersionNotFound};
use s3s::dto::ObjectIdentifier;
use s3s::{S3, S3ErrorCode};

const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";

fn request(
    entries: &[(&str, Option<&str>)],
    quiet: bool,
    objects: ScriptedObjects,
) -> (S3Request<DeleteObjectsInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    request_configured(entries, quiet, objects, ScriptPolicy::default(), bucket_metadata())
}

fn bucket_metadata() -> ScriptMetadata {
    ScriptMetadata {
        versioning: Some(Versioning::default()),
        object_lock_retention: Some(Retention::default()),
        ..Default::default()
    }
}

fn request_configured(
    entries: &[(&str, Option<&str>)],
    quiet: bool,
    objects: ScriptedObjects,
    policy: ScriptPolicy,
    metadata: ScriptMetadata,
) -> (S3Request<DeleteObjectsInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let delete = Delete {
        objects: entries
            .iter()
            .map(|(key, version)| ObjectIdentifier {
                key: (*key).to_owned(),
                version_id: version.map(str::to_owned),
                ..Default::default()
            })
            .collect(),
        quiet: Some(quiet),
    };
    let xml = to_xml(&delete);
    let length = xml.len().to_string();
    let digest = STANDARD.encode(Md5::digest(&xml));
    let input = DeleteObjectsInput::builder()
        .bucket("bucket".into())
        .delete(delete)
        .build()
        .unwrap();
    let (mut request, objects, _, notifier) = request_with_notifier(
        "DeleteObjects",
        ("bucket", ""),
        Method::POST,
        "/bucket?delete",
        headers(&[("content-md5", &digest), ("content-length", &length)]),
        input,
        objects,
        policy,
        metadata,
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    request.extensions.insert(RawBody(Bytes::from(xml)));
    (request, objects, notifier)
}

#[tokio::test]
async fn a_decoded_delete_document_with_the_wrong_digest_does_not_delete_any_key() {
    let (mut request, objects, notifier) = request(&[("report", None)], false, ScriptedObjects::default());
    let wire = [b"\n".as_slice(), &to_xml(&request.input.delete)].concat();
    request.extensions.insert(RawBody(Bytes::from(wire)));

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::BadDigest);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_duplicate_delete_is_reported_twice_but_deleted_and_announced_once() {
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "report".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("report", None), ("report", None)], false, script);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    let deleted = output.deleted.unwrap();
    assert_eq!(deleted.len(), 2);
    assert!(deleted.iter().all(|entry| entry.key.as_deref() == Some("report")));
    assert!(output.errors.is_none());
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert_eq!(objects.bulk_deletes.lock()[0][0].object_name, "report");
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn a_named_version_is_deleted_individually_and_quiet_replies_keep_per_key_errors() {
    let entries = [("archived", Some(VERSION)), ("invalid-version", Some("yesterday"))];
    let (request, objects, notifier) = request(&entries, true, ScriptedObjects::default());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.deleted.is_none());
    let errors = output.errors.unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("invalid-version"));
    assert_eq!(errors[0].version_id.as_deref(), Some("yesterday"));
    assert_eq!(errors[0].code.as_deref(), Some("NoSuchVersion"));
    assert_eq!(objects.asked(), ["delete_object bucket archived"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn deleting_from_a_bucket_removed_after_metadata_lookup_returns_no_such_bucket() {
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "report".into(),
            ..Default::default()
        }],
        delete_errors: parking_lot::Mutex::new(vec![Some(
            BucketNotFound {
                bucket: "bucket".into(),
                ..Default::default()
            }
            .into(),
        )]),
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("report", None)], false, script);

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_batch_does_not_delete_any_keys_when_retention_configuration_cannot_be_read() {
    let (request, objects, notifier) = request_configured(
        &[("report", None), ("archive", Some(VERSION))], false, ScriptedObjects::default(),
        ScriptPolicy::default(), bucket_metadata(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
        fail: Some("object lock metadata read quorum lost".into()), ..Default::default()
    })));

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_bulk_write_failure_becomes_an_error_for_only_the_failed_key() {
    let script = ScriptedObjects {
        deleted: vec![
            DeletedObject {
                object_name: "first".into(),
                ..Default::default()
            },
            DeletedObject {
                object_name: "second".into(),
                ..Default::default()
            },
        ],
        delete_errors: parking_lot::Mutex::new(vec![None, Some(anyhow::anyhow!("volume disconnected"))]),
        ..Default::default()
    };
    let (request, objects, notifier) = request(&[("first", None), ("second", None)], false, script);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].key.as_deref(), Some("first"));
    assert_eq!(deleted.len(), 1);
    let errors = output.errors.unwrap();
    assert_eq!(errors[0].key.as_deref(), Some("second"));
    assert_eq!(errors[0].code.as_deref(), Some("InternalError"));
    assert_eq!(errors.len(), 1);
    assert_eq!(objects.asked(), ["delete_objects bucket 2"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

#[tokio::test]
async fn an_empty_batch_or_more_than_a_thousand_keys_is_rejected_before_storage() {
    let too_many = vec![("report", None); MAX_OBJECTS + 1];
    for entries in [&[][..], &too_many] {
        let (request, objects, notifier) = request(entries, false, ScriptedObjects::default());

        let error = Adapter.delete_objects(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::MalformedXML);
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_batch_with_an_oversized_body_cannot_delete_any_key() {
    let (mut request, objects, notifier) = request(&[("report", None)], false, ScriptedObjects::default());
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).content_length = MAX_BODY + 1;
    request.extensions.remove::<RawBody>();

    let error = Adapter.delete_objects(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::EntityTooLarge);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn permission_to_delete_the_latest_version_does_not_allow_deleting_a_named_version() {
    let entries = [("current", None), ("history", Some(VERSION))];
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "current".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let policy = ScriptPolicy {
        only: Some(vec![policy::DELETE_OBJECT_ACTION]),
        ..Default::default()
    };
    let (request, objects, notifier) = request_configured(&entries, false, script, policy, bucket_metadata());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert_eq!(output.deleted.unwrap()[0].key.as_deref(), Some("current"));
    let errors = output.errors.unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("history"));
    assert_eq!(errors[0].code.as_deref(), Some("AccessDenied"));
    assert_eq!(objects.asked(), ["delete_objects bucket 1"]);
    assert_eq!(notifier.calls.lock().len(), 1);
}

#[tokio::test]
async fn directory_deletes_address_the_null_version_and_reply_with_the_requested_version() {
    for (wanted, error) in [
        (None, None),
        (Some(NULL_VERSION_ID), None),
        (None, Some(anyhow::anyhow!("volume disconnected"))),
    ] {
        let fails = error.is_some();
        let script = ScriptedObjects {
            delete_error: parking_lot::Mutex::new(error),
            ..Default::default()
        };
        let (request, objects, notifier) = request(&[("reports/", wanted)], false, script);

        let output = Adapter.delete_objects(request).await.unwrap().output;

        if fails {
            let errors = output.errors.unwrap();
            assert!(output.deleted.is_none());
            assert_eq!(errors.len(), 1);
            assert_eq!(errors[0].key.as_deref(), Some("reports/"));
            assert_eq!(errors[0].version_id.as_deref(), wanted);
            assert_eq!(errors[0].code.as_deref(), Some("InternalError"));
            assert!(notifier.calls.lock().is_empty());
        } else {
            assert!(output.errors.is_none());
            let deleted = output.deleted.unwrap();
            assert_eq!(deleted.len(), 1);
            assert_eq!(deleted[0].key.as_deref(), Some("reports/"));
            assert_eq!(deleted[0].version_id.as_deref(), wanted);
            assert_eq!(notifier.calls.lock().len(), 1);
        }
        assert_eq!(objects.asked(), ["delete_object bucket reports/"]);
        assert_eq!(objects.single_deletes.lock()[0].version_id, NULL_VERSION_ID);
    }
}

#[tokio::test]
async fn deleting_already_missing_keys_and_versions_is_idempotent() {
    let script = ScriptedObjects {
        deleted: vec![DeletedObject {
            object_name: "report".into(),
            ..Default::default()
        }],
        delete_errors: parking_lot::Mutex::new(vec![Some(
            ObjectNotFound {
                bucket: "bucket".into(),
                object: "report".into(),
                ..Default::default()
            }
            .into(),
        )]),
        delete_error: parking_lot::Mutex::new(Some(
            VersionNotFound {
                bucket: "bucket".into(),
                object: "backup".into(),
                version_id: VERSION.into(),
                ..Default::default()
            }
            .into(),
        )),
        ..Default::default()
    };
    let (request, objects, _) = request(&[("report", None), ("backup", Some(VERSION))], false, script);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let deleted = output.deleted.unwrap();
    assert_eq!(deleted.len(), 2);
    assert_eq!(deleted[0].key.as_deref(), Some("report"));
    assert_eq!(deleted[1].key.as_deref(), Some("backup"));
    assert_eq!(deleted[1].version_id.as_deref(), Some(VERSION));
    assert_eq!(
        objects.asked(),
        ["delete_object bucket backup", "delete_objects bucket 1"]
    );
}

#[tokio::test]
async fn a_bulk_delete_sweeps_the_remote_copy_only_after_the_local_delete_succeeds() {
    for fail_write in [false, true] {
        let mut archived = ObjectInfo {
            bucket: "bucket".into(),
            name: "report".into(),
            version_id: NULL_VERSION_ID.into(),
            ..Default::default()
        };
        archived.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
        archived.transitioned_object.tier = "COLD".into();
        archived.transitioned_object.name = "archived-report".into();
        archived.transitioned_object.version_id = "archived-version".into();
        let script = ScriptedObjects {
            object: Some(archived),
            deleted: vec![DeletedObject {
                object_name: "report".into(),
                ..Default::default()
            }],
            delete_errors: parking_lot::Mutex::new(vec![fail_write.then(|| anyhow::anyhow!("volume disconnected"))]),
            ..Default::default()
        };
        let (request, objects, notifier) = request_configured(
            &[("report", None)],
            false,
            script,
            ScriptPolicy::default(),
            ScriptMetadata {
                versioning: Some(Versioning {
                    status: "Suspended".into(),
                    ..Default::default()
                }),
                ..bucket_metadata()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        let mut queue = archive_cleanup_queue(state, objects.clone());

        let output = Adapter.delete_objects(request).await.unwrap().output;

        assert_eq!(
            objects.asked(),
            ["get_object_info bucket report", "delete_objects bucket 1"]
        );
        assert_eq!(*objects.object_info_versions.lock(), [NULL_VERSION_ID]);
        if fail_write {
            assert_eq!(output.errors.unwrap()[0].code.as_deref(), Some("InternalError"));
            assert!(notifier.calls.lock().is_empty());
        } else {
            assert_eq!(output.deleted.unwrap()[0].key.as_deref(), Some("report"));
            assert_eq!(notifier.calls.lock().len(), 1);
            let queued = queue.try_recv().unwrap().unwrap();
            let entry = queued.as_any().downcast_ref::<Jentry>().unwrap();
            assert_eq!(entry.bucket, "bucket");
            assert_eq!(entry.object, "report");
            assert_eq!(entry.remote_object, "archived-report");
            assert_eq!(entry.remote_version_id, "archived-version");
            assert_eq!(entry.tier_name, "COLD");
        }
        assert!(queue.try_recv().is_err());
    }
}

#[tokio::test]
async fn a_missing_key_in_a_batch_has_no_archived_copy_to_sweep() {
    let script = ScriptedObjects {
        object_info_error: parking_lot::Mutex::new(Some(ObjectNotFound {
            bucket: "bucket".into(), object: "report".into(), ..Default::default()
        }.into())),
        deleted: vec![DeletedObject { object_name: "report".into(), ..Default::default() }],
        ..Default::default()
    };
    let (request, objects, _) = request(&[("report", None)], false, script);
    let state = Prepared::of(&request.extensions).state;
    let mut queue = archive_cleanup_queue(state, objects.clone());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    assert_eq!(output.deleted.unwrap()[0].key.as_deref(), Some("report"));
    assert_eq!(objects.asked(), ["get_object_info bucket report", "delete_objects bucket 1"]);
    assert!(queue.try_recv().is_err());
}

#[tokio::test]
async fn a_named_version_under_compliance_retention_is_kept_by_a_batch_delete() {
    let locked = ObjectInfo {
        version_id: VERSION.into(),
        user_defined: std::collections::HashMap::from([
            ("X-Amz-Object-Lock-Mode".into(), "COMPLIANCE".into()),
            (
                "X-Amz-Object-Lock-Retain-Until-Date".into(),
                "2099-02-01T00:00:00Z".into(),
            ),
        ]),
        ..Default::default()
    };
    let (request, objects, notifier) = request_configured(
        &[("report", Some(VERSION))],
        false,
        ScriptedObjects {
            object: Some(locked),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Retention {
                lock_enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.deleted.is_none());
    let errors = output.errors.unwrap();
    let locked = crate::errors::from_code(s3lite_types::reloc::api_errors::ERR_OBJECT_LOCKED);
    assert_eq!(errors[0].code.as_deref(), Some(locked.code().as_str()));
    assert_eq!(errors[0].version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["delete_object bucket report"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_batch_keeps_the_locked_null_version_and_creates_a_marker_for_a_versioned_prefix() {
    use s3lite_services::internal::bucket::versioning::{ENABLED, ExcludedPrefix};

    let protected = ObjectInfo {
        bucket: "bucket".into(),
        name: "current/report".into(),
        version_id: NULL_VERSION_ID.into(),
        user_defined: [
            ("X-Amz-Object-Lock-Mode".into(), "COMPLIANCE".into()),
            ("X-Amz-Object-Lock-Retain-Until-Date".into(), "2099-02-01T00:00:00Z".into()),
        ].into_iter().collect(),
        ..Default::default()
    };
    let (request, objects, notifier) = request_configured(
        &[("current/report", None), ("historical/report", None)],
        false,
        ScriptedObjects {
            object: Some(protected),
            deleted: vec![DeletedObject {
                object_name: "historical/report".into(),
                delete_marker: true,
                delete_marker_version_id: VERSION.into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: ENABLED.into(),
                excluded_prefixes: vec![ExcludedPrefix { prefix: "current/".into() }],
                ..Default::default()
            }),
            object_lock_retention: Some(Retention { lock_enabled: true, ..Default::default() }),
            ..Default::default()
        },
    );

    let output = Adapter.delete_objects(request).await.unwrap().output;

    let errors = output.errors.unwrap();
    let [error] = errors.as_slice() else { panic!("the protected object must be the only failure") };
    assert_eq!(error.key.as_deref(), Some("current/report"));
    let locked = crate::errors::from_code(s3lite_types::reloc::api_errors::ERR_OBJECT_LOCKED);
    assert_eq!(error.code.as_deref(), Some(locked.code().as_str()));
    let deleted = output.deleted.unwrap();
    let [entry] = deleted.as_slice() else { panic!("the versioned key must be the only deletion") };
    assert_eq!(entry.key.as_deref(), Some("historical/report"));
    assert_eq!(entry.delete_marker, Some(true));
    assert_eq!(entry.delete_marker_version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["delete_object bucket current/report", "delete_objects bucket 1"]);
    assert!(objects.single_deletes.lock()[0].refuse_locked_overwrite);
    let bulk = objects.bulk_delete_options.lock();
    let prefix_enabled = bulk[0].prefix_enabled_fn.as_ref().unwrap();
    assert!(!prefix_enabled("current/report"));
    assert!(prefix_enabled("historical/report"));
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE_MARKER_CREATED)]);
}

#[tokio::test]
async fn a_batch_delete_of_a_named_archived_version_queues_that_versions_tier_copy() {
    let mut archived = s3lite_types::cmd::ObjectInfo {
        bucket: "bucket".into(),
        name: "report".into(),
        version_id: VERSION.into(),
        ..Default::default()
    };
    archived.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    archived.transitioned_object.tier = "COLD".into();
    archived.transitioned_object.name = "archived-report".into();
    archived.transitioned_object.version_id = "archived-version".into();
    let (request, objects, notifier) = request_configured(
        &[("report", Some(VERSION))],
        false,
        ScriptedObjects {
            object: Some(archived.clone()),
            written: archived,
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            ..bucket_metadata()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let mut queue = archive_cleanup_queue(state, objects.clone());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].version_id.as_deref(), Some(VERSION));
    assert_eq!(objects.asked(), ["delete_object bucket report"]);
    let job = queue.try_recv().unwrap().unwrap();
    let entry = job.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!(entry.remote_object, "archived-report");
    assert_eq!(entry.remote_version_id, "archived-version");
    assert_eq!(entry.tier_name, "COLD");
    assert!(queue.try_recv().is_err());
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]
    );
}

struct PeerRegistration;

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for PeerRegistration {
    async fn round_trip_streaming(
        &self,
        _: http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>,
    ) -> anyhow::Result<http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>> {
        unreachable!("delete planning only needs a registered target")
    }
}

#[tokio::test]
async fn a_replicated_delete_marker_is_passed_to_storage_with_its_target_pending() {
    use s3lite_services::internal::bucket::replication;
    let (output, objects, notifier) = delete_marker_with_replication("Enabled").await;
    assert!(output.errors.is_none());
    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].delete_marker, Some(true));
    assert_eq!(deleted[0].delete_marker_version_id.as_deref(), Some(VERSION));
    let calls = objects.bulk_deletes.lock();
    let planned = &calls[0][0];
    assert_eq!(planned.replication_state().targets[DELETE_TARGET], *replication::PENDING);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE_MARKER_CREATED)]);
}

#[tokio::test]
async fn replication_disabled_for_delete_markers_leaves_the_local_marker_unqueued() {
    let (output, objects, _) = delete_marker_with_replication("Disabled").await;
    assert!(output.errors.is_none());
    assert_eq!(output.deleted.unwrap()[0].delete_marker_version_id.as_deref(), Some(VERSION));
    assert!(objects.bulk_deletes.lock()[0][0].replication_state().targets.is_empty());
}

const DELETE_TARGET: &str = "arn:s3lite:replication:us-east-1:peer-id:backup";

fn deletion_rules(markers: &str, versions: &str) -> ScriptMetadata {
    use s3lite_services::internal::bucket::replication;
    let xml = format!(
        "<ReplicationConfiguration><Role>{DELETE_TARGET}</Role><Rule><ID>deletes</ID><Status>Enabled</Status>\
         <Priority>1</Priority><Filter><Prefix/></Filter><DeleteMarkerReplication><Status>{markers}</Status>\
         </DeleteMarkerReplication><DeleteReplication><Status>{versions}</Status></DeleteReplication>\
         <Destination><Bucket>{DELETE_TARGET}</Bucket></Destination></Rule></ReplicationConfiguration>"
    );
    ScriptMetadata {
        versioning: Some(Versioning { status: "Enabled".into(), ..Default::default() }),
        replication: Some(replication::parse_config(&mut xml.as_bytes()).unwrap()),
        ..bucket_metadata()
    }
}

async fn delete_marker_with_replication(markers: &str) -> (DeleteObjectsOutput, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (request, objects, notifier) = request_configured(
        &[("report", None)],
        false,
        ScriptedObjects {
            object: Some(ObjectInfo {
                bucket: "bucket".into(),
                name: "report".into(),
                ..Default::default()
            }),
            deleted: vec![DeletedObject {
                object_name: "report".into(),
                delete_marker: true,
                delete_marker_version_id: VERSION.into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        ScriptPolicy::default(),
        deletion_rules(markers, "Disabled"),
    );
    install_delete_target(Prepared::of(&request.extensions).state);
    let output = Adapter.delete_objects(request).await.unwrap().output;
    (output, objects, notifier)
}

fn install_delete_target(state: &'static s3lite_services::cmd::AppState) {
    use s3lite_services::cmd::{TargetClient, new_bucket_target_sys};
    use s3lite_services::s3_client;

    const PEER: &str = "replica.example:9000";
    let client = s3_client::new(
        PEER,
        s3_client::Options {
            transport: Some(
                Arc::new(PeerRegistration) as Arc<dyn s3lite_kernel::domain::kernel::roundtrip::RoundTripper>
            ),
            region: "us-east-1".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let ctx = Ctx::background().child();
    ctx.cancel();
    let targets = new_bucket_target_sys(ctx, state);
    targets.arn_remotes_map.lock().entry(DELETE_TARGET.into()).or_default().client = Some(Arc::new(TargetClient {
        client,
        health_check_duration: std::time::Duration::from_secs(30),
        bucket: "backup".into(),
        replicate_sync: false,
        storage_class: String::new(),
        disable_proxy: false,
        arn: DELETE_TARGET.into(),
        reset_id: String::new(),
        endpoint: PEER.into(),
        secure: false,
    }));
    state.repl.bucket_target_sys.svc_set(Some(targets));
}

#[tokio::test]
async fn a_named_version_gets_its_replication_decision_during_the_storage_delete() {
    let stored = ObjectInfo { bucket: "bucket".into(), name: "report".into(), version_id: VERSION.into(), ..Default::default() };
    let (request, objects, notifier) = request_configured(
        &[("report", Some(VERSION))], false,
        ScriptedObjects { object: Some(stored.clone()), written: stored, ..Default::default() },
        ScriptPolicy::default(), deletion_rules("Disabled", "Enabled"),
    );
    install_delete_target(Prepared::of(&request.extensions).state);

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].version_id.as_deref(), Some(VERSION));
    assert!(deleted[0].delete_marker.is_none());
    assert_eq!(objects.asked(), ["delete_object bucket report"]);
    let decisions = objects.delete_replication.lock();
    let [decision] = decisions.as_slice() else { panic!("expected one version replication decision") };
    assert!(decision.replicate_any());
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]);
}

#[tokio::test]
async fn batch_tier_inspection_keeps_the_named_version_in_a_suspended_bucket() {
    let stored = ObjectInfo { bucket: "bucket".into(), name: "report".into(), version_id: VERSION.into(), ..Default::default() };
    let (request, objects, _) = request_configured(
        &[("report", Some(VERSION))], false,
        ScriptedObjects { object: Some(stored), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning { status: "Suspended".into(), ..Default::default() }),
            ..bucket_metadata()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let _queue = archive_cleanup_queue(state, objects.clone());
    let mut checked = target("report", VERSION);
    let batch = Batch::open(Cx::of(&request), "bucket", vec![checked.clone()], false).await.unwrap();

    batch.inspect(0, &mut checked).await;

    assert_eq!(*objects.object_info_versions.lock(), [VERSION]);
    let sweepers = batch.sweepers.lock().unwrap();
    assert_eq!(sweepers[0].as_ref().unwrap().get_opts().version_id, VERSION);
}

#[tokio::test]
async fn batch_replication_preflight_marks_a_named_version_as_a_purge() {
    use s3lite_services::internal::bucket::replication;

    let stored = ObjectInfo { bucket: "bucket".into(), name: "report".into(), version_id: VERSION.into(), ..Default::default() };
    let (request, objects, _) = request_configured(
        &[("report", Some(VERSION))], false,
        ScriptedObjects { object: Some(stored), ..Default::default() },
        ScriptPolicy::default(), deletion_rules("Disabled", "Enabled"),
    );
    install_delete_target(Prepared::of(&request.extensions).state);
    let mut checked = target("report", VERSION);
    let batch = Batch::open(Cx::of(&request), "bucket", vec![checked.clone()], false).await.unwrap();

    batch.inspect(0, &mut checked).await;

    assert_eq!(*objects.object_info_versions.lock(), [VERSION]);
    assert_eq!(checked.version_purge_status, *replication::VERSION_PURGE_PENDING);
    assert!(checked.version_purge_statuses.contains(DELETE_TARGET));
    assert!(checked.delete_marker_replication_status.is_empty());
}

#[tokio::test]
async fn a_suspended_batch_sweeper_normalizes_only_an_unnamed_version() {
    let (request, objects, _) = request_configured(
        &[("named", Some(VERSION)), ("latest", None)], false,
        ScriptedObjects::default(), ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning { status: "Suspended".into(), ..Default::default() }),
            object_lock_retention: Some(Retention { lock_enabled: true, ..Default::default() }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let _queue = archive_cleanup_queue(state, objects);
    let mut batch = Batch::open(Cx::of(&request), "bucket", requested(&request.input.delete), false).await.unwrap();
    batch.plan().await;

    batch.execute().await.unwrap();

    let sweepers = batch.sweepers.lock().unwrap();
    assert_eq!(sweepers[0].as_ref().unwrap().version_id, VERSION);
    assert_eq!(sweepers[1].as_ref().unwrap().version_id, NULL_VERSION_ID);
}

#[tokio::test]
async fn an_unprotected_null_version_in_an_excluded_prefix_is_deleted_without_replication() {
    use s3lite_services::internal::bucket::versioning::ExcludedPrefix;

    let mut metadata = deletion_rules("Enabled", "Enabled");
    metadata.versioning.as_mut().unwrap().excluded_prefixes.push(ExcludedPrefix { prefix: "current/".into() });
    metadata.object_lock_retention = Some(Retention { lock_enabled: true, ..Default::default() });
    let stored = ObjectInfo {
        bucket: "bucket".into(), name: "current/report".into(), version_id: NULL_VERSION_ID.into(),
        ..Default::default()
    };
    let (request, objects, notifier) = request_configured(
        &[("current/report", None)], false,
        ScriptedObjects { object: Some(stored.clone()), written: stored, ..Default::default() },
        ScriptPolicy::default(), metadata,
    );
    let state = Prepared::of(&request.extensions).state;
    install_delete_target(state);
    let mut cleanup = archive_cleanup_queue(state, objects.clone());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let deleted = output.deleted.unwrap();
    assert_eq!(deleted[0].key.as_deref(), Some("current/report"));
    assert!(deleted[0].delete_marker.is_none());
    assert_eq!(objects.asked(), ["delete_object bucket current/report"]);
    assert!(objects.single_deletes.lock()[0].refuse_locked_overwrite);
    let decisions = objects.delete_replication.lock();
    let [decision] = decisions.as_slice() else { panic!("expected one decision for deleting the null version") };
    assert!(!decision.replicate_any());
    assert!(cleanup.try_recv().is_err());
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE)]);
}

#[tokio::test]
async fn a_preexisting_suspension_on_a_locked_bucket_reports_the_created_null_marker() {
    let metadata = ScriptMetadata {
        versioning: Some(Versioning { status: "Suspended".into(), ..Default::default() }),
        object_lock_retention: Some(Retention { lock_enabled: true, ..Default::default() }),
        ..Default::default()
    };
    let mut stored = ObjectInfo { bucket: "bucket".into(), name: "report".into(), version_id: NULL_VERSION_ID.into(), ..Default::default() };
    let marker = ObjectInfo {
        delete_marker: true,
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..stored.clone()
    };
    stored.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    stored.transitioned_object.tier = "COLD".into();
    stored.transitioned_object.name = "archived-null-version".into();
    stored.transitioned_object.version_id = "archive-revision".into();
    let (request, objects, notifier) = request_configured(
        &[("report", None)], false,
        ScriptedObjects { object: Some(stored), written: marker, ..Default::default() },
        ScriptPolicy::default(), metadata,
    );
    let state = Prepared::of(&request.extensions).state;
    let mut cleanup = archive_cleanup_queue(state, objects.clone());

    let output = Adapter.delete_objects(request).await.unwrap().output;

    assert!(output.errors.is_none());
    let entries = output.deleted.unwrap();
    assert_eq!(entries[0].delete_marker, Some(true));
    assert_eq!(entries[0].delete_marker_version_id.as_deref(), Some(NULL_VERSION_ID));
    assert_eq!(objects.asked(), ["delete_object bucket report"]);
    assert!(objects.single_deletes.lock()[0].version_suspended);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_REMOVED_DELETE_MARKER_CREATED)]);
    let job = cleanup.try_recv().unwrap().unwrap();
    let entry = job.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!(entry.remote_object, "archived-null-version");
    assert_eq!(entry.remote_version_id, "archive-revision");
    assert!(cleanup.try_recv().is_err());
}
