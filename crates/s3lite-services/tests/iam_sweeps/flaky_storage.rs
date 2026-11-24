//! An IAM storage that wraps a real one and fails ONE call of its port on demand, with the error the caller asked for.
//! The sweeps built on it run a scenario of the IAM store again and again, each time failing the next call, so that every
//! place where the store reads or writes meets a failure of every kind it tells apart (a plain one, "no such policy", ...).
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::{ConfigError, Options};
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_services::cmd::*;
use s3lite_types::reloc::iam::{GroupInfo, IAMUserType, IamRevisionIndex, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType};
use std::any::Any;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// What the failing call answers with.
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    Plain,
    NoSuchPolicy,
    NoSuchGroup,
    NoSuchUser,
    NotFound,
    Stale,
    Retained,
    Gone,
    /// The call answers success and does nothing (a load that finds nothing to put into the map).
    Silent,
}

pub const FAULTS: [Fault; 8] = [Fault::Plain, Fault::NoSuchPolicy, Fault::NoSuchGroup, Fault::NoSuchUser, Fault::NotFound, Fault::Stale, Fault::Retained, Fault::Gone];

impl Fault {
    fn error(self) -> anyhow::Error {
        match self {
            Fault::Plain => anyhow::anyhow!("the storage failed"),
            Fault::NoSuchPolicy => anyhow::Error::new(IamError::NoSuchPolicy),
            Fault::NoSuchGroup => anyhow::Error::new(IamError::NoSuchGroup),
            Fault::NoSuchUser => anyhow::Error::new(IamError::NoSuchUser),
            Fault::NotFound => anyhow::Error::new(ConfigError::NotFound),
            Fault::Stale => anyhow::Error::new(IamRevisionError::StaleUpdate),
            Fault::Retained => anyhow::Error::new(IamRevisionError::RevocationRetained),
            Fault::Gone => anyhow::Error::new(IamRevisionError::IdentityGone),
            Fault::Silent => anyhow::anyhow!("the call was silenced"),
        }
    }
}

pub struct FlakyStorage {
    inner: Arc<dyn IAMStorageAPI>,
    calls: AtomicUsize,
    fail_at: AtomicUsize,
    fault: parking_lot::Mutex<Fault>,
    fired: AtomicUsize,
    hook: parking_lot::Mutex<Option<(usize, Arc<dyn Fn() + Send + Sync>)>>,
}

const NEVER: usize = usize::MAX;

impl FlakyStorage {
    pub fn over(inner: Arc<dyn IAMStorageAPI>) -> Arc<FlakyStorage> {
        Arc::new(FlakyStorage { inner, calls: AtomicUsize::new(0), fail_at: AtomicUsize::new(NEVER), fault: parking_lot::Mutex::new(Fault::Plain), fired: AtomicUsize::new(0), hook: parking_lot::Mutex::new(None) })
    }

    /// Fails the `n`-th call from now on (counting from zero) with `fault`.
    pub fn arm(&self, n: usize, fault: Fault) {
        self.calls.store(0, Ordering::SeqCst);
        self.fired.store(0, Ordering::SeqCst);
        *self.fault.lock() = fault;
        self.fail_at.store(n, Ordering::SeqCst);
    }

    pub fn disarm(&self) {
        self.fail_at.store(NEVER, Ordering::SeqCst);
        *self.hook.lock() = None;
    }

    /// Runs `action` just before the `n`-th call from now (counting from zero) is made, and lets that call through: what a
    /// concurrent writer would have done to the cache while the store was reading.
    pub fn run_before(&self, n: usize, action: impl Fn() + Send + Sync + 'static) {
        self.calls.store(0, Ordering::SeqCst);
        *self.hook.lock() = Some((n, Arc::new(action)));
    }

    /// The armed call existed and failed.
    pub fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst) > 0
    }

    /// Counts the call; an error when it is the one to fail, true when it is the one to be silenced.
    fn step(&self) -> anyhow::Result<bool> {
        let nth = self.calls.fetch_add(1, Ordering::SeqCst);
        let action = self.hook.lock().as_ref().filter(|(at, _)| *at == nth).map(|(_, action)| action.clone());
        if let Some(action) = action {
            action();
        }
        if nth == self.fail_at.load(Ordering::SeqCst) {
            self.fired.fetch_add(1, Ordering::SeqCst);
            let fault = *self.fault.lock();
            return if matches!(fault, Fault::Silent) { Ok(true) } else { Err(fault.error()) };
        }
        Ok(false)
    }
}

#[async_trait]
impl IAMStorageAPI for FlakyStorage {
    fn as_any(&self) -> &dyn Any {
        self.inner.as_any()
    }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> {
        self.inner.cache_lock()
    }
    fn get_users_sys_type(&self) -> UsersSysType {
        self.inner.get_users_sys_type()
    }
    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        self.inner.revision_index()
    }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_policy_doc(ctx, policy, map).await
    }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_policy_doc_with_retry(ctx, policy, map, retries).await
    }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_policy_docs(ctx, map).await
    }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_user(ctx, user, user_type, map).await
    }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> anyhow::Result<String> {
        if self.step()? {
            return Ok(String::new());
        }
        self.inner.load_secret_key(ctx, user, user_type).await
    }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_users(ctx, user_type, map).await
    }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_group(ctx, group, map).await
    }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_groups(ctx, map).await
    }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_mapped_policy(ctx, key, mapping).await
    }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_mapped_policy_with_retry(ctx, key, mapping, retries).await
    }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_mapped_policies(ctx, user_type, is_group, mapping).await
    }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), path: &str, opts: Vec<Options>) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.save_iam_config(ctx, item, path, opts).await
    }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.load_iam_config(ctx, item, path).await
    }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> anyhow::Result<()> {
        if self.step()? {
            return Ok(());
        }
        self.inner.delete_iam_config(ctx, path).await
    }
}

/// The IAM store of the system with a flaky storage in place of its own (the cache and the data are the same).
pub fn flaky_store(iam: &IAMSys) -> (Arc<IAMStoreSys>, Arc<FlakyStorage>) {
    let real = iam.store();
    let flaky = FlakyStorage::over(real.iam_storage_api.clone());
    let store = IAMStoreSys { iam_storage_api: flaky.clone(), write_mu: Default::default(), group: real.group.clone(), policy: real.policy.clone(), auth: real.auth };
    (Arc::new(store), flaky)
}

/// Runs the scenario once for every call it makes and every kind of failure: the n-th call fails and the scenario goes on.
/// Returns how many runs met a failure.
pub async fn sweep<F, Fut>(storage: &Arc<FlakyStorage>, faults: &[Fault], scenario: F) -> usize
where
    F: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    let mut met = 0;
    for fault in faults {
        for nth in 0.. {
            storage.arm(nth, *fault);
            scenario().await;
            let fired = storage.fired();
            storage.disarm();
            if !fired {
                break;
            }
            met += 1;
        }
    }
    met
}

/// Runs the sweep of `scenario` over the storage of the IAM system; the real store is put back afterwards.
pub async fn swept<F, Fut>(iam: &IAMSys, faults: &[Fault], scenario: F) -> usize
where
    F: Fn() -> Fut,
    Fut: Future<Output = ()>,
{
    let real = iam.store();
    let (flaky, storage) = flaky_store(iam);
    *iam.store.write() = Some(flaky);
    let met = sweep(&storage, faults, scenario).await;
    *iam.store.write() = Some(real);
    met
}
