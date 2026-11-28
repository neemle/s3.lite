use super::listing_drive_tests::{CacheWrites, ListingDisk};
use super::listing_hub_tests::{BucketMetadataLookup, ListingPeer};
use super::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_metacache::cmd::{BytesBufferWriter, new_metacache_writer};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::DefaultRpcClientHost;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

const BUCKET: &str = "photos";
const COVER: &str = "album/cover";
const FIRST_VERSION: &str = "00000000-0000-0000-0000-000000000011";
const NEXT_VERSION: &str = "00000000-0000-0000-0000-000000000012";

fn file(name: &str, version: &str, modified: u64) -> FileInfo {
    FileInfo {
        volume: BUCKET.into(),
        name: name.into(),
        version_id: version.into(),
        data_dir: "e36c37fd-101c-4394-a8c2-b5b8d3658304".into(),
        mod_time: *TIME_SENTINEL1970 + Duration::from_secs(modified),
        size: 12,
        parts: vec![ObjectPartInfo {
            number: 1,
            size: 12,
            actual_size: 12,
            ..Default::default()
        }],
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            index: 1,
            block_size: 1 << 20,
            distribution: vec![1, 2, 3, 4],
            ..Default::default()
        },
        ..Default::default()
    }
}

async fn walk_bytes(entries: &[FileInfo]) -> Arc<Vec<u8>> {
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    let entries = entries
        .iter()
        .map(|file| {
            let mut xl_meta = XlMetaV2::default();
            xl_meta.add_version(file.clone()).unwrap();
            MetaCacheEntry {
                name: file.name.clone(),
                metadata: xl_meta.append_to(Vec::new()).unwrap(),
                ..Default::default()
            }
        })
        .collect();
    writer.write(entries).await.unwrap();
    writer.close().await.unwrap();
    Arc::new(sink.0.lock().unwrap().clone())
}

fn pool_set(index: usize, deps: &Arc<ObjectLayerDeps>, disk: Arc<ListingDisk>) -> Arc<ErasureSets> {
    let disk: Arc<dyn StorageAPI> = disk;
    let set = Arc::new(ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: index,
        get_disks: Arc::new(move || vec![Some(disk.clone()); 4]),
        get_lockers: Arc::new(|| panic!("local set does not consult remote lockers")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: deps.clone(),
    });
    erasure_set(index, deps, set)
}

fn erasure_set(index: usize, deps: &Arc<ObjectLayerDeps>, set: Arc<ErasureObjects>) -> Arc<ErasureSets> {
    Arc::new(ErasureSets {
        sets: vec![set],
        format: Default::default(),
        erasure_disks_mu: Default::default(),
        erasure_disks: Default::default(),
        erasure_lockers: Vec::new(),
        erasure_lock_owner: String::new(),
        endpoints: Default::default(),
        endpoint_strings: Vec::new(),
        set_count: 1,
        set_drive_count: 4,
        default_parity_count: 2,
        pool_index: index,
        distribution_algo: "CRCMOD".into(),
        deployment_id: [0; 16],
        last_connect_disks_op_time: Default::default(),
        deps: deps.clone(),
    })
}

fn pools_with_disks(disks: Vec<Arc<ListingDisk>>) -> Arc<ErasureServerPools> {
    pools_with_topology(disks, |_| {})
}

fn pools_with_topology(
    disks: Vec<Arc<ListingDisk>>,
    configure: impl FnOnce(&mut [Arc<ErasureSets>]),
) -> Arc<ErasureServerPools> {
    let deps = ObjectLayerDeps::standalone();
    deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    let pools_count = disks.len();
    deps.drives.replace_map(
        disks
            .iter()
            .enumerate()
            .map(|(index, disk)| (index.to_string(), disk.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let local_peer = Arc::new(LocalPeerS3Client {
        node: s3lite_types::cmd::Node {
            is_local: true,
            ..Default::default()
        },
        pools: (0..pools_count as i64).collect::<Vec<_>>().into(),
        drives: deps.drives.clone(),
        sys: deps.sys.clone(),
    });
    let mut server_pools: Vec<_> = disks
        .into_iter()
        .enumerate()
        .map(|(index, disk)| pool_set(index, &deps, disk))
        .collect();
    configure(&mut server_pools);
    Arc::new_cyclic(|weak| ErasureServerPools {
        pool_meta_mutex: Default::default(),
        pool_meta: Default::default(),
        rebal_mu: Default::default(),
        rebal_meta: Default::default(),
        rebal_cancel: Default::default(),
        deployment_id: [0; 16],
        distribution_algo: "CRCMOD".into(),
        server_pools,
        decommission_cancelers: Default::default(),
        s3_peer: Arc::new(S3PeerSys {
            peer_clients: vec![local_peer],
            pools_count,
            heal: deps.heal,
        }),
        mp_cache: Default::default(),
        deps,
        self_ref: weak.clone(),
        engine: Default::default(),
    })
}

fn listing_disk(file: Option<FileInfo>, walk: Option<Arc<Vec<u8>>>) -> Arc<ListingDisk> {
    Arc::new(ListingDisk {
        file,
        walk,
        read_error: StorageError::FileNotFound,
        has_volume: true,
        has_space: true,
        cache_writes: None,
        walk_limit: None,
        cancel_during_read: None,
    })
}

fn listing_options() -> ListPathOptions {
    ListPathOptions {
        bucket: BUCKET.into(),
        limit: 4,
        ..Default::default()
    }
}

fn walked(pools: &ErasureServerPools, pool: usize) -> MetaCacheEntry {
    MetaCacheEntry {
        name: COVER.into(),
        listing_set: Some(pools.server_pools[pool].sets[0].clone()),
        reusable: true,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_walk_entry_is_resolved_against_the_current_version() {
    let current = file(COVER, NEXT_VERSION, 1_700_000_010);
    let disk = listing_disk(Some(current), None);
    let pools = pools_with_disks(vec![disk]);

    let mut resolved = pools
        .resolve_listing_group(&Ctx::background(), BUCKET, vec![walked(&pools, 0)])
        .await
        .unwrap()
        .expect("the object still exists");

    assert_eq!(resolved.name, COVER);
    assert_eq!(resolved.xlmeta().unwrap().versions.len(), 1);
    assert_eq!(
        resolved.file_info_versions(BUCKET).unwrap().versions[0].version_id,
        NEXT_VERSION
    );
}

#[tokio::test]
async fn an_absent_source_uses_the_other_pools_current_copy_or_omits_a_deleted_object() {
    let origin = listing_disk(None, None);
    let existing = listing_disk(Some(file(COVER, NEXT_VERSION, 1_700_000_010)), None);
    let pools = pools_with_disks(vec![origin.clone(), origin.clone(), existing]);
    let ctx = Ctx::background();

    let mut resolved = pools
        .resolve_listing_group(&ctx, BUCKET, vec![walked(&pools, 0), walked(&pools, 1)])
        .await
        .unwrap()
        .expect("migration left a live copy in another pool");
    assert_eq!(
        resolved.file_info_versions(BUCKET).unwrap().versions[0].version_id,
        NEXT_VERSION
    );

    let no_copies = pools_with_disks(vec![origin.clone(), origin]);
    let resolved = no_copies
        .resolve_listing_group(&ctx, BUCKET, vec![walked(&no_copies, 0)])
        .await
        .unwrap();
    assert!(resolved.is_none(), "a stale walk cannot resurrect a deleted object");
}

#[tokio::test]
async fn a_canceled_migration_lookup_does_not_return_the_replacement() {
    let ctx = Ctx::background();
    let mut destination = listing_disk(Some(file(COVER, NEXT_VERSION, 1_700_000_010)), None);
    Arc::get_mut(&mut destination).unwrap().cancel_during_read = Some(ctx.clone());
    let pools = pools_with_disks(vec![listing_disk(None, None), destination]);

    let group = vec![walked(&pools, 0)];
    let result = pools.resolve_listing_group(&ctx, BUCKET, group).await;

    let error = result.err().expect("a canceled read lock cannot authorize recovered metadata");
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(pools.server_pools[0].sets[0].ns_mutex.lock_map.lock().is_empty());
}

#[tokio::test]
async fn a_single_pool_does_not_recover_a_walk_from_the_wrong_set() {
    let pools = pools_with_topology(vec![listing_disk(None, None)], |pools| {
        let pool = Arc::get_mut(&mut pools[0]).unwrap();
        let mut second_set = (*pool.sets[0]).clone();
        second_set.set_index = 1;
        pool.sets.push(Arc::new(second_set));
        pool.set_count = 2;
    });
    let pool = &pools.server_pools[0];
    let wrong_set = 1 - pool.get_hashed_set_index(COVER) as usize;
    let group = vec![MetaCacheEntry {
        name: COVER.into(),
        listing_set: Some(pool.sets[wrong_set].clone()),
        ..Default::default()
    }];

    let result = pools.resolve_listing_group(&Ctx::background(), BUCKET, group).await;

    let error = result.err().expect("wrong placement cannot prove object absence");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}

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

async fn wait_for_lock_release(lockers: &[Arc<LocalLocker>]) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while lockers.iter().any(|locker| !locker.dup_lock_map().is_empty()) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the locker should finish its background release");
}

#[tokio::test]
async fn resolving_a_walk_with_a_canceled_request_does_not_read_the_drive() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    ctx.cancel();

    let result = pools.resolve_listing_group(&ctx, BUCKET, vec![walked(&pools, 0)]).await;

    let error = result.err().expect("a canceled request cannot acquire a listing lock");
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(pools.server_pools[0].sets[0].ns_mutex.lock_map.lock().is_empty());
}

#[tokio::test]
async fn a_zero_limit_checks_that_the_bucket_exists_without_walking_it() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    pools
        .deps
        .buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketMetadataLookup)));
    let mut options = ListPathOptions {
        limit: 0,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(page.entries().is_empty());
    let error = error.unwrap();
    assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
}

#[tokio::test]
async fn a_marker_outside_the_prefix_and_a_leading_slash_return_empty_pages() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    pools
        .deps
        .buckets
        .bucket_metadata_sys
        .svc_set(Some(Arc::new(BucketMetadataLookup)));
    let ctx = Ctx::background();

    for (prefix, marker) in [("album/", "other/item"), ("/album/", ""), ("album/", "album/item")] {
        let mut options = ListPathOptions {
            prefix: prefix.into(),
            marker: marker.into(),
            limit: if marker == "album/item" { 0 } else { 4 },
            ..listing_options()
        };
        let (page, error) = pools.list_path(&ctx, &mut options).await;
        assert!(page.entries().is_empty());
        let error = error.unwrap();
        assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
    }
}

#[tokio::test]
async fn a_cache_record_that_reports_missing_files_ends_the_continuation() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background();
    let original = ListPathOptions {
        id: "empty-listing".into(),
        create: true,
        ..listing_options()
    };
    let bucket_cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let mut record = bucket_cache.find_cache(original.clone());
    record.file_not_found = true;
    bucket_cache.update_cache_entry(record).unwrap();
    let mut options = ListPathOptions {
        marker: original.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&ctx, &mut options).await;

    assert!(page.entries().is_empty());
    let error = error.unwrap();
    assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
    assert_eq!(options.id, original.id);
}

#[tokio::test]
async fn a_cancelled_request_leaves_before_starting_a_drive_walk() {
    let disk = listing_disk(None, None);
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    ctx.cancel();

    let (page, error) = pools.list_path(&ctx, &mut listing_options()).await;

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
}

#[tokio::test]
async fn a_missing_source_requires_an_authoritative_answer_from_other_pools() {
    let origin = listing_disk(None, None);
    let unknown = Arc::new(ListingDisk {
        file: None,
        walk: None,
        read_error: StorageError::DiskAccessDenied,
        has_volume: true,
        has_space: true,
        cache_writes: None,
        walk_limit: None,
        cancel_during_read: None,
    });
    let pools = pools_with_disks(vec![origin, unknown]);
    let group = vec![walked(&pools, 0)];

    let outcome = pools.resolve_listing_group(&Ctx::background(), BUCKET, group).await;

    let error = outcome.err().expect("an unavailable pool cannot prove absence");
    let quorum = error.downcast_ref::<InsufficientReadQuorum>().unwrap();
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, COVER));
}

#[tokio::test]
async fn discarding_a_disconnected_peers_listing_abandons_the_update() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let peer = Arc::new(MetacachePeerClient(disconnected_peer(attempts.clone())));
    super::mark_cache::mark_cache_unused(peer, listing_options()).await;

    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "failed lookup leaves nothing to update"
    );
}

fn disconnected_peer(attempts: Arc<AtomicUsize>) -> Arc<PeerRESTClient> {
    let host = must_parse_host("listing-peer:9000");
    let mut peer = new_peer_rest_client(&host, "http://listing-peer:9000", Arc::new(DefaultRpcClientHost));
    peer.grid_conn = Box::new(move || {
        attempts.fetch_add(1, Ordering::SeqCst);
        None
    });
    Arc::new(peer)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disconnected_cache_owner_causes_the_listing_to_continue_locally() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let stale = ListPathOptions {
        id: "prior-page".into(),
        ..listing_options()
    };
    let mut options = ListPathOptions {
        marker: stale.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(options.transient);
    assert_ne!(options.id, stale.id);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transient_listing_ignores_the_old_cache_id_in_a_continuation() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let stale = ListPathOptions {
        id: "prior-page".into(),
        ..listing_options()
    };
    let mut options = ListPathOptions {
        marker: stale.encode_marker(""),
        separator: "/".into(),
        recursive: true,
        transient: true,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(page.list_id.is_empty());
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_bad_cached_set_location_requests_retirement_from_the_peer() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let attempts = Arc::new(AtomicUsize::new(0));
    pools
        .deps
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(ListingPeer(disconnected_peer(attempts.clone())))));
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        id: "unreachable-listing".into(),
        set: 3,
        ..listing_options()
    };

    let flow = pools.continue_cached_listing(&ctx, &mut options).await;

    assert!(matches!(flow, std::ops::ControlFlow::Continue(_)));
    assert!(options.id.is_empty());
    tokio::time::timeout(Duration::from_secs(3), async {
        while attempts.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_listing_reads_the_entries_persisted_by_its_first_page() {
    let files = [
        file(COVER, FIRST_VERSION, 1_700_000_000),
        file("album/second", NEXT_VERSION, 1_700_000_010),
    ];
    let mut disk = listing_disk(None, Some(walk_bytes(&files).await));
    let writes = Arc::new(CacheWrites::default());
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(writes.clone());
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    let mut options = ListPathOptions {
        marker: ListPathOptions::default().encode_marker(""),
        limit: 1,
        ..listing_options()
    };
    let (page, error) = pools.list_path(&ctx, &mut options).await;
    assert!(error.is_none(), "{error:?}");
    let names: Vec<&str> = page.entries().iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [COVER]);
    assert!(!options.id.is_empty());
    tokio::time::timeout(Duration::from_secs(3), async {
        while writes.objects.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    for (path, file) in writes.objects.lock().unwrap().iter() {
        assert_eq!(path.volume, pools.sys().meta());
        assert_eq!(path.path, options.object_path(0));
        assert!(file.data.as_ref().is_some_and(|bytes| !bytes.is_empty()));
    }

    let resume_ctx = Ctx::background().with_timeout(Duration::from_secs(3));
    let mut resume = ListPathOptions {
        marker: options.encode_marker("album/second"),
        ..listing_options()
    };
    let (page, error) = pools.list_path(&resume_ctx, &mut resume).await;
    resume_ctx.cancel();
    ctx.cancel();

    let end = error.expect("resuming at the final entry should reach the end");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    assert!(page.reuse);
    let names: Vec<&str> = page.entries().iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["album/second"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_continuation_with_a_stale_set_location_restarts_in_place() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let pools = pools_with_disks(vec![listing_disk(None, Some(walk_bytes(&[entry]).await))]);
    let ctx = Ctx::background();
    let stale = ListPathOptions {
        id: "stale-set".into(),
        create: true,
        set: 3,
        ..listing_options()
    };
    let cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    cache.find_cache(stale.clone());
    let mut requested = ListPathOptions {
        marker: stale.encode_marker(""),
        ..listing_options()
    };

    let (page, error) = pools.list_path(&ctx, &mut requested).await;
    ctx.cancel();

    let end = error.expect("the walk contains only one entry");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(requested.id.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_refusal_marks_the_listing_cache_failed() {
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let mut disk = listing_disk(None, Some(walk_bytes(&[entry]).await));
    Arc::get_mut(&mut disk).unwrap().cache_writes = Some(Arc::new(CacheWrites {
        refuse: true,
        ..Default::default()
    }));
    let pools = pools_with_disks(vec![disk]);
    let ctx = Ctx::background();
    let mut requested = ListPathOptions {
        marker: ListPathOptions::default().encode_marker(""),
        ..listing_options()
    };

    pools.list_path(&ctx, &mut requested).await;
    let bucket_cache = pools.deps.metacache.get_bucket(&ctx, BUCKET).await;
    let failure = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let record = bucket_cache.find_cache(requested.clone());
            if record.status == SCAN_STATE_ERROR {
                break record.error;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    ctx.cancel();

    assert!(!failure.is_empty());
}

#[tokio::test]
async fn an_expired_cached_listing_preserves_the_request_deadline() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background().with_timeout(Duration::ZERO);
    ctx.cancelled().await;
    let mut options = ListPathOptions {
        id: "continued-listing".into(),
        ..listing_options()
    };

    let std::ops::ControlFlow::Break((page, error)) = pools.continue_cached_listing(&ctx, &mut options).await else {
        panic!("an expired request cannot restart its listing");
    };

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_deadline_exceeded(&error.unwrap()));
    assert_eq!(options.id, "continued-listing");
}

#[tokio::test]
async fn a_canceled_cached_listing_preserves_the_request_cancellation() {
    let pools = pools_with_disks(vec![listing_disk(None, None)]);
    let ctx = Ctx::background();
    ctx.cancel();
    let mut options = ListPathOptions {
        id: "continued-listing".into(),
        ..listing_options()
    };

    let std::ops::ControlFlow::Break((page, error)) = pools.continue_cached_listing(&ctx, &mut options).await else {
        panic!("a canceled request cannot restart its listing");
    };

    assert!(page.entries().is_empty());
    assert!(s3lite_ctx::is_canceled(&error.unwrap()));
    assert_eq!(options.id, "continued-listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_in_place_page_allocates_a_continuation_when_more_keys_remain() {
    let files = [
        file(COVER, FIRST_VERSION, 1_700_000_000),
        file("album/second", NEXT_VERSION, 1_700_000_010),
    ];
    let disk = listing_disk(None, Some(walk_bytes(&files).await));
    let pools = pools_with_disks(vec![disk]);
    let mut options = ListPathOptions {
        limit: 1,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert!(!page.list_id.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_filtering_leaves_the_drive_walk_uncapped() {
    let config = crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(
        br#"<LifecycleConfiguration><Rule><ID>prune-old-photos</ID><Filter><Prefix>album/</Prefix></Filter><Status>Enabled</Status><Expiration><Days>3650</Days></Expiration></Rule></LifecycleConfiguration>"#,
    ).unwrap();
    assert!(config.has_expiry());
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let mut disk = listing_disk(None, Some(walk_bytes(&[entry]).await));
    let drive_limit = Arc::new(AtomicI32::new(-1));
    Arc::get_mut(&mut disk).unwrap().walk_limit = Some(drive_limit.clone());
    let pools = pools_with_disks(vec![disk]);
    let mut options = ListPathOptions {
        lifecycle: Some(Arc::new(config)),
        limit: 1,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert_eq!(drive_limit.load(Ordering::SeqCst), 0);
}
