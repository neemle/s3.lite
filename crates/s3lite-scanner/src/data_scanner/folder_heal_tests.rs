use super::*;
use crate::cmd::{
    AppState, CachedFolder, DataFolderScan, HealResult, HealSlots, HealTask, OsMetrics,
    ScannerService, XlStorage, new_bg_heal_sequence, new_xl_storage_disk_id_check,
};
use crate::data_scanner::folder_scan::FolderScan;
use crate::scanner_drive_tests::{TempDrive, disk_version, metadata};
use s3lite_metacache::cmd::{MetadataResolutionParams, new_metacache_writer};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{DiskInfo, ObjectNotFound, StorageError, VersionNotFound};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry, DataUsageHashMap, SizeSummary};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;
use tokio::task::JoinHandle;

fn folder(enabled: bool, delay: bool) -> (FolderHeal, Arc<Mutex<Vec<String>>>) {
    let app = Box::leak(Box::new(AppState::new()));
    let tracked = Arc::new(Mutex::new(Vec::new()));
    let paths = tracked.clone();
    let healer = AbandonedHealer {
        svc: ScannerService::of(app), root: "/drive".into(), verbose: true, quorum: 2,
        log_prefix: "missing object:".into(),
        update_current_path: Arc::new(move |name| paths.lock().unwrap().push(name.into())),
        should_heal: Arc::new(move || enabled), we_sleep: Arc::new(move || delay),
        sequence: new_bg_heal_sequence(app),
        resolver: Arc::new(parking_lot::Mutex::new(MetadataResolutionParams {
            dir_quorum: 2, obj_quorum: 2, bucket: "bucket".into(), ..Default::default()
        })),
    };
    let heal = FolderHeal {
        healer: Arc::new(healer), bucket: "bucket".into(), ctx: Ctx::background().child(),
        found: Arc::new(AtomicBool::new(false)),
    };
    (heal, tracked)
}

fn worker(heal: &FolderHeal, replies: Vec<Option<Error>>) -> JoinHandle<Vec<HealTask>> {
    let routine = heal.healer.svc.heal.background_heal_routine();
    tokio::spawn(async move {
        let mut requests = Vec::new();
        let mut tasks = routine.tasks_rx.lock().await;
        for error in replies {
            let mut task = tokio::time::timeout(Duration::from_secs(2), tasks.recv()).await.unwrap().unwrap();
            task.resp_ch.take().unwrap().send(HealResult {
                result: admin_types::HealResultItem::default(), err: error,
            }).await.unwrap();
            requests.push(task);
        }
        requests
    })
}

#[tokio::test]
async fn matching_listing_entries_only_update_the_path_and_insufficient_drives_cancel() {
    let (heal, tracked) = folder(true, false);
    let mut opts = heal.options(&[], "prefix".into());
    (opts.agreed.as_mut().unwrap())(MetaCacheEntry { name: "prefix/doc".into(), ..Default::default() }).await;
    assert_eq!(*tracked.lock().unwrap(), ["prefix/doc"]);
    assert!(!heal.ctx.is_cancelled());
    assert!(!heal.found.load(Ordering::SeqCst));
    (opts.finished.as_mut().unwrap())(&[Some(anyhow!("drive offline"))]);
    assert!(heal.ctx.is_cancelled());
}

#[tokio::test]
async fn partial_listing_skips_when_healing_stops_or_no_drive_reports_a_candidate() {
    let (stopped, paths) = folder(false, false);
    let mut entries = MetaCacheEntries(vec![MetaCacheEntry::default()]);
    stopped.on_partial(&mut entries).await;
    assert!(stopped.ctx.is_cancelled());
    assert!(paths.lock().unwrap().is_empty());

    let (running, paths) = folder(true, false);
    running.on_partial(&mut entries).await;
    assert!(!running.ctx.is_cancelled());
    assert!(paths.lock().unwrap().is_empty());
}

#[tokio::test]
async fn partial_listing_uses_a_candidate_below_quorum_and_heals_unreadable_metadata_by_key() {
    let (heal, paths) = folder(true, true);
    let replies = worker(&heal, vec![None]);
    let mut entries = MetaCacheEntries(vec![MetaCacheEntry {
        name: "prefix/doc".into(), metadata: b"truncated".to_vec(), ..Default::default()
    }]);
    let mut opts = heal.options(&[], "prefix".into());
    (opts.partial.as_mut().unwrap())(&mut entries, &[]).await;
    let tasks = replies.await.unwrap();
    assert_eq!(tasks[0].bucket, "bucket");
    assert_eq!(tasks[0].object, "prefix/doc");
    assert_eq!(tasks[0].version_id, "");
    assert!(heal.found.load(Ordering::SeqCst));
    assert_eq!(*paths.lock().unwrap(), ["prefix/doc"]);
}

#[tokio::test]
async fn partial_listing_resolves_a_directory_with_quorum_without_queueing_an_object() {
    let (heal, paths) = folder(true, false);
    let directory = MetaCacheEntry { name: "prefix/".into(), ..Default::default() };
    let mut entries = MetaCacheEntries(vec![directory.clone(), directory]);
    heal.on_partial(&mut entries).await;
    assert_eq!(*paths.lock().unwrap(), ["prefix/"]);
    assert!(!heal.found.load(Ordering::SeqCst));
}

#[tokio::test]
async fn version_healing_counts_successes_even_if_other_versions_are_gone_or_unreadable() {
    let (heal, _) = folder(true, false);
    let replies = worker(&heal, vec![
        Some(ObjectNotFound::default().into()), Some(VersionNotFound::default().into()),
        None, Some(anyhow!("disk I/O")),
    ]);
    let version_info: Vec<_> = (1..=4).map(|seconds| {
        disk_version("prefix/doc", seconds, Timestamp::from_secs_nanos(seconds, 0))
    }).collect();
    let ids: Vec<_> = version_info.iter().rev().map(|version| version.version_id.clone()).collect();
    let mut entry = MetaCacheEntry {
        name: "prefix/doc".into(), metadata: metadata(version_info), ..Default::default()
    };
    let mut report = HashMap::new();
    heal.heal_versions(&mut entry, &mut report).await;
    let requests: Vec<_> = replies.await.unwrap().into_iter().map(|task| task.version_id).collect();
    assert_eq!(requests, ids);
    assert_eq!((&report["versions"], &report["success_versions"], &report["failed_versions"]),
        (&"4".into(), &"1".into(), &"3".into()));
    assert!(heal.found.load(Ordering::SeqCst));
}

#[tokio::test]
async fn failed_whole_object_heals_do_not_mark_the_folder_as_found() {
    let (heal, _) = folder(true, false);
    let replies = worker(&heal, vec![
        Some(ObjectNotFound::default().into()), Some(VersionNotFound::default().into()), Some(anyhow!("quorum loss")),
    ]);
    for object in ["prefix/vanished", "prefix/old", "prefix/offline"] {
        heal.heal_unreadable(object).await;
        assert!(!heal.found.load(Ordering::SeqCst));
    }
    let requests: Vec<_> = replies.await.unwrap().into_iter().map(|task| task.object).collect();
    assert_eq!(requests, ["prefix/vanished", "prefix/old", "prefix/offline"]);
}

struct ListingHost {
    base: DefaultXlStorageHost,
    records: Result<Vec<MetaCacheEntry>, StorageError>,
}

#[async_trait::async_trait]
impl XlStorageHost for ListingHost {
    fn trace(&self) -> TraceBus { self.base.trace() }
    fn os_metrics(&self) -> &OsMetrics { self.base.os_metrics() }

    async fn walk_dir(&self, _: &XlStorage, _: &Ctx, opts: WalkDirOptions, writer: WalkDirWriter) -> Result<()> {
        assert_eq!((opts.bucket.as_str(), opts.base_dir.trim_end_matches('/')), ("bucket", "prefix"));
        assert!(opts.recursive && opts.report_not_found);
        let entries = self.records.as_ref().map_err(|error| *error)?;
        let mut stream = new_metacache_writer(writer, 0);
        stream.write(entries.clone()).await?;
        stream.close().await
    }
}

fn listing(temp: &TempDrive, records: Result<Vec<MetaCacheEntry>, StorageError>) -> Arc<dyn StorageAPI> {
    let host = Arc::new(ListingHost { base: DefaultXlStorageHost::new(), records });
    new_xl_storage_disk_id_check(temp.drive_with_host(DiskInfo::default, host), false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_partial_drive_listing_heals_an_abandoned_object_and_requests_its_bucket_once() {
    let (mut heal, paths) = folder(true, false);
    Arc::get_mut(&mut heal.healer).unwrap().quorum = 1;
    heal.healer.resolver.lock().bucket.clear();
    let replies = worker(&heal, vec![None, None]);
    let temp = TempDrive::new();
    let version = disk_version("prefix/doc", 11, Timestamp::now());
    let id = version.version_id.clone();
    let entry = MetaCacheEntry { name: "prefix/doc".into(), metadata: metadata(vec![version]), ..Default::default() };
    let disks = [listing(&temp, Ok(vec![entry])), listing(&temp, Ok(Vec::new()))];
    let found = heal.healer.heal_folder(&heal.ctx, &disks, "bucket/prefix").await;
    assert!(found);
    let tasks = replies.await.unwrap();
    assert_eq!((tasks[0].bucket.as_str(), tasks[0].object.as_str()), ("bucket", ""));
    assert_eq!((tasks[1].object.as_str(), tasks[1].version_id.as_str()), ("prefix/doc", id.as_str()));
    assert_eq!(*paths.lock().unwrap(), ["bucket/prefix", "prefix/doc"]);
    assert!(!heal.healer.heal_folder(&heal.ctx, &disks[1..], "bucket/prefix").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_folder_or_unavailable_drive_has_no_object_to_heal() {
    let (mut heal, _) = folder(true, false);
    Arc::get_mut(&mut heal.healer).unwrap().quorum = 1;
    let temp = TempDrive::new();
    for error in [StorageError::FileNotFound, StorageError::DiskNotFound] {
        let disk = listing(&temp, Err(error));
        let found = heal.healer.heal_folder(&heal.ctx, &[disk], "bucket/prefix").await;
        assert!(!found);
    }
}

fn scanner_with_missing_replica(temp: &TempDrive, heal: &FolderHeal) -> crate::cmd::FolderScanner {
    temp.write("bucket/prefix/doc", b"restored");
    let version = disk_version("prefix/doc", 8, Timestamp::now());
    let entry = MetaCacheEntry { name: "prefix/doc".into(), metadata: metadata(vec![version]), ..Default::default() };
    let mut cache = DataUsageCache::default();
    cache.info.name = "bucket".into();
    let scan = DataFolderScan {
        svc: heal.healer.svc, disks: vec![listing(temp, Ok(vec![entry])), listing(temp, Ok(Vec::new()))],
        drive: temp.drive(DiskInfo::default), cache, scan_mode: admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
        get_size: Arc::new(|_| Ok(SizeSummary { total_size: 8, ..Default::default() })),
    };
    let mut scanner = scan.folder_scanner(&heal.ctx, scan.drive.drive_path.clone(), Arc::new(|_| {}));
    scanner.should_heal = Arc::new(|| true);
    scanner
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recovered_abandoned_folder_is_rescanned_and_returned_to_the_usage_tree() {
    let (heal, _) = folder(true, false);
    let temp = TempDrive::new();
    let mut scanner = scanner_with_missing_replica(&temp, &heal);
    let mut root_usage = DataUsageEntry::default();
    let mut bucket = FolderScan::new(&mut scanner, &heal.ctx, CachedFolder {
        name: "bucket".into(), object_heal_prob_div: 1, parent: None,
    }, &mut root_usage);
    let abandoned = DataUsageHashMap::from(["bucket/prefix".to_owned()]);
    bucket.heal_abandoned(abandoned.clone()).await;
    assert!(bucket.scanner.new_cache.find("bucket/prefix").is_none());
    register_sequence(&heal);
    let allowed = AtomicUsize::new(0);
    bucket.scanner.should_heal = Arc::new(move || allowed.fetch_add(1, Ordering::SeqCst) == 0);
    bucket.heal_abandoned(abandoned.clone()).await;
    assert!(bucket.scanner.new_cache.find("bucket/prefix").is_none());

    bucket.scanner.should_heal = Arc::new(|| true);
    let partial = bucket.scanner.disks[0].clone();
    bucket.scanner.disks[0] = bucket.scanner.disks[1].clone();
    let replies = worker(&heal, vec![None]);
    bucket.heal_abandoned(abandoned.clone()).await;
    assert_eq!(replies.await.unwrap()[0].object, "");
    assert!(bucket.scanner.new_cache.find("bucket/prefix").is_none());

    bucket.scanner.disks[0] = partial;
    let replies = worker(&heal, vec![None, None]);
    bucket.heal_abandoned(abandoned).await;
    assert_eq!(replies.await.unwrap().len(), 2);
    let recovered = bucket.scanner.new_cache.find("bucket/prefix").unwrap();
    assert_eq!((recovered.size, recovered.objects), (8, 1));
}

fn register_sequence(heal: &FolderHeal) {
    let state = heal.healer.svc.heal.background_heal_state();
    state.rw_mutex.write().heal_seq_map.insert("/".into(), heal.healer.sequence.clone());
}
