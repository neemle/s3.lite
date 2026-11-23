//! First-start bootstrap from environment variables (DOS-81): the server-facing half.
//!
//! `spec_from_process_env` is called once the root credentials are known; `run_server_bootstrap` is called
//! by `serverMain` right after the IAM system finished initialising. Both return a precise message on invalid
//! input (secrets are never part of any message), the caller aborts the start-up with it. `ServerPorts` implements
//! the applier ports over the object layer (make bucket), the IAM store (access keys) and the namespace lock.
use super::apply::{apply, BootstrapPorts, BucketOutcome, KeyState, ReportItem};
use super::spec::{parse_env, AccessKeySpec, BootstrapSpec, BucketSpec};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::{AuthPorts, IAMSys, IamStoreSlots};
use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::hubs::iam::{CredentialLookup, IamPeerReload, ServiceAccountAdministration};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::ports;
use s3lite_service_core::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, IamHandle, host, iam, notify,
};
use s3lite_service_core::cmd::hub_ports::{
    BucketMetadataBroadcast, HubAny, IamPeerBroadcast, LifecycleSysHandle, NotificationHandle,
    ReplicationStatsReports,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::reloc::iam::NewServiceAccountOpts;
use s3lite_types::reloc::locking::LockContext;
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
use s3lite_state::Svc;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::BucketExists;
use crate::internal::logger;
use crate::pkg::env;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LOCK_RESOURCE: &str = "bootstrap/env-bootstrap.lock";
const LOCK_WAIT: Duration = Duration::from_secs(5 * 60);
const KEY_NAME: &str = "env-bootstrap";
const KEY_DESCRIPTION: &str = "created at first start from S3LITE_DEFAULT_ACCESS_KEY / S3LITE_DEFAULT_SECRET_KEY";

// Every bootstrap variable is an `S3LITE_` name; `pkg::env` also reads its legacy spellings (the first non-blank one of
// the primary and the legacy spellings wins, see s3lite_kernel::pkg::envname).
fn process_env(key: &str) -> Option<String> {
    Some(env::get_value(key, "")).filter(|value| !value.is_empty())
}

/// spec_from_process_env parses and validates the bootstrap variables. `None` means none of them is set,
/// so the server behaves exactly as before. Invalid or conflicting values are an error (the startup aborts).
pub fn spec_from_process_env(root_access_key: &str) -> Result<Option<BootstrapSpec>> {
    let spec = parse_env(&process_env).map_err(|errors| anyhow!("{errors}"))?;
    spec.check_against_root(root_access_key).map_err(|error| anyhow!("{error}"))?;
    Ok((!spec.is_empty()).then_some(spec))
}

/// What the bootstrap reads from the running server, built once by the composition root (`BootstrapEnv::of`).
pub struct BootstrapEnv {
    /// Bucket federation (etcd + S3LITE_DOMAIN) is configured: the bootstrap buckets cannot be combined with it.
    pub federated: bool,
    /// The access key of the root credentials (the parent of the created access key).
    pub root_access_key: String,
    /// The notification system that announces new buckets to the peers.
    pub notify: &'static Svc<dyn NotificationHandle>,
}

impl BootstrapEnv {
    /// The environment of the process state `app` (reads the notification system, so it must be wired).
    pub fn of(app: &'static AppState) -> BootstrapEnv {
        let host = app.host_ports();
        BootstrapEnv {
            federated: host.dns.read().is_some(),
            root_access_key: app.iam.active_cred.read().access_key.clone(),
            notify: &app.notify.notification_sys,
        }
    }
}

/// run_server_bootstrap applies `spec` and logs one line per item; any failure is an error (the startup aborts).
pub async fn run_server_bootstrap(spec: &BootstrapSpec, object: Arc<dyn ObjectLayer>, iam: Arc<dyn IamHandle>, env: BootstrapEnv) -> Result<()> {
    if env.federated {
        return Err(anyhow!("S3LITE_DEFAULT_BUCKETS cannot be combined with bucket federation (etcd + S3LITE_DOMAIN)"));
    }
    let ports = ServerPorts::new(object, iam, env.notify);
    let report = apply(spec, &env.root_access_key, &ports).await?;
    report.iter().for_each(log_item);
    Ok(())
}

fn log_item(item: &ReportItem) {
    match item {
        ReportItem::BucketCreated(n) => logger::info("Bootstrap: created bucket '%s'", &[n]),
        ReportItem::BucketExists(n) => logger::info("Bootstrap: bucket '%s' already exists, left unchanged", &[n]),
        ReportItem::KeyCreated(n) => logger::info("Bootstrap: created access key '%s'", &[n]),
        ReportItem::KeyExists(n) => logger::info("Bootstrap: access key '%s' already exists, left unchanged", &[n]),
        ReportItem::KeyExistsWithOtherSecret(n) => logger::warning(
            "Bootstrap: access key '%s' already exists with a different secret; it was not modified",
            &[n],
        ),
    }
}

/// ServerPorts implements the bootstrap ports over the running server.
pub(crate) struct ServerPorts {
    obj: Arc<dyn ObjectLayer>,
    iam: Arc<dyn IamHandle>,
    notify: &'static Svc<dyn NotificationHandle>,
    held: Mutex<Option<(Arc<dyn RWLocker>, LockContext)>>,
}

impl ServerPorts {
    pub fn new(object: Arc<dyn ObjectLayer>, iam: Arc<dyn IamHandle>, notify: &'static Svc<dyn NotificationHandle>) -> ServerPorts {
        ServerPorts {
            obj: object,
            iam,
            notify,
            held: Mutex::new(None),
        }
    }
}

#[async_trait]
impl BootstrapPorts for ServerPorts {
    async fn lock(&self) -> Result<()> {
        let locker = self.obj.new_ns_lock(self.obj.sys_dirs().meta(), &[LOCK_RESOURCE]);
        let timeout = new_dynamic_timeout(LOCK_WAIT, Duration::from_secs(10));
        let lk = locker.get_lock(&GLOBAL_CONTEXT, &timeout).await?;
        *self.held.lock().unwrap() = Some((locker, lk));
        Ok(())
    }

    async fn unlock(&self) {
        if let Some((locker, lk)) = self.held.lock().unwrap().take() {
            locker.unlock_exclusive(lk);
        }
    }

    async fn make_bucket(&self, bucket: &BucketSpec) -> Result<BucketOutcome> {
        let options = MakeBucketOptions {
            lock_enabled: bucket.object_lock,
            versioning_enabled: bucket.versioning,
            ..Default::default()
        };
        match self.obj.make_bucket(&GLOBAL_CONTEXT, &bucket.name, options).await {
            Ok(()) => {
                self.notify.load_bucket_metadata(&GLOBAL_CONTEXT, &bucket.name).await;
                Ok(BucketOutcome::Created)
            }
            Err(error) if s3lite_errkit::find::<_, BucketExists>(&error).is_some() => Ok(BucketOutcome::AlreadyExists),
            Err(error) => Err(error),
        }
    }

    async fn key_state(&self, key: &AccessKeySpec) -> Result<KeyState> {
        let store = self.iam.hub_as_any().downcast_ref::<IAMSys>().expect("the IAM system of the process is the IAMSys").store();
        // Refresh from storage so a key created meanwhile by another node is seen (best effort).
        let _ = store.load_user_by_access_key(&GLOBAL_CONTEXT, &key.access_key).await;
        let (user, found) = store.get_user(&key.access_key);
        if !found {
            return Ok(KeyState::Absent);
        }
        let cred = &user.credentials;
        Ok(KeyState::Present {
            parent: cred.parent_user.clone(),
            secret_matches: cred.secret_key == key.secret_key.expose(),
        })
    }

    async fn create_key(&self, key: &AccessKeySpec, parent: &str) -> Result<()> {
        let options = NewServiceAccountOpts {
            access_key: key.access_key.clone(),
            secret_key: key.secret_key.expose().to_string(),
            name: KEY_NAME.to_string(),
            description: KEY_DESCRIPTION.to_string(),
            ..Default::default()
        };
        self.iam
            .new_service_account(&GLOBAL_CONTEXT, parent, Vec::new(), options)
            .await
            .map(|_| ())
    }
}
