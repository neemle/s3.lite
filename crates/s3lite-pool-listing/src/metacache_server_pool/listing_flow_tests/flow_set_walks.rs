use super::*;

#[tokio::test]
async fn a_damaged_walk_entry_cannot_be_merged_with_recovered_metadata() {
    let current = file(COVER, NEXT_VERSION, 1_700_000_010);
    let pools = pools_with_disks(vec![listing_disk(Some(current), None)]);
    let group = vec![
        walked(&pools, 0),
        MetaCacheEntry {
            name: COVER.into(),
            metadata: vec![0xc6],
            ..Default::default()
        },
    ];

    let result = pools.resolve_listing_group(&Ctx::background(), BUCKET, group).await;

    let error = result.err().expect("damaged listing metadata cannot prove quorum");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}

#[tokio::test]
async fn a_set_with_unreadable_metadata_cannot_prove_a_stale_listing_entry_absent() {
    let faulty = Arc::new(ListingDisk {
        file: None,
        walk: None,
        read_error: StorageError::DiskAccessDenied,
        has_volume: true,
        has_space: true,
        cache_writes: None,
        walk_limit: None,
        cancel_during_read: None,
    });
    let pools = pools_with_disks(vec![faulty]);
    let outcome = pools
        .resolve_listing_group(&Ctx::background(), BUCKET, vec![walked(&pools, 0)])
        .await;
    let error = outcome.err().expect("unreadable metadata cannot be omitted");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_uncached_listing_merges_the_sorted_set_walks() {
    let left = file(COVER, FIRST_VERSION, 1_700_000_000);
    let right = file("album/second", NEXT_VERSION, 1_700_000_010);
    let left = listing_disk(None, Some(walk_bytes(&[left]).await));
    let right = listing_disk(None, Some(walk_bytes(&[right]).await));
    let pools = pools_with_disks(vec![left, right]);
    let mut options = listing_options();
    options.transient = true;

    let (entries, error) = pools.list_path(&Ctx::background(), &mut options).await;
    let names: Vec<&str> = entries.entries().iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [COVER, "album/second"]);
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

#[tokio::test]
async fn canceling_an_in_place_listing_during_drive_selection_drops_the_page() {
    let ctx = Ctx::background();
    let disk = listing_disk(None, None);
    let pools = pools_with_topology(vec![disk], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let set = Arc::get_mut(&mut pool.sets[0]).unwrap();
        let get_disks = set.get_disks.clone();
        let request = ctx.clone();
        set.get_disks = Arc::new(move || {
            request.cancel();
            get_disks()
        });
    });
    let mut options = listing_options();
    options.transient = true;

    let (page, error) = pools.list_in_place(&ctx, &options).await;

    assert!(ctx.is_cancelled());
    assert!(page.entries().is_empty());
    assert!(page.list_id.is_empty());
    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
}

#[tokio::test]
async fn a_panicked_set_task_returns_a_listing_failure() {
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let set = Arc::get_mut(&mut pool.sets[0]).unwrap();
        set.get_disks = Arc::new(|| panic!("drive selection panicked"));
    });
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);

    let error = pools.list_merged(&Ctx::background(), listing_options(), sender).await.unwrap_err();

    let message = error.to_string();
    assert!(message.contains("set listing task failed"), "{message}");
    assert!(message.contains("drive selection panicked"), "{message}");
    assert!(receiver.recv().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listing_with_disagreeing_walks_uses_the_current_quorum() {
    let current = file(COVER, NEXT_VERSION, 1_700_000_010);
    let mut replicas = Vec::new();
    for index in 1..=4 {
        let version = format!("00000000-0000-0000-0000-{index:012}");
        let walked = file(COVER, &version, 1_700_000_000 + index);
        let replica: Arc<dyn StorageAPI> = listing_disk(Some(current.clone()), Some(walk_bytes(&[walked]).await));
        replicas.push(Some(replica));
    }
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let first_set = Arc::get_mut(&mut pool.sets[0]).unwrap();
        first_set.get_disks = Arc::new(move || replicas.clone());
    });
    let mut options = listing_options();
    options.transient = true;

    let (mut page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    let end = error.expect("the walks contain a single key");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    assert_eq!(page.entries().len(), 1);
    let versions = page.entries.0[0].file_info_versions(BUCKET).unwrap();
    assert_eq!(versions.versions[0].version_id, NEXT_VERSION);
}

#[tokio::test]
async fn a_single_local_pool_uses_one_listing_read_lock_across_sets() {
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let mut second_set = (*pool.sets[0]).clone();
        second_set.set_index = 1;
        pool.sets.push(Arc::new(second_set));
        pool.set_count = 2;
    });
    let second = &pools.server_pools[0].sets[1];
    let ctx = Ctx::background();

    let (lock, unlock) = pools.listing_r_lock(&ctx, BUCKET, COVER, second).await.unwrap();
    let resource = format!("{BUCKET}/{COVER}");
    {
        let held = second.ns_mutex.lock_map.lock();
        assert_eq!(held[&resource].r#ref.load(Ordering::SeqCst), 1);
    }
    assert!(lock.context().err().is_none());
    unlock().await;

    assert!(second.ns_mutex.lock_map.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_distributed_listing_holds_both_lock_domains_and_releases_the_first_on_failure() {
    let mut lockers = Vec::new();
    let second_queries = Arc::new(AtomicUsize::new(0));
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let mut sibling = (*pool.sets[0]).clone();
        sibling.set_index = 1;
        pool.sets.push(Arc::new(sibling));
        pool.set_count = 2;
        let lock_map = new_ns_lock(true);
        for (index, set) in pool.sets.iter_mut().enumerate() {
            let set = Arc::get_mut(set).unwrap();
            let name = format!("locker-set-{index}");
            let locker = Arc::new(LocalLocker::new(pool.deps.host, Box::new(move || name.clone())));
            lockers.push(locker.clone());
            set.ns_mutex = lock_map.clone();
            let queries = second_queries.clone();
            set.get_lockers = Arc::new(move || {
                if index == 1 {
                    queries.fetch_add(1, Ordering::SeqCst);
                }
                (vec![locker.clone()], "listing-node".into())
            });
        }
    });
    let second = &pools.server_pools[0].sets[1];
    let resource = format!("{BUCKET}/{COVER}");
    let ctx = Ctx::background();

    let (lock, unlock) = pools.listing_r_lock(&ctx, BUCKET, COVER, second).await.unwrap();
    for locker in &lockers {
        let entries = locker.dup_lock_map();
        let readers = entries.get(&resource).expect("the listing holds a read lock");
        assert_eq!(readers.len(), 1);
        assert!(!readers[0].writer);
    }
    assert!(lock.context().err().is_none());
    unlock().await;
    wait_for_lock_release(&lockers).await;

    let writer = second.new_ns_lock(BUCKET, COVER);
    let writer_lock = writer.get_lock(&ctx, &pools.deps.operation_timeout).await.unwrap();
    let before = second_queries.load(Ordering::SeqCst);
    let request = ctx.with_timeout(Duration::from_secs(2));
    let attempt = pools.listing_r_lock(&request, BUCKET, COVER, second);
    let cancel = async {
        while second_queries.load(Ordering::SeqCst) == before && !request.is_cancelled() {
            tokio::task::yield_now().await;
        }
        request.cancel();
    };
    let (result, ()) = tokio::join!(attempt, cancel);

    assert!(result.is_err(), "the listing cannot pass the current writer");
    assert!(second_queries.load(Ordering::SeqCst) > before);
    wait_for_lock_release(&lockers[..1]).await;
    writer.unlock_exclusive(writer_lock);
    wait_for_lock_release(&lockers[1..]).await;
}
