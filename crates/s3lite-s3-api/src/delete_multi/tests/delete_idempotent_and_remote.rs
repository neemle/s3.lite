use super::*;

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
