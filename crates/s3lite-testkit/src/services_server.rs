//! A server of the services layer in the test process: one pool of four temporary drives under a real object layer, the
//! service shells the boot wires (IAM, bucket metadata, config, notification, replication, tiers, batch pool) and the root
//! credentials. The integration tests of the services drive them through the same entry points the handlers use.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_services::cmd::*;
use s3lite_services::internal::{auth, hash};
use s3lite_types::cmd::{EndpointCtx, ObjectInfo, create_server_endpoints};
use s3lite_types::reloc::iam::REG_USER;
use s3lite_types::reloc::layout::PoolDisksLayout;
use s3lite_types::reloc::readers::new_put_obj_reader;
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
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..pool_count * DRIVES).map(|drive| std::env::temp_dir().join(format!("s3lite-svc-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.rt.is_cicd.store(true, Ordering::SeqCst);
        app.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let layouts: Vec<PoolDisksLayout> = paths.chunks(DRIVES).map(|pool| PoolDisksLayout { cmdline: pool.join(" "), layout: vec![pool.to_vec()] }).collect();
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

    /// Stores an object with the given options (user metadata, versioning, ...).
    pub async fn put_object_with(&self, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> ObjectInfo {
        let ctx = Ctx::background();
        let size = data.len() as i64;
        let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
        let reader = hash::new_reader(&ctx, source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
        ObjectLayer::put_object(&*self.objects(), &ctx, ObjectRef::new(bucket, object), new_put_obj_reader(Arc::new(reader)), options).await.expect("object")
    }
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
fn wire(app: &'static AppState) {
    let ctx = Ctx::background();
    init_help(&app.rt);
    metacache_of(app);
    *app.notify.notification_sys.write() = Some(Arc::new(new_notification_sys(app.rt.endpoints.read().clone(), app)));
    *app.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&ctx, app)));
    *app.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(app)));
    *app.repl.bucket_monitor.write() = Some(s3lite_services::internal::bucket::bandwidth::new_monitor(ctx.to_token(), 1));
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
