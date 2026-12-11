use super::*;

pub(super) fn transition_event() -> lifecycle::Event {
    lifecycle::Event {
        action: lifecycle::TRANSITION_VERSION_ACTION, storage_class: "COLD".into(), ..Default::default()
    }
}

pub(super) fn stopped_workers(ctx: Ctx, storage: Arc<IlmObjects>) -> Arc<ExpiryState> {
    let (app, _) = app(versioning::ENABLED);
    new_expiry_state(ctx, storage, -1, app)
}

#[tokio::test]
async fn expiry_workers_are_resized_and_the_slot_reports_the_active_queues() {
    let (app, _) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let storage = Arc::new(IlmObjects::default());
    let state = new_expiry_state(ctx.clone(), storage, 2, app);
    app.ilm.set_expiry_state(state.clone());
    let installed = app.ilm.expiry_state_now().unwrap();
    assert!(Arc::ptr_eq(&state, &installed));
    assert_eq!(state.stats.num_workers(), 2);
    assert!(state.get_worker_ch(314).is_some());
    assert_eq!(ExpiryStateHandle::figures(&*state).workers, 2);
    ExpiryStateHandle::set_worker_count(installed, 1);
    assert_eq!(state.stats.num_workers(), 1);
    state.resize_workers(1);
    assert_eq!(state.stats.num_workers(), 1);
    ctx.cancel();
}

#[tokio::test]
async fn an_expiry_task_reaches_the_object_layer_and_notifies_its_version() {
    let (app, events) = app(versioning::ENABLED);
    let ctx = Ctx::background().child();
    let storage = Arc::new(IlmObjects::default());
    storage.delete_replies.lock().unwrap().push_back(Ok(object()));
    let event = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    apply_expiry_rule(&app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, object());
    let state = new_expiry_state(ctx.clone(), storage.clone(), 1, app);
    app.ilm.set_expiry_state(state);
    apply_expiry_rule(&app.ilm, event, LC_EVENT_SRC_SCANNER, object());
    tokio::time::timeout(Duration::from_secs(1), async {
        while events.0.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    assert_eq!(storage.deletes.lock().unwrap()[0].2.version_id, REVISION);
    assert_eq!(events.0.lock().unwrap()[0].object.version_id, REVISION);
    ctx.cancel();
}

#[derive(Debug)]
struct UnsupportedExpiryOperation;

impl ExpiryOp for UnsupportedExpiryOperation {
    fn op_hash(&self) -> u64 { 0 }
    fn as_any(&self) -> &dyn std::any::Any { self }
}

#[tokio::test(start_paused = true)]
async fn an_unsupported_expiry_operation_does_not_interrupt_the_next_queued_delete() {
    let (app, events) = app(versioning::ENABLED);
    let storage = Arc::new(IlmObjects::default());
    storage.delete_replies.lock().unwrap().push_back(Ok(object()));
    let state = new_expiry_state(Ctx::background().child(), storage.clone(), 1, app);
    let operation = UnsupportedExpiryOperation;
    let queue = state.get_worker_ch(operation.op_hash()).unwrap();
    queue.try_send(Some(Box::new(operation))).unwrap();

    let event = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    state.enqueue_by_days(object(), event, LC_EVENT_SRC_SCANNER);
    queue.try_send(None).unwrap();
    // The queue must finish before the supervisor could restart a panicked worker.
    tokio::time::timeout(Duration::from_millis(100), queue.closed()).await.unwrap();

    let deletes = storage.deletes.lock().unwrap();
    assert_eq!(deletes.len(), 1);
    assert_eq!((deletes[0].1.as_str(), deletes[0].2.version_id.as_str()), (KEY, REVISION));
    let notifications = events.0.lock().unwrap();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].object.version_id, REVISION);
    assert_eq!(state.stats.missed_tasks(), 0);
}

#[tokio::test]
async fn closed_and_retired_expiry_queues_let_the_worker_return() {
    let ctx = Ctx::background().child();
    let state = stopped_workers(ctx.clone(), Arc::new(IlmObjects::default()));
    let (retire, queue) = mpsc::channel(1);
    retire.send(None).await.unwrap();
    state.clone().worker(Arc::new(Mutex::new(queue))).await;
    let (closed, queue) = mpsc::channel(1);
    drop(closed);
    state.clone().worker(Arc::new(Mutex::new(queue))).await;
    let (_empty, queue) = mpsc::channel(1);
    ctx.cancel();
    state.worker(Arc::new(Mutex::new(queue))).await;
}

#[tokio::test]
async fn an_expiry_queue_counts_full_or_unassigned_work_and_ignores_cancelled_dispatch() {
    let ctx = Ctx::background().child();
    let state = stopped_workers(ctx.clone(), Arc::new(IlmObjects::default()));
    assert!(state.get_worker_ch(0).is_none());
    assert_eq!(state.pending_tasks(), 0);
    state.enqueue_free_version(object());
    state.enqueue_tier_journal_entry(Jentry::default());
    let event = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    state.enqueue_by_days(object(), event.clone(), LC_EVENT_SRC_SCANNER);
    let (sender, mut queue) = mpsc::channel(1);
    *state.workers.write() = Some(Arc::new(vec![sender]));
    state.enqueue_by_days(object(), event.clone(), LC_EVENT_SRC_SCANNER);
    assert_eq!(state.pending_tasks(), 1);
    state.enqueue_by_days(object(), event.clone(), LC_EVENT_SRC_SCANNER);
    ctx.cancel();
    assert!(queue.try_recv().unwrap().is_some());
    state.enqueue_by_days(object(), event, LC_EVENT_SRC_SCANNER);
    assert!(queue.try_recv().is_err());
    assert_eq!(state.stats.missed_tasks(), 2);
    assert_eq!(state.stats.missed_free_vers_tasks(), 1);
    assert_eq!(state.stats.missed_tier_journal_tasks(), 1);
}
