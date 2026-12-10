use super::*;

#[test]
fn the_usage_of_a_cache_names_its_buckets_and_leaves_out_the_ones_it_does_not_know_or_that_use_no_tier() {
    let cache = cache();
    let buckets = [bucket("root/tiered"), bucket("root/plain"), bucket("root/unknown")];

    let usage = cache.dui("root", &buckets);

    assert_eq!(usage.buckets_count, 2);
    assert_eq!(usage.objects_total_count, 3);
    let mut names: Vec<&String> = usage.buckets_usage.keys().collect();
    names.sort();
    assert_eq!(names, ["root/plain", "root/tiered"]);
    assert_eq!(usage.tier_stats.expect("the tier of the first bucket").tiers["COLD"].total_size, 7);
}

#[test]
fn the_usage_of_a_path_that_is_not_in_the_cache_is_empty_and_buckets_without_tiers_have_no_tier_stats() {
    let cache = cache();
    assert_eq!(cache.dui("elsewhere", &[bucket("root/tiered")]).buckets_count, 0);
    assert!(cache.tiers_usage_info(&[bucket("root/plain"), bucket("root/unknown")]).is_none());
}

#[tokio::test]
async fn a_node_without_pools_has_no_prefix_usage() {
    let infra = crate::InfraState::default();
    let usage = crate::load_prefix_usage_from_backend(&infra, &tokio_util::sync::CancellationToken::new(), "bucket").await.unwrap();
    assert!(usage.is_empty());
}

#[tokio::test(start_paused = true)]
async fn cache_load_decodes_the_primary_document_without_a_backup_read() {
    let store = MemoryUsageStore::with_replies([CacheReply::Bytes(encoded_cache())]);
    let mut loaded = DataUsageCache::default();

    loaded.load(&CancellationToken::new(), store.clone(), "usage.bin").await.unwrap();

    assert_eq!(loaded.find("root/tiered").unwrap().size, 10);
    assert_eq!(loaded.find("root/plain").unwrap().objects, 1);
    store.assert_reads(&[(store.sys.meta(), "buckets/usage.bin")]);
}

#[tokio::test(start_paused = true)]
async fn cache_load_checks_the_legacy_location_only_when_the_primary_object_is_missing() {
    let ctx = CancellationToken::new();
    let missing = || CacheReply::Error(ObjectNotFound::default().into());
    let legacy = MemoryUsageStore::with_replies([missing(), CacheReply::Bytes(encoded_cache())]);
    let mut loaded = DataUsageCache::default();
    loaded.load(&ctx, legacy.clone(), "usage.bin").await.unwrap();
    assert_eq!(loaded.find("root/plain").unwrap().size, 5);
    legacy.assert_reads(&[(legacy.sys.meta(), "buckets/usage.bin"), (legacy.sys.buckets(), "usage.bin")]);

    let absent = MemoryUsageStore::with_replies([CacheReply::Error(BucketNotFound::default().into()), missing()]);
    loaded.load(&ctx, absent.clone(), "usage.bin").await.unwrap();
    assert!(loaded.find("root/plain").is_none(), "a missing cache replaces stale in-memory usage");
    absent.assert_reads(&[(absent.sys.meta(), "buckets/usage.bin"), (absent.sys.buckets(), "usage.bin")]);
}

#[tokio::test(start_paused = true)]
async fn an_unexpected_read_error_on_the_legacy_path_is_returned_to_the_scanner() {
    let store = MemoryUsageStore::with_replies([
        CacheReply::Error(ObjectNotFound::default().into()),
        CacheReply::Error(anyhow::anyhow!("legacy cache read rejected")),
    ]);
    let mut loaded = cache();
    let error = loaded.load(&CancellationToken::new(), store.clone(), "usage.bin").await.unwrap_err();
    assert_eq!(error.to_string(), "legacy cache read rejected");
    assert!(loaded.find("root/plain").is_none());
    store.assert_reads(&[(store.sys.meta(), "buckets/usage.bin"), (store.sys.buckets(), "usage.bin")]);
}

#[tokio::test(start_paused = true)]
async fn cache_load_uses_the_backup_after_quorum_storage_or_decode_failures() {
    let ctx = CancellationToken::new();
    for primary in [
        CacheReply::Error(InsufficientReadQuorum::default().into()),
        CacheReply::Error(StorageError::DiskNotFound.into()),
        CacheReply::Bytes(vec![0xff]),
        CacheReply::BrokenBody,
    ] {
        let store = MemoryUsageStore::with_replies([primary, CacheReply::Bytes(encoded_cache())]);
        let mut loaded = DataUsageCache::default();

        loaded.load(&ctx, store.clone(), "usage.bin").await.unwrap();

        assert_eq!(loaded.find("root/tiered").unwrap().objects, 2);
        store.assert_reads(&[(store.sys.meta(), "buckets/usage.bin"), (store.sys.meta(), "buckets/usage.bin.bkp")]);
    }
}

#[tokio::test(start_paused = true)]
async fn cache_load_stops_on_unexpected_errors_and_virtual_read_deadlines() {
    for reply in [CacheReply::Error(anyhow::anyhow!("cache request rejected")), CacheReply::Pending] {
        let deadline = matches!(&reply, CacheReply::Pending);
        let store = MemoryUsageStore::with_replies([reply]);
        let mut loaded = cache();

        let error = loaded.load(&CancellationToken::new(), store.clone(), "usage.bin").await.unwrap_err();

        if deadline {
            let incomplete = s3lite_errkit::find::<_, IncompleteBody>(&error).expect("the object error for a read deadline");
            assert_eq!(incomplete.bucket, store.sys.buckets());
            assert_eq!(incomplete.object, "usage.bin");
        } else {
            assert_eq!(error.to_string(), "cache request rejected");
        }
        assert!(loaded.find("root/tiered").is_none());
        store.assert_reads(&[(store.sys.meta(), "buckets/usage.bin")]);
    }
}

#[tokio::test(start_paused = true)]
async fn cache_save_attempts_both_documents_and_returns_the_primary_outcome() {
    let ctx = CancellationToken::new();
    let slots = Semaphore::new(1);
    for (primary, backup) in [(None, Some("backup write failed")), (Some("primary write failed"), None)] {
        let store = MemoryUsageStore::with_replies([]);
        store.write_errors.lock().unwrap().extend([primary, backup]);

        let result = cache().save(&slots, &ctx, store.clone(), "usage.bin").await;

        assert_eq!(result.err().as_ref().map(ToString::to_string), primary.map(str::to_string));
        let writes = store.writes.lock().unwrap();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].name, "buckets/usage.bin");
        assert_eq!(writes[1].name, "buckets/usage.bin.bkp");
        assert!(writes.iter().all(|write| write.bucket == store.sys.meta()));
        assert_eq!(writes[0].body, writes[1].body);
        let mut decoded = DataUsageCache::default();
        decoded.deserialize(&mut writes[0].body.as_slice()).unwrap();
        assert_eq!(decoded.find("root/tiered").unwrap().size, 10);
        assert_eq!(slots.available_permits(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_cache_save_never_writes_when_the_slot_is_occupied() {
    let ctx = CancellationToken::new();
    let slots = Semaphore::new(1);
    let occupied = slots.acquire().await.unwrap();
    let store = MemoryUsageStore::with_replies([]);
    ctx.cancel();

    let error = cache().save(&slots, &ctx, store.clone(), "usage.bin").await.unwrap_err();

    assert_eq!(error.to_string(), "context canceled");
    assert!(store.writes.lock().unwrap().is_empty());
    drop(occupied);
    assert_eq!(slots.available_permits(), 1);
}

#[tokio::test(start_paused = true)]
async fn persistent_quorum_loss_retries_primary_and_backup_five_times_before_using_an_empty_cache() {
    let unavailable = || CacheReply::Error(InsufficientReadQuorum::default().into());
    let replies = (0..5).flat_map(|_| [unavailable(), unavailable()]);
    let store = MemoryUsageStore::with_replies(replies);
    let mut loaded = cache();
    loaded.load(&CancellationToken::new(), store.clone(), "usage.bin").await.unwrap();
    assert!(loaded.find("root/plain").is_none());
    let reads = [(store.sys.meta(), "buckets/usage.bin"), (store.sys.meta(), "buckets/usage.bin.bkp")];
    store.assert_reads(&reads.repeat(5));
}

#[tokio::test(start_paused = true)]
async fn a_backup_read_deadline_leaves_the_primary_eligible_for_recovery() {
    let store = MemoryUsageStore::with_replies([
        CacheReply::Error(InsufficientReadQuorum::default().into()), CacheReply::Pending,
        CacheReply::Bytes(encoded_cache()),
    ]);
    let mut loaded = DataUsageCache::default();
    let started = tokio::time::Instant::now();
    loaded.load(&CancellationToken::new(), store.clone(), "usage.bin").await.unwrap();
    assert!(started.elapsed() >= std::time::Duration::from_secs(30));
    assert_eq!(loaded.find("root/plain").unwrap().size, 5);
    let meta = store.sys.meta();
    store.assert_reads(&[(meta, "buckets/usage.bin"), (meta, "buckets/usage.bin.bkp"), (meta, "buckets/usage.bin")]);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_primary_save_has_a_deadline_and_still_attempts_the_backup() {
    let store = MemoryUsageStore::with_replies([]);
    store.pending_writes.lock().unwrap().insert("buckets/usage.bin".into());
    store.write_errors.lock().unwrap().push_back(None);
    let started = tokio::time::Instant::now();
    let error = cache().save(&Semaphore::new(1), &CancellationToken::new(), store.clone(), "usage.bin")
        .await.unwrap_err();
    assert_eq!(error.to_string(), "context deadline exceeded");
    assert_eq!(started.elapsed(), std::time::Duration::from_secs(60));
    assert_eq!(store.writes.lock().unwrap()[1].name, "buckets/usage.bin.bkp");
}

#[test]
fn a_usage_snapshot_aggregates_tier_versions_only_for_present_buckets() {
    let mut usage = DataUsageCache::default();
    for (name, payload, versions) in [("first", 11, 2), ("second", 7, 1)] {
        let entry = DataUsageEntry { size: payload, objects: 1, versions,
            all_tier_stats: Some(Box::new(AllTierStats { tiers: [(
                "ARCHIVE".into(), TierStats {
                    total_size: payload as u64, num_versions: versions as i64, ..Default::default()
                },
            )].into() })), ..Default::default()
        };
        usage.replace(name, "/", entry);
    }
    usage.replace("third", "/", DataUsageEntry { size: 5, objects: 1, ..Default::default() });
    let buckets = [bucket("first"), bucket("removed"), bucket("third"), bucket("second")];
    let report = usage.dui("/", &buckets);
    assert_eq!((report.objects_total_size, report.versions_total_count, report.objects_total_count), (23, 3, 3));
    assert_eq!(report.buckets_usage["second"].versions_count, 1);
    assert!(!report.buckets_usage.contains_key("removed"));
    let archive = &report.tier_stats.unwrap().tiers["ARCHIVE"];
    assert_eq!((archive.num_versions, archive.total_size), (3, 18));
    assert!(usage.tiers_usage_info(&[bucket("third")]).is_none());
    assert!(usage.dui("removed", &buckets).buckets_usage.is_empty());
}

#[test]
fn a_leaf_usage_report_uses_the_selected_prefix_and_retains_the_snapshot_time() {
    let mut data = cache();
    let updated = Timestamp::from_secs_nanos(1_700_000_000, 21);
    data.info.last_update = updated;
    let report = data.dui("root/tiered", &[bucket("root/tiered")]);

    assert_eq!(report.last_update, updated);
    assert_eq!((report.objects_total_count, report.objects_total_size, report.buckets_count), (2, 10, 0));
    assert_eq!(report.buckets_usage.len(), 1);
    assert_eq!(report.buckets_usage["root/tiered"].size, 10);
    assert_eq!(report.tier_stats.unwrap().tiers["COLD"].num_versions, 1);
}
