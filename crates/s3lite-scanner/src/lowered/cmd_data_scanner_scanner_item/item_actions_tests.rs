use super::*;
use crate::cmd::{AppState, new_expiry_state, new_transition_state};
use crate::scanner_buckets_tests::ScannerBuckets;
use crate::scanner_events_tests::ScannerEvents;
use crate::scanner_objects_tests::ScannerObjects;
use s3lite_time::Timestamp;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

fn versions(latest: ObjectInfo, older: ObjectInfo, unversioned: bool) -> VersionEvents {
    let versions = vec![latest, older];
    VersionEvents {
        options: versions.iter().map(ObjectInfo::to_lifecycle_opts).collect(),
        versions, unversioned, to_delete: Vec::new(), noncurrent_events: Vec::new(),
        cumulative_size: 0, remaining_versions: 2,
    }
}

fn object(size: i64) -> ObjectInfo {
    ObjectInfo {
        bucket: "bucket".into(), name: "doc".into(), size,
        version_id: uuid::Uuid::new_v4().to_string(),
        is_latest: true,
        num_versions: 1,
        mod_time: Timestamp(Timestamp::now().0 - chrono::Duration::days(10)),
        ..Default::default()
    }
}

fn damaged_object() -> ObjectInfo {
    let mut damaged = object(41);
    damaged.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "s2".into());
    damaged.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "bad".into());
    damaged
}

fn item() -> ScannerItem {
    ScannerItem { bucket: "bucket".into(), prefix: "photos".into(), object_name: "doc".into(), ..Default::default() }
}

fn actions<'a>(item: &'a ScannerItem, ctx: &'a Ctx, store: Arc<ScannerObjects>, summary: &'a mut SizeSummary)
    -> ItemActions<'a> {
    let app = Box::leak(Box::new(AppState::new()));
    ScannerBuckets::install(app, false, false);
    ItemActions {
        item, svc: ScannerService::of(app), ctx, obj_api: store, versions: Vec::new(),
        retention: lock::Retention::default(), summary,
        accounting: Arc::new(|_, size, _, summary| summary.total_size += size),
    }
}

#[tokio::test]
async fn usage_without_a_policy_counts_readable_versions_and_skips_corrupt_metadata() {
    let item = item();
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, store.clone(), &mut summary);
    scan.versions = vec![object(31), damaged_object()];
    scan.apply().await;
    assert_eq!(summary.total_size, 31);
    assert!(store.heals.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_usage_is_reported_for_an_empty_object_or_unavailable_bucket_configuration() {
    let item = item();
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let mut summary = SizeSummary::default();
    actions(&item, &ctx, store.clone(), &mut summary).apply().await;
    let mut scan = actions(&item, &ctx, store, &mut summary);
    ScannerBuckets::install(scan.svc.app, true, false);
    scan.versions = vec![object(31)];
    scan.apply().await;
    assert_eq!(summary.total_size, 0);
}

#[tokio::test]
async fn selected_versions_use_healed_size_and_check_abandoned_parts() {
    let mut item = item();
    item.heal.enabled = true;
    item.heal.bitrot = true;
    item.debug = true;
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let mut summary = SizeSummary::default();
    store.heal_replies.lock().unwrap().push_back((admin_types::HealResultItem {
        object_size: 29, ..Default::default()
    }, None));
    let mut scan = actions(&item, &ctx, store.clone(), &mut summary);
    let old = object(31);
    assert_eq!(scan.heal_actions(&old, 31).await, 29);
    *store.abandoned_error.lock().unwrap() = true;
    let null_version = ObjectInfo { version_id: String::new(), ..object(31) };
    assert_eq!(scan.heal_actions(&null_version, 31).await, 0);
    assert_eq!(*store.abandoned_checks.lock().unwrap(), ["photos/doc", "photos/doc"]);
    assert_eq!(*store.heals.lock().unwrap(), [
        ("photos/doc".into(), old.version_id, admin_types::HEAL_DEEP_SCAN),
        ("photos/doc".into(), String::new(), admin_types::HEAL_DEEP_SCAN),
    ]);
}

#[tokio::test]
async fn a_sampled_object_in_a_normal_scan_heals_without_debug_logging() {
    let mut item = item();
    item.heal.enabled = true;
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let mut summary = SizeSummary::default();
    store.heal_replies.lock().unwrap().push_back((admin_types::HealResultItem {
        object_size: 23, ..Default::default()
    }, None));
    let version = object(23);
    let mut scan = actions(&item, &ctx, store.clone(), &mut summary);
    scan.versions = vec![version.clone()];
    scan.apply().await;
    assert_eq!(summary.total_size, 23);
    let expected = ("photos/doc".into(), version.version_id, admin_types::HEAL_NORMAL_SCAN);
    assert_eq!(*store.heals.lock().unwrap(), [expected]);
}

#[tokio::test]
async fn lifecycle_expiry_removes_an_unversioned_object_from_accounting() {
    let mut item = item();
    let xml = b"<LifecycleConfiguration><Rule><Status>Enabled</Status><Filter><Prefix></Prefix></Filter>\
        <Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";
    item.life_cycle = Some(Arc::new(lifecycle::parse_lifecycle_config(&xml[..]).unwrap()));
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let mut queued = expiry_queue(&scan);
    scan.versions = vec![ObjectInfo { version_id: String::new(), ..object(31) }];
    scan.apply().await;
    assert!(queued.try_recv().unwrap().is_some());
    assert_eq!(summary.total_size, 0);
}

fn expiry_queue(scan: &ItemActions<'_>) -> tokio::sync::mpsc::Receiver<s3lite_ilm::ExpiryOpMsg> {
    let expiry = new_expiry_state(scan.ctx.clone(), scan.obj_api.clone(), 0, scan.svc.app);
    let (send, receive) = tokio::sync::mpsc::channel(8);
    *expiry.workers.write() = Some(Arc::new(vec![send]));
    scan.svc.app.ilm.set_expiry_state(expiry);
    receive
}

#[tokio::test]
async fn an_expired_noncurrent_version_is_queued_once_for_its_key() {
    let mut item = item();
    let xml = b"<LifecycleConfiguration><Rule><Status>Enabled</Status><Filter><Prefix></Prefix></Filter>\
        <NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>\
        </Rule></LifecycleConfiguration>";
    item.life_cycle = Some(Arc::new(lifecycle::parse_lifecycle_config(&xml[..]).unwrap()));
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    ScannerBuckets::install(scan.svc.app, false, true);
    let latest = ObjectInfo { num_versions: 2, ..object(31) };
    let older = ObjectInfo {
        num_versions: 2, is_latest: false, successor_mod_time: latest.mod_time,
        mod_time: Timestamp(latest.mod_time.0 - chrono::Duration::days(1)), ..object(19)
    };
    let mut queued = expiry_queue(&scan);
    scan.versions = vec![latest.clone(), older.clone()];
    let app = scan.svc.app;
    scan.apply().await;
    assert_eq!(summary.total_size, 31);
    assert!(queued.try_recv().unwrap().is_some());
    assert!(queued.try_recv().is_err());

    app.ilm.expiry_state.svc_set(None);
    let mut without_workers = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    without_workers.svc = ScannerService::of(app);
    without_workers.versions = vec![latest, older];
    without_workers.apply().await;
    assert_eq!(summary.total_size, 62);
}

#[tokio::test]
async fn delete_all_queues_a_single_expiry_and_keeps_accounting_the_key_until_work_completes() {
    let mut item = item();
    let xml = b"<LifecycleConfiguration><Rule><Status>Enabled</Status><Filter><Prefix></Prefix></Filter>\
        <Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>\
        </Rule></LifecycleConfiguration>";
    item.life_cycle = Some(Arc::new(lifecycle::parse_lifecycle_config(&xml[..]).unwrap()));
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    ScannerBuckets::install(scan.svc.app, false, true);
    let latest = ObjectInfo { num_versions: 2, ..object(31) };
    let older = ObjectInfo { num_versions: 2, is_latest: false, ..object(19) };
    let mut queued = expiry_queue(&scan);
    scan.versions = vec![latest, older];
    scan.apply().await;
    assert_eq!(summary.total_size, 50);
    assert!(queued.try_recv().unwrap().is_some());
    assert!(queued.try_recv().is_err());
}

#[tokio::test]
async fn a_versioned_expiration_still_accounts_for_the_object_and_noncurrent_expiry_queues_the_version() {
    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let mut run = versions(object(31), ObjectInfo { is_latest: false, ..object(20) }, false);
    let latest = lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() };
    let older = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    assert!(scan.apply_event(&mut run, 0, &latest).await);
    assert!(scan.apply_event(&mut run, 1, &older).await);
    assert_eq!((run.remaining_versions, run.cumulative_size), (1, 31));
    assert_eq!(run.to_delete[0].object_v.version_id, run.versions[1].version_id);
    assert_eq!(run.noncurrent_events[0].action, lifecycle::DELETE_VERSION_ACTION);
    assert_eq!(summary.total_size, 31);
}

#[tokio::test]
async fn an_expired_restore_keeps_its_version_accounted_for() {
    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let mut restored = object(31);
    restored.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    restored.transitioned_object.tier = "ARCHIVE".into();
    restored.transitioned_object.name = "remote-key".into();
    restored.restore_expires = Timestamp(Timestamp::now().0 - chrono::Duration::days(1));
    let mut run = versions(restored, object(11), true);
    let event = lifecycle::Event { action: lifecycle::DELETE_RESTORED_ACTION, ..Default::default() };
    assert!(scan.apply_event(&mut run, 0, &event).await);
    assert_eq!((run.remaining_versions, run.cumulative_size), (2, 31));
    assert_eq!(summary.total_size, 31);
}

#[tokio::test]
async fn an_object_transitions_to_the_requested_tier_and_still_counts_its_size() {
    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let transition = new_transition_state(ctx.clone(), scan.svc.app);
    scan.svc.app.ilm.set_transition_state(transition.clone());
    let mut run = versions(object(31), object(11), false);
    let event = lifecycle::Event {
        action: lifecycle::TRANSITION_ACTION, storage_class: "ARCHIVE".into(), ..Default::default()
    };
    assert!(scan.apply_event(&mut run, 0, &event).await);
    let work = transition.transition_ch_rx.try_lock().unwrap().try_recv().unwrap();
    assert_eq!(work.obj_info.version_id, run.versions[0].version_id);
    assert_eq!(work.event.storage_class, "ARCHIVE");
    assert_eq!(summary.total_size, 31);
}

#[tokio::test]
async fn delete_all_accounts_the_versions_but_retains_the_key_if_one_version_is_remote() {
    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let event = lifecycle::Event { action: lifecycle::DELETE_ALL_VERSIONS_ACTION, ..Default::default() };
    let mut older = ObjectInfo { is_latest: false, ..object(11) };
    older.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    older.transitioned_object.tier = "ARCHIVE".into();
    older.transitioned_object.name = "remote-key".into();
    let mut retained = versions(object(31), older, false);
    assert!(!scan.apply_event(&mut retained, 0, &event).await);
    assert_eq!((retained.remaining_versions, retained.cumulative_size), (2, 42));
    assert_eq!(scan.summary.total_size, 42);

    let mut queued = versions(object(31), object(11), false);
    assert!(!scan.apply_event(&mut queued, 0, &event).await);
    assert_eq!((queued.remaining_versions, queued.cumulative_size), (0, 0));
    assert_eq!(summary.total_size, 84);
}

#[tokio::test]
async fn a_transitioned_latest_version_uses_the_tiered_expiry_path() {
    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    let mut remote = object(31);
    remote.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    remote.transitioned_object.tier = "ARCHIVE".into();
    remote.transitioned_object.name = "remote-key".into();
    let mut run = versions(remote, object(11), false);
    let event = lifecycle::Event { action: lifecycle::DELETE_ALL_VERSIONS_ACTION, ..Default::default() };
    let mut queued = expiry_queue(&scan);
    assert!(!scan.apply_event(&mut run, 0, &event).await);
    assert_eq!(run.remaining_versions, 0);
    assert!(queued.try_recv().unwrap().is_some());
}

#[tokio::test]
async fn a_version_without_a_lifecycle_action_still_checks_healing_and_uses_its_available_size() {
    let mut item = item();
    item.debug = true;
    item.heal.enabled = true;
    let ctx = Ctx::background();
    let store = Arc::new(ScannerObjects::default());
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, store.clone(), &mut summary);
    let mut run = versions(damaged_object(), object(17), false);
    let none = lifecycle::Event { action: lifecycle::NONE_ACTION, ..Default::default() };
    assert!(scan.apply_event(&mut run, 0, &none).await);
    assert_eq!(scan.summary.total_size, 0);
    assert_eq!(store.heals.lock().unwrap()[0].2, admin_types::HEAL_NORMAL_SCAN);
    assert_eq!(scan.actual_size_of(&run.versions[1]), 17);
}

#[tokio::test]
async fn excess_live_versions_publish_the_counts_and_size_of_the_object() {
    use std::sync::atomic::Ordering;
    use crate::internal::event;

    let item = item();
    let ctx = Ctx::background();
    let mut summary = SizeSummary::default();
    let mut scan = actions(&item, &ctx, Arc::new(ScannerObjects::default()), &mut summary);
    scan.svc.scanner.scanner_excess_object_versions.store(2, Ordering::SeqCst);
    scan.svc.scanner.scanner_excess_object_versions_total_size.store(50, Ordering::SeqCst);
    let events = ScannerEvents::install(scan.svc.app);
    scan.versions = vec![
        ObjectInfo { num_versions: 2, ..object(31) },
        ObjectInfo { num_versions: 2, is_latest: false, ..object(19) },
    ];
    scan.apply().await;
    let received = events.0.lock().unwrap();
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].event_name, event::OBJECT_MANY_VERSIONS);
    assert_eq!(received[0].resp_elements["x-s3lite-versions"], "2");
    assert_eq!(received[1].event_name, event::OBJECT_LARGE_VERSIONS);
    assert_eq!(received[1].resp_elements["x-s3lite-versions-size"], "50");
    assert!(received.iter().all(|entry| entry.object.name == "photos/doc"));
}
