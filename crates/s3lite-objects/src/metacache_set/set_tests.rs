//! The list quorum a client asks for and the choice of the drives whose counters of writes and deletes agree with most of the
//! set, which a listing trusts.

use crate::cmd::*;
use crate::prelude::*;
use s3lite_types::cmd::DiskInfo;
fn info(writes: u64, deletes: u64, error: &str) -> DiskInfo {
    let mut info = DiskInfo::default();
    info.metrics.total_writes = writes;
    info.metrics.total_deletes = deletes;
    info.error = error.to_string();
    info
}

#[test]
fn the_list_quorum_names_how_many_drives_must_answer() {
    assert_eq!(get_list_quorum("disk", 8), 1);
    assert_eq!(get_list_quorum("reduced", 8), 2);
    assert_eq!(get_list_quorum("optimal", 8), 4);
    assert_eq!(get_list_quorum("optimal", 5), 3);
    assert_eq!(get_list_quorum("auto", 8), -1, "the set decides");
    assert_eq!(get_list_quorum("strict", 8), 8);
    assert_eq!(get_list_quorum("anything else", 6), 6, "an unknown quorum is the strict one");
}

#[test]
fn the_counters_of_writes_and_deletes_that_the_drives_agree_on_are_the_common_ones() {
    let agreeing = [info(5, 1, ""), info(5, 1, ""), info(5, 1, ""), info(5, 1, "")];
    assert_eq!(calc_common_writes_deletes(&agreeing, 2), (5, 1));

    let scattered = [info(1, 10, ""), info(2, 20, ""), info(3, 30, ""), info(4, 40, "")];
    assert_eq!(calc_common_writes_deletes(&scattered, 2), (0, 0), "no two drives agree: there is no common value");
    assert_eq!(calc_common_writes_deletes(&[], 1), (0, 0));
}

#[test]
fn the_common_counter_leaves_out_the_drives_that_reported_an_error() {
    let infos = [info(4, 6, ""), info(4, 6, ""), info(10, 10, "drive is faulty"), info(10, 10, "drive is faulty"), info(10, 10, "drive is faulty")];

    assert_eq!(calc_common_counter(&infos, 2), 10, "the three drives with an error are no majority");
    assert_eq!(calc_common_counter(&infos, 3), 0, "the two that answered are fewer than the quorum");
}

#[test]
fn a_tied_listing_quorum_prefers_the_drives_with_the_higher_counter() {
    let infos = [info(5, 4, ""), info(8, 1, ""), info(5, 4, ""), info(8, 1, "")];
    assert_eq!(calc_common_writes_deletes(&infos, 2), (8, 4));
    assert_eq!(calc_common_writes_deletes(&infos, 3), (0, 0));
}

#[test]
fn the_drives_that_lag_behind_the_common_counter_are_left_out_of_the_listing() {
    let infos = [info(6, 4, ""), info(6, 4, ""), info(6, 4, ""), info(2, 1, "")];
    let drives: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; infos.len()];

    let (kept_drives, kept_infos) = get_quorum_disk_infos(&drives, &infos, 3);

    assert_eq!((kept_drives.len(), kept_infos.len()), (3, 3), "the drive that missed writes and deletes is not asked");
    assert!(kept_infos.iter().all(|kept| kept.metrics.total_writes == 6));
    assert_eq!(get_quorum_disks(&drives, &infos, 3).len(), 3);

    let no_quorum = get_quorum_disks(&drives, &infos, 4);
    assert_eq!(no_quorum.len(), 4, "without a common counter every drive is a candidate");
}

#[test]
fn the_value_that_most_drives_report_is_the_common_one_whatever_the_order_of_the_values() {
    // three drives report 5 writes and one reports 7: every run must choose 5 (the map of the counts is walked in a different order each time)
    for _ in 0..200 {
        let infos = [info(5, 0, ""), info(5, 0, ""), info(5, 0, ""), info(7, 0, "")];
        assert_eq!(calc_common_writes_deletes(&infos, 2).0, 5);
    }
}

#[test]
fn divergent_walk_snapshots_request_a_fresh_read_only_for_a_qualified_latest_listing() {
    use crate::object_version_revision_tests::object_info;
    use crate::restore_generation_tests::erasure_set;

    let name = "report.csv";
    let old = object_info();
    let mut recent = old.clone();
    recent.version_id = "33333333-3333-4333-8333-333333333333".into();
    recent.mod_time = recent.mod_time + std::time::Duration::from_secs(30);
    let entry = |version| {
        let mut metadata = XlMetaV2::default();
        metadata.add_version(version).unwrap();
        MetaCacheEntry { name: name.into(), metadata: metadata.append_to(Vec::new()).unwrap(), ..Default::default() }
    };
    let snapshots = MetaCacheEntries(vec![entry(old), entry(recent)]);
    let set = Arc::new(erasure_set(vec![None; 4]));
    let mut params = MetadataResolutionParams {
        bucket: "reports".into(), dir_quorum: 2, obj_quorum: 2, requested_versions: 1, ..Default::default()
    };
    let pending = set.resolve_list_entry(&mut snapshots.clone(), &[None, None], &mut params).unwrap();
    assert_eq!(pending.name, name);
    assert!(pending.metadata.is_empty());
    let owner = pending.listing_set.unwrap().downcast::<ErasureObjects>().unwrap();
    assert!(Arc::ptr_eq(&owner, &set));

    params.requested_versions = 0;
    assert!(set.resolve_list_entry(&mut snapshots.clone(), &[None, None], &mut params).is_none());
    params.requested_versions = 1;
    params.obj_quorum = 3;
    assert!(set.resolve_list_entry(&mut snapshots.clone(), &[None, None], &mut params).is_none());
    assert!(set.resolve_list_entry(&mut MetaCacheEntries::default(), &[None, None], &mut params).is_none());
}

#[test]
fn a_directory_copy_in_a_group_of_divergent_snapshots_is_never_counted_as_a_copy_of_the_object() {
    use crate::object_version_revision_tests::object_info;
    use crate::restore_generation_tests::erasure_set;

    let mut metadata = XlMetaV2::default();
    metadata.add_version(object_info()).unwrap();
    let object = MetaCacheEntry {
        name: "report.csv".into(),
        metadata: metadata.append_to(Vec::new()).unwrap(),
        ..Default::default()
    };
    let directory = MetaCacheEntry {
        name: "report.csv/".into(),
        ..Default::default()
    };

    let set = Arc::new(erasure_set(vec![None; 4]));
    let mut params = MetadataResolutionParams {
        bucket: "reports".into(), dir_quorum: 2, obj_quorum: 2, requested_versions: 1, ..Default::default()
    };

    assert!(
        set
            .resolve_list_entry(&mut MetaCacheEntries(vec![directory, object]), &[None, None], &mut params)
            .is_none(),
        "one drive listed a directory and only one listed the object, which is below the object quorum"
    );
}

#[tokio::test]
async fn automatic_listing_reports_unavailable_when_every_drive_is_offline() {
    use crate::restore_generation_tests::erasure_set;
    use s3lite_ctx::Ctx;

    let set = Arc::new(erasure_set(vec![None; 8]));
    let options = ListPathOptions { bucket: "reports".into(), ask_disks: "auto".into(), ..Default::default() };
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let error = set.list_path(&Ctx::background(), options, &send).await.unwrap_err();
    assert_eq!(error.to_string(), "listPathRaw: 0 drives provided");
    drop(send);
    assert!(receive.recv().await.is_none());
}

#[test]
fn missing_cache_blocks_are_classified_by_their_typed_storage_cause() {
    use super::quorum_common::is_missing_block;

    for missing in [StorageError::FileNotFound, StorageError::FileVersionNotFound, StorageError::VolumeNotFound] {
        let error = Error::new(missing).context("reading the listing cache");
        assert!(is_missing_block(&error));
    }
    assert!(!is_missing_block(&Error::new(StorageError::DiskNotFound)));
    assert!(!is_missing_block(&Error::new(StorageError::FileAccessDenied)));
    assert!(!is_missing_block(&anyhow::anyhow!("cache file not found")));
}

#[tokio::test]
async fn an_in_memory_cache_entry_keeps_its_metadata_and_a_closed_receiver_is_harmless() {
    use super::quorum_common::deliver_entry;
    use s3lite_ctx::Ctx;

    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let entry = MetaCacheEntry {
        name: "reports/monthly".to_owned(),
        metadata: vec![7, 9],
        reusable: true,
        ..Default::default()
    };
    deliver_entry(&send, &ctx, entry.clone()).await;
    let reported = receive.try_recv().unwrap();
    assert_eq!(reported.name, entry.name);
    assert_eq!(reported.metadata, [7, 9]);
    assert!(reported.reusable);

    drop(receive);
    deliver_entry(&send, &ctx, entry).await;
    assert!(send.is_closed());
    assert!(ctx.err().is_none());
}

#[tokio::test]
async fn canceling_a_cache_listing_discards_an_entry_waiting_for_channel_capacity() {
    use super::quorum_common::deliver_entry;
    use s3lite_ctx::Ctx;
    use tokio::sync::mpsc::error::TryRecvError;

    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let first = MetaCacheEntry { name: "reports/first".into(), ..Default::default() };
    deliver_entry(&send, &ctx, first).await;
    let waiting = MetaCacheEntry { name: "reports/second".into(), ..Default::default() };
    let mut pending = deliver_entry(&send, &ctx, waiting);
    assert!(futures::poll!(pending.as_mut()).is_pending());

    ctx.cancel();
    pending.await;
    assert_eq!(receive.try_recv().unwrap().name, "reports/first");
    assert!(matches!(receive.try_recv(), Err(TryRecvError::Empty)));
}
