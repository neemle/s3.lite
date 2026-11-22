//! A running single-node erasure server of the services layer in the test process: pools of erasure sets on temporary
//! drives under a real object layer, the service shells the boot wires, the root credentials. Tests drive the object
//! layer the way the handlers do and look at the drives on disk where the behaviour is about them.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions};
use crate::cmd::*;
use crate::internal::{auth, hash};
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use crate::prelude::Result;

pub(crate) const ROOT_ACCESS_KEY: &str = "rootaccesskey";
pub(crate) const ROOT_SECRET_KEY: &str = "rootsecretkey1234";

/// The shape of one pool: sets of the same number of drives.
#[derive(Clone, Copy)]
pub(crate) struct PoolShape {
    pub sets: usize,
    pub drives_per_set: usize,
}

impl PoolShape {
    pub const fn new(sets: usize, drives_per_set: usize) -> PoolShape {
        PoolShape { sets, drives_per_set }
    }
}

pub(crate) struct TestServer {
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
    pub(crate) async fn start_pools(tag: &str, pool_count: usize) -> TestServer {
        TestServer::start_shaped(tag, &vec![PoolShape::new(1, 4); pool_count]).await
    }

    /// Pools of the given shapes.
    pub(crate) async fn start_shaped(tag: &str, shapes: &[PoolShape]) -> TestServer {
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
        app.rt.is_cicd.store(true, Ordering::SeqCst);
        app.rt.is_erasure.store(true, Ordering::SeqCst);
        let layouts: Vec<PoolDisksLayout> = directories
            .iter()
            .map(|sets| {
                let layout: Vec<Vec<String>> = sets.iter().map(|set| set.iter().map(|path| path.to_str().unwrap().to_string()).collect()).collect();
                PoolDisksLayout { cmdline: layout.iter().flatten().cloned().collect::<Vec<_>>().join(" "), layout }
            })
            .collect();
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.rt.endpoints.write() = pools.clone();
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
    pub(crate) fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    /// The same object layer as the pools.
    pub(crate) fn pools(&self) -> Arc<ErasureServerPools> {
        let objects = self.objects();
        objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools").arc()
    }

    /// The directory of one drive.
    pub(crate) fn drive(&self, pool: usize, set: usize, drive: usize) -> &PathBuf {
        &self.directories[pool][set][drive]
    }

    /// The bucket exists afterwards.
    pub(crate) async fn make_bucket(&self, bucket: &str) {
        self.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("bucket");
    }

    /// Stores an object through the object layer.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &[u8]) -> ObjectInfo {
        self.put_object_with(bucket, object, data, ObjectOptions::default()).await
    }

    /// The whole content of an object version.
    pub(crate) async fn read_object(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        self.read_object_with(bucket, object, None, ObjectOptions::default()).await
    }

    /// The content of an object (version), or the given byte range of it.
    pub(crate) async fn read_object_with(&self, bucket: &str, object: &str, range: Option<HTTPRangeSpec>, options: ObjectOptions) -> Result<Vec<u8>> {
        let request = ReadRequest { rs: range, headers: http::HeaderMap::new() };
        let mut reader = ObjectLayer::get_object_n_info(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), request, options).await?;
        let mut content = Vec::new();
        let read = tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut content).await;
        reader.close()?;
        read?;
        Ok(content)
    }

    /// The object info of a version.
    pub(crate) async fn stat_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.objects().get_object_info(&Ctx::background(), bucket, object, options).await
    }

    /// Deletes an object (version).
    pub async fn delete_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::delete_object(&*self.objects(), &Ctx::background(), bucket, object, options).await
    }

    /// Stores an object with the given options (user metadata, versioning, ...).
    pub(crate) async fn put_object_with(&self, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
        ObjectLayer::put_object(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), put_reader(data), options).await.expect("object")
    }
}

/// The data of a write as the object layer takes it.
pub(crate) fn put_reader(data: &[u8]) -> PutObjReader {
    let size = data.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    new_put_obj_reader(Arc::new(reader))
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
fn wire(app: &'static AppState) {
    let ctx = Ctx::background();
    init_help(&app.rt);
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(Arc::new(new_notification_sys(app.rt.endpoints.read().clone(), app)));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(crate::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
    *app.cfg.config_sys.write() = Some(Arc::new(new_config_sys_with(app)));
    *app.iam.iam_sys.write() = Some(Arc::new(new_iam_sys_with(AuthCtx::of(app))));
    *app.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.ilm.lifecycle_sys.write() = Some(Arc::from(new_lifecycle_sys_over(&app.buckets.bucket_metadata_sys, &app.tele, &app.rt)));
    *app.buckets.bucket_sse_config_sys.write() = Some(Arc::from(new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys)));
    *app.buckets.bucket_quota_sys.write() = Some(Arc::new(new_bucket_quota_sys_over(&app.buckets.bucket_metadata_sys, app.buckets.bucket_storage_cache.clone(), &app.infra)));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, &app.rt)));
    init_metrics_resource(app);
    init_metrics_v2(app);
    *app.tele.console_sys.write() = Some(new_console_logger(&ctx, Box::new(std::io::sink())));
    app.repl.site_replication_sys.set_deps(SrDeps::of(app));
    *app.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(GLOBAL_CONTEXT.clone(), app));
    *app.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(app)));
    *app.ilm.transition_state.write() = Some(new_transition_state(GLOBAL_CONTEXT.clone(), app));
    *app.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&app.repl, &app.infra, &GLOBAL_CONTEXT));
}

/// The stages of the boot after the object layer exists: configuration, IAM, bucket metadata, tiers, site replication.
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>) {
    let config_sys = app.cfg.config_sys.read().clone().unwrap();
    config_sys.initialize(&*objects).await.expect("config");
    let iam_sys = app.iam.iam_sys.read().clone().unwrap();
    iam_sys.initialize(ctx, objects.clone(), None, Duration::from_secs(3600)).await;
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.batch_job_pool.store(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone());
    let _ = Arc::clone(&app.repl.site_replication_sys).initialize(ctx, objects).await;
}
