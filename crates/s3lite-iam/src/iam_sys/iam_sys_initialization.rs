use crate::*;
use crate::prelude::*;
use std::sync::atomic::Ordering;
use crate::internal::{config, logger};
use s3lite_types::reloc::iam::LDAP_USERS_SYS_TYPE;
use rand::SeedableRng;
use crate::pkg::env;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_rt::singleflight::Group;
use s3lite_errkit::Shared;
use std::collections::HashMap;
use std::time::Duration;
use crate::iam_sys::iam_sys::IAMSys;
use crate::iam_sys::service_account::{random_interval, sleep_if_retriable};
use crate::iam_sys::provider_init::ProviderInit;

impl IAMSys {
    pub fn init_store(&self, obj_api: Arc<dyn ObjectLayer>, etcd_client: Option<Arc<EtcdClient>>) {
        if self.ldap_config.read().enabled() {
            self.set_users_sys_type(LDAP_USERS_SYS_TYPE.to_string());
        }

        let store = match etcd_client {
            None => {
                let single_flight = env::get_value("_S3LITE_IAM_SINGLE_FLIGHT", config::ENABLE_ON) == config::ENABLE_ON;
                IAMStoreSys {
                    iam_storage_api: Arc::new(new_iam_object_store(Some(obj_api), self.users_sys_type.read().clone(), self.auth)),
                    write_mu: Default::default(),
                    group: single_flight.then(Arc::<Group<std::result::Result<(), Shared>>>::default),
                    policy: single_flight.then(Arc::<Group<std::result::Result<Vec<String>, Shared>>>::default),
                    auth: self.auth,
                }
            }
            Some(etcd_client) => IAMStoreSys { iam_storage_api: Arc::new(new_iam_etcd_store(etcd_client, self.users_sys_type.read().clone(), self.auth)), write_mu: Default::default(), group: None, policy: None, auth: self.auth },
        };
        *self.store.write() = Some(Arc::new(store));
    }

    // Initialized checks if IAM is initialized
    pub fn initialized(&self) -> bool {
        let _guard = self.lock_exclusive();
        self.store.read().is_some()
    }

    // Load - loads all credentials, policies and policy mappings.
    pub async fn load(&self, ctx: &Ctx, first_time: bool) -> Result<()> {
        let load_start_time = std::time::Instant::now();
        let load_start_wall = SystemTime::now();
        let error = self.store().load_iam_cache(ctx, first_time).await;
        if let Err(error) = error {
            self.total_refresh_failures.fetch_add(1, Ordering::SeqCst);
            return Err(error);
        }
        let load_duration = load_start_time.elapsed();

        self.last_refresh_duration_milliseconds.store(load_duration.as_millis() as u64, Ordering::SeqCst);
        self.last_refresh_time_unix_nano.store((load_start_wall + load_duration).duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64, Ordering::SeqCst);
        self.total_refresh_successes.fetch_add(1, Ordering::SeqCst);

        if !self.auth.site_replicator_cred().is_valid()
            && let Ok((service_account, _)) = self.get_service_account_identity(ctx, SITE_REPLICATOR_SVC_ACC).await {
                self.auth.site_replicator_cred().set(&service_account.credentials.secret_key);
            }

        if first_time {
            bootstrap_trace_msg(&self.auth, &format!("globalIAMSys.Load(): (duration: {load_duration:?})"));
            if self.auth.is_dist_erasure() {
                logger::info("IAM load(startup) finished. (duration: %s)", &[&format!("{load_duration:?}")]);
            }
        }

        // select { case <-sys.configLoaded: default: close(sys.configLoaded) }
        if !self.config_loaded.is_cancelled() {
            self.config_loaded.cancel();
        }
        Ok(())
    }

    // Init - initializes config system by reading entries from config/iam
    pub async fn initialize(self: &Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, etcd_client: Option<Arc<EtcdClient>>, iam_refresh_interval: Duration) {
        bootstrap_trace_msg(&self.auth, "IAM initialization started");

        {
            let _guard = self.lock_exclusive();
            *self.iam_refresh_interval.write() = iam_refresh_interval;
        }

        let mut rng = rand::rngs::StdRng::seed_from_u64(SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64);

        self.wait_for_providers(ctx, &mut rng).await;

        // Initialize IAM store
        {
            let _guard = self.lock_exclusive();

            self.init_store(obj_api, etcd_client);
            self.init_role_arns();
            self.print_iam_roles();
        }

        let retry_ctx = ctx.child();

        // Indicate to our routine to exit cleanly upon return.
        let _cancel = scopeguard::guard((), |_| retry_ctx.cancel());

        // Migrate storage format if needed.
        if !self.save_format_with_retry(ctx, &retry_ctx, &mut rng).await {
            return;
        }

        let store = self.store();
        {
            let mut cache = store.lock().await;
            set_default_canned_policies(&mut cache.iam_policy_docs_map);
        }

        // Load IAM data from storage.
        self.load_with_retry(ctx, &retry_ctx, &mut rng).await;

        let refresh_interval = *self.iam_refresh_interval.read();
        self.start_iam_watcher(ctx);
        self.start_iam_refresh(ctx, refresh_interval);

        bootstrap_trace_msg(&self.auth, "finishing IAM loading");
    }

    // Retries the identity and policy providers until each of them is configured.
    pub(super) async fn wait_for_providers(&self, ctx: &Ctx, rng: &mut rand::rngs::StdRng) {
        let mut providers = ProviderInit::new(self, ctx);
        providers.init_tls();
        loop {
            providers.attempt_pending().await;
            if providers.all_ready() {
                return;
            }
            let retry_interval = random_interval(rng, 3.0);
            providers.log_waiting(retry_interval);
            tokio::time::sleep(retry_interval).await;
        }
    }

    // Initialize RoleARNs: from OpenID, then from the AuthN plugin if enabled.
    pub(super) fn init_role_arns(&self) {
        let mut roles = HashMap::new();
        if let Some(openid_roles) = self.open_id_config.read().get_role_info() {
            for (arn, role) in openid_roles {
                roles.insert(arn.clone(), role.clone());
            }
        }
        if let Some(authn) = self.auth.authn_plugin() {
            roles.extend(authn.get_role_info());
        }
        *self.roles_map.write() = roles;
    }

    // Migrates the IAM configuration, retrying while the storage is not ready. False when the format could not be written.
    pub(super) async fn save_format_with_retry(&self, ctx: &Ctx, retry_ctx: &Ctx, rng: &mut rand::rngs::StdRng) -> bool {
        loop {
            let iam_store = self.store();
            let Err(error) = save_iam_format(&self.auth, retry_ctx, &*iam_store.iam_storage_api).await else {
                return true;
            };
            if sleep_if_retriable(&error, rng).await {
                continue;
            }
            iam_log_if(ctx, Some(&anyhow!("IAM sub-system is partially initialized, unable to write the IAM format: {error}")), &[logger::WARNING_KIND]);
            return false;
        }
    }

    // Loads the IAM data from storage, retrying while the storage is not ready.
    pub(super) async fn load_with_retry(&self, ctx: &Ctx, retry_ctx: &Ctx, rng: &mut rand::rngs::StdRng) {
        loop {
            let Err(error) = self.load(retry_ctx, true).await else {
                return;
            };
            if sleep_if_retriable(&error, rng).await {
                continue;
            }
            iam_log_if(ctx, Some(&load_failure(&error)), &[logger::WARNING_KIND]);
            return;
        }
    }
}

// The log entry of a failed load, with every cause: the innermost one says what to change (a vendor name, for example).
pub(super) fn load_failure(error: &anyhow::Error) -> anyhow::Error {
    // the text of a set holds the outermost message of each member only
    let causes = match error.downcast_ref::<s3lite_errkit::ErrorSet>() {
        Some(set) => set.members().iter().map(|member| format!("{member:#}")).collect::<Vec<_>>().join("
"),
        None => format!("{error:#}"),
    };
    anyhow!("Unable to initialize IAM sub-system, some users may not be available: {causes}")
}
