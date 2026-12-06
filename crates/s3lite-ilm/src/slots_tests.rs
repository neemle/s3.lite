//! The slots of the lifecycle services: a slot that holds a service of another type panics when the concrete one is asked for.
use crate::{
    AppState, ExpiryFigures, ExpiryStateHandle, ExpiryStats, IlmSlots, LastDayTierStats,
    TransitionState, TransitionStateHandle, new_transition_state, validate_transition_tier,
};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, LC_EVENT_SRC_S3_COPY_OBJECT,
    LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use tokio::sync::{Mutex, mpsc};

/// An expiry state that is not the one of the lifecycle crate.
struct Foreign;

s3lite_service_core::impl_hub_any!(Foreign);

impl ExpiryStateHandle for Foreign {
    fn figures(&self) -> ExpiryFigures {
        ExpiryFigures::default()
    }
    fn set_worker_count(self: Arc<Self>, _worker_count: i32) {}
}

#[test]
fn a_slot_that_holds_another_service_panics_when_the_concrete_one_is_asked_for() {
    let app = AppState::new();
    app.ilm.expiry_state.svc_set(Some(Arc::new(Foreign)));
    let payload = catch_unwind(AssertUnwindSafe(|| app.ilm.expiry_state_now())).err().expect("another type");
    let text = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|text| text.to_string())).unwrap_or_default();
    assert!(text.contains("the slot holds another type"), "{text}");
}

#[test]
fn an_expiry_with_no_expiry_state_to_queue_it_is_not_queued_anywhere() {
    let app = AppState::new();
    let event = s3lite_bucket_rules::internal::bucket::lifecycle::Event { action: s3lite_bucket_rules::internal::bucket::lifecycle::DELETE_ACTION, ..Default::default() };
    crate::apply_expiry_rule(&app.ilm, event, crate::LC_EVENT_SRC_SCANNER, s3lite_types::cmd::ObjectInfo::default());
    assert!(app.ilm.expiry_state_now().is_none());
}

fn single_slot_transition_queue(ctx: Ctx) -> Arc<TransitionState> {
    let app = Box::leak(Box::new(AppState::new()));
    let mut state = new_transition_state(ctx, app);
    let inner = Arc::get_mut(&mut state).unwrap();
    let (sender, receiver) = mpsc::channel(1);
    inner.transition_ch = sender;
    inner.transition_ch_rx = Arc::new(Mutex::new(receiver));
    state
}

#[test]
fn a_full_transition_queue_preserves_the_waiting_task_and_counts_incoming_requests() {
    let state = single_slot_transition_queue(Ctx::background());
    let object = ObjectInfo {
        bucket: "archive".to_string(),
        name: "2026/report.csv".to_string(),
        version_id: "4b14562b-643b-4b43-9ef6-1bb0338adc9f".to_string(),
        ..Default::default()
    };
    let event = lifecycle::Event {
        action: lifecycle::TRANSITION_VERSION_ACTION,
        rule_id: "archive-noncurrent".to_string(),
        storage_class: "COLD".to_string(),
        ..Default::default()
    };

    assert_eq!(state.pending_tasks(), 0);
    state.queue_transition_task(object.clone(), event.clone(), LC_EVENT_SRC_SCANNER);
    state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), LC_EVENT_SRC_SCANNER);
    assert_eq!(state.missed_immediate_tasks(), 0);
    for (index, source) in [
        LC_EVENT_SRC_S3_PUT_OBJECT,
        LC_EVENT_SRC_S3_COPY_OBJECT,
        LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD,
    ]
    .into_iter()
    .enumerate()
    {
        state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), source);
        assert_eq!(state.missed_immediate_tasks(), index as i64 + 1);
    }

    assert_eq!(state.pending_tasks(), 1);
    let task = state.transition_ch_rx.try_lock().unwrap().try_recv().unwrap();
    assert_eq!(task.obj_info.bucket, object.bucket);
    assert_eq!(task.obj_info.name, object.name);
    assert_eq!(task.obj_info.version_id, object.version_id);
    assert_eq!(task.event.action, event.action);
    assert_eq!(task.event.rule_id, event.rule_id);
    assert_eq!(task.event.storage_class, event.storage_class);
    assert_eq!(task.src, LC_EVENT_SRC_SCANNER);
    assert_eq!(state.pending_tasks(), 0);

    state.queue_transition_task(object, event, LC_EVENT_SRC_S3_PUT_OBJECT);
    assert_eq!(state.pending_tasks(), 1);
    assert_eq!(state.active_tasks(), 0);
    assert_eq!(state.missed_immediate_tasks(), 3);
}

#[test]
fn a_closed_transition_queue_counts_incoming_requests_until_canceled() {
    let ctx = Ctx::background();
    let state = single_slot_transition_queue(ctx.clone());
    state.transition_ch_rx.try_lock().unwrap().close();

    state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), LC_EVENT_SRC_SCANNER);
    assert_eq!(state.missed_immediate_tasks(), 0);
    state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), LC_EVENT_SRC_S3_COPY_OBJECT);
    assert_eq!(state.missed_immediate_tasks(), 1);

    ctx.cancel();
    state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), LC_EVENT_SRC_S3_PUT_OBJECT);
    assert_eq!(state.missed_immediate_tasks(), 1);
    assert_eq!(state.pending_tasks(), 0);
}

#[test]
fn cancellation_keeps_an_open_transition_queue_empty() {
    let ctx = Ctx::background();
    let state = single_slot_transition_queue(ctx.clone());
    ctx.cancel();
    state.queue_transition_task(ObjectInfo::default(), lifecycle::Event::default(), LC_EVENT_SRC_S3_PUT_OBJECT);

    assert_eq!(state.pending_tasks(), 0);
    assert_eq!(state.missed_immediate_tasks(), 0);
    assert!(matches!(
        state.transition_ch_rx.try_lock().unwrap().try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
}

#[test]
fn an_installed_transition_queue_reports_figures_before_workers_start() {
    let app = Box::leak(Box::new(AppState::new()));
    assert!(app.ilm.transition_state_now().is_none());
    let state = new_transition_state(Ctx::background(), app);
    app.ilm.set_transition_state(state.clone());
    let installed = app.ilm.transition_state_now().unwrap();
    assert!(Arc::ptr_eq(&installed, &state));

    let port: Arc<dyn TransitionStateHandle> = installed;
    port.clone().set_worker_count(2);
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 0);
    assert!(state.kill_ch_rx.try_lock().unwrap().try_recv().is_err());
    assert_eq!(port.pending_tasks(), 0);
    assert_eq!(port.active_tasks(), 0);
    assert_eq!(port.missed_immediate_tasks(), 0);
}

struct TransitionMetricsOnly;

s3lite_service_core::impl_hub_any!(TransitionMetricsOnly);

impl TransitionStateHandle for TransitionMetricsOnly {
    fn pending_tasks(&self) -> usize { 2 }
    fn active_tasks(&self) -> i64 { 1 }
    fn missed_immediate_tasks(&self) -> i64 { 0 }
    fn set_worker_count(self: Arc<Self>, _: i32) {}
}

#[test]
fn a_metrics_handle_can_report_transitions_but_cannot_supply_a_concrete_worker() {
    let app = AppState::new();
    let slot = &app.ilm.transition_state;
    slot.svc_set(Some(Arc::new(TransitionMetricsOnly)));
    assert_eq!(slot.svc_get().unwrap().pending_tasks(), 2);

    let error = catch_unwind(AssertUnwindSafe(|| {
        let _ = app.ilm.transition_state_now();
    }))
    .expect_err("a transition worker requires a concrete TransitionState");
    assert_eq!(
        error.downcast_ref::<String>().unwrap(),
        &format!("the slot holds another type than {}", std::any::type_name::<TransitionState>()),
    );
    assert_eq!(slot.svc_get().unwrap().active_tasks(), 1);
}

#[test]
fn transition_stats_are_snapshotted_per_tier() {
    let state = single_slot_transition_queue(Ctx::background());
    let mut first = LastDayTierStats::default();
    first.updated_at = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    first.bins[2].total_size = 321;
    first.bins[2].num_versions = 3;
    let mut second = LastDayTierStats::default();
    second.bins[4].num_objects = 7;
    {
        let mut stats = state.last_day_stats.lock();
        stats.insert("COLD".to_string(), first.clone());
        stats.insert("ARCHIVE".to_string(), second);
    }

    let snapshot = state.get_daily_all_tier_stats();
    state.last_day_stats.lock().clear();
    assert!(state.get_daily_all_tier_stats().0.is_empty());
    assert_eq!(snapshot.0.len(), 2);
    assert_eq!(snapshot.0["COLD"].updated_at, first.updated_at);
    assert_eq!(snapshot.0["COLD"].bins[2].total_size, 321);
    assert_eq!(snapshot.0["COLD"].bins[2].num_versions, 3);
    assert_eq!(snapshot.0["ARCHIVE"].bins[4].num_objects, 7);
}

#[test]
fn expiry_metrics_keep_each_miss_reason_and_worker_count_separate() {
    let stats = ExpiryStats {
        missed_expiry_tasks: AtomicI64::new(7),
        missed_free_vers_tasks: AtomicI64::new(11),
        missed_tier_journal_tasks: AtomicI64::new(19),
        workers: AtomicI32::new(3),
    };
    assert_eq!(stats.missed_tasks(), 7);
    assert_eq!(stats.missed_free_vers_tasks(), 11);
    assert_eq!(stats.missed_tier_journal_tasks(), 19);
    assert_eq!(stats.num_workers(), 3);
}

#[tokio::test]
async fn rules_without_transition_classes_need_no_tier_manager() {
    let app = AppState::new();
    let mut expiration = lifecycle::Expiration::default();
    expiration.days = lifecycle::ExpirationDays(7);
    let config = lifecycle::Lifecycle {
        rules: vec![lifecycle::Rule {
            expiration,
            ..Default::default()
        }],
        ..Default::default()
    };
    validate_transition_tier(&app.tiers.tier_config_mgr, &config)
        .await
        .unwrap();
}

#[test]
fn expiry_outcomes_distinguish_absence_refusals_retryable_history_and_other_failures() {
    use crate::{DeleteAllError, LifecycleError, ilm_expiry_not_done, ilm_expiry_refused};
    use s3lite_types::cmd::{
        InsufficientReadQuorum, InsufficientWriteQuorum, ObjectLocked, ObjectNotFound, VersionNotFound,
    };

    assert_eq!(ilm_expiry_not_done(None), (String::new(), false));
    for error in [anyhow::Error::from(ObjectNotFound::default()), VersionNotFound::default().into()] {
        assert_eq!(ilm_expiry_not_done(Some(&error)), (String::new(), false));
    }

    let cases: [(anyhow::Error, &str, bool); 8] = [
        (DeleteAllError::DeleteAllTiered.into(), "tier_unsupported", true),
        (DeleteAllError::DeleteAllChanged.into(), "changed", true),
        (DeleteAllError::DeleteAllBudget.into(), "budget", false),
        (LifecycleError::LifecycleNotApplicable.into(), "not_applicable", true),
        (ObjectLocked::default().into(), "locked", true),
        (InsufficientReadQuorum::default().into(), "history_unavailable", false),
        (InsufficientWriteQuorum::default().into(), "history_unavailable", false),
        (anyhow::anyhow!("temporary storage failure"), "error", false),
    ];
    for (error, reason, refused) in cases {
        let error = error.context("expiry of archive/report");
        assert_eq!(ilm_expiry_not_done(Some(&error)), (reason.to_owned(), true), "{error:#}");
        assert_eq!(ilm_expiry_refused(reason), refused, "{reason}");
    }
    assert!(!ilm_expiry_refused(""));
}

#[test]
fn an_expiry_refusal_updates_its_counter_and_preserves_the_version_in_the_trace() {
    use crate::{DeleteAllError, ILM_EXPIRY, IlmExpiryReport, ilm_trace_adapter};
    use std::collections::HashMap;
    use s3lite_types::cmd::VersionNotFound;

    let app = AppState::new();
    let ctx = Ctx::background();
    let object = ObjectInfo {
        bucket: "archive".into(),
        name: "report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000003".into(),
        ..Default::default()
    };
    let captured = parking_lot::Mutex::new(Vec::new());
    let receiver = |event: &str, metadata: Option<HashMap<String, String>>, error: Option<&anyhow::Error>| {
        let error = error.unwrap();
        captured.lock().push((
            event.to_owned(),
            metadata.unwrap(),
            s3lite_errkit::has(error, &DeleteAllError::DeleteAllChanged),
        ));
    };
    let trace = ilm_trace_adapter(&receiver);
    let report = IlmExpiryReport {
        app: &app,
        ctx: &ctx,
        object: &object,
        event: lifecycle::Event { action: lifecycle::DELETE_ALL_VERSIONS_ACTION, ..Default::default() },
        source: LC_EVENT_SRC_SCANNER,
        log_id: "archive/report",
        trace_fn: &trace,
    };
    assert!(!report.report_not_done(&VersionNotFound::default().into()));
    assert!(captured.lock().is_empty());
    assert!(app.ilm.ilm_incomplete.snapshot().values().all(|count| *count == 0));

    assert!(report.report_not_done(&DeleteAllError::DeleteAllChanged.into()));
    let recorded = captured.lock();
    assert_eq!(recorded.len(), 1);
    let (event, metadata, typed) = &recorded[0];
    assert_eq!(event, ILM_EXPIRY);
    assert_eq!(metadata["version-id"], object.version_id);
    assert_eq!(metadata["result"], "refused");
    assert_eq!(metadata["reason"], "changed");
    assert!(*typed);
    let counters = app.ilm.ilm_incomplete.snapshot();
    assert_eq!(counters["changed"], 1);
    assert_eq!(counters.values().sum::<i64>(), 1);
}

#[test]
fn expiry_notifications_distinguish_creating_a_marker_from_removing_a_version() {
    use crate::ilm_expiry_event_name;
    use crate::internal::event::{OBJECT_REMOVED_DELETE, OBJECT_REMOVED_DELETE_MARKER_CREATED};

    let marker = ObjectInfo { delete_marker: true, version_id: "null".into(), ..Default::default() };
    let removed = ObjectInfo { version_id: "null".into(), ..Default::default() };
    assert_eq!(ilm_expiry_event_name("", &marker), OBJECT_REMOVED_DELETE_MARKER_CREATED);
    assert_eq!(ilm_expiry_event_name("null", &marker), OBJECT_REMOVED_DELETE);
    assert_eq!(ilm_expiry_event_name("", &removed), OBJECT_REMOVED_DELETE);
    assert_eq!(ilm_expiry_event_name("null", &removed), OBJECT_REMOVED_DELETE);
}

#[test]
fn version_expiry_waits_for_a_pending_purge_when_replication_applies_to_that_key() {
    use crate::version_expiry_blocked;
    use s3lite_bucket_rules::internal::bucket::{object::lock, replication};

    let ctx = Ctx::background();
    let retention = lock::Retention { lock_enabled: true, ..Default::default() };
    let config = br#"<ReplicationConfiguration><Rule><ID>archive</ID><Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>archive/</Prefix></Filter><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Destination><Bucket>arn:s3lite:replication::11111111-1111-4111-8111-111111111111:backup</Bucket></Destination></Rule></ReplicationConfiguration>"#;
    let config = replication::parse_config(&mut config.as_slice()).unwrap();
    let mut version = ObjectInfo { name: "archive/report".into(), ..Default::default() };
    assert!(version_expiry_blocked(&ctx, &retention, None, &version));
    version.version_id = "00000000-0000-0000-0000-000000000003".into();
    assert!(!version_expiry_blocked(&ctx, &retention, Some(&config), &version));
    version.version_purge_status = replication::VERSION_PURGE_PENDING.clone();
    assert!(!version_expiry_blocked(&ctx, &retention, None, &version));
    assert!(version_expiry_blocked(&ctx, &retention, Some(&config), &version));
    version.name = "current/report".into();
    assert!(!version_expiry_blocked(&ctx, &retention, Some(&config), &version));
}

#[test]
fn transition_dispatch_ignores_directory_entries_and_markers_and_preserves_the_real_task() {
    use crate::apply_transition_rule;

    let state = single_slot_transition_queue(Ctx::background());
    let event = lifecycle::Event {
        action: lifecycle::TRANSITION_VERSION_ACTION,
        storage_class: "COLD".into(),
        rule_id: "archive-old".into(),
        ..Default::default()
    };
    let object = ObjectInfo {
        bucket: "archive".into(),
        name: "report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000002".into(),
        ..Default::default()
    };
    assert!(apply_transition_rule(&state.app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, object.clone()));
    assert_eq!(state.pending_tasks(), 0);
    state.app.ilm.set_transition_state(state.clone());

    let directory = ObjectInfo { is_dir: true, ..object.clone() };
    let marker = ObjectInfo { delete_marker: true, ..object.clone() };
    for ineligible in [directory, marker] {
        assert!(!apply_transition_rule(&state.app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, ineligible));
        assert_eq!(state.pending_tasks(), 0);
    }
    assert!(apply_transition_rule(&state.app.ilm, event, LC_EVENT_SRC_SCANNER, object));
    let task = state.transition_ch_rx.try_lock().unwrap().try_recv().unwrap();
    assert_eq!(task.obj_info.name, "report.csv");
    assert_eq!(task.obj_info.version_id, "00000000-0000-0000-0000-000000000002");
    assert_eq!(task.event.rule_id, "archive-old");
    assert_eq!(task.event.storage_class, "COLD");
    assert_eq!(task.src, LC_EVENT_SRC_SCANNER);
}

struct FixedBucketVersioning {
    enabled: bool,
    suspended: bool,
}

s3lite_service_core::impl_hub_any!(FixedBucketVersioning);

#[async_trait::async_trait]
impl crate::BucketVersioningQueries for FixedBucketVersioning {
    async fn enabled(&self, _bucket: &str) -> bool {
        panic!("restore uses the prefix-level versioning query")
    }

    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!((bucket, prefix), ("archive", "folder/report.csv"));
        self.enabled
    }

    async fn suspended(&self, _bucket: &str) -> bool {
        panic!("restore uses the prefix-level suspension query")
    }

    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!((bucket, prefix), ("archive", "folder/report.csv"));
        self.suspended
    }

    async fn get_value(&self, _bucket: &str) -> anyhow::Result<s3lite_bucket_rules::internal::bucket::versioning::Versioning> {
        panic!("restore only needs the prefix flags")
    }
}

#[tokio::test]
async fn restore_options_request_the_prefix_flags_and_preserve_the_explicit_or_null_revision() {
    use crate::{ReqHead, post_restore_opts};
    use s3lite_types::cmd::InvalidArgument;

    let ctx = Ctx::background();
    let bucket = "archive";
    let object = "folder/report.csv";
    let selected = "00000000-0000-0000-0000-000000000004";
    let explicit = format!("/archive/folder/report.csv?restore&versionId=%20{selected}%20");
    let head = |target: &str| {
        ReqHead::new(&http::Method::POST, &target.parse::<http::Uri>().unwrap(), &http::HeaderMap::new(), "", false)
    };
    let request = head(&explicit);
    for (enabled, suspended) in [(true, false), (false, true)] {
        let app = AppState::new();
        app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(FixedBucketVersioning { enabled, suspended })));
        let options = post_restore_opts(&app.buckets, &ctx, &request, bucket, object).await.unwrap();
        assert_eq!((options.versioned, options.version_suspended), (enabled, suspended));
        assert_eq!(options.version_id, selected);
    }

    let app = AppState::new();
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(FixedBucketVersioning { enabled: false, suspended: false })));
    let error = post_restore_opts(&app.buckets, &ctx, &request, bucket, object).await.err().unwrap();
    let error = error.downcast_ref::<InvalidArgument>().unwrap();
    assert_eq!((error.bucket.as_str(), error.object.as_str()), (bucket, object));

    let null = head("/archive/folder/report.csv?restore&versionId=null");
    let options = post_restore_opts(&app.buckets, &ctx, &null, bucket, object).await.unwrap();
    assert_eq!(options.version_id, "null");
    assert!(!options.versioned && !options.version_suspended);
    let latest = head("/archive/folder/report.csv?restore");
    assert!(post_restore_opts(&app.buckets, &ctx, &latest, bucket, object).await.unwrap().version_id.is_empty());
}
