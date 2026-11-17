//! First-start bootstrap from environment variables (DOS-81): the server-facing half.
//!
//! `spec_from_process_env` is called once the root credentials are known; `run_server_bootstrap` is called
//! by `serverMain` right after the IAM system finished initialising. Both abort the process with a precise
//! message on invalid input (secrets are never part of any message). `ServerPorts` implements the applier
//! ports over the object layer (make bucket), the IAM store (access keys) and the namespace lock.
use super::apply::{apply, BootstrapPorts, BucketOutcome, KeyState, ReportItem};
use super::spec::{parse_env, AccessKeySpec, BootstrapSpec, BucketSpec};
use crate::cmd::*;
use s3lite_state::Svc;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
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
const KEY_DESCRIPTION: &str = "created at first start from MINIO_DEFAULT_ACCESS_KEY / MINIO_DEFAULT_SECRET_KEY";

// Every bootstrap variable also accepts the `S3LITE_` spelling of its `MINIO_` name (the documented one of this server) and the
// older `SILO_` spelling (a feature of this server; the env package itself, like pkg/env, only looks up the exact key).
// The exact `MINIO_` key wins, then `S3LITE_`, then `SILO_`.
const ALIAS_PREFIXES: [&str; 2] = ["S3LITE_", "SILO_"];

fn lookup_with_aliases(key: &str, get: &dyn Fn(&str) -> String) -> Option<String> {
    let non_empty = |v: String| (!v.trim().is_empty()).then_some(v);
    if let Some(v) = non_empty(get(key)) {
        return Some(v);
    }
    let rest = key.strip_prefix("MINIO_")?;
    ALIAS_PREFIXES.iter().find_map(|p| non_empty(get(&format!("{}{}", p, rest))))
}

fn process_env(key: &str) -> Option<String> {
    lookup_with_aliases(key, &|k| env::Get(k, ""))
}

/// spec_from_process_env parses and validates the bootstrap variables. `None` means none of them is set,
/// so the server behaves exactly as before. Invalid or conflicting values abort the startup.
pub fn spec_from_process_env(root_access_key: &str) -> Option<BootstrapSpec> {
    let spec = match parse_env(&process_env) {
        Ok(s) => s,
        Err(errs) => fatal_start(&anyhow!("{}", errs)),
    };
    if let Err(e) = spec.check_against_root(root_access_key) {
        fatal_start(&anyhow!("{}", e));
    }
    (!spec.is_empty()).then_some(spec)
}

fn fatal_start(err: &anyhow::Error) -> ! {
    logger::Fatal(err, "Invalid first-start bootstrap configuration", &[]);
    std::process::exit(1)
}

/// What the bootstrap reads from the running server, built once by the composition root (`BootstrapEnv::of`).
pub struct BootstrapEnv {
    /// Bucket federation (etcd + MINIO_DOMAIN) is configured: the bootstrap buckets cannot be combined with it.
    pub federated: bool,
    /// The access key of the root credentials (the parent of the created access key).
    pub root_access_key: String,
    /// The notification system that announces new buckets to the peers.
    pub notify: &'static Svc<NotificationSys>,
}

impl BootstrapEnv {
    /// The environment of the process state `app` (reads the notification system, so it must be wired).
    pub fn of(app: &'static AppState) -> BootstrapEnv {
        BootstrapEnv {
            federated: app.cfg.dns_config.read().is_some(),
            root_access_key: app.iam.active_cred.read().AccessKey.clone(),
            notify: &app.notify.notification_sys,
        }
    }
}

/// run_server_bootstrap applies `spec` and logs one line per item; any failure aborts the startup.
pub async fn run_server_bootstrap(spec: &BootstrapSpec, obj: Arc<dyn ObjectLayer>, iam: Arc<IAMSys>, env: BootstrapEnv) {
    if env.federated {
        let msg = anyhow!("MINIO_DEFAULT_BUCKETS cannot be combined with bucket federation (etcd + MINIO_DOMAIN)");
        fatal_start(&msg);
    }
    let ports = ServerPorts::new(obj, iam, env.notify);
    match apply(spec, &env.root_access_key, &ports).await {
        Ok(report) => report.iter().for_each(log_item),
        Err(err) => fatal_start(&err),
    }
}

fn log_item(item: &ReportItem) {
    match item {
        ReportItem::BucketCreated(n) => logger::Info("Bootstrap: created bucket '%s'", &[n]),
        ReportItem::BucketExists(n) => logger::Info("Bootstrap: bucket '%s' already exists, left unchanged", &[n]),
        ReportItem::KeyCreated(n) => logger::Info("Bootstrap: created access key '%s'", &[n]),
        ReportItem::KeyExists(n) => logger::Info("Bootstrap: access key '%s' already exists, left unchanged", &[n]),
        ReportItem::KeyExistsWithOtherSecret(n) => logger::Warning(
            "Bootstrap: access key '%s' already exists with a different secret; it was not modified",
            &[n],
        ),
    }
}

/// ServerPorts implements the bootstrap ports over the running server.
pub struct ServerPorts {
    obj: Arc<dyn ObjectLayer>,
    iam: Arc<IAMSys>,
    notify: &'static Svc<NotificationSys>,
    held: Mutex<Option<(Arc<dyn RWLocker>, LockContext)>>,
}

impl ServerPorts {
    pub fn new(obj: Arc<dyn ObjectLayer>, iam: Arc<IAMSys>, notify: &'static Svc<NotificationSys>) -> ServerPorts {
        ServerPorts {
            obj,
            iam,
            notify,
            held: Mutex::new(None),
        }
    }
}

#[async_trait]
impl BootstrapPorts for ServerPorts {
    async fn lock(&self) -> Result<()> {
        let locker = self.obj.NewNSLock(self.obj.sys_dirs().meta(), &[LOCK_RESOURCE]);
        let timeout = newDynamicTimeout(LOCK_WAIT, Duration::from_secs(10));
        let lk = locker.GetLock(&GlobalContext, &timeout).await?;
        *self.held.lock().unwrap() = Some((locker, lk));
        Ok(())
    }

    async fn unlock(&self) {
        if let Some((locker, lk)) = self.held.lock().unwrap().take() {
            locker.Unlock(lk);
        }
    }

    async fn make_bucket(&self, b: &BucketSpec) -> Result<BucketOutcome> {
        let opts = MakeBucketOptions {
            LockEnabled: b.object_lock,
            VersioningEnabled: b.versioning,
            ..Default::default()
        };
        match self.obj.MakeBucket(&GlobalContext, &b.name, opts).await {
            Ok(()) => {
                self.notify.LoadBucketMetadata(&GlobalContext, &b.name).await;
                Ok(BucketOutcome::Created)
            }
            Err(e) if s3lite_errkit::find::<_, BucketExists>(&e).is_some() => Ok(BucketOutcome::AlreadyExists),
            Err(e) => Err(e),
        }
    }

    async fn key_state(&self, key: &AccessKeySpec) -> Result<KeyState> {
        let store = self.iam.store();
        // Refresh from storage so a key created meanwhile by another node is seen (best effort).
        let _ = store.LoadUser(&GlobalContext, &key.access_key).await;
        let (user, found) = store.GetUser(&key.access_key);
        if !found {
            return Ok(KeyState::Absent);
        }
        let cred = &user.Credentials;
        Ok(KeyState::Present {
            parent: cred.ParentUser.clone(),
            secret_matches: cred.SecretKey == key.secret_key.expose(),
        })
    }

    async fn create_key(&self, key: &AccessKeySpec, parent: &str) -> Result<()> {
        let opts = newServiceAccountOpts {
            accessKey: key.access_key.clone(),
            secretKey: key.secret_key.expose().to_string(),
            name: KEY_NAME.to_string(),
            description: KEY_DESCRIPTION.to_string(),
            ..Default::default()
        };
        self.iam
            .NewServiceAccount(&GlobalContext, parent, Vec::new(), opts)
            .await
            .map(|_| ())
    }
}
