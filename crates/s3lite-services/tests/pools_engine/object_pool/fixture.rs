//! A running single-node erasure server of the services layer in the test process: pools of erasure sets on temporary
//! drives under a real object layer, the service shells the boot wires, the root credentials. Tests drive the object
//! layer the way the handlers do and look at the drives on disk where the behaviour is about them.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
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
use s3lite_config::internal::config::drive;
use s3lite_config_svc::config::new_config_sys_with;
use s3lite_config_svc::config_current::init_help;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::{credentials, set};
use s3lite_service_core::cmd::{
    AppState, BucketMetadataRegistry, BucketQuotaQueries, ObjectDeleter, ObjectIO,
    new_console_logger, pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{NoPeers, SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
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
use s3lite_services::internal::{auth, hash};
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use s3lite_services::prelude::Result;

pub const ROOT_ACCESS_KEY: &str = "rootaccesskey";
pub const ROOT_SECRET_KEY: &str = "rootsecretkey1234";

/// The shape of one pool: sets of the same number of drives.
#[derive(Clone, Copy)]
pub struct PoolShape {
    pub sets: usize,
    pub drives_per_set: usize,
}

impl PoolShape {
    pub const fn new(sets: usize, drives_per_set: usize) -> PoolShape {
        PoolShape { sets, drives_per_set }
    }
}

pub struct TestServer {
    pub app: &'static AppState,
    directories: Vec<Vec<Vec<PathBuf>>>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        for directory in self.directories.iter().flatten().flatten() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

impl TestServer {
    /// One pool of one set of four drives (parity two).
    pub async fn start(tag: &str) -> TestServer {
        TestServer::start_shaped(tag, &[PoolShape::new(1, 4)]).await
    }

    /// The given number of pools of one set of four drives each.
    pub async fn start_pools(tag: &str, pool_count: usize) -> TestServer {
        TestServer::start_shaped(tag, &vec![PoolShape::new(1, 4); pool_count]).await
    }

    /// Pools of the given shapes.
    pub async fn start_shaped(tag: &str, shapes: &[PoolShape]) -> TestServer {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let mut directories = Vec::new();
        for (pool, shape) in shapes.iter().enumerate() {
            let sets: Vec<Vec<PathBuf>> = (0..shape.sets)
                .map(|set| (0..shape.drives_per_set).map(|drive| std::env::temp_dir().join(format!("s3lite-pools-{tag}-{}-{nanos}-{pool}-{set}-{drive}", std::process::id()))).collect())
                .collect();
            for directory in sets.iter().flatten() {
                std::fs::create_dir_all(directory).unwrap();
            }
            directories.push(sets);
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        let layouts: Vec<PoolDisksLayout> = directories
            .iter()
            .map(|sets| {
                let layout: Vec<Vec<String>> = sets.iter().map(|set| set.iter().map(|path| path.to_str().unwrap().to_string()).collect()).collect();
                PoolDisksLayout { cmdline: layout.iter().flatten().cloned().collect::<Vec<_>>().join(" "), layout }
            })
            .collect();
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.cells.rt.endpoints.write() = pools.clone();
        let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
        *app.iam.active_cred.write() = credentials;
        wire(app);
        let ctx = Ctx::background();
        let parts = new_erasure_server_pools(&ctx, pools, ObjectLayerDeps::from_state(app)).await.expect("object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects)).await.expect("the services of the server did not come up in two minutes");
        TestServer { app, directories }
    }

    /// The object layer under the services.
    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    /// The same object layer as the pools.
    pub fn pools(&self) -> Arc<ErasureServerPools> {
        let objects = self.objects();
        objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools").arc()
    }

    /// The directory of one drive.
    pub fn drive(&self, pool: usize, set: usize, drive: usize) -> &PathBuf {
        &self.directories[pool][set][drive]
    }

    /// The bucket exists afterwards.
    pub async fn make_bucket(&self, bucket: &str) {
        self.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("bucket");
    }

    /// Stores an object through the object layer.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &[u8]) -> ObjectInfo {
        self.put_object_with(bucket, object, data, ObjectOptions::default()).await
    }

    /// The whole content of an object version.
    pub async fn read_object(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        self.read_object_with(bucket, object, None, ObjectOptions::default()).await
    }

    /// The content of an object (version), or the given byte range of it.
    pub async fn read_object_with(&self, bucket: &str, object: &str, range: Option<HTTPRangeSpec>, options: ObjectOptions) -> Result<Vec<u8>> {
        let request = ReadRequest { rs: range, headers: http::HeaderMap::new() };
        let mut reader = ObjectLayer::get_object_n_info(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), request, options).await?;
        let mut content = Vec::new();
        let read = tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut content).await;
        reader.close()?;
        read?;
        Ok(content)
    }

    /// The object info of a version.
    pub async fn stat_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.objects().get_object_info(&Ctx::background(), bucket, object, options).await
    }

    /// Deletes an object (version).
    pub async fn delete_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::delete_object(&*self.objects(), &Ctx::background(), bucket, object, options).await
    }

    /// Stores an object with the given options (user metadata, versioning, ...).
    pub async fn put_object_with(&self, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
        ObjectLayer::put_object(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), put_reader(data), options).await.expect("object")
    }
}

/// The data of a write as the object layer takes it.
pub fn put_reader(data: &[u8]) -> PutObjReader {
    let size = data.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    new_put_obj_reader(Arc::new(reader))
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
fn wire(app: &'static AppState) {
    let ctx = Ctx::background();
    init_help(app.host_ports());
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(s3lite_services::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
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
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&app.repl, app.host_ports())));
    app.ilm.set_transition_state(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

/// The stages of the boot after the object layer exists: configuration, IAM, bucket metadata, tiers, site replication.
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>) {
    let config_sys = new_config_sys_with(app);
    config_sys.initialize(&*objects).await.expect("config");
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    let _ = objects;
}
