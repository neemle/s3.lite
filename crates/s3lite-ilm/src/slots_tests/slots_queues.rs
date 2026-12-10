use super::*;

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

pub(super) fn single_slot_transition_queue(ctx: Ctx) -> Arc<TransitionState> {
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
