use super::*;
use super::disk::Disk;
use super::raw_storage_fixture_tests::{WalkDisk, WalkResult};
use crate::cmd::{MetaCacheEntries, MetaCacheEntry};
use crate::cmd::listing_fixtures_tests::{object, stream, version, versions};
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::storage_errors::StorageError;
use std::sync::{Arc, Mutex};

fn disk(drive: &Arc<WalkDisk>) -> Disk {
    Some(drive.clone())
}

#[derive(Default)]
struct WalkResults {
    agreed: Vec<String>,
    partial: Vec<Vec<String>>,
    finished: Vec<Vec<Option<String>>>,
}

fn observe(disks: Vec<Disk>, min_disks: i32) -> (ListPathRawOptions, Arc<Mutex<WalkResults>>) {
    let results = Arc::new(Mutex::new(WalkResults::default()));
    let all = results.clone();
    let mix = results.clone();
    let end = results.clone();
    let options = ListPathRawOptions {
        disks, min_disks, bucket: "archives".into(), path: "year/".into(), recursive: true,
        filter_prefix: "report".into(), forward_to: "year/report-a".into(), report_not_found: true, per_disk_limit: 40,
        agreed: Some(Box::new(move |entry: MetaCacheEntry| {
            all.lock().unwrap().agreed.push(entry.name);
            Box::pin(std::future::ready(()))
        })),
        partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _errors: &[Option<Error>]| {
            mix.lock().unwrap().partial.push(entries.names());
            Box::pin(std::future::ready(()))
        })),
        finished: Some(Box::new(move |errors: &[Option<Error>]| {
            end.lock().unwrap().finished.push(errors.iter().map(|error| error.as_ref().map(ToString::to_string)).collect());
        })),
        ..Default::default()
    };
    (options, results)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_drive_with_an_earlier_name_changes_the_round_and_equal_names_are_compared_before_agreeing() {
    let name = "year/report-b";
    let third = "year/report-c";
    let a = Arc::new(WalkDisk::new("drive-a", WalkResult::Listing(stream(vec![object(name), object(third), object("year/report-d")]).await)));
    let b = Arc::new(WalkDisk::new("drive-b", WalkResult::Listing(stream(vec![
        object("year/report-a"), versions(name, [version(name, 1, 100, false), version(name, 2, 200, true)]), object(third), object("year/report-f"),
    ]).await)));
    let (options, results) = observe(vec![disk(&a), disk(&b)], 1);
    list_path_raw(&Ctx::background(), options).await.unwrap();
    let results = results.lock().unwrap();
    assert_eq!(results.partial, [["", "year/report-a"], [name, name], ["year/report-d", ""], ["", "year/report-f"]]);
    assert_eq!(results.agreed, [third]);
    assert!(results.finished.is_empty());
    let observed = a.requests.lock().unwrap();
    let walked = observed.first().unwrap();
    assert_eq!((&*walked.bucket, &*walked.base_dir, &*walked.filter_prefix, &*walked.forward_to), ("archives", "year/", "report", "year/report-a"));
    assert!(walked.recursive && walked.report_not_found);
    assert_eq!(walked.limit, 40);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fallback_walks_skip_absent_and_offline_drives_then_retry_storage_errors() {
    let mut offline = WalkDisk::new("offline", WalkResult::WorkerFailure("offline drive must not be walked"));
    offline.online = false;
    let offline = Arc::new(offline);
    let failed = Arc::new(WalkDisk::new("failed-fallback", WalkResult::StorageFailure(StorageError::DiskNotFound)));
    let recovered = Arc::new(WalkDisk::new("working-fallback", WalkResult::Listing(stream(vec![object("year/report-found")]).await)));
    let (mut options, results) = observe(vec![None], 1);
    options.fallback_disks = vec![None, disk(&offline), disk(&failed), disk(&recovered)];
    list_path_raw(&Ctx::background(), options).await.unwrap();
    assert!(offline.requests.lock().unwrap().is_empty());
    assert_eq!(failed.requests.lock().unwrap().len(), 1);
    assert_eq!(recovered.requests.lock().unwrap().len(), 1);
    assert_eq!(results.lock().unwrap().agreed, ["year/report-found"]);

    let broken = Arc::new(WalkDisk::new("broken", WalkResult::WorkerFailure("worker disconnected")));
    let (mut options, results) = observe(vec![disk(&broken)], 1);
    options.fallback_disks = vec![disk(&recovered)];
    let error = list_path_raw(&Ctx::background(), options).await.unwrap_err();
    assert_eq!(error.to_string(), "drive: broken returned err: worker disconnected");
    assert_eq!(recovered.requests.lock().unwrap().len(), 1);
    assert_eq!(results.lock().unwrap().finished.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_replica_can_be_reported_without_losing_the_healthy_listing() {
    let healthy = Arc::new(WalkDisk::new("healthy", WalkResult::Listing(stream(vec![object("year/report-1"), object("year/report-2")]).await)));
    let (options, results) = observe(vec![None, disk(&healthy)], 1);
    list_path_raw(&Ctx::background(), options).await.unwrap();
    let results = results.lock().unwrap();
    assert_eq!(results.partial, [["", "year/report-1"], ["", "year/report-2"]]);
    assert_eq!(results.finished.len(), 1);
    assert!(results.finished[0][0].as_ref().unwrap().contains("drive: <nil>"));
    assert!(results.finished[0][1].is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn volume_and_path_absence_retain_their_types_and_cancellation_stops_a_walk() {
    let context = Ctx::background();
    for missing in [StorageError::VolumeNotFound, StorageError::FileNotFound] {
        let drive = Arc::new(WalkDisk::new("missing", WalkResult::StorageFailure(missing)));
        let options = ListPathRawOptions { disks: vec![disk(&drive)], min_disks: 1, ..Default::default() };
        assert!(s3lite_errkit::has(&list_path_raw(&context, options).await.unwrap_err(), &missing));
    }
    assert_eq!(list_path_raw(&context, ListPathRawOptions::default()).await.unwrap_err().to_string(), "listPathRaw: 0 drives provided");

    let healthy = Arc::new(WalkDisk::new("healthy", WalkResult::Listing(stream(vec![object("year/report")]).await)));
    let options = ListPathRawOptions { disks: vec![disk(&healthy)], min_disks: 1, ..Default::default() };
    list_path_raw(&context, options).await.unwrap();
    let options = ListPathRawOptions { disks: vec![None, disk(&healthy)], min_disks: 1, ..Default::default() };
    list_path_raw(&context, options).await.unwrap();
    let second = Arc::new(WalkDisk::new("replica", WalkResult::Listing(stream(vec![object("year/report")]).await)));
    for missing in [StorageError::VolumeNotFound, StorageError::FileNotFound] {
        let unavailable = Arc::new(WalkDisk::new("missing", WalkResult::StorageFailure(missing)));
        let options = ListPathRawOptions { disks: vec![disk(&unavailable), disk(&healthy), disk(&second)], min_disks: 1, ..Default::default() };
        list_path_raw(&context, options).await.unwrap();
    }

    context.cancel();
    let options = ListPathRawOptions { disks: vec![None], min_disks: 1, ..Default::default() };
    let error = list_path_raw(&context, options).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled));
}
