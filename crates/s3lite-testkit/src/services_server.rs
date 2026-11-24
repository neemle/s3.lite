//! A server of the services layer in the test process: one pool of four temporary drives under a real object layer, the
//! service shells the boot wires (IAM, bucket metadata, config, notification, replication, tiers, batch pool) and the root
//! credentials. The integration tests of the services drive them through the same entry points the handlers use.
use crate::drive_faults::{DriveFaults, FaultyDrive};
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_services::internal::{auth, hash};
use s3lite_types::cmd::{EndpointCtx, ObjectInfo, create_server_endpoints};
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::layout::PoolDisksLayout;
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub const ROOT_ACCESS_KEY: &str = "rootaccesskey";
pub const ROOT_SECRET_KEY: &str = "rootsecretkey1234";
const DRIVES: usize = 4;

pub struct TestServer {
    pub app: &'static AppState,
    directories: Vec<PathBuf>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

impl TestServer {
    /// A running single-node erasure server (four drives, parity two) with the root user.
    pub async fn start(tag: &str) -> TestServer {
        TestServer::start_pools(tag, 1).await
    }

    /// The same server with the given number of pools of four drives each.
    pub async fn start_pools(tag: &str, pool_count: usize) -> TestServer {
        TestServer::start_with(tag, pool_count, None).await
    }

    /// A single-node server whose drives fail as the returned rules say (none to begin with).
    pub async fn start_faulty(tag: &str) -> (TestServer, Arc<DriveFaults>) {
        TestServer::start_faulty_pools(tag, 1).await
    }

    /// The same with the given number of pools.
    pub async fn start_faulty_pools(tag: &str, pool_count: usize) -> (TestServer, Arc<DriveFaults>) {
        let faults = Arc::new(DriveFaults::default());
        (TestServer::start_with(tag, pool_count, Some(faults.clone())).await, faults)
    }

    async fn start_with(tag: &str, pool_count: usize, faults: Option<Arc<DriveFaults>>) -> TestServer {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..pool_count * DRIVES).map(|drive| std::env::temp_dir().join(format!("s3lite-svc-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let layouts: Vec<PoolDisksLayout> = paths.chunks(DRIVES).map(|pool| PoolDisksLayout { cmdline: pool.join(" "), layout: vec![pool.to_vec()] }).collect();
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.cells.rt.endpoints.write() = pools.clone();
        let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
        *app.iam.active_cred.write() = credentials;
        wire(app);
        let ctx = Ctx::background();
        let deps = faulty_deps(ObjectLayerDeps::from_state(app), faults, &paths);
        let parts = new_erasure_server_pools(&ctx, pools, deps).await.expect("object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects, pending_config(tag))).await.expect("the services of the server did not come up in two minutes");
        TestServer { app, directories }
    }

    /// The object layer under the services.
    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    /// The bucket exists afterwards.
    pub async fn make_bucket(&self, bucket: &str) {
        self.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("bucket");
    }

    /// The bucket exists afterwards, created with the options (Object Lock, versioning).
    pub async fn make_bucket_with(&self, bucket: &str, options: MakeBucketOptions) {
        self.objects().make_bucket(&Ctx::background(), bucket, options).await.expect("bucket");
    }

    /// A user of the built-in IAM with a policy of its own (the document, when given); the credentials of the stored identity.
    pub async fn add_user(&self, access_key: &str, secret_key: &str, policy_document: Option<&str>) -> auth::Credentials {
        let ctx = Ctx::background();
        let iam_sys = self.app.iam.iam_sys.read().clone().expect("iam system");
        let request = s3lite_services::admin_types::AddOrUpdateUserReq { secret_key: secret_key.to_string(), policy: String::new(), status: s3lite_services::admin_types::ACCOUNT_ENABLED };
        iam_sys.create_user(&ctx, access_key, request).await.expect("user");
        if let Some(document) = policy_document {
            let policy_name = format!("policy-of-{access_key}");
            let parsed = s3lite_services::pkg::policy::parse_config(document.as_bytes()).expect("policy document");
            iam_sys.set_policy(&ctx, &policy_name, parsed).await.expect("policy");
            let key = s3lite_ports::ports::iam::MappedPolicyKey { name: access_key, user_type: REG_USER, is_group: false };
            iam_sys.policy_db_set(&ctx, key, &policy_name).await.expect("policy mapping");
        }
        let (identity, found) = iam_sys.check_key(&ctx, access_key).await.expect("identity");
        assert!(found, "the user is stored");
        identity.credentials
    }

    /// Stores an object through the object layer.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &[u8]) -> ObjectInfo {
        self.put_object_with(bucket, object, data, ObjectOptions::default()).await
    }

    /// The object info of a version.
    pub async fn stat_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        self.objects().get_object_info(&Ctx::background(), bucket, object, options).await
    }

    /// Deletes an object (version).
    pub async fn delete_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> anyhow::Result<ObjectInfo> {
        ObjectLayer::delete_object(&*self.objects(), &Ctx::background(), bucket, object, options).await
    }

    /// Stores an object with the given options (user metadata, versioning, ...).
    pub async fn put_object_with(&self, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
        ObjectLayer::put_object(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), reader_of(data), options).await.expect("object")
    }
}

/// The body of a write: `data` with its size and no checksum.
pub fn reader_of(data: &[u8]) -> PutObjReader {
    stored_reader_of(data, data.len() as i64)
}

/// The body of a write whose stored bytes (compressed, encrypted) stand for `actual_size` bytes of the object.
pub fn stored_reader_of(stored: &[u8], actual_size: i64) -> PutObjReader {
    let size = stored.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(stored.to_vec()))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size, actual_size, ..Default::default() }).expect("reader");
    new_put_obj_reader(Arc::new(reader))
}

/// The dependencies of the object layer with the drives wrapped in [`FaultyDrive`]s of `faults`, when there are any.
fn faulty_deps(deps: Arc<ObjectLayerDeps>, faults: Option<Arc<DriveFaults>>, paths: &[String]) -> Arc<ObjectLayerDeps> {
    let Some(faults) = faults else { return deps };
    let engine = Arc::new(FaultyEngine { inner: deps.engine.clone(), faults, paths: paths.to_vec() });
    Arc::new(ObjectLayerDeps { engine, ..(*deps).clone() })
}

/// The engine host of the server, opening every drive behind a [`FaultyDrive`].
struct FaultyEngine {
    inner: Arc<dyn EngineHost>,
    faults: Arc<DriveFaults>,
    paths: Vec<String>,
}

#[async_trait::async_trait]
impl EngineHost for FaultyEngine {
    fn drive_max_timeout(&self) -> Duration {
        self.inner.drive_max_timeout()
    }

    fn sys_dirs(&self) -> SysDirs {
        self.inner.sys_dirs()
    }

    fn rename_all(&self, source: &str, destination: &str, base_dir: &str) -> anyhow::Result<()> {
        self.inner.rename_all(source, destination, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut HealingTracker) -> anyhow::Result<()> {
        self.inner.save_healing_tracker(ctx, tracker).await
    }

    fn new_storage_api(&self, endpoint: s3lite_types::cmd::Endpoint, options: StorageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        let index = self.paths.iter().position(|path| *path == endpoint.url.path).expect("a drive of the server");
        let inner = self.inner.new_storage_api(endpoint, options)?;
        Ok(Arc::new(FaultyDrive { inner, index, faults: self.faults.clone() }))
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
async fn initialize(app: &'static AppState, ctx: &Ctx, objects: Arc<dyn ObjectLayer>, config_lines: Vec<String>) {
    let config_sys = new_config_sys_with(app);
    config_sys.initialize(&*objects).await.expect("config");
    apply_config_lines(app, &config_lines);
    let iam_sys = app.iam.iam_sys.read().clone().unwrap();
    iam_sys.initialize(ctx, objects.clone(), None, Duration::from_secs(3600)).await;
    let bucket_metadata_sys = app.buckets.bucket_metadata_sys.read().clone().unwrap();
    let _ = bucket_metadata_sys.initialize(ctx, Vec::new(), Some(objects.clone())).await;
    let tiers = app.tiers.tier_config_mgr.read().clone().unwrap();
    let _ = tiers.initialize(ctx, objects.clone()).await;
    app.batch.set_batch_pool(Some(new_batch_job_pool(GLOBAL_CONTEXT.clone(), objects.clone(), 100, app)));
    init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone());
    let _ = futures::future::OptionFuture::from(app.repl.site_replication_sys.clone().map(|system| system.initialize(ctx, objects))).await;
}

/// The server configuration lines (`sub-system key=value ...`) that a server of the tag reads before its identity providers
/// initialize (see [`TestServer::start_with_config`]).
static PENDING_CONFIG: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

fn pending_config(tag: &str) -> Vec<String> {
    let mut pending = PENDING_CONFIG.lock().unwrap();
    pending.iter().position(|(named, _)| named == tag).map(|index| pending.remove(index).1).unwrap_or_default()
}

fn apply_config_lines(app: &'static AppState, config_lines: &[String]) {
    if config_lines.is_empty() {
        return;
    }
    let mut server_config = app.cells.cfg.server_config.write();
    let mut config = server_config.clone().unwrap_or_default();
    config.read_config(&mut std::io::Cursor::new(config_lines.join("
").into_bytes())).expect("config lines");
    *server_config = Some(config);
}

impl TestServer {
    /// A running single-node server whose configuration has the lines (`identity_ldap server_addr=...`) before its identity
    /// providers initialize. The tag names the server, so it must be unique among the servers that start at the same time.
    pub async fn start_with_config(tag: &str, config_lines: &[String]) -> TestServer {
        PENDING_CONFIG.lock().unwrap().push((tag.to_string(), config_lines.to_vec()));
        TestServer::start(tag).await
    }

    /// The same with drives that fail as the returned rules say.
    pub async fn start_faulty_with_config(tag: &str, config_lines: &[String]) -> (TestServer, Arc<DriveFaults>) {
        PENDING_CONFIG.lock().unwrap().push((tag.to_string(), config_lines.to_vec()));
        TestServer::start_faulty(tag).await
    }
}
