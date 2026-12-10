//! The background heal routine: its workers and tasks, the throttle on the HTTP load, the heal of a replaced drive and the
//! start of the automatic healing of a server.
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, HealOpts};
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

mod heal_load_and_sequences;
mod drive_heal_results;

fn bare_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn pools_of(server: &TestServer) -> Arc<dyn ObjectLayer> {
    server.objects()
}

/// A heal sequence of the whole server that nothing started: the background routine counts its results.
fn idle_sequence(app: &'static AppState) -> Arc<HealSequence> {
    sequence_at(app, "", "", "0000-0000-0000-0000")
}

/// A heal sequence of the client with the token, on the bucket and the object, that nothing started.
fn sequence_at(app: &'static AppState, bucket: &str, object: &str, token: &str) -> Arc<HealSequence> {
    let ctx = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    Arc::new(HealSequence {
        bucket: bucket.to_string(),
        object: object.to_string(),
        report_progress: true,
        start_time: s3lite_time::Timestamp::now(),
        client_token: token.to_string(),
        client_address: String::new(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        cancel_ctx: ctx.clone(),
        ctx,
        mutex: parking_lot::RwLock::new(HealSequenceState {
            end_time: None,
            settings: HealOpts::default(),
            current_status: HealSequenceStatus::default(),
            last_sent_result_index: 0,
            scanned_items_map: Default::default(),
            healed_items_map: Default::default(),
            heal_failed_items_map: Default::default(),
            last_heal_activity: None,
        }),
        heal: &app.heal,
        app,
    })
}

fn erasure_pools(objects: &Arc<dyn ObjectLayer>) -> &ErasureServerPools {
    objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools")
}

fn task(bucket: &str, object: &str) -> (HealTask, tokio::sync::mpsc::Receiver<HealResult>) {
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    (HealTask { bucket: bucket.into(), object: object.into(), opts: HealOpts { scan_mode: admin_types::HEAL_NORMAL_SCAN, ..Default::default() }, resp_ch: Some(sender), ..Default::default() }, receiver)
}

// ----------------------------------------------------------------------------- the heal of one drive

fn first_endpoint(server: &TestServer) -> Endpoint {
    server.app.cells.rt.endpoints.read()[0].endpoints[0].clone()
}

// ----------------------------------------------------------------------------- what fails under the heal

/// Runs a worker of a heal routine over the objects until the returned context is cancelled.
fn start_worker(objects: Arc<dyn ObjectLayer>) -> (Arc<HealRoutine>, Ctx, tokio::task::JoinHandle<()>) {
    let routine = Arc::new(new_heal_routine());
    let ctx = Ctx::background().child();
    let worker = tokio::spawn({
        let (routine, ctx) = (routine.clone(), ctx.clone());
        async move { routine.add_worker(&ctx, objects, None).await }
    });
    (routine, ctx, worker)
}
