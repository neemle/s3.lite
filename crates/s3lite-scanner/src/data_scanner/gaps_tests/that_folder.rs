use crate::cmd::DATA_SCANNER_COMPACT_AT_FOLDERS;
use std::sync::Arc;
use crate::cmd::{CachedFolder, DATA_SCANNER_COMPACT_LEAST_OBJECT, DATA_USAGE_UPDATE_DIR_CYCLES, GetSizeFn, ScannerItem};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry, SizeSummary, hash_path};
use crate::cmd::ScannerMetric::ScannerMetricYield;
use s3lite_ctx::Ctx;
use crate::data_scanner::gaps_tests::an_object::{folder_scanner, leaked_app, scan_bucket, sized_by_file, totals};
use crate::data_scanner::gaps_tests::tree::Tree;
use crate::data_scanner::gaps_tests::visited::Visited;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_the_size_of_which_fails_is_left_out_and_one_that_is_ignored_is_not_counted() {
    let tree = Tree::new("failures");
    for name in ["ok", "skip", "ignore", "boom"] {
        tree.file(name, 5);
    }
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.data_usage_scanner_debug = true;

    let (outcome, root) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan goes on");
    assert_eq!(visited.lock().len(), 4, "every file is asked for");
    assert_eq!((root.objects, root.size), (1, 5), "only the file that was sized is an object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_a_context_that_ended_does_nothing_and_one_that_ends_stops_at_the_next_entry() {
    let tree = Tree::new("cancelled");
    for name in ["one", "two", "three"] {
        tree.file(name, 1);
    }
    let visited = Visited::default();
    let ended = Ctx::background().child();
    ended.cancel();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    let (outcome, _) = scan_bucket(&mut scanner, &ended).await;
    assert_eq!(outcome.expect_err("nothing is scanned").to_string(), "context canceled");
    assert!(visited.lock().is_empty());

    // the first file ends the scan: the next entry is not looked at
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    let seen = visited.clone();
    let get_size: GetSizeFn = Arc::new(move |item: ScannerItem| {
        seen.lock().push(item.path.clone());
        canceller.cancel();
        Ok(SizeSummary { total_size: 1, ..Default::default() })
    });
    let mut scanner = folder_scanner(leaked_app(), &tree, get_size, DataUsageCache::default());
    let (outcome, root) = scan_bucket(&mut scanner, &ctx).await;
    outcome.expect("a scan that is ended is not an error of the folder");
    assert_eq!(visited.lock().len(), 1);
    assert_eq!(root.objects, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_with_many_objects_stays_a_branch_unless_it_holds_only_objects() {
    let tree = Tree::new("compaction");
    for index in 0..DATA_SCANNER_COMPACT_LEAST_OBJECT + 100 {
        tree.file(&format!("flat/f{index}"), 1);
    }
    for index in 0..DATA_SCANNER_COMPACT_LEAST_OBJECT {
        tree.file(&format!("big/f{index}"), 1);
    }
    tree.file("big/inner/g0", 1);
    tree.file("big/inner/g1", 1);
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan");
    assert!(scanner.new_cache.find("bucket/flat").unwrap().compacted, "only objects below: one total");
    let big = scanner.new_cache.find("bucket/big").unwrap();
    assert!(!big.compacted, "objects and a branch with more than an object in it");
    assert!(big.children.contains("bucket/big/inner"));
    assert_eq!(totals(&scanner).0, (DATA_SCANNER_COMPACT_LEAST_OBJECT * 2 + 102) as u64);
}

/// The cycle at which the folder is (or is not) among those the scan visits again.
fn cycle_visiting(folder: &str, visited: bool) -> u32 {
    (0..DATA_USAGE_UPDATE_DIR_CYCLES as u32).find(|cycle| hash_path(folder).mod_(*cycle, DATA_USAGE_UPDATE_DIR_CYCLES as u32) == visited).expect("a cycle")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compacted_folder_is_scanned_again_only_in_its_cycle_and_a_folder_that_vanished_is_dropped() {
    let tree = Tree::new("cycles");
    tree.file("a/x", 1);
    tree.file("b/y", 2);
    let visited = Visited::default();
    let mut first = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scan_bucket(&mut first, &Ctx::background()).await.0.expect("the first scan");
    assert_eq!(totals(&first), (2, 3));
    visited.lock().clear();

    // not the cycle of a: its totals are taken over from the cache, its files are not read again
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", false);
    let mut second = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    scan_bucket(&mut second, &Ctx::background()).await.0.expect("the second scan");
    assert!(!visited.lock().iter().any(|path| path.contains("/a/")), "{:?}", visited.lock());
    assert_eq!(totals(&second), (2, 3), "the totals are the same");

    // the cycle of a: it is read again, and a folder that is gone from the drive is checked for healing
    std::fs::remove_dir_all(tree.0.join("bucket/b")).unwrap();
    visited.lock().clear();
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", true);
    let mut third = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    third.should_heal = Arc::new(|| true);
    scan_bucket(&mut third, &Ctx::background()).await.0.expect("the third scan");
    assert!(visited.lock().iter().any(|path| path.ends_with("/a/x")));
    assert_eq!(totals(&third), (1, 1), "the folder that vanished is not in the new cache: no drive to check it on");

    // the same where the scan does not heal at all
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", true);
    let mut fourth = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    scan_bucket(&mut fourth, &Ctx::background()).await.0.expect("the fourth scan");
    assert_eq!(totals(&fourth), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_that_sleeps_yields_between_the_folders_and_sends_its_totals_to_the_updates() {
    let tree = Tree::new("updates");
    tree.file("a/x", 1);
    tree.file("b/y", 2);
    let app = leaked_app();
    let visited = Visited::default();
    let mut scanner = folder_scanner(app, &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.we_sleep = Arc::new(|| true);
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<DataUsageEntry>(8);
    scanner.updates = Some(sender);

    scan_bucket(&mut scanner, &Ctx::background()).await.0.expect("the scan");

    let update = receiver.try_recv().expect("the totals so far");
    assert!(update.objects >= 1);
    assert!(receiver.try_recv().is_err(), "at most one update a minute");
    assert!(app.scanner.scanner_metrics.operations[ScannerMetricYield as usize].load(std::sync::atomic::Ordering::SeqCst) >= 1, "the scan yielded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_is_not_a_valid_bucket_is_not_read() {
    let tree = Tree::new("invalid");
    // a name of two letters is no bucket name
    let directory = tree.0.join("ab");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("x"), b"x").unwrap();
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.data_usage_scanner_debug = true;
    let mut into = DataUsageEntry::default();
    let folder = CachedFolder { name: "ab".to_string(), parent: None, object_heal_prob_div: 1 };

    scanner.scan_folder(&Ctx::background(), folder, &mut into).await.expect("the listing stops, the scan does not fail");

    assert!(visited.lock().is_empty());
    assert_eq!(into.objects, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_with_very_many_subfolders_is_kept_as_one_total_and_scanned_into_itself() {
    let tree = Tree::new("many-folders");
    for index in 0..DATA_SCANNER_COMPACT_AT_FOLDERS {
        std::fs::create_dir_all(tree.0.join(format!("bucket/many/d{index}"))).unwrap();
    }
    tree.file("many/d0/f", 3);
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan");
    let many = scanner.new_cache.find("bucket/many").expect("the folder is in the cache");
    assert!(many.compacted, "the subfolders are not tracked one by one");
    assert!(many.children.is_empty());
    assert_eq!((many.objects, many.size), (1, 3), "what is below them is in its total");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_that_ends_in_the_first_subfolder_leaves_the_others_unread() {
    let tree = Tree::new("cancel-subfolders");
    tree.file("a/x", 1);
    tree.file("b/y", 1);
    let visited = Visited::default();
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    let seen = visited.clone();
    let get_size: GetSizeFn = Arc::new(move |item: ScannerItem| {
        seen.lock().push(item.path.clone());
        canceller.cancel();
        Ok(SizeSummary { total_size: 1, ..Default::default() })
    });
    let mut scanner = folder_scanner(leaked_app(), &tree, get_size, DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &ctx).await;

    outcome.expect("an ended scan is not an error of the folder");
    assert_eq!(visited.lock().len(), 1, "{:?}", visited.lock());
}

use crate::cmd::{FolderScanner, ScannerService};
use crate::data_scanner::folder_listing::FolderListing;
use crate::data_scanner::folder_scan::FolderScan;
use s3lite_sysio::fsmode::FileMode;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::usage_cache::{DataUsageCacheInfo, DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS};

fn memory_scanner(get_size: GetSizeFn) -> FolderScanner {
    let cache = DataUsageCache {
        info: DataUsageCacheInfo { name: "archive".into(), ..Default::default() },
        ..Default::default()
    };
    FolderScanner {
        svc: ScannerService::of(leaked_app()),
        root: "memory-root".into(),
        get_size,
        old_cache: cache.clone(),
        new_cache: cache.clone(),
        update_cache: cache,
        data_usage_scanner_debug: false,
        heal_object_select: 0,
        scan_mode: s3lite_admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
        should_heal: Arc::new(|| false),
        disks: Vec::new(),
        disks_quorum: 0,
        updates: None,
        last_update: Timestamp::default(),
        update_current_path: Arc::new(|_| {}),
    }
}

fn memory_folder<'a>(
    scanner: &'a mut FolderScanner,
    ctx: &'a Ctx,
    into: &'a mut DataUsageEntry,
    name: &str,
) -> FolderScan<'a> {
    let folder = CachedFolder {
        name: name.into(),
        parent: name.rsplit_once('/').map(|(parent, _)| hash_path(parent)),
        object_heal_prob_div: 1,
    };
    FolderScan {
        scanner,
        ctx,
        folder,
        into,
        this_hash: hash_path(name),
        log_prefix: String::new(),
    }
}

#[test]
fn directory_entries_split_known_and_new_children_and_copy_the_known_subtree() {
    let mut scanner = memory_scanner(Arc::new(|_| panic!("directories must not be sized")));
    scanner.old_cache.replace("archive/known", "archive", DataUsageEntry { objects: 2, size: 15, ..Default::default() });
    scanner.old_cache.replace("archive/known/nested", "archive/known", DataUsageEntry { objects: 1, size: 4, ..Default::default() });

    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut into, "archive");
    let mut listing = FolderListing {
        abandoned: ["archive/known".into(), "archive/old".into()].into(),
        ..Default::default()
    };
    let rules = scan.prefix_rules();
    scan.visit_entry(&mut listing, &rules, "known".into(), FileMode::DIR).unwrap();
    scan.visit_entry(&mut listing, &rules, "fresh".into(), FileMode::DIR).unwrap();
    assert_eq!(listing.total_folders(), 2);
    assert_eq!(listing.existing[0].name, "archive/known");
    assert_eq!(listing.new[0].name, "archive/fresh");
    assert_eq!(listing.new[0].parent, Some(hash_path("archive")));
    assert_eq!(listing.abandoned, std::collections::HashSet::from(["archive/old".to_owned()]));
    assert!(!listing.found_objects);

    let nested = scan.scanner.update_cache.size_recursive("archive/known").unwrap();
    assert_eq!((nested.objects, nested.size), (3, 19));
    assert!(scan.scanner.update_cache.find("archive/fresh").is_none());

    scan.scanner.update_cache.delete_recursive(&hash_path("archive/known"));
    scan.transfer_existing(&listing.existing);
    assert_eq!(scan.scanner.update_cache.find("archive/known/nested").unwrap().size, 4);
    scan.scanner.update_cache.delete_recursive(&hash_path("archive/known"));
    scan.into.compacted = true;
    scan.transfer_existing(&listing.existing);
    assert!(scan.scanner.update_cache.find("archive/known").is_none());
}

#[tokio::test]
async fn entry_callback_accounts_only_for_sized_objects_and_respects_cancellation() {
    let seen = Visited::default();
    let called = seen.clone();
    let mut scanner = memory_scanner(Arc::new(move |item: ScannerItem| {
        called.lock().push(item.path.clone());
        match item.prefix.as_str() {
            "ordinary" => Ok(SizeSummary { total_size: 27, versions: 2, delete_markers: 1, ..Default::default() }),
            "deeper/ignore" => Err(StorageError::IgnoreFileContrib.into()),
            "skipped" => Err(StorageError::SkipFile.into()),
            "failed" => Err(anyhow::anyhow!("size unavailable")),
            other => panic!("unexpected size callback for {other}"),
        }
    }));
    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut into, "archive");
    let mut listing = FolderListing {
        abandoned: [
            "archive/ordinary".into(),
            "archive/deeper/ignore".into(),
            "archive/skipped".into(),
            "archive/failed".into(),
        ].into(),
        ..Default::default()
    };
    let rules = scan.prefix_rules();
    for key in ["skipped", "failed"] {
        scan.visit_entry(&mut listing, &rules, format!("{key}/xl.meta"), FileMode(0)).unwrap();
    }
    assert!(!listing.found_objects);
    scan.visit_entry(&mut listing, &rules, "deeper/ignore/xl.meta".into(), FileMode(0)).unwrap();
    assert!(listing.found_objects);
    assert_eq!(scan.into.objects, 0);
    scan.visit_entry(&mut listing, &rules, "ordinary/xl.meta".into(), FileMode(0)).unwrap();
    assert_eq!(
        (scan.into.objects, scan.into.size, scan.into.versions, scan.into.delete_markers),
        (1, 27, 2, 1),
    );
    assert_eq!(listing.abandoned, std::collections::HashSet::from(["archive/skipped".to_owned(), "archive/failed".to_owned()]));
    assert_eq!(*seen.lock(), [
        "memory-root/archive/skipped/xl.meta",
        "memory-root/archive/failed/xl.meta",
        "memory-root/archive/deeper/ignore/xl.meta",
        "memory-root/archive/ordinary/xl.meta",
    ]);

    let invalid = scan.check_bucket("ab", "ab/xl.meta").unwrap_err();
    assert!(s3lite_errkit::has(&invalid, &StorageError::DoneForNow));
    ctx.cancel();
    let stopped = scan.visit_entry(&mut listing, &rules, "later/xl.meta".into(), FileMode(0)).unwrap_err();
    assert!(s3lite_errkit::has(&stopped, &StorageError::DoneForNow));
    assert_eq!(seen.lock().len(), 4);
    assert_eq!(scan.run().await.unwrap_err().to_string(), "context canceled");
}

#[test]
fn listed_folder_compaction_uses_distinct_root_and_nested_thresholds() {
    let mut scanner = memory_scanner(Arc::new(|_| panic!("compaction uses listing counts")));
    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut into, "archive/branch");
    let mut listing = FolderListing {
        new: vec![CachedFolder::default(); DATA_SCANNER_COMPACT_AT_FOLDERS - 1],
        ..Default::default()
    };
    scan.compact_listing(&mut listing);
    assert!(!scan.into.compacted);
    listing.existing.push(CachedFolder { name: "archive/branch/cached".into(), ..Default::default() });
    scan.compact_listing(&mut listing);
    assert!(scan.into.compacted);
    assert!(listing.existing.is_empty());
    assert_eq!(listing.new.last().unwrap().name, "archive/branch/cached");

    let mut root = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut root, "archive");
    scan.compact_listing(&mut listing);
    assert!(!scan.into.compacted);
    listing.new.resize(DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS, CachedFolder::default());
    scan.compact_listing(&mut listing);
    assert!(scan.into.compacted);
}

#[test]
fn cached_totals_move_only_outside_the_scheduled_rescan_and_keep_the_child_link() {
    let mut scanner = memory_scanner(Arc::new(|_| panic!("transferring a total must not size objects")));
    let key = "archive/cached";
    let hash = hash_path(key);
    scanner.old_cache.replace(key, "archive", DataUsageEntry { objects: 8, size: 32, compacted: true, ..Default::default() });
    scanner.old_cache.info.next_cycle = cycle_visiting(key, false);

    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut into, "archive");
    let mut folder = CachedFolder { name: key.into(), parent: Some(hash_path("archive")), object_heal_prob_div: 1 };
    assert!(scan.transfer_unchanged(&mut folder));
    assert!(scan.into.children.contains(key));
    let total = scan.scanner.new_cache.size_recursive("archive").unwrap();
    assert_eq!((total.objects, total.size), (8, 32));

    scan.scanner.old_cache.info.next_cycle = cycle_visiting(key, true);
    assert!(!scan.transfer_unchanged(&mut folder));
    assert_eq!(folder.object_heal_prob_div, DATA_USAGE_UPDATE_DIR_CYCLES as u32);
    scan.into.compacted = true;
    folder.object_heal_prob_div = 1;
    assert!(!scan.transfer_unchanged(&mut folder));
    assert_eq!(folder.object_heal_prob_div, 1);
    assert!(scan.scanner.new_cache.is_compacted(&hash));
}

#[test]
fn update_cache_adopts_a_new_subtree_then_refreshes_it_as_one_total() {
    let mut scanner = memory_scanner(Arc::new(|_| panic!("the cache already has totals")));
    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let mut scan = memory_folder(&mut scanner, &ctx, &mut into, "archive/branch");
    let child = hash_path("archive/branch/item");
    assert!(scan.update_cache_tracks_folder());
    scan.register_new_folder(&child);
    assert!(scan.scanner.update_cache.find(&child.key()).is_none());

    scan.scanner.update_cache.replace("archive/branch", "archive", DataUsageEntry::default());
    assert!(!scan.update_cache_tracks_folder());
    scan.register_new_folder(&child);
    assert_eq!(scan.scanner.update_cache.find(&child.key()).unwrap().objects, 0);
    scan.scanner.new_cache.replace(&child.key(), "archive/branch", DataUsageEntry { objects: 3, size: 21, ..Default::default() });
    scan.adopt_new_folder(&child);
    assert_eq!(scan.scanner.update_cache.find(&child.key()).unwrap().size, 21);

    scan.refresh_update_cache();
    let branch = scan.scanner.update_cache.find("archive/branch").unwrap();
    assert_eq!((branch.objects, branch.size), (3, 21));
    assert!(branch.children.is_empty());
    assert!(scan.scanner.update_cache.find(&child.key()).is_none());
    assert!(scan.scanner.update_cache.find("archive").unwrap().children.contains("archive/branch"));
}

#[test]
fn the_folder_only_carries_lifecycle_and_replication_rules_relevant_to_its_prefix() {
    use s3lite_bucket_rules::internal::bucket::{lifecycle, replication};

    let mut scanner = memory_scanner(Arc::new(|_| panic!("rule selection does not size objects")));
    scanner.old_cache.info.life_cycle = Some(Arc::new(
        lifecycle::Lifecycle::unmarshal_xml_bytes(br#"<LifecycleConfiguration><Rule><ID>expire-a</ID><Status>Enabled</Status><Filter><Prefix>active/</Prefix></Filter><Expiration><Days>7</Days></Expiration></Rule></LifecycleConfiguration>"#).unwrap(),
    ));
    let mut xml: &[u8] = br#"<ReplicationConfiguration><Rule><ID>replicate-a</ID><Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>active/</Prefix></Filter><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Disabled</Status></DeleteReplication><Destination><Bucket>arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive-target</Bucket></Destination></Rule></ReplicationConfiguration>"#;
    scanner.old_cache.info.replication.config = Some(replication::parse_config(&mut xml).unwrap());

    let ctx = Ctx::background();
    let mut into = DataUsageEntry::default();
    let rules = memory_folder(&mut scanner, &ctx, &mut into, "archive/active/day").prefix_rules();
    assert!(rules.life_cycle.is_some());
    assert!(!rules.replication.empty());
    let rules = memory_folder(&mut scanner, &ctx, &mut into, "archive/unrelated/day").prefix_rules();
    assert!(rules.life_cycle.is_none());
    assert!(rules.replication.empty());
}
