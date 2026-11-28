use crate::cmd::{
    AppState, BucketVersioningQueries, DeleteAllError, DeleteAllResult, apply_expiry_on_non_transitioned_objects,
    apply_expiry_on_transitioned_object, delete_object_versions, new_lifecycle_sys_over,
};
use crate::ilm_ports::IlmSlots;
use crate::ilm_events_tests::IlmEvents;
use crate::ilm_objects_tests::IlmObjects;
use crate::internal::event;
use s3lite_bucket_rules::internal::bucket::{lifecycle, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{InsufficientReadQuorum, ObjectInfo, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::ilm::{LC_EVENT_SRC_SCANNER, LcAuditEvent, new_lifecycle_audit_event};
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::sync::Arc;

pub(crate) const KEY: &str = "reports/old.csv";
pub(crate) const REVISION: &str = "11111111-1111-4111-8111-111111111111";

pub(crate) struct Versioning(pub(crate) versioning::Versioning);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool { self.0.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.0.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.0.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.0.prefix_suspended(prefix) }
    async fn get_value(&self, _: &str) -> anyhow::Result<versioning::Versioning> { Ok(self.0.clone()) }
}

pub(crate) fn app(status: &str) -> (&'static AppState, Arc<IlmEvents>) {
    let app = Box::leak(Box::new(AppState::new()));
    let metadata = new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports());
    app.ilm.set_lifecycle_sys(metadata.into());
    let versioning = versioning::Versioning { status: status.into(), ..Default::default() };
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning))));
    let events = IlmEvents::install(app);
    (app, events)
}

pub(crate) fn object() -> ObjectInfo {
    ObjectInfo {
        bucket: "archive".into(), name: KEY.into(), version_id: REVISION.into(),
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), size: 23,
        e_tag: "d41d8cd98f00b204e9800998ecf8427e".into(), ..Default::default()
    }
}

pub(crate) fn tiered() -> ObjectInfo {
    let mut object = object();
    object.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    object.transitioned_object.tier = "COLD".into();
    object.transitioned_object.name = "remote-reports/13".into();
    object.transitioned_object.version_id = "remote-version".into();
    object
}

fn audit(action: lifecycle::Action) -> LcAuditEvent {
    new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, lifecycle::Event { action, ..Default::default() })
}

#[tokio::test]
async fn expiring_a_remote_version_uses_the_tuple_from_its_durable_metadata() {
    use crate::ownership_pools_tests::OwnershipPools;
    let (app, events) = app(versioning::ENABLED);
    let pools = Arc::new(OwnershipPools::default());
    let storage = Arc::new(IlmObjects::default());
    app.infra.pools.svc_set(Some(pools.clone()));
    let ctx = Ctx::background();
    let action = lifecycle::DELETE_VERSION_ACTION;
    storage.delete_replies.lock().unwrap().push_back(Ok(ObjectInfo::default()));
    assert!(apply_expiry_on_transitioned_object(app, &ctx, storage.clone(), tiered(), audit(action)).await);
    pools.replies.lock().unwrap().push_back(Err(anyhow::anyhow!("tier temporarily offline")));
    assert!(apply_expiry_on_transitioned_object(app, &ctx, storage, tiered(), audit(action)).await);
    let deleted = pools.deleted.lock().unwrap();
    let (bucket, key, tuple) = &deleted[0];
    assert_eq!((bucket.as_str(), key.as_str()), ("archive", KEY));
    assert_eq!((tuple.tier.as_str(), tuple.object.as_str(), tuple.version_id.as_str()),
        ("COLD", "remote-reports/13", "remote-version"));
    let delivered = events.0.lock().unwrap();
    assert_eq!(delivered[0].object.version_id, REVISION);
}

#[tokio::test]
async fn expiry_removes_the_selected_version_and_emits_its_notification() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    let source = object();
    storage.delete_replies.lock().unwrap().push_back(Ok(source.clone()));
    let removed = apply_expiry_on_non_transitioned_objects(
        app, &Ctx::background(), storage.clone(), source, audit(lifecycle::DELETE_VERSION_ACTION),
    ).await;
    assert!(removed);
    let requests = storage.deletes.lock().unwrap();
    let (bucket, key, options) = &requests[0];
    assert_eq!((bucket.as_str(), key.as_str(), options.version_id.as_str()), ("archive", KEY, REVISION));
    assert!(options.expiration.expire && options.versioned);
    let delivered = events.0.lock().unwrap();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].event_name, event::OBJECT_REMOVED_DELETE);
    assert_eq!(delivered[0].object.version_id, REVISION);
}

#[tokio::test]
async fn a_completed_purge_sends_one_notification_with_the_last_removed_version() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    *storage.purge.lock().unwrap() = DeleteAllResult {
        latest: object(), removed: 2, started: true, complete: true, ..Default::default()
    };
    storage.delete_replies.lock().unwrap().extend([Ok(ObjectInfo::default()), Ok(object())]);
    let ctx = Ctx::background();
    for action in [lifecycle::DELETE_ALL_VERSIONS_ACTION, lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION] {
        assert!(apply_expiry_on_non_transitioned_objects(app, &ctx, storage.clone(), object(), audit(action)).await);
    }
    let requests = storage.deletes.lock().unwrap();
    assert!(requests.iter().all(|(_, _, options)| options.delete_all_versions && options.expiration.expire));
    let received = events.0.lock().unwrap();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].event_name, event::OBJECT_REMOVED_DELETE_ALL_VERSIONS);
    assert_eq!(received[1].event_name, event::ILM_DEL_MARKER_EXPIRATION_DELETE);
    assert!(received.iter().all(|args| args.object.version_id == REVISION));
}

#[tokio::test]
async fn an_empty_a_partial_and_a_refused_purge_do_not_announce_a_removed_key() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    let ctx = Ctx::background();
    let action = lifecycle::DELETE_ALL_VERSIONS_ACTION;
    assert!(!apply_expiry_on_non_transitioned_objects(app, &ctx, storage.clone(), object(), audit(action)).await);

    *storage.purge.lock().unwrap() = DeleteAllResult {
        latest: object(), removed: 2, started: true, ..Default::default()
    };
    storage.delete_replies.lock().unwrap().extend([
        Err(DeleteAllError::DeleteAllBudget.into()), Err(InsufficientReadQuorum::default().into()),
    ]);
    for _ in 0..2 {
        assert!(!apply_expiry_on_non_transitioned_objects(app, &ctx, storage.clone(), object(), audit(action)).await);
    }

    *storage.purge.lock().unwrap() = DeleteAllResult::default();
    storage.delete_replies.lock().unwrap().push_back(Err(DeleteAllError::DeleteAllTiered.into()));
    assert!(!apply_expiry_on_non_transitioned_objects(app, &ctx, storage.clone(), object(), audit(action)).await);
    assert!(events.0.lock().unwrap().is_empty());
    let counters = app.ilm.ilm_incomplete.snapshot();
    assert_eq!((counters["budget"], counters["history_unavailable"], counters["tier_unsupported"]), (1, 1, 1));
}

#[tokio::test]
async fn a_vanished_hot_version_does_not_increase_incomplete_expiry_counters() {
    let (app, events) = app(versioning::SUSPENDED);
    let storage = Arc::new(IlmObjects::default());
    storage.delete_replies.lock().unwrap().push_back(Err(VersionNotFound::default().into()));
    let removed = apply_expiry_on_non_transitioned_objects(
        app, &Ctx::background(), storage.clone(), object(), audit(lifecycle::DELETE_VERSION_ACTION),
    ).await;
    assert!(!removed);
    assert!(events.0.lock().unwrap().is_empty());
    assert!(app.ilm.ilm_incomplete.snapshot().values().all(|count| *count == 0));
    let requests = storage.deletes.lock().unwrap();
    assert!(requests[0].2.version_suspended && !requests[0].2.versioned);
}

#[tokio::test]
async fn batch_expiry_announces_gone_versions_and_reports_unavailable_history() {
    let (app, events) = app(versioning::SUSPENDED);
    let storage = Arc::new(IlmObjects::default());
    storage.batch_errors.lock().unwrap().extend([
        None, Some(ObjectNotFound::default().into()), Some(VersionNotFound::default().into()),
        Some(InsufficientReadQuorum::default().into()),
    ]);
    let targets = (0..4).map(|index| ObjectToDelete {
        object_v: ObjectV {
            object_name: format!("reports/{index}"), version_id: REVISION.into(), ..Default::default()
        },
        ..Default::default()
    }).collect::<Vec<_>>();
    let action = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    delete_object_versions(app, &*storage, "archive", targets, &vec![action; 4]).await;
    let batches = storage.batches.lock().unwrap();
    assert_eq!((batches[0].0.as_str(), batches[0].1.len()), ("archive", 4));
    assert!(batches[0].2.expiration.expire && batches[0].2.version_suspended);
    assert!(!batches[0].2.prefix_enabled_fn.as_ref().unwrap()(KEY));
    let received = events.0.lock().unwrap();
    assert_eq!(received.iter().map(|event| event.object.name.as_str()).collect::<Vec<_>>(),
        ["reports/0", "reports/1", "reports/2"]);
    assert!(received[0].resp_elements.is_empty());
    assert!(received[1].resp_elements["error"].contains("reports/1"));
    assert_eq!(app.ilm.ilm_incomplete.snapshot()["history_unavailable"], 1);
}

#[tokio::test]
async fn clearing_a_restored_copy_targets_the_exact_version_and_never_sends_a_removal() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    let source = tiered();
    let null = ObjectInfo { version_id: String::new(), ..source.clone() };
    let ctx = Ctx::background();
    let action = lifecycle::DELETE_RESTORED_ACTION;
    assert!(apply_expiry_on_transitioned_object(app, &ctx, storage.clone(), null, audit(action)).await);
    storage.delete_replies.lock().unwrap().push_back(Err(InsufficientReadQuorum::default().into()));
    assert!(!apply_expiry_on_transitioned_object(app, &ctx, storage.clone(), source, audit(action)).await);
    let requests = storage.deletes.lock().unwrap();
    let versions: Vec<_> = requests.iter().map(|(_, _, options)| options.version_id.as_str()).collect();
    assert_eq!(versions, ["null", REVISION]);
    assert!(requests.iter().all(|(_, _, options)| options.transition.expire_restored));
    assert!(events.0.lock().unwrap().is_empty());
    assert_eq!(app.ilm.ilm_incomplete.snapshot()["history_unavailable"], 1);
}

#[tokio::test]
async fn a_marker_only_expiry_keeps_the_remote_version_and_sends_a_marker_notification() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    storage.delete_replies.lock().unwrap().push_back(Ok(ObjectInfo {
        delete_marker: true, version_id: "22222222-2222-4222-8222-222222222222".into(), ..Default::default()
    }));
    let expired = apply_expiry_on_transitioned_object(
        app, &Ctx::background(), storage.clone(), tiered(), audit(lifecycle::DELETE_ACTION),
    ).await;
    assert!(expired);
    assert!(storage.deletes.lock().unwrap()[0].2.version_id.is_empty());
    let received = events.0.lock().unwrap();
    assert_eq!(received[0].event_name, event::OBJECT_REMOVED_DELETE_MARKER_CREATED);
    assert!(received[0].object.delete_marker);
}

#[tokio::test]
async fn a_transitioned_version_loses_its_hot_name_when_remote_ownership_is_unavailable() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    let expired = apply_expiry_on_transitioned_object(
        app, &Ctx::background(), storage.clone(), tiered(), audit(lifecycle::DELETE_VERSION_ACTION),
    ).await;
    assert!(expired);
    let requests = storage.deletes.lock().unwrap();
    assert_eq!(requests[0].2.version_id, REVISION);
    assert!(requests[0].2.expiration.expire);
    assert!(events.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn expiring_latest_tiered_data_in_a_suspended_bucket_treats_the_null_revision_differently() {
    use crate::ownership_pools_tests::OwnershipPools;
    let (app, _) = app(versioning::SUSPENDED);
    let pools = Arc::new(OwnershipPools::default());
    let storage = Arc::new(IlmObjects::default());
    app.infra.pools.svc_set(Some(pools.clone()));
    let ctx = Ctx::background();
    let action = lifecycle::DELETE_ACTION;
    assert!(apply_expiry_on_transitioned_object(app, &ctx, storage.clone(), tiered(), audit(action)).await);
    assert!(pools.deleted.lock().unwrap().is_empty());

    for revision in ["null", ""] {
        let null_version = ObjectInfo { version_id: revision.into(), ..tiered() };
        assert!(apply_expiry_on_transitioned_object(app, &ctx, storage.clone(), null_version, audit(action)).await);
    }
    assert_eq!(pools.deleted.lock().unwrap().len(), 2);
    assert!(storage.deletes.lock().unwrap().iter().all(|(_, _, options)| options.version_id.is_empty()));
}

#[tokio::test]
async fn latest_expiry_in_a_versioned_bucket_asks_for_a_marker_at_the_key() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    let marker = ObjectInfo { delete_marker: true, ..object() };
    storage.delete_replies.lock().unwrap().push_back(Ok(marker));
    assert!(apply_expiry_on_non_transitioned_objects(
        app, &Ctx::background(), storage.clone(), object(), audit(lifecycle::DELETE_ACTION),
    ).await);
    let requests = storage.deletes.lock().unwrap();
    assert!(requests[0].2.expiration.expire && requests[0].2.versioned);
    assert!(requests[0].2.version_id.is_empty());
    assert_eq!(events.0.lock().unwrap()[0].event_name, event::OBJECT_REMOVED_DELETE_MARKER_CREATED);
}
