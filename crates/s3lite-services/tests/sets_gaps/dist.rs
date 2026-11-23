//! A single pool of two erasure sets whose locks are distributed: every set has lockers of its own, so the locks of the
//! objects are taken per set, and a bulk delete locks and deletes the names of each set as a group. The node is a real
//! erasure server started twice on the same drives: the first start formats them, the second one is the distributed one
//! (the local drives are registered in the matrix of the set drives before the object layer is built, as the storage
//! REST server of a distributed node does).
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectLayer, ObjectOptions};
use s3lite_batch::batch_handlers::new_batch_job_pool;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_batch::batch_ports::BatchSlots;
use s3lite_bucket_meta::bucket_metadata_sys;
use s3lite_bucket_meta::bucket_encryption::new_bucket_sse_config_sys;
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys;
use s3lite_bucket_meta::bucket_object_lock_sys::new_bucket_object_lock_sys_over;
use s3lite_bucket_meta::bucket_policy::new_policy_sys_over;
use s3lite_bucket_meta::bucket_quota::new_bucket_quota_sys_over;
use s3lite_bucket_meta::bucket_versioning::new_bucket_versioning_sys_over;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_config::internal::config::drive;
use s3lite_config_svc::config::new_config_sys_with;
use s3lite_config_svc::config_current::init_help;
use s3lite_erasure::env::{EngineHost, StorageOpts};
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metacache::host::MetacacheHost;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRefresh, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO,
    document, new_console_logger, pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_sysio::disk;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::endpoint;
use s3lite_xl_storage::host::XlStorageHost;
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
use s3lite_services::internal::auth;
use s3lite_testkit::services_server::reader_of;
use s3lite_types::cmd::{EndpointCtx, EndpointServerPools, ObjectInfo, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const BUCKET: &str = "dist-bucket";
const SETS: usize = 2;
const SET_DRIVES: usize = 4;

struct Directories(Vec<PathBuf>);

impl Drop for Directories {
    fn drop(&mut self) {
        for directory in &self.0 {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

struct DistNode {
    app: &'static AppState,
    _directories: Arc<Directories>,
}

fn new_state(paths: &[String], distributed: bool) -> (&'static AppState, EndpointServerPools) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
    app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
    app.cells.rt.is_dist_erasure.store(distributed, Ordering::SeqCst);
    let layout: Vec<Vec<String>> = paths.chunks(SET_DRIVES).map(<[String]>::to_vec).collect();
    let layouts = vec![PoolDisksLayout { cmdline: paths.join(" "), layout }];
    let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
    *app.cells.rt.endpoints.write() = pools.clone();
    *app.iam.active_cred.write() = auth::Credentials { access_key: "rootaccesskey".into(), secret_key: "rootsecretkey1234".into(), ..Default::default() };
    wire(app);
    (app, pools)
}

/// The `this` of the format of a drive: the id of its place in the sets.
fn id_of_drive(path: &str, meta: &str) -> String {
    fn find(value: &serde_json::Value) -> Option<String> {
        let serde_json::Value::Object(map) = value else { return None };
        map.get("this").and_then(serde_json::Value::as_str).map(str::to_string).or_else(|| map.values().find_map(find))
    }
    let document: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(path).join(meta).join("format.json")).expect("the format of the drive")).expect("a json format");
    find(&document).expect("the id of the drive in its format")
}

impl DistNode {
    async fn start(tag: &str) -> DistNode {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..SETS * SET_DRIVES).map(|drive| std::env::temp_dir().join(format!("s3lite-dist-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let directories = Arc::new(Directories(directories));
        let ctx = Ctx::background();

        // the first start formats the drives
        let (first, pools) = new_state(&paths, false);
        new_erasure_server_pools(&ctx, pools, ObjectLayerDeps::from_state(first)).await.expect("the first start formats the drives");

        // the distributed start finds its local drives registered
        let (app, pools) = new_state(&paths, true);
        let deps = ObjectLayerDeps::from_state(app);
        app.infra.drives.reset(&[(SETS, SET_DRIVES)]);
        let meta = app.cells.rt.sys_dirs().meta().to_string();
        for endpoint in pools[0].endpoints.iter() {
            let disk = deps.engine.new_storage_api(endpoint.clone(), StorageOpts { clean_up: true, health_check: true }).expect("a local drive");
            disk.set_disk_id(&id_of_drive(&endpoint.url.path, &meta));
            app.infra.drives.register_endpoint(endpoint, &disk);
        }
        let parts = new_erasure_server_pools(&ctx, pools, deps).await.expect("the object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects)).await.expect("the services of the node did not come up in two minutes");
        DistNode { app, _directories: directories }
    }

    fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    fn pools(&self) -> Arc<ErasureServerPools> {
        let objects = self.objects();
        objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools").arc()
    }

    async fn put(&self, object: &str, data: &[u8]) -> ObjectInfo {
        ObjectLayer::put_object(&*self.objects(), &Ctx::background(), s3lite_ports::cmd::ObjectRef::new(BUCKET, object), reader_of(data), ObjectOptions::default()).await.expect("an object")
    }

    async fn exists(&self, object: &str) -> bool {
        self.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.is_ok()
    }
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
fn wire(app: &'static AppState) {
    let ctx = Ctx::background();
    init_help(app.host_ports());
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(new_notification_handle(app.cells.rt.endpoints.read().clone(), app));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(s3lite_services::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
    *app.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(app)));
    *app.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&app.buckets.bucket_metadata_sys)));
    app.ilm.set_lifecycle_sys(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, app.host_ports())));
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys)));
    install_request_auth(&app.iam);
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(new_bucket_quota_sys_over(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, app.host_ports())));
    init_metrics_resource(app);
    init_metrics_v2(app);
    *app.tele.console_sys.write() = Some(new_console_logger(&ctx, Box::new(std::io::sink())));
    install_site_replication(app);
    *app.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(GLOBAL_CONTEXT.clone(), app));
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&app.repl, app.host_ports())));
    app.ilm.set_transition_state(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

/// The stages of the boot after the object layer exists: configuration, IAM, bucket metadata, tiers, site replication.
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>) {
    let config_sys = new_config_sys_with(app);
    config_sys.initialize(&*objects).await.expect("config");
    let iam_sys = app.iam.iam_sys.read().clone().unwrap();
    iam_sys.initialize(ctx, objects.clone(), None, Duration::from_secs(3600)).await;
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone());
    if let Some(system) = app.repl.site_replication_sys.clone() {
        let _ = system.initialize(ctx, objects).await;
    }
}

/// `per_set` names of the objects of each of the two sets.
fn names_of_both_sets(pools: &ErasureServerPools, per_set: usize) -> [Vec<String>; 2] {
    let mut names: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for number in 0..10_000 {
        let name = format!("object-{number}");
        let set = pools.server_pools[0].get_hashed_set_index(&name) as usize;
        if names[set].len() < per_set {
            names[set].push(name);
        }
        if names.iter().all(|group| group.len() == per_set) {
            return names;
        }
    }
    panic!("not enough names for the two sets");
}

fn to_delete(names: &[String]) -> Vec<ObjectToDelete> {
    names.iter().map(|name| ObjectToDelete { object_v: ObjectV { object_name: name.clone(), ..Default::default() }, ..Default::default() }).collect()
}

async fn node_with_bucket(tag: &str) -> DistNode {
    let node = DistNode::start(tag).await;
    node.objects().make_bucket(&Ctx::background(), BUCKET, MakeBucketOptions::default()).await.expect("a bucket");
    node
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_a_distributed_pool_deletes_the_names_of_every_set_and_answers_each_name_in_its_place() {
    let node = node_with_bucket("dist-bulk").await;
    let pools = node.pools();
    let [first, second] = names_of_both_sets(&pools, 4);
    for name in first.iter().chain(&second) {
        node.put(name, b"data").await;
    }
    let mut names: Vec<String> = Vec::new();
    for (from_first, from_second) in first.iter().zip(&second) {
        names.push(from_first.clone());
        names.push(from_second.clone());
    }
    names.insert(3, "never-written".to_string());

    let (deleted, errs) = node.objects().delete_objects(&Ctx::background(), BUCKET, to_delete(&names), ObjectOptions::default()).await;

    assert_eq!((deleted.len(), errs.len()), (names.len(), names.len()));
    for (position, name) in names.iter().enumerate() {
        if name == "never-written" {
            assert!(errs[position].is_none(), "there is nothing to delete of an object that was never there, which is no error: {:?}", errs[position]);
            continue;
        }
        assert!(errs[position].is_none(), "{name}: {:?}", errs[position]);
        assert!(deleted[position].found && deleted[position].object_name == *name, "{name}: {:?}", deleted[position]);
        assert!(!node.exists(name).await, "{name} is gone");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_of_a_set_whose_lock_is_held_fails_with_the_request_and_the_other_set_is_deleted() {
    let node = node_with_bucket("dist-bulk-held").await;
    let pools = node.pools();
    let [blocked, free] = names_of_both_sets(&pools, 3);
    for name in blocked.iter().chain(&free) {
        node.put(name, b"data").await;
    }
    let holder = pools.new_object_ns_lock(BUCKET, &blocked[1]);
    let held = holder.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("the lock of one object");
    let names: Vec<String> = blocked.iter().chain(&free).cloned().collect();
    let ctx = Ctx::background().with_timeout(Duration::from_secs(3));

    let (deleted, errs) = node.objects().delete_objects(&ctx, BUCKET, to_delete(&names), ObjectOptions::default()).await;
    holder.unlock_exclusive(held);

    for position in 0..3 {
        assert!(errs[position].is_some(), "{} was deleted under a lock that is held", names[position]);
        assert!(node.exists(&names[position]).await);
    }
    for position in 3..6 {
        assert!(errs[position].is_none() && deleted[position].found, "{}: {:?}", names[position], errs[position]);
        assert!(!node.exists(&names[position]).await);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_locks_of_several_objects_of_a_distributed_pool_are_one_per_name_in_the_lock_domain_of_its_set() {
    let node = node_with_bucket("dist-lock-objects").await;
    let pools = node.pools();
    let [first, second] = names_of_both_sets(&pools, 2);
    let ctx = Ctx::background();
    let short = Ctx::background();
    let lock = |object: &str, write: bool| s3lite_types::reloc::erasure::ObjectLockRequest { bucket: BUCKET.to_string(), object: object.to_string(), write };

    let requests = [lock(&second[0], false), lock(&first[0], false), lock(&second[1], true), lock(&first[0], true), lock(&second[0], false)];
    let (_, unlock) = ObjectLayer::lock_objects(&*pools, &ctx, &requests).await.expect("the locks of both sets");

    for name in [&first[0], &second[1]] {
        let attempt = tokio::time::timeout(Duration::from_millis(400), pools.new_object_ns_lock(BUCKET, name).get_lock(&short, &pools.deps.operation_timeout)).await;
        assert!(!matches!(attempt, Ok(Ok(_))), "{name} is locked against writers");
    }
    let readable = tokio::time::timeout(Duration::from_secs(5), pools.new_object_ns_lock(BUCKET, &second[0]).get_r_lock(&short, &pools.deps.operation_timeout)).await;
    assert!(matches!(readable, Ok(Ok(_))), "a name that is only read can be read by others");
    unlock();
    let free = tokio::time::timeout(Duration::from_secs(5), pools.new_object_ns_lock(BUCKET, &first[0]).get_lock(&short, &pools.deps.operation_timeout)).await;
    assert!(matches!(free, Ok(Ok(_))), "released");
}
