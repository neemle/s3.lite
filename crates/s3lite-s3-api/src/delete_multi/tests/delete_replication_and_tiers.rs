use super::*;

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

pub(super) fn deletion_rules(markers: &str, versions: &str) -> ScriptMetadata {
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

pub(super) fn install_delete_target(state: &'static s3lite_services::cmd::AppState) {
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
