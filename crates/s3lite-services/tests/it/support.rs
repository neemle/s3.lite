//! A server in the test process: pools of four temporary drives under a real erasure object layer and the service shells the
//! boot wires (IAM, bucket metadata, config, notification, replication, tiers). The tests of the object engine, healing,
//! multipart, scanner and replication share it, so a service is driven the way the server drives it, over real files.
use crate::prelude::Result;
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
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{init_background_expiry, new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO, new_console_logger,
    pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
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
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{init_background_expiry, new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO, new_console_logger,
    pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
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
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{init_background_expiry, new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO, new_console_logger,
    pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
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
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{init_background_expiry, new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO, new_console_logger,
    pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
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
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::ReadAt;
use s3lite_iam::{AuthPorts, IamStoreSlots, new_iam_handle};
use s3lite_ilm::ExpiryOp;
use s3lite_ilm::bucket_lifecycle::{init_background_expiry, new_lifecycle_sys_over, new_transition_state};
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics::metrics_resource::init_metrics_resource;
use s3lite_metrics::metrics_v2::init_metrics_v2;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_notify_svc::notification::new_notification_handle;
use s3lite_pool_admin::pool_engine::new_erasure_server_pools;
use s3lite_pools::{ErasureObjects, ObjectLayerDeps, ObjectLayerDepsFromState, metacache_of};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::new_bucket_target_sys;
use s3lite_replication::bucket_replication::{ReplicationWorkerOperation, init_background_replication};
use s3lite_request_auth::authority::install_request_auth;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AppState, AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectIO, new_console_logger,
    pools, tiers,
};
use s3lite_service_core::cmd::hub_ports::{SiteReplicationStartup, TierConfigReloading};
use s3lite_service_core::cmd::site_replication_types::new_site_resync_metrics;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::site_replication::install_site_replication;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_tier::new_tier_config_mgr;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_services::internal::hash;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub const DRIVES_PER_SET: usize = 4;

pub struct TestServer {
    pub app: &'static AppState,
    pub directories: Vec<PathBuf>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        for directory in &self.directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

impl TestServer {
    /// A running single-node erasure server (four drives, parity two).
    pub async fn start(tag: &str) -> TestServer {
        TestServer::start_pools(tag, 1).await
    }

    /// The same server with the given number of pools of four drives each.
    pub async fn start_pools(tag: &str, pool_count: usize) -> TestServer {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let directories: Vec<PathBuf> = (0..pool_count * DRIVES_PER_SET).map(|drive| std::env::temp_dir().join(format!("s3lite-svc-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for directory in &directories {
            std::fs::create_dir_all(directory).unwrap();
        }
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths: Vec<String> = directories.iter().map(|directory| directory.to_str().unwrap().to_string()).collect();
        let layouts: Vec<PoolDisksLayout> = paths.chunks(DRIVES_PER_SET).map(|pool| PoolDisksLayout { cmdline: pool.join(" "), layout: vec![pool.to_vec()] }).collect();
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.cells.rt.endpoints.write() = pools.clone();
        let credentials = s3lite_services::internal::auth::Credentials { access_key: "rootaccesskey".into(), secret_key: "rootsecretkey1234".into(), ..Default::default() };
        *app.iam.active_cred.write() = credentials;
        wire(app);
        let ctx = Ctx::background();
        let parts = new_erasure_server_pools(&ctx, pools, ObjectLayerDeps::from_state(app)).await.expect("object layer");
        let objects = parts.install(app);
        tokio::time::timeout(Duration::from_secs(120), initialize(app, &ctx, objects)).await.expect("the services of the server did not come up in two minutes");
        TestServer { app, directories }
    }

    /// The object layer.
    pub fn objects(&self) -> Arc<dyn ObjectLayer> {
        self.app.infra.object_layer().expect("object layer")
    }

    /// The first erasure set of the first pool.
    pub fn first_set(&self) -> Arc<ErasureObjects> {
        let pools = self.objects();
        let pools = pools.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools");
        pools.server_pools[0].sets[0].clone()
    }

    pub fn drive_directory(&self, drive: usize) -> &Path {
        &self.directories[drive]
    }

    /// The bucket exists afterwards.
    pub async fn make_bucket(&self, bucket: &str) {
        self.objects().make_bucket(&Ctx::background(), bucket, MakeBucketOptions::default()).await.expect("bucket");
    }

    /// Stores an object through the object layer.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &[u8]) -> ObjectInfo {
        self.put_object_with(bucket, object, data, ObjectOptions::default()).await.expect("object")
    }

    pub async fn put_object_with(&self, bucket: &str, object: &str, data: &[u8], options: ObjectOptions) -> Result<ObjectInfo> {
        ObjectLayer::put_object(&*self.objects(), &Ctx::background(), ObjectRef::new(bucket, object), reader_of(data), options).await
    }

    /// The whole body of an object.
    pub async fn read_object(&self, bucket: &str, object: &str) -> Result<Vec<u8>> {
        let ctx = Ctx::background();
        let mut reader = ObjectLayer::get_object_n_info(&*self.objects(), &ctx, ObjectRef::new(bucket, object), ReadRequest { rs: None, headers: http::HeaderMap::new() }, ObjectOptions::default()).await?;
        let body = s3lite_rt::io::read_all(&mut reader).await?;
        let _ = reader.close();
        Ok(body)
    }
}

/// A put reader over the bytes.
pub fn reader_of(data: &[u8]) -> PutObjReader {
    let ctx = Ctx::background();
    let size = data.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
    let reader = hash::new_reader(&ctx, source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    new_put_obj_reader(Arc::new(reader))
}

/// The service shells of the boot (`wire`): created empty, filled by [`initialize`].
pub fn wire(app: &'static AppState) {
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
    init_background_expiry(app, GLOBAL_CONTEXT.clone(), objects.clone());
    if let Some(system) = app.repl.site_replication_sys.clone() {
        let _ = system.initialize(ctx, objects).await;
    }
}
