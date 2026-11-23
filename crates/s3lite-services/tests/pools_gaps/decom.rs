//! The decommission of the first pool of a node: what it moves, what it cannot move and how the failures read to an admin.
use s3lite_services::cmd::TierSlot;
use s3lite_services::cmd::PoolDecommissionControl;
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2, committed_in, delete_of, delete_v1_from_first_pool, once, once_when, payload};
use crate::warm::{Removal, TIER, register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, PartRef, ReadRequest, UploadRef};
use s3lite_services::admin_types::{TRACE_DECOMMISSION, TraceInfo};
use s3lite_services::cmd::{DecomError, PoolDecommissionInfo};
use s3lite_types::cmd::CompletePart;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Starts the decommission of the first pool.
async fn start(cluster: &Cluster) {
    cluster.pools().decommission(&Ctx::background(), &[0]).await.expect("the decommission starts");
}

async fn wait_for_end(cluster: &Cluster) -> PoolDecommissionInfo {
    let ctx = Ctx::background();
    for _ in 0..1200 {
        if let Ok(status) = cluster.pools().status(&ctx, 0).await
            && let Some(info) = status.decommission
            && (info.complete || info.failed || info.canceled)
        {
            return info;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the decommission did not end in two minutes");
}

async fn decommission_first_pool(cluster: &Cluster) -> PoolDecommissionInfo {
    start(cluster).await;
    wait_for_end(cluster).await
}

/// The decommission of the first pool; the second one refuses writes from the moment the decommission has started (the
/// pool metadata is written to both pools when it starts).
async fn decommission_first_pool_with_pool_one_unwritable(cluster: &Cluster) -> PoolDecommissionInfo {
    start(cluster).await;
    cluster.break_pool(1, Op::RenameData);
    wait_for_end(cluster).await
}

/// Whether the decommission of the first pool completes.
pub async fn drain(cluster: &Cluster) -> bool {
    let info = decommission_first_pool(cluster).await;
    info.complete && !info.failed
}

fn trace_of(cluster: &Cluster) -> (tokio::sync::mpsc::Receiver<TraceInfo>, tokio_util::sync::CancellationToken) {
    let (sender, events) = tokio::sync::mpsc::channel(10_000);
    let stop = tokio_util::sync::CancellationToken::new();
    cluster.server.app.tele.trace.subscribe(TRACE_DECOMMISSION, sender, stop.clone(), None).expect("subscribed");
    (events, stop)
}

/// A rule that runs the action once, the moment the other pool has committed the version of "w": the source is not retired
/// yet, because the walk retires it only after the move has returned.
fn after_the_move_of_w(cluster: &Cluster, action: impl Fn() + Send + Sync + 'static) -> Rule {
    let hook = once_when(committed_in(cluster, 1, "w"), move || {
        action();
        std::future::ready(())
    });
    Rule { count: usize::MAX, ..Rule::answering_late(Op::RenameData, DRIVES, hook) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_moves_versions_and_markers_and_traces_its_steps() {
    let cluster = Cluster::start("pg-decom-trace", 2).await;
    cluster.put_version(0, "a", V1, 400).await;
    cluster.put_version(0, "a", V2, 300).await;
    cluster.marker_in(0, "a", 100).await;
    let (mut events, stop) = trace_of(&cluster);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(cluster.holds(1, "a", V1).await && cluster.holds(1, "a", V2).await && !cluster.has_entry(0, "a"));
    stop.cancel();
    let mut seen = Vec::new();
    while let Ok(event) = events.try_recv() {
        seen.push(event);
    }
    let named = |function: &str| seen.iter().filter(|event| event.func_name == format!("decommission.{function} (pool-id=0)")).count();
    assert_eq!(seen.iter().filter(|event| event.func_name.starts_with("decommission.DecommissionBucket") && event.path == BUCKET).count(), 1, "{seen:?}");
    assert!(named("DecommissionBucket") >= 1);
    assert!(named("DecommissionObject") >= 3, "one step for each version and the marker");
    assert!(named("DecommissionRemoveObject") >= 1);
    assert!(seen.iter().all(|event| event.trace_type == TRACE_DECOMMISSION));
    let step = seen.iter().find(|event| event.func_name.starts_with("decommission.DecommissionObject") && event.bytes > 0 && event.path.starts_with(&format!("{BUCKET} a "))).expect("the step of a version");
    assert!(step.error.is_empty(), "{step:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multipart_object_is_moved_by_a_decommission_with_its_parts() {
    let cluster = Cluster::start_unversioned("pg-decom-multipart", 2).await;
    let (ctx, pool) = (Ctx::background(), &cluster.pools().server_pools[0]);
    let upload = pool.new_multipart_upload(&ctx, BUCKET, "big", ObjectOptions::default()).await.expect("upload").upload_id;
    let (first, second) = (payload(5 * 1024 * 1024 + 17), payload(1000));
    let mut parts = Vec::new();
    for (number, data) in [(1, &first), (2, &second)] {
        let part = pool.put_object_part(PartRef { upload: UploadRef::new(BUCKET, "big", &upload), part_id: number }, &mut reader_of(data), ObjectOptions::default()).await.expect("part");
        parts.push(CompletePart { part_number: part.part_number, e_tag: part.e_tag.clone(), ..Default::default() });
    }
    let written = pool.complete_multipart_upload(UploadRef::new(BUCKET, "big", &upload), parts, ObjectOptions::default()).await.expect("completed");

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.has_entry(0, "big") && cluster.has_entry(1, "big"));
    let moved = cluster.info("big", "").await.expect("the moved object");
    assert_eq!((moved.e_tag, moved.size), (written.e_tag, written.size));
    let mut body = first;
    body.extend_from_slice(&second);
    let mut reader = cluster.objects().get_object_n_info(&ctx, ObjectRef::new(BUCKET, "big"), ReadRequest { rs: None, headers: Default::default() }, ObjectOptions::default()).await.expect("reader");
    let mut read = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut read).await.expect("body");
    assert!(read == body, "the bytes of the parts are the same");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cannot_be_written_to_the_other_pool_fails_the_decommission_and_stays() {
    let cluster = Cluster::start("pg-decom-write-fails", 2).await;
    cluster.put_version(0, "stuck", V1, 300).await;
    let (mut events, stop) = trace_of(&cluster);

    let info = decommission_first_pool_with_pool_one_unwritable(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(info.items_decommission_failed >= 1, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "stuck", V1).await && !cluster.has_entry(1, "stuck"));
    stop.cancel();
    let mut failed = 0;
    while let Ok(event) = events.try_recv() {
        if event.func_name.starts_with("decommission.DecommissionObject") && event.path.starts_with(BUCKET) && !event.error.is_empty() {
            failed += 1;
        }
    }
    assert_eq!(failed, 3, "the move is tried three times");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_bucket_that_cannot_be_moved_is_tried_and_the_decommission_fails_once() {
    let cluster = Cluster::start("pg-decom-two-buckets", 2).await;
    cluster.server.make_bucket_with("second", s3lite_ports::cmd::MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await;
    cluster.put_version(0, "a", V1, 300).await;
    cluster.pools().server_pools[0].put_object(ObjectRef::new("second", "b"), &mut reader_of(b"data"), Cluster::version_options(V1, 200)).await.expect("object of the second bucket");

    let info = decommission_first_pool_with_pool_one_unwritable(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(info.queued_buckets.len() >= 2, "both buckets stay queued for a retry: {info:?}");
    cluster.faults.clear();
    assert!(cluster.has_entry(0, "a"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_that_cannot_be_written_to_the_other_pool_fails_the_decommission() {
    let cluster = Cluster::start("pg-decom-marker-fails", 2).await;
    cluster.put_version(0, "gone", V1, 200).await;
    cluster.marker_in(0, "gone", 100).await;
    cluster.break_pool(1, Op::WriteMetadata);
    cluster.break_pool(1, Op::DeleteVersion);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.has_entry(0, "gone"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cannot_be_read_from_the_source_fails_the_decommission_and_stays() {
    let cluster = Cluster::start("pg-decom-read-fails", 2).await;
    cluster.put_version(0, "unreadable", V1, 300).await;
    cluster.break_pool(0, Op::ReadVersion);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "unreadable", V1).await && !cluster.has_entry(1, "unreadable"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_a_client_deletes_before_it_is_read_is_not_moved_and_does_not_fail_the_decommission() {
    let cluster = Cluster::start("pg-decom-deleted-before-read", 2).await;
    cluster.put_version(0, "doomed", V1, 300).await;
    let ran = Arc::new(AtomicBool::new(false));
    let pools = cluster.pools().arc();
    let seen = ran.clone();
    let hook = once(move || {
        seen.store(true, Ordering::SeqCst);
        delete_v1_from_first_pool(pools.clone(), "doomed")
    });
    cluster.faults.inject(Rule { count: usize::MAX, ..Rule::observing(Op::ReadVersion, 0, hook) });

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(ran.load(Ordering::SeqCst));
    assert!(!cluster.has_entry(0, "doomed") && !cluster.has_entry(1, "doomed"), "nothing is moved for a version that is gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_that_cannot_be_listed_is_listed_again_until_it_can_be() {
    let cluster = Cluster::start("pg-decom-listing-retried", 2).await;
    cluster.put_version(0, "late", V1, 300).await;
    cluster.break_pool(0, Op::DiskInfo);

    start(&cluster).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let ctx = Ctx::background();
    let still_running = cluster.pools().status(&ctx, 0).await.ok().and_then(|status| status.decommission).is_some_and(|info| !info.complete && !info.failed && !info.canceled);
    cluster.faults.clear();

    assert!(still_running, "a listing that fails is retried, not given up");
    let info = wait_for_end(&cluster).await;
    assert!(info.complete && !info.failed, "{info:?}");
    assert!(cluster.holds(1, "late", V1).await && !cluster.has_entry(0, "late"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_that_is_canceled_while_the_listing_is_retried_ends_canceled() {
    let cluster = Cluster::start("pg-decom-listing-canceled", 2).await;
    cluster.put_version(0, "kept", V1, 300).await;
    cluster.break_pool(0, Op::DiskInfo);

    start(&cluster).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    cluster.pools().decommission_cancel(&Ctx::background(), 0).await.expect("canceled");
    let info = wait_for_end(&cluster).await;

    assert!(info.canceled && !info.complete, "{info:?}");
    cluster.faults.clear();
    assert!(cluster.holds(0, "kept", V1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_count_that_is_not_a_number_falls_back_to_the_default() {
    // SAFETY: the variable is only read when a decommission starts, and every reader falls back to the same default.
    unsafe { std::env::set_var("_S3LITE_DECOMMISSION_WORKERS", "many") };
    let cluster = Cluster::start("pg-decom-workers", 2).await;
    cluster.put_version(0, "w", V1, 300).await;

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await);
}

/// A pool 0 that holds nothing but the free version that a transitioned version left when it was deleted.
async fn node_with_a_free_version(tag: &str) -> (Cluster, Arc<crate::warm::MemoryTier>) {
    let cluster = Cluster::start(tag, 2).await;
    let tier = register_tier(&cluster);
    let written = cluster.put_version(0, "o", V1, 300).await;
    transition_in(&cluster, 0, "o", &written).await;
    cluster.delete("o", delete_of(V1)).await.expect("the delete");
    assert!(cluster.has_entry(0, "o"), "the free version of the tier object is all that is left");
    (cluster, tier)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_tier_is_gone_keeps_the_pool_until_the_tier_is_configured_again() {
    let (cluster, _tier) = node_with_a_free_version("pg-decom-free-no-tier").await;
    cluster.server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().remove(TIER);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "o"), "the free version is the only record of the remote object");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_remote_object_is_gone_is_removed() {
    let (cluster, tier) = node_with_a_free_version("pg-decom-free-object-gone").await;
    tier.answer_removals(Removal::ObjectGone);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.complete && !info.failed, "{info:?}");
    assert!(!cluster.has_entry(0, "o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_free_version_whose_tier_refuses_the_removal_keeps_the_pool() {
    let (cluster, tier) = node_with_a_free_version("pg-decom-free-refused").await;
    tier.answer_removals(Removal::Refuses);

    let info = decommission_first_pool(&cluster).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "o"));
}

/// A node whose version V1 of "w" has moved, with the answer that the drives of the first pool give to the read of
/// the metadata of "w" from the moment its source is retired.
async fn decommission_with_source_drives_answering(tag: &str, error: StorageError) -> (Cluster, PoolDecommissionInfo) {
    let cluster = Cluster::start(tag, 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for drive in 0..DRIVES {
            faults.inject(Rule { error, ..Rule::failing(Op::ReadXl, drive) });
        }
    }));
    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();
    (cluster, info)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_whose_drives_are_all_gone_cannot_prove_the_move_and_fails_the_decommission() {
    let (cluster, info) = decommission_with_source_drives_answering("pg-decom-drives-gone", StorageError::DiskNotFound).await;

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await, "the moved copy is there");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_do_not_know_the_object_prove_that_it_is_absent() {
    for (tag, error) in [("pg-decom-no-file", StorageError::FileNotFound), ("pg-decom-no-volume", StorageError::VolumeNotFound)] {
        let (cluster, info) = decommission_with_source_drives_answering(tag, error).await;

        assert!(info.complete && !info.failed, "{tag}: {info:?}");
        assert!(cluster.holds(1, "w", V1).await && !cluster.has_entry(0, "w"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_fail_to_read_the_object_cannot_prove_anything_and_fail_the_decommission() {
    let (_, info) = decommission_with_source_drives_answering("pg-decom-drives-faulty", StorageError::FaultyDisk).await;

    assert!(info.failed && !info.complete, "{info:?}");
}

#[test]
fn a_decommission_error_reads_as_its_text() {
    assert_eq!(DecomError { err: "the pool is busy".to_string() }.to_string(), "the pool is busy");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_whose_metadata_is_corrupt_after_the_move_cannot_prove_it_and_fails_the_decommission() {
    let cluster = Cluster::start("pg-decom-corrupt-source", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let paths = cluster.drive_paths();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for path in &paths[..DRIVES] {
            std::fs::write(std::path::Path::new(path).join(BUCKET).join("w").join("xl.meta"), b"not the metadata of an object").expect("corrupted");
        }
    }));

    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.holds(1, "w", V1).await, "the moved copy is there");
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_that_deny_an_object_that_they_still_hold_are_corrupt_and_not_proof_of_absence() {
    let cluster = Cluster::start("pg-decom-denied-entry", 2).await;
    cluster.put_version(0, "w", V1, 300).await;
    let faults = cluster.faults.clone();
    cluster.faults.inject(after_the_move_of_w(&cluster, move || {
        for drive in 0..DRIVES {
            faults.inject(Rule { error: StorageError::FileNotFound, ..Rule::failing(Op::ReadXl, drive) });
            faults.inject(Rule::failing(Op::DeleteVersion, drive));
        }
    }));

    let info = decommission_first_pool(&cluster).await;
    cluster.faults.clear();

    assert!(info.failed && !info.complete, "{info:?}");
    assert!(cluster.has_entry(0, "w"), "the source stays");
}
