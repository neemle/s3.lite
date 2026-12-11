use super::*;

#[tokio::test]
async fn a_resync_of_versions_its_replica_already_holds_completes_without_sending_anything() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target("", Timestamp::default())), vec![]);
    run.objects.walk_over(BUCKET, vec![version(FIRST, &format!("{ARN}=COMPLETED;")), version(SECOND, &format!("{ARN}=COMPLETED;"))]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.wire.take_requests().is_empty(), "the replica already holds both versions, so the resync has nothing to send it");
    assert_eq!(run.state(ARN).resync_status, RESYNC_COMPLETED, "the listing was gone through to the end");
    assert_eq!((run.state(ARN).replicated_count, run.state(ARN).failed_count), (0, 0), "nothing was copied and nothing failed");
}
#[tokio::test]
async fn a_resync_canceled_while_the_bucket_is_still_listing_stops_the_walk() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.objects.walk_stalls.lock().unwrap().insert(BUCKET.to_string());
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")]);
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "a run canceled half-way through the listing did not complete");
}

#[tokio::test]
async fn a_resync_canceled_before_a_worker_is_free_is_recorded_as_canceled() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.take_all_workers().await;
    run.track(ARN, RESYNC_PENDING, "");
    let ctx = Ctx::background();
    ctx.cancel_with_cause(Some(anyhow::Error::new(ErrResyncCanceled)));

    run.run(false, ctx).await;

    assert!(run.walks().is_empty(), "the run never took a worker, so it never listed the bucket");
    assert_eq!(run.state(ARN).resync_status, RESYNC_CANCELED, "a canceled resync is never persisted as a failure");
}

#[tokio::test]
async fn a_run_stopped_for_another_reason_keeps_its_failure() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.take_all_workers().await;
    run.track(ARN, RESYNC_PENDING, "");
    let ctx = Ctx::background();
    ctx.cancel();

    run.run(false, ctx).await;

    assert!(run.walks().is_empty());
    assert_eq!(run.state(ARN).resync_status, RESYNC_PENDING, "only the cause of a resync cancellation marks the target canceled; any other stop leaves the status of the run alone");
}

/// The run that the start of a resync spawns for itself: it lists the bucket on its own and ends the
/// resync it was started for, leaving no cancel handle behind.
#[tokio::test]
async fn the_run_a_started_resync_spawns_lists_the_bucket_and_ends_its_own_resync() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);

    run.resyncer.clone().start(&Ctx::background(), run.objects.clone() as Arc<dyn ObjectLayer>, opts()).await.expect("the resync of a bucket that holds nothing yet still starts");

    let mut rounds = 0;
    while rounds < 500 && run.state(ARN).resync_status != RESYNC_COMPLETED {
        rounds += 1;
        tokio::task::yield_now().await;
    }
    assert_eq!(run.state(ARN).resync_status, RESYNC_COMPLETED, "the run a started resync spawns walks the bucket and marks its target done");
    assert!(run.resyncer.cancel_resyncs.lock().is_empty(), "the run of a resync that ended leaves no cancel handle for the bucket");
    assert_eq!(run.walks(), vec![format!("{BUCKET}|")], "the run lists the whole bucket once");
    assert!(run.wire.take_requests().is_empty(), "a bucket with no version copies nothing to the replica");
}

/// The worker of a resync that a version of `BUCKET` is handed to: the run routes a version by the hash of
/// its bucket and name, so a test that wants one worker chooses the names that land on it.
fn worker_of(name: &str) -> usize {
    (xxhash_rust::xxh3::xxh3_64(format!("{BUCKET}{name}").as_bytes()) % RESYNC_PARALLEL_ROUTINES as u64) as usize
}

/// `count` versions of `BUCKET` that all go to the worker the first of them lands on, in listing order.
fn one_worker_versions(count: usize) -> Vec<ObjectInfo> {
    let chosen = worker_of("bulk/0000");
    let mut versions = Vec::with_capacity(count);
    let mut index = 0usize;
    while versions.len() < count {
        let name = format!("bulk/{index:04}");
        index += 1;
        if worker_of(&name) == chosen {
            versions.push(version(&name, ""));
        }
    }
    versions
}

/// A resync whose worker no longer takes versions: the run is waiting for a place in an inbox that is full,
/// and a cancel of the run ends it there instead of handing on the versions that are still waiting.
#[tokio::test]
async fn a_resync_canceled_while_its_worker_is_full_stops_without_reading_the_waiting_versions() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    // More versions than one worker can hold, all routed to the same worker, and the first of them is a
    // read that never ends, so the worker stops taking anything else.
    let versions = one_worker_versions(RESYNC_WORKER_INBOX + RESYNC_PARALLEL_ROUTINES);
    let held = versions[0].name.clone();
    run.objects.walk_over(BUCKET, versions);
    run.objects.stalled_reads.lock().unwrap().insert(held.clone());
    // The listing has handed out more versions than the worker can hold and more than the run can hold
    // for it, so the run is parked on the send of one more version.
    let listing_caught_up = run.objects.walk_gate(RESYNC_WORKER_INBOX + 3);
    run.track(ARN, RESYNC_PENDING, "");

    let ctx = Ctx::background();
    let cancel = ctx.clone();
    tokio::join!(run.run(false, ctx), async move {
        listing_caught_up.await.expect("the listing handed out every version it was asked for");
        cancel.cancel();
    });

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")]);
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the run that was waiting for a place in a full inbox did not finish");
    assert_eq!(run.objects.reads.lock().unwrap().len(), 1, "only the version the worker took is read; the versions waiting in its inbox never are");
    assert!(run.wire.take_requests().is_empty(), "nothing of a resync that stopped with a full worker inbox reaches the replica");
}
