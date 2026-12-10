use super::*;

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
