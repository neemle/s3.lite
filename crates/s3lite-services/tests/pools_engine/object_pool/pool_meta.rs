//! The pool metadata (`pool.bin`): the decommission state of every pool, its buckets, its persisted form.
use crate::env::msgp;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_pool_admin::pool_decommission::ErasureServerPoolsPoolDecommission5;
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool_decom::{POOL_META_VERSION, PoolMeta, PoolMetaCorrupt};
use s3lite_pools::pool_admin_types::PoolSpaceInfo;
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketMetadataStore, PoolOpError, pools};
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, TierConfigEditing};
use s3lite_service_core::cmd::pools_types::{DecomBucketInfo, PoolDecommissionInfo, PoolStatus};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;

fn meta(count: usize) -> PoolMeta {
    let pools = (0..count).map(|id| PoolStatus { id: id as i32, cmd_line: format!("pool-{id}"), ..Default::default() }).collect();
    PoolMeta { version: POOL_META_VERSION, pools, dont_save: false }
}

fn space() -> PoolSpaceInfo {
    PoolSpaceInfo { free: 40, total: 100, used: 60 }
}

fn bucket(name: &str, prefix: &str) -> DecomBucketInfo {
    DecomBucketInfo { name: name.to_string(), prefix: prefix.to_string() }
}

fn decommission_of(meta: &PoolMeta, index: usize) -> &PoolDecommissionInfo {
    meta.pools[index].decommission.as_ref().expect("the pool is being decommissioned")
}

#[test]
fn a_pool_decommission_starts_with_the_space_of_the_pool_and_refuses_a_second_one_while_it_runs() {
    let mut metadata = meta(3);
    metadata.decommission(1, space()).unwrap();
    let started = decommission_of(&metadata, 1);
    assert_eq!((started.start_size, started.current_size, started.total_size), (40, 40, 100));
    assert!(!started.complete && !started.failed && !started.canceled);
    assert!(metadata.pools[0].decommission.is_none());

    let error = metadata.decommission(1, space()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &PoolOpError::DecommissionAlreadyRunning));
}

#[test]
fn a_finished_decommission_can_be_started_again() {
    for finish in [PoolMeta::decommission_complete, PoolMeta::decommission_failed, PoolMeta::decommission_cancel] {
        let mut metadata = meta(2);
        metadata.decommission(0, space()).unwrap();
        assert!(finish(&mut metadata, 0));
        metadata.decommission(0, PoolSpaceInfo { free: 10, total: 100, used: 90 }).expect("a finished decommission starts again");
        let restarted = decommission_of(&metadata, 0);
        assert_eq!(restarted.start_size, 10);
        assert!(!restarted.complete && !restarted.failed && !restarted.canceled);
    }
}

#[test]
fn only_a_pool_with_a_decommission_is_suspended() {
    let mut metadata = meta(2);
    assert!(!metadata.is_suspended(0));
    metadata.decommission(0, space()).unwrap();
    assert!(metadata.is_suspended(0));
    assert!(!metadata.is_suspended(1));
    assert!(!metadata.is_suspended(7), "a pool that does not exist is not suspended");
}

#[test]
fn a_pool_without_a_decommission_cannot_complete_fail_or_cancel_it() {
    let mut metadata = meta(1);
    assert!(!metadata.decommission_complete(0));
    assert!(!metadata.decommission_failed(0));
    assert!(!metadata.decommission_cancel(0));
    assert!(metadata.pools[0].decommission.is_none());
}

#[test]
fn a_decommission_ends_in_one_state_and_a_canceled_one_stays_canceled() {
    let mut metadata = meta(1);
    metadata.decommission(0, space()).unwrap();
    assert!(metadata.decommission_complete(0));
    assert!(decommission_of(&metadata, 0).complete);
    assert!(!metadata.decommission_complete(0), "complete once");

    // a completed decommission can still be marked failed, and then canceled
    assert!(metadata.decommission_failed(0));
    let failed = decommission_of(&metadata, 0);
    assert!(failed.failed && !failed.complete && !failed.canceled);
    assert_eq!(failed.start_time, time_zero_for_tests());
    assert!(!metadata.decommission_failed(0), "failed once");

    assert!(metadata.decommission_cancel(0));
    let canceled = decommission_of(&metadata, 0);
    assert!(canceled.canceled && !canceled.failed && !canceled.complete);
    assert!(!metadata.decommission_cancel(0), "canceled once");
    assert!(!metadata.decommission_complete(0), "a canceled decommission does not complete");
    assert!(!metadata.decommission_failed(0), "a canceled decommission does not fail");
}

fn time_zero_for_tests() -> s3lite_time::Timestamp {
    PoolDecommissionInfo::default().start_time
}

#[test]
fn only_the_decommissions_that_are_neither_complete_nor_canceled_are_resumed() {
    let mut metadata = meta(5);
    metadata.decommission(1, space()).unwrap();
    metadata.decommission(2, space()).unwrap();
    metadata.decommission(3, space()).unwrap();
    metadata.decommission(4, space()).unwrap();
    assert!(metadata.decommission_complete(2));
    assert!(metadata.decommission_cancel(3));
    assert!(metadata.decommission_failed(4));

    let resumable: Vec<i32> = metadata.return_resumable_pools().iter().map(|pool| pool.id).collect();
    assert_eq!(resumable, vec![1, 4], "a running and a failed decommission are resumed, none, complete and canceled are not");
}

#[test]
fn the_buckets_of_a_decommission_are_queued_once_tracked_and_retired() {
    let mut metadata = meta(2);
    assert!(metadata.pending_buckets(0).is_empty(), "no decommission, nothing pending");
    assert!(!metadata.is_bucket_decommissioned(0, "photos"));
    assert!(!metadata.bucket_done(0, &bucket("photos", "")));
    metadata.track_current_bucket_object(0, "photos", "cat.jpg");
    assert!(metadata.pools[0].decommission.is_none(), "tracking does not start a decommission");

    metadata.decommission(0, space()).unwrap();
    metadata.queue_buckets(0, &[bucket("photos", ""), bucket(".sys", "config/"), bucket("photos", "")]);
    let pending = metadata.pending_buckets(0);
    assert_eq!(pending.iter().map(|pending| (pending.name.as_str(), pending.prefix.as_str())).collect::<Vec<_>>(), vec![("photos", ""), (".sys", "config/")], "a bucket is queued once");
    assert_eq!(decommission_of(&metadata, 0).bucket, ".sys", "the last pushed bucket is the current one");

    metadata.track_current_bucket_object(0, "photos", "cat.jpg");
    let tracking = decommission_of(&metadata, 0);
    assert_eq!((tracking.bucket.as_str(), tracking.object.as_str()), ("photos", "cat.jpg"));

    assert!(metadata.bucket_done(0, &bucket("photos", "")));
    assert!(metadata.is_bucket_decommissioned(0, "photos"));
    let after = decommission_of(&metadata, 0);
    assert_eq!((after.bucket.as_str(), after.object.as_str()), ("", ""), "the tracker of the retired bucket is cleared");
    assert_eq!(after.queued_buckets, vec![".sys/config/".to_string()]);
    assert!(!metadata.bucket_done(0, &bucket("photos", "")), "a bucket that is not queued is not retired again");
    assert!(!metadata.is_bucket_decommissioned(0, "videos"));
}

#[test]
fn a_bucket_is_not_queued_behind_a_decommissioned_one() {
    let mut info = PoolDecommissionInfo { queued_buckets: vec!["a".to_string()], decommissioned_buckets: vec!["a".to_string()], ..Default::default() };
    info.bucket_push(&bucket("b", ""));
    assert_eq!(info.queued_buckets, vec!["a".to_string()]);
    assert_eq!(info.bucket, "");
}

#[test]
fn popping_another_bucket_keeps_the_tracker() {
    let mut info = PoolDecommissionInfo::default();
    info.bucket_push(&bucket("a", ""));
    info.bucket_push(&bucket("b", ""));
    info.bucket = "b".to_string();
    info.object = "key".to_string();
    assert!(info.bucket_pop("a"));
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("b", "key"));
    assert!(!info.bucket_pop("zzz"));
    assert_eq!(info.decommissioned_buckets, vec!["a".to_string(), "zzz".to_string()]);
}

#[test]
fn items_are_counted_as_moved_or_failed_only_while_a_decommission_runs() {
    let mut metadata = meta(2);
    metadata.count_item(0, 10, false);
    assert!(metadata.pools[0].decommission.is_none());

    metadata.decommission(0, space()).unwrap();
    metadata.count_item(0, 10, false);
    metadata.count_item(0, 5, false);
    metadata.count_item(0, 7, true);
    let counted = decommission_of(&metadata, 0);
    assert_eq!((counted.items_decommissioned, counted.bytes_done, counted.items_decommission_failed, counted.bytes_failed), (2, 15, 1, 7));
}

#[tokio::test]
async fn the_pool_metadata_is_persisted_only_when_a_decommission_state_changes_after_its_interval() {
    let ctx = Ctx::background();
    let mut metadata = meta(1);
    let error = metadata.update_after(&ctx, 0, &[], Duration::ZERO).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a pool without a decommission has nothing to persist");

    metadata.decommission(0, space()).unwrap();
    assert!(!metadata.update_after(&ctx, 0, &[], Duration::from_secs(3600)).await.unwrap(), "the last update is recent");
    metadata.pools[0].last_update = utc_now() - chrono::Duration::seconds(120);
    assert!(metadata.update_after(&ctx, 0, &[], Duration::from_secs(60)).await.unwrap());
    assert!(utc_now() - metadata.pools[0].last_update < chrono::Duration::seconds(60), "the update time moved");

    metadata.dont_save = true;
    metadata.save(&ctx, &[]).await.expect("nothing is saved before the metadata was loaded");
}

#[test]
fn a_pool_meta_file_is_decoded_only_when_its_header_and_content_are_valid() {
    let saved = |header: [u8; 4], payload: &[u8]| {
        let mut data = header.to_vec();
        data.extend_from_slice(payload);
        data
    };
    let good = meta(2).marshal_msg(Vec::new()).unwrap();
    let valid_header = [1, 0, 1, 0];

    let mut decoded = PoolMeta::default();
    decoded.decode(&saved(valid_header, &good)).unwrap();
    assert_eq!(decoded.pools.len(), 2);
    assert_eq!(decoded.pools[1].cmd_line, "pool-1");

    let corrupt = |data: Vec<u8>| -> String {
        let error = PoolMeta::default().decode(&data).unwrap_err();
        assert!(s3lite_errkit::find::<_, PoolMetaCorrupt>(&error).is_some(), "{error}");
        error.to_string()
    };
    assert_eq!(corrupt(vec![1, 0, 1]), "poolMeta: no data");
    assert!(corrupt(saved([2, 0, 1, 0], &good)).contains("unknown format: 2"));
    assert!(corrupt(saved([1, 0, 9, 0], &good)).contains("unknown version: 9"));
    assert!(!corrupt(saved(valid_header, &good[..good.len() - 3])).is_empty(), "a truncated body is corrupt");
    let mut other_version = meta(1);
    other_version.version = 5;
    assert!(corrupt(saved(valid_header, &other_version.marshal_msg(Vec::new()).unwrap())).contains("unexpected pool meta version: 5"));
}

#[test]
fn the_decommission_state_survives_the_msgpack_encoding_and_every_truncation_of_it_is_refused() {
    let mut metadata = meta(2);
    metadata.decommission(1, space()).unwrap();
    metadata.queue_buckets(1, &[bucket("photos", ""), bucket("docs", "2024/")]);
    metadata.count_item(1, 100, false);
    metadata.count_item(1, 50, true);
    metadata.track_current_bucket_object(1, "photos", "cat.jpg");
    {
        let info = metadata.pools[1].decommission.as_mut().unwrap();
        info.prefix = "cats/".to_string();
        info.decommissioned_buckets.push("old".to_string());
        info.complete = true;
        info.failed = true;
        info.canceled = true;
    }
    let bytes = metadata.marshal_msg(Vec::new()).unwrap();

    let mut decoded = PoolMeta::default();
    let rest = decoded.unmarshal_msg(&bytes).unwrap();
    assert!(rest.is_empty());
    assert_eq!(decoded.version, 1);
    assert!(decoded.pools[0].decommission.is_none(), "a nil decommission stays nil");
    let before = decommission_of(&metadata, 1);
    let after = decommission_of(&decoded, 1);
    assert_eq!(after.queued_buckets, before.queued_buckets);
    assert_eq!(after.decommissioned_buckets, before.decommissioned_buckets);
    assert_eq!((after.bucket.as_str(), after.prefix.as_str(), after.object.as_str()), ("photos", "cats/", "cat.jpg"));
    assert_eq!((after.items_decommissioned, after.bytes_done, after.items_decommission_failed, after.bytes_failed), (1, 100, 1, 50));
    assert_eq!((after.start_size, after.current_size, after.total_size), (40, 40, 100));
    assert!(after.complete && after.failed && after.canceled);
    assert_eq!(after.start_time, before.start_time);
    assert_eq!(decoded.marshal_msg(Vec::new()).unwrap(), bytes, "the encoding is stable");

    for length in 0..bytes.len() {
        assert!(PoolMeta::default().unmarshal_msg(&bytes[..length]).is_err(), "a prefix of {length} bytes is complete");
    }
}

#[test]
fn unknown_keys_of_the_pool_metadata_are_skipped() {
    let mut bytes = msgp::append_map_header(Vec::new(), 3);
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "value");
    bytes = msgp::append_string(bytes, "v");
    bytes = msgp::append_int(bytes, 1);
    bytes = msgp::append_string(bytes, "pls");
    bytes = msgp::append_array_header(bytes, 1);
    bytes = msgp::append_map_header(bytes, 2);
    bytes = msgp::append_string(bytes, "id");
    bytes = msgp::append_int(bytes, 4);
    bytes = msgp::append_string(bytes, "unknown");
    bytes = msgp::append_nil(bytes);

    let mut decoded = PoolMeta::default();
    decoded.unmarshal_msg(&bytes).unwrap();
    assert_eq!((decoded.version, decoded.pools.len(), decoded.pools[0].id), (1, 1, 4));

    let mut status = PoolStatus::default();
    let wrong_type = msgp::append_string(msgp::append_string(msgp::append_map_header(Vec::new(), 1), "dec"), "not a map");
    assert!(status.unmarshal_msg(&wrong_type).is_err());
}

#[test]
fn duplicates_of_the_pool_status_do_not_share_state() {
    let mut original = PoolStatus { id: 3, cmd_line: "pool".to_string(), ..Default::default() };
    original.decommission = Some(PoolDecommissionInfo { queued_buckets: vec!["a".to_string()], bucket: "a".to_string(), ..Default::default() });
    let mut copy = original.duplicate();
    copy.decommission.as_mut().unwrap().queued_buckets.push("b".to_string());
    assert_eq!(original.decommission.as_ref().unwrap().queued_buckets.len(), 1);
    assert_eq!(copy.id, 3);
    assert!(PoolStatus::default().duplicate().decommission.is_none());
    assert_eq!(bucket("photos", "a/b").to_string(), "photos/a/b");
}
