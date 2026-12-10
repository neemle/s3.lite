use super::*;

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
