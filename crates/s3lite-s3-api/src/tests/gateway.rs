//! The in-process server: the process state, the object layer over four temporary drives, the bucket systems and IAM of the
//! boot of `s3lite-app` (`wire`), and the S3 stack of this crate in front. One gateway serves the whole test binary
//! (`gateway()`), on a runtime of its own so that the background tasks of the object layer outlive every test; tests that
//! change the configuration of the process state build a gateway of their own (`Gateway::start`).
use super::FaultyObjects;
use crate::front;
use crate::stack::{self, Stack};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_kernel::internal::bucket::bandwidth as kernel_bandwidth;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, BucketMetadataRegistry, BucketQuotaQueries,
    BucketVersioningQueries, IamStoreSlots, IlmSlots, KmsAccess, ObjectLayerDeps,
    ObjectLayerDepsFromState, RpcClientHost, ServerOptions, SiteReplicationStartup, SrDepsPorts,
    TierConfigReloading, XlStorageHost, bucket_metadata, compress, config, domain, drive, iam,
    init_background_expiry, init_background_replication, init_help, install_request_auth,
    install_site_replication, metacache_of, new_bucket_metadata_sys,
    new_bucket_object_lock_sys_over, new_bucket_quota_sys_over, new_bucket_sse_config_sys,
    new_bucket_target_sys, new_bucket_versioning_sys_over, new_config_sys_with,
    new_erasure_server_pools, new_event_notifier, new_iam_handle, new_lifecycle_sys_over,
    new_notification_handle, new_policy_sys_over, new_site_resync_metrics, new_tier_config_mgr,
    new_transition_state, total_node_count,
};
use base64::Engine as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_services::internal::{auth, kms};
use s3lite_types::cmd::{create_server_endpoints, merge_disks_layout_from_args, EndpointCtx};
use s3lite_types::reloc::layout::ServerCtxt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const DRIVES: usize = 4;

pub(crate) const ROOT_ACCESS: &str = "gatewayroot";
pub(crate) const ROOT_SECRET: &str = "gatewayroot-secret-key";

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static GATEWAY: tokio::sync::OnceCell<Gateway> = tokio::sync::OnceCell::const_new();
static SERIAL: AtomicUsize = AtomicUsize::new(0);

fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(16).enable_all().build().expect("test runtime"))
}

/// Runs a test body on the shared runtime.
pub(crate) fn run<F: Future>(body: F) -> F::Output {
    runtime().block_on(body)
}

/// The gateway all the tests share (buckets are named per test, see `Gateway::bucket_name`).
pub(crate) async fn gateway() -> &'static Gateway {
    GATEWAY.get_or_init(|| Gateway::start(Setup::full())).await
}

/// What the process state of a gateway is configured with.
pub(crate) struct Setup {
    /// A static-key KMS (SSE-S3, SSE-KMS, bucket encryption).
    pub kms: bool,
    /// The server is reached over TLS (SSE-C, `aws:SecureTransport`).
    pub tls: bool,
    /// The region of the site ("" is any).
    pub region: &'static str,
    /// The domains of virtual-host style addressing.
    pub domains: &'static [&'static str],
    /// Objects are compressed (and encrypted objects too).
    pub compression: bool,
    /// The object layer is wrapped by a `FaultyObjects` before any system takes it (`Gateway::faulty`).
    pub faulty: bool,
}

impl Setup {
    /// Everything on: what the shared gateway runs with.
    pub(crate) fn full() -> Setup {
        Setup { kms: true, tls: true, region: "", domains: &[], compression: false, faulty: false }
    }

    /// A bare server: no KMS, plain HTTP.
    pub(crate) fn bare() -> Setup {
        Setup { kms: false, tls: false, region: "", domains: &[], compression: false, faulty: false }
    }
}

pub(crate) struct Gateway {
    pub state: &'static AppState,
    pub stack: Stack,
    /// The wrapper of the object layer, when the setup asked for one.
    pub faulty: Option<Arc<FaultyObjects>>,
}

impl Gateway {
    /// A new server over fresh drives; its state is its own.
    pub(crate) async fn start(setup: Setup) -> Gateway {
        let state: &'static AppState = Box::leak(Box::new(AppState::new()));
        *state.iam.active_cred.write() = auth::Credentials { access_key: ROOT_ACCESS.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };
        state.cells.rt.is_tls.store(setup.tls, Ordering::SeqCst);
        state.cells.rt.server_ctxt.write().strict_s3_compat = true;
        *state.cells.rt.domain_names.write() = setup.domains.iter().map(|domain| domain.to_string()).collect();
        if setup.kms {
            let secret = format!("gateway-key:{}", base64::engine::general_purpose::STANDARD.encode([7u8; 32]));
            state.cells.cfg.kms.svc_set(Some(Arc::from(kms::parse_secret_key(&secret).expect("static key"))));
        }
        let mut objects = Self::install_object_layer(state).await;
        let faulty = setup.faulty.then(|| FaultyObjects::install(state));
        if let Some(faulty) = &faulty {
            objects = faulty.clone();
        }
        Self::wire(state);
        init_help(state.host_ports());
        let ctx = Ctx::background();
        let config = new_config_sys_with(state);
        config.initialize(&*objects).await.expect("server config");
        state.cells.cfg.site.write().region = setup.region.to_string();
        {
            // the configuration loaded above resets the settings of compression
            let mut compress = state.cells.cfg.compress_config.write();
            compress.enabled = setup.compression;
            compress.allow_encrypted = setup.compression;
        }
        let bucket_metadata = state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        bucket_metadata.initialize(&ctx, Vec::new(), Some(objects.clone())).await.expect("bucket metadata");
        let iam = state.iam.iam_sys.read().clone().expect("iam system");
        iam.initialize(&ctx, objects.clone(), None, Duration::from_secs(3600)).await;
        init_background_replication(state, ctx.clone(), objects.clone());
        init_background_expiry(state, ctx.clone(), objects.clone());
        state.ilm.transition_state_now().expect("transition state").initialize(objects);
        Gateway { state, stack: stack::build(state, front::service(state)), faulty }
    }

    /// The object layer over `DRIVES` drives of one erasure set, published in the state.
    async fn install_object_layer(state: &'static AppState) -> Arc<dyn s3lite_ports::ports::object::ObjectLayer> {
        let serial = SERIAL.fetch_add(1, Ordering::SeqCst);
        let base: PathBuf = std::env::temp_dir().join(format!("s3lite-s3api-{}-{serial}", std::process::id()));
        let drives: Vec<String> = (0..DRIVES).map(|drive| base.join(format!("drive{drive}")).to_str().expect("utf-8 path").to_string()).collect();
        let mut context = ServerCtxt::default();
        merge_disks_layout_from_args(&drives, 0, &mut context).expect("disk layout");
        let (endpoints, _) =
            create_server_endpoints("127.0.0.1:9000", &context.layout.pools, context.layout.legacy, &EndpointCtx::default()).expect("endpoints");
        *state.cells.rt.endpoints.write() = endpoints.clone();
        *state.cells.rt.nodes.write() = endpoints.get_nodes();
        state.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        state.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        let deps = ObjectLayerDeps::from_state(state);
        let parts = new_erasure_server_pools(&Ctx::background(), endpoints, deps).await.expect("object layer");
        parts.install(state)
    }

    /// The service shells of the boot of `s3lite-app`, in its order.
    fn wire(state: &'static AppState) {
        metacache_of(state);
        *state.repl.bucket_monitor.write() = Some(kernel_bandwidth::new_monitor(Ctx::background().to_token(), total_node_count(state.host_ports()) as u64));
        *state.notify.notification_sys.write() = Some(new_notification_handle(state.cells.rt.endpoints.read().clone(), state));
        *state.notify.event_notifier.write() = Some(Arc::new(new_event_notifier(&Ctx::background(), state)));
        *state.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(state)));
        *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
        *state.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys)));
        state.ilm.set_lifecycle_sys(Arc::from(new_lifecycle_sys_over(&state.buckets.bucket_metadata_sys, &state.tele, state.host_ports())));
        *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys)));
        install_request_auth(&state.iam);
        *state.buckets.bucket_object_lock_sys.write() = Some(Arc::new(new_bucket_object_lock_sys_over(&state.buckets.bucket_metadata_sys)));
        *state.buckets.bucket_quota_sys.write() =
            Some(Arc::new(new_bucket_quota_sys_over(&state.buckets.bucket_metadata_sys, state.buckets.bucket_storage_cache.clone(), &state.infra)));
        *state.buckets.bucket_versioning_sys.write() = Some(Arc::new(new_bucket_versioning_sys_over(&state.buckets.bucket_metadata_sys, state.host_ports())));
        install_site_replication(state);
        *state.repl.bucket_target_sys.write() = Some(new_bucket_target_sys(Ctx::background(), state));
        *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
        state.ilm.set_transition_state(new_transition_state(Ctx::background(), state));
        *state.repl.site_resync_metrics.write() = Some(new_site_resync_metrics(&state.repl, &state.infra, &Ctx::background()));
    }

    /// A bucket name no other test uses.
    pub(crate) fn bucket_name(&self, stem: &str) -> String {
        format!("{stem}-{}", SERIAL.fetch_add(1, Ordering::SeqCst))
    }
}
