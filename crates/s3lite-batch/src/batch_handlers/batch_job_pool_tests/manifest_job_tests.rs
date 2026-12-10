use super::*;

#[tokio::test]
async fn a_stored_manifest_is_queued_once_and_remembered() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest was read and queued, so the scan is complete");
    assert_eq!(queued(&pool), vec!["job-1".to_string()], "the job went to the workers");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "queued", "the pool owns it now");
    assert!(admitted.contains(&manifest("job-1")), "its path is remembered as settled");

    assert!(!pool.resume_once(&mut admitted).await, "a second scan finds the same path");
    assert!(queued(&pool).is_empty(), "an already admitted manifest is not queued a second time");
}

#[tokio::test]
async fn a_report_under_the_manifest_prefix_is_not_a_job() {
    let (pool, store) = pool(4);
    list(&store, &[&expire_report("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the reports are read by their own owners, not admitted as jobs");
    assert!(queued(&pool).is_empty(), "no worker was handed a report");
    assert!(admitted.is_empty(), "and the path is not remembered as a job");
}

#[tokio::test]
async fn a_manifest_that_disappeared_between_the_listing_and_the_read_is_settled() {
    let (pool, store) = pool(4);
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "a manifest that is no longer there will not come back on another scan");
    assert!(queued(&pool).is_empty(), "there was nothing to queue");
}

#[tokio::test]
async fn a_manifest_the_server_cannot_understand_is_left_on_disk_and_never_retried() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-1"), b"SILO-BATCH\x03too-new");
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "another read of the same bytes cannot make them a job");
    assert!(store.documents.lock().unwrap().contains_key(&manifest("job-1")), "an unreadable definition stays on disk for inspection");
    assert!(queued(&pool).is_empty(), "and it is never handed to a worker");
}

#[tokio::test]
async fn a_manifest_that_cannot_be_read_keeps_the_discovery_open_for_another_try() {
    let (pool, store) = pool(4);
    store.bad_reads.lock().unwrap().insert(manifest("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "a storage read that failed may succeed on the next scan");
    assert!(queued(&pool).is_empty(), "the job was not queued on the way");
}

#[tokio::test]
async fn a_listing_that_reports_a_broken_key_keeps_the_discovery_open() {
    let (pool, store) = pool(4);
    *store.walk_item_error.lock().unwrap() = true;

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(pool.resume_once(&mut admitted).await, "a key that could not be listed may be listable later");
    assert!(queued(&pool).is_empty(), "the broken key named no job");
}

#[tokio::test]
async fn a_manifest_whose_id_names_this_node_is_queued_here() {
    let (pool, store) = pool(4);
    // This node is the first endpoint of the cluster: an id ending in its index is a job of these workers.
    *pool.app.cells.rt.proxy_endpoints.write() = vec![ProxyEndpoint { endpoint: Endpoint { is_local: true, ..Default::default() }, transport: None }];
    write(&store, &manifest("job-3:0"), &manifest_bytes("job-3:0"));
    list(&store, &[&manifest("job-3:0")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest is settled: this node is the one that runs it");
    assert_eq!(queued(&pool), vec!["job-3:0".to_string()], "an id naming this node reaches these workers");
    assert_eq!(pool.jmu.lock().job_owners["job-3:0"].state, "queued", "and this pool owns the job it queued");
}

#[tokio::test]
async fn a_manifest_whose_id_names_another_node_is_not_queued_here() {
    let (pool, store) = pool(4);
    write(&store, &manifest("job-2:0"), &manifest_bytes("job-2:0"));
    list(&store, &[&manifest("job-2:0")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the manifest is settled: this node is not the one that runs it");
    assert!(queued(&pool).is_empty(), "a job of another node never reaches these workers");
    assert!(pool.jmu.lock().job_owners.is_empty(), "and this pool takes no ownership of it");
}

#[tokio::test]
async fn a_job_cancelled_before_the_discovery_admits_it_is_never_queued() {
    let (pool, store) = pool(4);
    pool.canceler("job-1", true).expect("an id the discovery has not reached yet can be fenced");
    write(&store, &manifest("job-1"), &manifest_bytes("job-1"));
    list(&store, &[&manifest("job-1")]);

    let mut admitted: HashSet<String> = HashSet::new();
    assert!(!pool.resume_once(&mut admitted).await, "the refusal is final, not an uncertain read");
    assert!(queued(&pool).is_empty(), "the cancelled job was not handed to a worker");
    assert!(admitted.is_empty(), "the refused manifest is not marked as admitted");
    assert_eq!(pool.jmu.lock().job_owners["job-1"].state, "canceled", "the fence stays where it was put");
}

#[tokio::test]
async fn a_worker_ends_with_the_pool_without_touching_the_queue() {
    let (pool, _store) = pool(4);
    pool.ctx.cancel();

    pool.add_worker().await;

    assert!(queued(&pool).is_empty(), "a worker of a pool that is going away takes no job");
    assert!(pool.jmu.lock().job_owners.is_empty(), "and it leaves no ownership behind");
}

#[tokio::test]
async fn a_worker_ends_when_the_submission_channel_is_gone() {
    let (mut pool, _store) = pool(4);
    let (spare, gone) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(1);
    drop(gone);
    Arc::get_mut(&mut pool).expect("the test holds the only reference to the pool").job_ch = spare;

    pool.add_worker().await;

    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing was asked of the pool while the worker was gone");
}

#[tokio::test]
async fn a_worker_stops_when_the_pool_asks_it_to() {
    let (pool, _store) = pool(4);
    pool.worker_kill_ch.send(()).await.expect("the pool has a slot for the kill");

    pool.add_worker().await;

    assert!(pool.jmu.lock().job_owners.is_empty(), "the worker took no job with it");
}

#[tokio::test]
async fn a_worker_runs_a_queued_job_and_the_pool_remembers_it_as_over() {
    let (pool, _store) = pool(4);
    pool.queue_job(BatchJobRequest { id: "job-1".to_string(), ..Default::default() }).expect("the job is owned");
    let job_ctx = pool.jmu.lock().job_owners["job-1"].req.clone().expect("the owned manifest").ctx.clone();

    worker_runs(&pool, "job-1").await;

    let state = pool.jmu.lock();
    assert_eq!(state.job_owners["job-1"].state, "terminal", "the startup scan has not finished, so the finished job stays fenced");
    assert!(job_ctx.err().is_some(), "the context of a job that is over is cancelled");
}

#[tokio::test]
async fn a_job_whose_progress_cannot_be_read_is_paused_for_another_attempt() {
    let (pool, store) = pool(4);
    store.bad_reads.lock().unwrap().insert(expire_report("job-1"));
    pool.queue_job(BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() })
        .expect("the job is owned");

    worker_runs(&pool, "job-1").await;

    let state = pool.jmu.lock();
    let owner = &state.job_owners["job-1"];
    assert_eq!(owner.state, "paused", "a store that could not answer is an outage, not a failed job");
    assert_eq!(owner.retries, 1, "the spent attempt was counted");
    assert!(owner.due.is_some(), "the next attempt has a time of its own");
}

#[tokio::test]
async fn a_job_whose_report_says_it_is_done_is_taken_and_never_restarted() {
    let (pool, store) = pool(4);
    for (id, report, job) in [
        ("repl-1", replicate_report("repl-1"), BatchJobRequest { id: "repl-1".to_string(), replicate: Some(BatchJobReplicateV1::default()), ..Default::default() }),
        ("rot-1", rotate_report("rot-1"), BatchJobRequest { id: "rot-1".to_string(), key_rotate: Some(BatchJobKeyRotateV1::default()), ..Default::default() }),
        ("exp-1", expire_report("exp-1"), BatchJobRequest { id: "exp-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() }),
    ] {
        write(&store, &report, &finished_report_bytes(&report, id));
        pool.queue_job(job).expect("the job is owned");
        worker_runs(&pool, id).await;
        assert_eq!(pool.jmu.lock().job_owners[id].state, "terminal", "the {id} job ran to nothing: its report already says it is complete");
    }
}

#[tokio::test]
async fn a_worker_that_takes_a_job_the_pool_does_not_own_starts_nothing() {
    let (pool, _store) = pool(4);
    let job = Arc::new(BatchJobRequest { id: "job-9".to_string(), ..Default::default() });

    pool.run_job(&job).await;

    assert!(pool.jmu.lock().job_owners.is_empty(), "a manifest the pool never admitted is not started");
    assert_eq!(pool.worker_size.load(std::sync::atomic::Ordering::SeqCst), 0, "and it adds no worker to the pool");
}

#[tokio::test]
async fn a_pool_that_stops_while_it_reads_manifests_admits_no_more() {
    let (pool, _store) = pool(4);
    let (results_tx, mut results) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(4);
    let ctx = pool.ctx.child();
    ctx.cancel();
    let mut admitted = HashSet::new();

    let incomplete = pool.admit_manifests(&ctx, &mut results, &mut admitted).await;
    drop(results_tx);

    assert!(!incomplete, "a pool that stopped is not left with a discovery it would have to try again");
    assert!(admitted.is_empty() && queued(&pool).is_empty(), "and it queued no job of a manifest it did not read");
}
