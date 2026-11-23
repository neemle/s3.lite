//! Transition of objects to a tier and back: the transition itself, the read of a transitioned object, the workers of the
//! transitions, the expiry of transitioned objects and the checks of the tiers a lifecycle names.
use anyhow::Result;
use crate::common::{BUCKET, Failure, ctx, lifecycle_document, metadata_sys, server_with_bucket, versioning_document};
use s3lite_erasure::cmd::ReadAt;
use s3lite_ilm::{TransitionState, expire_transitioned_object, transition_object};
use s3lite_ilm::bucket_lifecycle::{new_expiry_state, new_transition_state, validate_transition_tier};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_VERSIONING_CONFIG, BucketConfigUpdates, BucketMetadataRegistry,
    BucketQuotaQueries, DailyAllTierStats, ObjectIO, condition, document, tier, tiers,
};
use s3lite_service_core::cmd::hub_ports::{
    PoolDecommissionControl, RemoteTargetAdministration, ReplicationStatsUpdates,
    SiteReplicationStartup, TierConfigReloading, TransitionStateHandle,
};
use s3lite_service_core::cmd::pools_types::LifecycleError;
use s3lite_service_core::internal::event;
use s3lite_tier::{CloudTier, TierSlot, WarmBackendGCS};
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, TransitionedObject};
use s3lite_types::reloc::ilm::{
    LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, LC_EVENT_SRC_S3_COPY_OBJECT,
    LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_SCANNER, LcAuditEvent, new_lifecycle_audit_event,
};
use s3lite_types::reloc::usage_cache::TierStats;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::common::S3_NAMESPACE;
use futures::TryStreamExt;
use object_store::memory::InMemory;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

async fn tiered_server(tag: &str) -> (TestServer, Arc<InMemory>) {
    let server = server_with_bucket(tag).await;
    let store = Arc::new(InMemory::new());
    let tier = CloudTier { store: store.clone(), bucket: "tier".into(), prefix: "p".into(), storage_class: String::new() };
    let manager = server.app.tiers.tier_config_mgr.concrete_manager();
    manager.drivercache.write().insert("WARM".to_string(), Arc::new(WarmBackendGCS { tier }));
    manager.tiers.write().insert("WARM".to_string(), admin_types::TierConfig { name: "WARM".into(), ..Default::default() });
    (server, store)
}

fn data(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 31 % 251) as u8).collect()
}

fn transition_event() -> lifecycle::Event {
    lifecycle::Event { action: lifecycle::TRANSITION_ACTION, storage_class: "WARM".into(), ..Default::default() }
}

fn audit_of(action: lifecycle::Action) -> LcAuditEvent {
    new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, lifecycle::Event { action, ..Default::default() })
}

async fn info_of(server: &TestServer, name: &str) -> ObjectInfo {
    server.objects().get_object_info(&Ctx::background(), BUCKET, name, ObjectOptions::default()).await.unwrap()
}

async fn remote_objects(store: &Arc<InMemory>) -> usize {
    use object_store::ObjectStore;
    store.list(None).try_collect::<Vec<_>>().await.unwrap().len()
}

async fn read_object(server: &TestServer, name: &str, range: Option<HTTPRangeSpec>) -> Result<Vec<u8>> {
    let request = ReadRequest { rs: range, headers: ::http::HeaderMap::new() };
    let mut reader = ObjectLayer::get_object_n_info(&*server.objects(), &Ctx::background(), ObjectRef::new(BUCKET, name), request, ObjectOptions::default()).await?;
    let mut body = Vec::new();
    reader.reader.read_to_end(&mut body).await?;
    let _ = reader.close();
    Ok(body)
}

async fn eventually(what: &str, mut condition: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !condition().await {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

fn old_options(versioned: bool) -> ObjectOptions {
    ObjectOptions { m_time: s3lite_time::Timestamp::from_unix(946_684_800, 0).unwrap(), versioned, ..Default::default() }
}

/// A lifecycle that expires every object after a day: the expiry of an old object is then due, which the delete rechecks.
async fn expire_after_a_day(server: &TestServer) {
    let document = format!(r#"<LifecycleConfiguration xmlns="{S3_NAMESPACE}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#);
    metadata_sys(server).update(&Ctx::background(), BUCKET, BUCKET_LIFECYCLE_CONFIG, document.into_bytes()).await.unwrap();
}

async fn transitioned(server: &TestServer, name: &str, body: &[u8]) -> ObjectInfo {
    let stored = server.put_object_with(BUCKET, name, body, old_options(false)).await;
    transition_object(server.app, &Ctx::background(), server.objects(), &stored, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, transition_event())).await.unwrap();
    info_of(server, name).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transitioned_object_keeps_its_metadata_and_is_read_from_its_tier() {
    let (server, store) = tiered_server("lct-read").await;
    let body = data(300_000);
    let info = transitioned(&server, "cold", &body).await;
    assert_eq!(info.transitioned_object.status, lifecycle::TRANSITION_COMPLETE);
    assert_eq!(info.transitioned_object.tier, "WARM");
    assert!(info.is_remote());
    assert_eq!(remote_objects(&store).await, 1);

    assert_eq!(read_object(&server, "cold", None).await.unwrap(), body);
    let range = HTTPRangeSpec { is_suffix_length: false, start: 10, end: 99 };
    assert_eq!(read_object(&server, "cold", Some(range)).await.unwrap(), body[10..100].to_vec());

    // the tier is gone from the configuration: the object cannot be read
    server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().clear();
    server.app.tiers.tier_config_mgr.concrete_manager().tiers.write().clear();
    let error = read_object(&server, "cold", None).await.failure();
    assert!(format!("{error:#}").contains("transition storage class not configured"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transition_to_an_unknown_tier_fails() {
    let server = server_with_bucket("lct-unknown").await;
    let stored = server.put_object(BUCKET, "cold", &data(1000)).await;
    let event = lifecycle::Event { action: lifecycle::TRANSITION_ACTION, storage_class: "NOSUCH".into(), ..Default::default() };
    let outcome = transition_object(server.app, &Ctx::background(), server.objects(), &stored, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, event)).await;
    assert!(outcome.is_err());
    assert!(!info_of(&server, "cold").await.is_remote());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lifecycle_may_name_only_tiers_that_exist() {
    let (server, _) = tiered_server("lct-validate").await;
    let tiers = &server.app.tiers.tier_config_mgr;
    let parse = |document: String| lifecycle::parse_lifecycle_config(document.as_bytes()).unwrap();
    let transition = |class: &str| format!(r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Transition><Days>1</Days><StorageClass>{class}</StorageClass></Transition></Rule></LifecycleConfiguration>"#);
    let noncurrent = |class: &str| format!(r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><NoncurrentVersionTransition><NoncurrentDays>1</NoncurrentDays><StorageClass>{class}</StorageClass></NoncurrentVersionTransition></Rule></LifecycleConfiguration>"#);
    validate_transition_tier(tiers, &parse(transition("WARM"))).await.unwrap();
    validate_transition_tier(tiers, &parse(noncurrent("WARM"))).await.unwrap();
    validate_transition_tier(tiers, &parse(lifecycle_document())).await.unwrap();
    for refused in [parse(transition("NOSUCH")), parse(noncurrent("NOSUCH"))] {
        let error = validate_transition_tier(tiers, &refused).await.failure();
        assert!(s3lite_errkit::has(&error, &LifecycleError::InvalidStorageClass));
    }
}

fn small_state(server: &TestServer, capacity: usize) -> Arc<TransitionState> {
    let (sender, receiver) = mpsc::channel(capacity);
    let (kill, killed) = mpsc::unbounded_channel();
    Arc::new(TransitionState { host: server.app.host_ports(), 
        transition_ch: sender,
        transition_ch_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        ctx: Ctx::background().child(),
        obj_api: parking_lot::RwLock::new(None),
        mu: parking_lot::Mutex::new(()),
        num_workers: Default::default(),
        kill_ch: kill,
        kill_ch_rx: Arc::new(tokio::sync::Mutex::new(killed)),
        active_tasks: Default::default(),
        missed_immediate_tasks: Default::default(),
        last_day_mu: parking_lot::RwLock::new(()),
        last_day_stats: parking_lot::Mutex::new(Default::default()),
        app: server.app,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tasks_a_full_queue_cannot_take_are_missed_only_when_the_request_could_not_wait_for_the_scanner() {
    let server = server_with_bucket("lct-queue").await;
    let state = small_state(&server, 1);
    let task = |source| (ObjectInfo { bucket: BUCKET.into(), name: "k".into(), ..Default::default() }, lifecycle::Event::default(), source);
    let (info, event, source) = task(LC_EVENT_SRC_S3_PUT_OBJECT);
    state.queue_transition_task(info, event, source);
    assert_eq!(state.pending_tasks(), 1);
    for source in [LC_EVENT_SRC_S3_PUT_OBJECT, LC_EVENT_SRC_S3_COPY_OBJECT, LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD] {
        let (info, event, source) = task(source);
        state.queue_transition_task(info, event, source);
    }
    assert_eq!(state.missed_immediate_tasks(), 3);
    let (info, event, source) = task(LC_EVENT_SRC_SCANNER);
    state.queue_transition_task(info, event, source);
    assert_eq!(state.missed_immediate_tasks(), 3, "the scanner comes back to the object by itself");
    assert_eq!(state.active_tasks(), 0);

    state.ctx.cancel();
    let (info, event, source) = task(LC_EVENT_SRC_S3_PUT_OBJECT);
    state.queue_transition_task(info, event, source);
    assert_eq!(state.missed_immediate_tasks(), 3, "a stopped state takes nothing and counts nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workers_of_the_transitions_start_with_the_object_layer_and_follow_the_requested_size() {
    let server = server_with_bucket("lct-workers").await;
    let state = new_transition_state(Ctx::background().child(), server.app);
    state.update_workers(5);
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 0, "nothing runs before the object layer is given");
    state.initialize(server.objects());
    let started = state.num_workers.load(Ordering::SeqCst);
    assert!(started > 0);
    state.update_workers(2);
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 2);
    state.update_workers(3);
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 3);
    state.update_workers(0);
    assert_eq!(state.num_workers.load(Ordering::SeqCst), 100, "zero asks for the default");
    state.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_transitions_what_it_is_given_and_counts_the_last_day_per_tier() {
    let (server, store) = tiered_server("lct-worker").await;
    let state = small_state(&server, 10);
    state.initialize(server.objects());
    state.update_workers(1);
    let latest = server.put_object(BUCKET, "w1", &data(70_000)).await;
    let older = ObjectInfo { is_latest: false, ..server.put_object(BUCKET, "w2", &data(30_000)).await };
    state.queue_transition_task(ObjectInfo { is_latest: true, ..latest }, transition_event(), LC_EVENT_SRC_SCANNER);
    state.queue_transition_task(older, transition_event(), LC_EVENT_SRC_SCANNER);
    eventually("both objects moved", async || remote_objects(&store).await == 2 && state.active_tasks() == 0).await;
    let stats = state.get_daily_all_tier_stats();
    let totals = |daily: &DailyAllTierStats| {
        let bins = &daily.0["WARM"].bins;
        (bins.iter().map(|bin| bin.total_size).sum::<u64>(), bins.iter().map(|bin| bin.num_versions).sum::<i64>(), bins.iter().map(|bin| bin.num_objects).sum::<i64>())
    };
    assert_eq!(totals(&stats), (100_000, 2, 1));
    state.add_last_day_stats("WARM", TierStats { total_size: 1, num_versions: 1, num_objects: 1 });
    assert_eq!(totals(&state.get_daily_all_tier_stats()).0, 100_001);
    state.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_logs_a_failed_transition_unless_the_object_is_gone() {
    let (server, store) = tiered_server("lct-worker-fail").await;
    let state = small_state(&server, 10);
    state.initialize(server.objects());
    state.update_workers(1);
    let missing = ObjectInfo { bucket: BUCKET.into(), name: "never-existed".into(), ..Default::default() };
    state.queue_transition_task(missing, transition_event(), LC_EVENT_SRC_SCANNER);
    let existing = server.put_object(BUCKET, "exists", &data(5_000)).await;
    let unknown_tier = lifecycle::Event { action: lifecycle::TRANSITION_ACTION, storage_class: "NOSUCH".into(), ..Default::default() };
    state.queue_transition_task(existing, unknown_tier, LC_EVENT_SRC_SCANNER);
    eventually("the tasks ran", async || state.pending_tasks() == 0 && state.active_tasks() == 0).await;
    assert_eq!(remote_objects(&store).await, 0);
    assert!(state.get_daily_all_tier_stats().0.is_empty());
    state.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expiring_a_transitioned_object_removes_it_here_and_from_its_tier() {
    let (server, store) = tiered_server("lct-expire").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(100_000)).await;
    assert_eq!(remote_objects(&store).await, 1);
    expire_transitioned_object(server.app, &Ctx::background(), server.objects(), &info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert!(server.objects().get_object_info(&Ctx::background(), BUCKET, "cold", ObjectOptions::default()).await.is_err());
    assert_eq!(remote_objects(&store).await, 0, "the data of the tier is removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_versioned_bucket_the_expiry_leaves_the_data_of_the_tier_for_the_version_that_is_kept() {
    let (server, store) = tiered_server("lct-expire-versioned").await;
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_VERSIONING_CONFIG, versioning_document("Enabled").into_bytes()).await.unwrap();
    expire_after_a_day(&server).await;
    let stored = server.put_object_with(BUCKET, "cold", &data(100_000), old_options(true)).await;
    transition_object(server.app, &ctx(), server.objects(), &stored, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, transition_event())).await.unwrap();
    let info = server.objects().get_object_info(&ctx(), BUCKET, "cold", ObjectOptions { version_id: stored.version_id.clone(), ..Default::default() }).await.unwrap();

    // expiry of the latest version creates a delete marker and keeps the remote data for the version
    expire_transitioned_object(server.app, &ctx(), server.objects(), &info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1);
    // the version itself is not due for expiry by this rule (it only expires noncurrent versions by their own rule): refused
    let refused = expire_transitioned_object(server.app, &ctx(), server.objects(), &info, audit_of(lifecycle::DELETE_VERSION_ACTION)).await;
    assert!(refused.is_err());
    assert_eq!(remote_objects(&store).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_restored_copy_of_a_transitioned_object_expires_without_touching_its_tier() {
    let (server, store) = tiered_server("lct-expire-restored").await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    // whether the delete of a restored copy of an object that was never restored succeeds is the object layer's decision; the
    // expiry of a restored copy never reaches for the tier either way
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &info, audit_of(lifecycle::DELETE_RESTORED_ACTION)).await;
    let versioned = ObjectInfo { version_id: "00000000-0000-0000-0000-000000000001".into(), ..info.clone() };
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &versioned, audit_of(lifecycle::DELETE_RESTORED_VERSION_ACTION)).await;
    assert_eq!(remote_objects(&store).await, 1, "the data on the tier is untouched");
}

async fn remove_remote_data(store: &Arc<InMemory>) {
    use object_store::{ObjectStore, ObjectStoreExt};
    let paths: Vec<_> = store.list(None).try_collect::<Vec<_>>().await.unwrap().into_iter().map(|meta| meta.location).collect();
    for path in paths {
        store.delete(&path).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transitioned_object_cannot_be_read_when_the_tier_lost_its_data_or_the_range_is_wrong() {
    let (server, store) = tiered_server("lct-read-fail").await;
    let body = data(100_000);
    transitioned(&server, "cold", &body).await;
    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 10_000_000, end: 10_000_100 };
    assert!(read_object(&server, "cold", Some(beyond)).await.is_err(), "a range beyond the object");
    remove_remote_data(&store).await;
    assert!(read_object(&server, "cold", None).await.is_err(), "the tier no longer has the data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_expires_a_transitioned_object_with_its_tier_data() {
    let (server, store) = tiered_server("lct-worker-expire").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    let event = lifecycle::Event { action: lifecycle::DELETE_ACTION, ..Default::default() };
    state.enqueue_by_days(info, event, LC_EVENT_SRC_SCANNER);
    eventually("the object and its data are gone", async || remote_objects(&store).await == 0).await;
    assert!(server.objects().get_object_info(&Ctx::background(), BUCKET, "cold", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_that_cannot_reach_the_tier_still_succeeds_and_the_free_version_is_cleaned_up_later() {
    let (server, store) = tiered_server("lct-free-version").await;
    expire_after_a_day(&server).await;
    let info = transitioned(&server, "cold", &data(50_000)).await;
    let manager = server.app.tiers.tier_config_mgr.concrete_manager();
    let driver = manager.drivercache.write().remove("WARM").unwrap();
    let tier = manager.tiers.write().remove("WARM").unwrap();

    // the local expiry completes; the remote delete fails and is left to the retry of the free version
    expire_transitioned_object(server.app, &Ctx::background(), server.objects(), &info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1);

    let free = ObjectInfo { bucket: BUCKET.into(), name: "cold".into(), transitioned_object: TransitionedObject { free_version: true, ..info.transitioned_object.clone() }, ..Default::default() };
    let state = new_expiry_state(Ctx::background().child(), server.objects(), 1, server.app);
    state.enqueue_free_version(free.clone());
    eventually("the retry ran", async || state.pending_tasks() == 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(remote_objects(&store).await, 1, "the tier cannot be reached: nothing is removed");

    // the tier is back: the retry removes the data
    manager.drivercache.write().insert("WARM".to_string(), driver);
    manager.tiers.write().insert("WARM".to_string(), tier);
    state.enqueue_free_version(free);
    eventually("the data of the tier is removed", async || remote_objects(&store).await == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_suspended_bucket_the_remote_data_stays_for_a_numbered_version_and_goes_with_the_null_version() {
    let (server, store) = tiered_server("lct-suspended").await;
    expire_after_a_day(&server).await;
    let numbered = server.put_object_with(BUCKET, "numbered", &data(40_000), old_options(true)).await;
    assert!(!numbered.version_id.is_empty() && numbered.version_id != "null");
    metadata_sys(&server).update(&ctx(), BUCKET, BUCKET_VERSIONING_CONFIG, versioning_document("Suspended").into_bytes()).await.unwrap();
    let null_version = server.put_object_with(BUCKET, "plain", &data(40_000), ObjectOptions { version_suspended: true, ..old_options(false) }).await;
    for stored in [&numbered, &null_version] {
        transition_object(server.app, &ctx(), server.objects(), stored, new_lifecycle_audit_event(LC_EVENT_SRC_SCANNER, transition_event())).await.unwrap();
    }
    assert_eq!(remote_objects(&store).await, 2);
    let info = |name: &'static str, version: &str| {
        let server = &server;
        let version = version.to_string();
        async move { server.objects().get_object_info(&Ctx::background(), BUCKET, name, ObjectOptions { version_id: version, ..Default::default() }).await.unwrap() }
    };
    let numbered_info = info("numbered", &numbered.version_id).await;
    expire_transitioned_object(server.app, &ctx(), server.objects(), &numbered_info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 2, "the numbered version stays behind the delete marker");
    let plain_info = info("plain", "").await;
    expire_transitioned_object(server.app, &ctx(), server.objects(), &plain_info, audit_of(lifecycle::DELETE_ACTION)).await.unwrap();
    assert_eq!(remote_objects(&store).await, 1, "the data of the null version is removed");
    let nameless = ObjectInfo { version_id: String::new(), ..numbered_info };
    let _ = expire_transitioned_object(server.app, &ctx(), server.objects(), &nameless, audit_of(lifecycle::DELETE_ACTION)).await;
}
