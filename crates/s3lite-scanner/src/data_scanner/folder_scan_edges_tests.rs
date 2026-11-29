use super::*;
use crate::cmd::{AppState, DataFolderScan, HEAL_OBJECT_SELECT_PROB, ScannerService};
use crate::scanner_drive_tests::TempDrive;
use crate::scanner_events_tests::ScannerEvents;
use s3lite_time::Timestamp;
use s3lite_types::cmd::DiskInfo;
use s3lite_types::reloc::usage_cache::DataUsageCache;

fn scanner(temp: &TempDrive, ctx: &Ctx) -> FolderScanner {
    let app = Box::leak(Box::new(AppState::new()));
    let mut cache = DataUsageCache::default();
    cache.info.name = "bucket".into();
    let scan = DataFolderScan {
        svc: ScannerService::of(app), disks: Vec::new(), drive: temp.drive(DiskInfo::default),
        cache, scan_mode: admin_types::HEAL_DEEP_SCAN, we_sleep: Arc::new(|| false),
        get_size: Arc::new(|_| Ok(SizeSummary::default())),
    };
    scan.folder_scanner(ctx, scan.drive.drive_path.clone(), Arc::new(|_| {}))
}

fn folder(name: &str) -> CachedFolder {
    CachedFolder {
        name: name.into(), parent: name.rsplit_once('/').map(|(parent, _)| hash_path(parent)),
        object_heal_prob_div: 1,
    }
}

#[test]
fn a_sampled_deep_scan_only_selects_healing_while_the_drive_allows_it() {
    let temp = TempDrive::new();
    let ctx = Ctx::background();
    let mut scanner = scanner(&temp, &ctx);
    scanner.heal_object_select = HEAL_OBJECT_SELECT_PROB;
    let name = "bucket/photos/doc";
    scanner.old_cache.info.next_cycle = (0..HEAL_OBJECT_SELECT_PROB)
        .find(|cycle| hash_path(name).mod_alt(*cycle, HEAL_OBJECT_SELECT_PROB)).unwrap();
    scanner.should_heal = Arc::new(|| true);
    let mut usage = DataUsageEntry::default();
    let scan = FolderScan::new(&mut scanner, &ctx, folder(name), &mut usage);
    let entry = FolderEntry {
        name: "bucket/photos/doc/xl.meta".into(), bucket: "bucket".into(), prefix: "photos/doc/xl.meta".into(),
    };
    let item = scan.scanner_item(&scan.prefix_rules(), &entry);
    assert!(item.heal.enabled && item.heal.bitrot);
    assert_eq!(item.prefix, "photos/doc");
    scan.scanner.should_heal = Arc::new(|| false);
    assert!(!scan.scanner_item(&scan.prefix_rules(), &entry).heal.enabled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prefix_with_excessive_children_reports_the_count_and_still_scans_them() {
    let temp = TempDrive::new();
    temp.write("bucket/photos/a/doc", b"one");
    temp.write("bucket/photos/b/doc", b"two");
    let ctx = Ctx::background();
    let mut scanner = scanner(&temp, &ctx);
    scanner.svc.scanner.scanner_excess_folders.store(1, Ordering::SeqCst);
    let events = ScannerEvents::install(scanner.svc.app);
    scanner.scan_folder(&ctx, folder("bucket"), &mut DataUsageEntry::default()).await.unwrap();
    let report = events.0.lock().unwrap();
    assert_eq!(report.len(), 1);
    let alert = &report[0];
    assert_eq!(alert.event_name, event::PREFIX_MANY_FOLDERS);
    let target = event::TargetID { id: "scanner".into(), name: "webhook".into() };
    let rules = HashMap::from([("bucket", event::new_rules_map(
        &[event::PREFIX_MANY_FOLDERS], &event::new_pattern("photos/", ""), target.clone(),
    ))]);
    let destinations = rules.get(alert.bucket_name.as_str())
        .map(|rules| rules.match_(alert.event_name, &alert.object.name)).unwrap_or_default();
    assert!(destinations.contains(&target), "alert for bucket {:?}, key {:?} missed the photos/ rule", alert.bucket_name, alert.object.name);
    assert_eq!((alert.bucket_name.as_str(), alert.object.name.as_str(), alert.object.size), ("bucket", "photos/", 2));
    assert_eq!(scanner.new_cache.size_recursive("bucket").unwrap().objects, 2);
}

#[test]
fn an_update_before_the_bucket_has_usage_leaves_room_for_the_first_snapshot() {
    let ctx = Ctx::background();
    let temp = TempDrive::new();
    let mut scanner = scanner(&temp, &ctx);
    let (send, mut updates) = tokio::sync::mpsc::channel(1);
    scanner.updates = Some(send);
    scanner.send_update();
    assert!(updates.try_recv().is_err());
    assert_eq!(scanner.last_update, Timestamp::default());

    scanner.update_cache.replace("bucket", "", DataUsageEntry { objects: 2, size: 9, ..Default::default() });
    scanner.send_update();
    let usage = updates.try_recv().unwrap();
    assert_eq!((usage.objects, usage.size), (2, 9));
}

#[test]
fn new_child_usage_is_not_reinserted_under_an_already_compacted_parent() {
    let ctx = Ctx::background();
    let temp = TempDrive::new();
    let mut scanner = scanner(&temp, &ctx);
    let parent = "bucket/photos";
    let child = "bucket/photos/new";
    let aggregate = DataUsageEntry { compacted: true, objects: 20, size: 90, ..Default::default() };
    scanner.update_cache.replace(parent, "bucket", aggregate);
    scanner.new_cache.replace(child, parent, DataUsageEntry { objects: 1, size: 9, ..Default::default() });
    let mut into = DataUsageEntry::default();
    let mut scan = FolderScan::new(&mut scanner, &ctx, folder(parent), &mut into);
    scan.adopt_new_folder(&hash_path(child));
    assert!(scan.scanner.update_cache.find(child).is_none());
    assert_eq!(scan.scanner.update_cache.find(parent).unwrap().objects, 20);
}

#[test]
fn a_detached_usage_subtree_is_not_used_as_an_update_parent() {
    let ctx = Ctx::background();
    let temp = TempDrive::new();
    let mut scanner = scanner(&temp, &ctx);
    let parent = hash_path("bucket/photos");
    let child = hash_path("bucket/photos/new");
    scanner.old_cache.replace_hashed(&parent, None, DataUsageEntry { objects: 1, size: 9, ..Default::default() });
    scanner.update_cache.copy_with_children(&scanner.old_cache, &parent, None);
    let mut into = DataUsageEntry::default();
    let mut scan = FolderScan::new(&mut scanner, &ctx, folder("bucket/photos"), &mut into);
    scan.register_new_folder(&child);
    assert!(scan.scanner.update_cache.find(&child.key()).is_none());
    assert!(scan.scanner.update_cache.find("bucket").is_none());
}
