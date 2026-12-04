//! The record of pool decommission: which run a restart resumes, how one is started, finished, failed and cancelled,
//! what its queue of buckets holds, and which pool.bin the node refuses as corrupt.
use super::constants::{POOL_META_FORMAT, POOL_META_NAME, POOL_META_VERSION, POOL_META_VERSION_V1};
use crate::erasure_server_pool::pool_fixture_tests::*;
use super::pool_meta::PoolMeta;
use crate::*;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_time::Timestamp;
use std::task::Poll;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn header() -> Vec<u8> {
    let mut data = vec![0u8; 4];
    data[0..2].copy_from_slice(&POOL_META_FORMAT.to_le_bytes());
    data[2..4].copy_from_slice(&(POOL_META_VERSION as u16).to_le_bytes());
    data
}

fn running() -> PoolDecommissionInfo {
    PoolDecommissionInfo { start_time: Timestamp::from_secs_nanos(1_700_000_000, 0), start_size: 400, current_size: 300, total_size: 1_000, ..Default::default() }
}

fn pool(cmd_line: &str, decommission: Option<PoolDecommissionInfo>) -> PoolStatus {
    PoolStatus { cmd_line: cmd_line.to_string(), decommission, ..Default::default() }
}

fn record(pools: Vec<PoolStatus>) -> PoolMeta {
    PoolMeta { version: POOL_META_VERSION_V1, pools, dont_save: true }
}

fn bucket(name: &str, prefix: &str) -> DecomBucketInfo {
    DecomBucketInfo { name: name.to_string(), prefix: prefix.to_string() }
}

#[test]
fn a_restart_resumes_every_decommission_that_neither_finished_nor_was_cancelled() {
    let mut done = running();
    done.complete = true;
    let mut cancelled = running();
    cancelled.canceled = true;
    let mut failed = running();
    failed.failed = true;

    let record = record(vec![
        pool("http://a1", Some(done)),
        pool("http://b1", Some(cancelled)),
        pool("http://c1", None),
        pool("http://d1", Some(running())),
        pool("http://e1", Some(failed)),
    ]);

    assert_eq!(
        record.return_resumable_pools().iter().map(|pool| pool.cmd_line.as_str()).collect::<Vec<_>>(),
        vec!["http://d1", "http://e1"],
        "a decommission that failed is resumed where it stopped; one that finished or was cancelled is not"
    );
}

#[test]
fn a_decommission_is_completed_once_and_the_pool_remembers_when_it_was_last_written() {
    let mut record = record(vec![pool("http://a1", Some(running()))]);

    assert!(record.decommission_complete(0));

    let finished = record.pools[0].decommission.clone().unwrap();
    assert!(finished.complete && !finished.failed && !finished.canceled);
    assert_eq!(finished.start_time, Timestamp::from_secs_nanos(1_700_000_000, 0), "the start of the run is kept for the report");
    assert_eq!((finished.start_size, finished.current_size, finished.total_size), (400, 300, 1_000), "finishing does not touch the sizes");
    assert_ne!(record.pools[0].last_update, time_zero(), "the record has to be written again");

    assert!(!record.decommission_complete(0), "a pool that is already complete is not completed a second time");
}

#[test]
fn a_failed_and_a_cancelled_decommission_forget_the_start_they_would_resume_from() {
    let mut failed_run = record(vec![pool("http://a1", Some(running()))]);
    assert!(failed_run.decommission_failed(0));
    let failed = failed_run.pools[0].decommission.clone().unwrap();
    assert!(failed.failed && !failed.complete && !failed.canceled);
    assert_eq!(failed.start_time, time_zero(), "a failed run has no start to resume from");
    assert!(!failed_run.decommission_failed(0), "a pool that already failed is not failed again");

    let mut cancelled_run = record(vec![pool("http://a1", Some(running()))]);
    assert!(cancelled_run.decommission_cancel(0));
    let cancelled = cancelled_run.pools[0].decommission.clone().unwrap();
    assert!(cancelled.canceled && !cancelled.complete && !cancelled.failed);
    assert_eq!(cancelled.start_time, time_zero());
    assert!(!cancelled_run.decommission_cancel(0), "a cancelled decommission stays cancelled");
}

#[test]
fn the_buckets_of_a_decommission_are_queued_once_and_leave_the_queue_when_they_are_done() {
    let mut record = record(vec![pool("http://a1", Some(running()))]);

    record.queue_buckets(0, &[bucket("media", ""), bucket("media", "videos"), bucket("media", "")]);
    assert_eq!(
        record.pending_buckets(0).iter().map(|pending| (pending.name.as_str(), pending.prefix.as_str())).collect::<Vec<_>>(),
        vec![("media", ""), ("media", "videos")],
        "the same bucket is never queued twice"
    );

    assert!(record.bucket_done(0, &bucket("media", "videos")));
    assert_eq!(record.pending_buckets(0).iter().map(|pending| pending.prefix.as_str()).collect::<Vec<_>>(), vec![""]);
    assert!(record.is_bucket_decommissioned(0, "media/videos"));
    assert!(!record.is_bucket_decommissioned(0, "media"), "the bucket that is still queued is not done");

    assert!(!record.bucket_done(0, &bucket("gone", "")), "a bucket that was never queued is not in the queue");
    assert_eq!(record.pending_buckets(0).len(), 1);
}

#[test]
fn the_progress_of_a_decommission_is_counted_and_a_pool_without_one_counts_nothing() {
    let mut record = record(vec![pool("http://a1", Some(running())), pool("http://b1", None)]);

    record.track_current_bucket_object(0, "media", "a/b.mp4");
    let tracked = record.pools[0].decommission.clone().unwrap();
    assert_eq!((tracked.bucket.as_str(), tracked.object.as_str()), ("media", "a/b.mp4"));

    record.track_current_bucket_object(1, "media", "x");
    assert!(record.pools[1].decommission.is_none(), "a pool that is not being decommissioned tracks nothing");

    record.count_item(0, 100, false);
    record.count_item(0, 7, true);
    let counted = record.pools[0].decommission.clone().unwrap();
    assert_eq!((counted.items_decommissioned, counted.bytes_done), (1, 100));
    assert_eq!((counted.items_decommission_failed, counted.bytes_failed), (1, 7));

    record.count_item(1, 5, false);
    assert!(record.pools[1].decommission.is_none());
}

#[test]
fn a_decommission_that_is_still_running_is_not_started_again() {
    let mut ongoing = record(vec![pool("http://a1", Some(running()))]);
    let error = ongoing.decommission(0, PoolSpaceInfo { free: 500, total: 900, used: 400 }).unwrap_err();
    assert!(s3lite_errkit::find::<_, PoolOpError>(&error).is_some(), "the operator has to cancel the running one first: {error:#}");
    assert_eq!(ongoing.pools[0].decommission.as_ref().unwrap().start_size, 400, "the running record is left alone");

    let mut finished = running();
    finished.complete = true;
    let mut restarted = record(vec![pool("http://a1", Some(finished))]);
    restarted.decommission(0, PoolSpaceInfo { free: 500, total: 900, used: 400 }).unwrap();

    let started = restarted.pools[0].decommission.clone().unwrap();
    assert_eq!((started.start_size, started.current_size, started.total_size), (500, 500, 900), "the new run starts from the space of now");
    assert!(!started.complete && !started.failed && !started.canceled);
    assert_ne!(started.start_time, time_zero());
    assert!(started.start_time <= utc_now());
}

#[test]
fn a_decommission_the_operator_cancelled_or_that_failed_may_be_started_again() {
    let mut cancelled = running();
    cancelled.canceled = true;
    let mut failed = running();
    failed.failed = true;

    for (how, before) in [("cancelled", cancelled), ("failed", failed)] {
        let mut restarted = record(vec![pool("http://a1", Some(before))]);
        restarted.decommission(0, PoolSpaceInfo { free: 500, total: 900, used: 400 }).unwrap_or_else(|error| panic!("a run that {how} is started again: {error:#}"));

        let started = restarted.pools[0].decommission.clone().unwrap();
        assert_eq!((started.start_size, started.total_size), (500, 900), "{how}: the new run starts from the space of now");
        assert!(!started.complete && !started.failed && !started.canceled, "{how}: the new run carries none of the old ending");
    }
}

#[test]
fn a_pool_is_suspended_while_a_decommission_is_recorded_and_an_unknown_pool_is_never() {
    let record = record(vec![pool("http://a1", Some(running())), pool("http://b1", None)]);

    assert!(record.is_suspended(0));
    assert!(!record.is_suspended(1));
    assert!(!record.is_suspended(7), "a pool this node does not have is neither suspended nor running");
}

#[test]
fn a_pool_record_with_no_body_or_another_header_is_refused_as_corrupt() {
    let mut record = PoolMeta::default();

    for (name, bytes) in [("empty", Vec::new()), ("header only", header()), ("three bytes", vec![1u8, 2, 3])] {
        let error = record.decode(&bytes).unwrap_err();
        let corrupt = s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).unwrap();
        assert_eq!(corrupt.0, "poolMeta: no data", "{name}");
    }

    let error = record.decode(&[POOL_META_FORMAT as u8, 0, POOL_META_VERSION as u8, 0, 0]).unwrap_err();
    assert!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).is_some(), "one byte past the header is a body the decoder cannot read: {error:#}");

    let error = record.decode(&[7, 0, POOL_META_VERSION as u8, 0, 0, 0, 0]).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).unwrap().0, "poolMeta: unknown format: 7");

    let error = record.decode(&[POOL_META_FORMAT as u8, 0, 9, 0, 0, 0, 0]).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).unwrap().0, "poolMeta: unknown version: 9");
}

#[test]
fn a_pool_record_of_the_node_is_written_and_read_back_with_its_one_version() {
    let written = record(vec![pool("http://a1", Some(running())), pool("http://b1", None)]).encode_msg(header());

    let mut read = PoolMeta::default();
    read.decode(&written).unwrap();

    assert_eq!(read.version, POOL_META_VERSION_V1);
    assert_eq!(read.pools.len(), 2);
    assert_eq!(read.pools[0].cmd_line, "http://a1");
    assert_eq!(read.pools[0].decommission.as_ref().unwrap().current_size, 300);
    assert!(read.pools[1].decommission.is_none());
    assert!(!read.dont_save, "a record that was read may be written again");

    let mut stale = record(vec![pool("http://a1", None)]);
    stale.version = POOL_META_VERSION_V1 + 1;
    let error = PoolMeta::default().decode(&stale.encode_msg(header())).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).unwrap().0, "unexpected pool meta version: 2");
}

#[test]
fn a_pool_record_whose_body_is_not_a_record_is_refused_as_corrupt_too() {
    let mut body = header();
    body.extend_from_slice(b"this is not a msgp map");

    let error = PoolMeta::default().decode(&body).unwrap_err();
    assert!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).is_some(), "a pool.bin the decoder cannot read is corrupt, not a drive failure: {error:#}");
}

#[tokio::test]
async fn a_record_that_was_never_loaded_is_not_written_and_a_node_without_pools_writes_nothing() {
    let unloaded = record(vec![pool("http://a1", Some(running()))]);
    unloaded.save(&Ctx::background(), &[]).await.unwrap();

    let mut loaded = unloaded.clone();
    loaded.dont_save = false;
    loaded.save(&Ctx::background(), &[]).await.unwrap();
}

#[tokio::test]
async fn the_periodic_write_of_a_decommission_waits_for_its_pause_and_refuses_a_pool_without_one() {
    let mut fresh = pool("http://a1", Some(running()));
    fresh.last_update = utc_now();
    let mut record = record(vec![fresh, pool("http://b1", None)]);

    let error = record.update_after(&Ctx::background(), 1, &[], Duration::from_secs(1)).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, RequestError>(&error).is_some(), "a pool that is not being decommissioned has nothing to update: {error:#}");

    assert!(!record.update_after(&Ctx::background(), 0, &[], Duration::from_secs(3_600)).await.unwrap(), "the pause of the record has not passed, so nothing is written");
    assert!(record.update_after(&Ctx::background(), 0, &[], Duration::ZERO).await.unwrap(), "the pause passed; a node with no pool to write to writes nothing");
}

#[test]
fn a_pool_that_is_not_being_decommissioned_has_no_bucket_pending() {
    let mut record = record(vec![pool("http://a1", Some(running())), pool("http://b1", None)]);
    record.queue_buckets(0, &[bucket("photos", "")]);

    let pending = record.pending_buckets(0);
    assert_eq!(pending.iter().map(|queued| (queued.name.as_str(), queued.prefix.as_str())).collect::<Vec<_>>(), [("photos", "")]);
    assert!(record.pending_buckets(1).is_empty(), "a pool without a decommission has nothing queued");
}

#[tokio::test]
async fn a_node_whose_pools_were_reordered_rewrites_the_record_and_one_whose_order_is_unchanged_does_not() {
    let (pools, _) = writable_pools(2, 4);
    let in_order = record(vec![pool(&pools.server_pools[0].endpoints.cmd_line, None), pool(&pools.server_pools[1].endpoints.cmd_line, None)]);
    let swapped = record(vec![pool(&pools.server_pools[1].endpoints.cmd_line, None), pool(&pools.server_pools[0].endpoints.cmd_line, None)]);

    assert!(!in_order.validate(&pools.server_pools), "the record names the pools in the order of the command line");
    assert!(swapped.validate(&pools.server_pools), "the same pools in another order is a change the record follows");
}

#[tokio::test]
async fn a_pool_record_with_no_bytes_loads_as_a_node_that_never_decommissioned() {
    let (pools, _) = writable_pools(2, 4);
    save_config(&Ctx::background(), pools.server_pools[0].as_ref(), POOL_META_NAME, &[]).await.expect("the pool takes an empty record");
    let mut loaded = PoolMeta::default();

    loaded.load(&Ctx::background(), pools.server_pools[0].as_ref(), &pools.server_pools).await.expect("an empty record is a fresh one");

    assert!(loaded.pools.is_empty(), "nothing was recorded");
}

/// A body that starts and then fails, as a read does when the drives lose the record under it.
struct BrokenBody(Option<anyhow::Error>);

impl tokio::io::AsyncRead for BrokenBody {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(s3lite_errkit::Shared::into_io(self.0.take().expect("the body is read once"))))
    }
}

/// A store whose record opens and then fails with `failure` while it is being read.
struct FailingStore {
    dirs: SysDirs,
    failure: std::sync::Mutex<Option<anyhow::Error>>,
}

#[async_trait]
impl ObjectIO for FailingStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert_eq!((object.bucket, object.object), (self.dirs.meta(), POOL_META_NAME));
        let failure = self.failure.lock().unwrap().take().expect("the record is read once");
        Ok(GetObjectReader { reader: Box::new(BrokenBody(Some(failure))), obj_info: ObjectInfo::default(), clean_up_fns: Vec::new(), once: std::sync::Once::new() })
    }

    async fn put_object(&self, _: &CancellationToken, _: ObjectRef<'_>, _: &mut PutObjReader, _: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        panic!("a load writes nothing")
    }
}

fn failing_store(failure: anyhow::Error) -> FailingStore {
    FailingStore { dirs: SysDirs::standard(), failure: std::sync::Mutex::new(Some(failure)) }
}

#[tokio::test]
async fn a_pool_record_that_is_lost_while_it_is_read_loads_as_a_node_that_never_decommissioned() {
    let store = failing_store(ObjectNotFound { bucket: ".s3lite.sys".to_string(), object: POOL_META_NAME.to_string(), ..Default::default() }.into());
    let mut loaded = PoolMeta::default();

    loaded.load(&Ctx::background(), &store, &[]).await.expect("a record that is gone is a fresh one");

    assert!(loaded.pools.is_empty(), "nothing was recorded");
}

#[tokio::test]
async fn a_pool_record_that_the_drives_fail_to_read_is_not_taken_for_a_fresh_one() {
    let store = failing_store(anyhow::anyhow!("the drives do not answer"));
    let mut loaded = PoolMeta::default();

    let error = loaded.load(&Ctx::background(), &store, &[]).await.expect_err("a read that failed says nothing about the record");

    assert!(error.to_string().contains("the drives do not answer"), "{error:#}");
}

#[tokio::test]
async fn a_pool_that_refuses_the_record_ends_the_periodic_write_with_its_failure() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.file_write_failure = Some(StorageError::DiskFull));
    let mut loaded = record(vec![pool("http://a1", Some(running()))]);
    loaded.dont_save = false;

    let error = loaded.update_after(&Ctx::background(), 0, &pools.server_pools, Duration::ZERO).await.unwrap_err();

    assert!(!s3lite_ctx::is_canceled(&error), "{error:#}");
}
