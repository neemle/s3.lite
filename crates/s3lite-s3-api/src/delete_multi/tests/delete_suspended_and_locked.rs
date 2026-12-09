use super::*;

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
