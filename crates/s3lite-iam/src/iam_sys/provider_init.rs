use crate::*;
use crate::prelude::*;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::tls as xtls;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;
use crate::internal::{config, logger};
use crate::internal::config::identity::openid;
use crate::internal::config::policy::opa;
use s3lite_ctx::Ctx;
use std::time::Duration;
use crate::iam_sys::iam_sys::IAMSys;

// The identity and policy providers (X.509/TLS, OpenID, LDAP, AuthN plugin, AuthZ plugin) that IAM initialization
// retries until each of them is configured.
pub(super) struct ProviderInit<'a> {
    pub(super) iam: &'a IAMSys,
    pub(super) ctx: &'a Ctx,
    pub(super) server_config: config::Config,
    pub(super) openid_ready: bool,
    pub(super) ldap_ready: bool,
    pub(super) authn_ready: bool,
    pub(super) authz_ready: bool,
}

impl<'a> ProviderInit<'a> {
    pub(super) fn new(iam: &'a IAMSys, ctx: &'a Ctx) -> Self {
        let server_config = {
            let _guard = iam.auth.host.etcd.server_config_lock().read();
            (*iam.auth.host.server_config.snapshot()).clone().unwrap_or_default()
        };
        Self { iam, ctx, server_config, openid_ready: false, ldap_ready: false, authn_ready: false, authz_ready: false }
    }

    fn warn(&self, message: String) {
        iam_log_if(self.ctx, Some(&anyhow!("{message}")), &[logger::WARNING_KIND]);
    }

    pub(super) fn init_tls(&mut self) {
        match xtls::lookup(self.server_config.kv(config::IDENTITY_TLS_SUB_SYS, config::DEFAULT)) {
            Err(error) => self.warn(format!("Unable to initialize X.509/TLS STS API: {error}")),
            Ok(sts_tls_config) => {
                if sts_tls_config.insecure_skip_verify {
                    self.warn(format!("Enabling {} is not recommended in a production environment", xtls::ENV_IDENTITY_TLS_SKIP_VERIFY));
                }
                let _guard = self.iam.lock_exclusive();
                *self.iam.sts_tls_config().write() = sts_tls_config;
            }
        }
    }

    pub(super) async fn attempt_pending(&mut self) {
        self.try_openid().await;
        self.try_ldap();
        self.try_authn().await;
        self.try_authz().await;
    }

    pub(super) fn all_ready(&self) -> bool {
        self.openid_ready && self.ldap_ready && self.authn_ready && self.authz_ready
    }

    pub(super) fn log_waiting(&self, retry_interval: Duration) {
        for (ready, provider) in [(self.openid_ready, "OpenID"), (self.ldap_ready, "LDAP"), (self.authn_ready, "AuthN"), (self.authz_ready, "AuthZ")] {
            if !ready {
                logger::info(&format!("Waiting for {provider} to be initialized.. (retrying in %s)"), &[&format!("{retry_interval:?}")]);
            }
        }
    }

    async fn try_openid(&mut self) {
        if self.openid_ready {
            return;
        }
        // TODO(compile): the reference passes xhttp.WithUserAgent(NewHTTPTransport(), getUserAgent(mode)); the config
        // lookups take a reqwest::Client, so cfgHTTPClient(self.auth.host) (config_current) is used and the User-Agent is
        // not applied.
        let site_region = self.iam.auth.host.site.snapshot().region(); // do not hold the lock guard across the await
        match openid::lookup_config(&mut self.server_config, cfg_http_client(self.iam.auth.host), None, &site_region).await {
            Err(error) => self.warn(format!("Unable to initialize OpenID: {error}")),
            Ok(openid_config) => {
                self.openid_ready = true;
                let _guard = self.iam.lock_exclusive();
                *self.iam.open_id_config().write() = openid_config;
            }
        }
    }

    // Initialize if LDAP is enabled
    fn try_ldap(&mut self) {
        if self.ldap_ready {
            return;
        }
        let (ldap_config, error) = xldap::lookup(&mut self.server_config, global_root_cert_store(self.iam.auth.host));
        if let Some(error) = error {
            self.warn(format!("Unable to load LDAP configuration (LDAP configuration will be disabled!): {error}"));
            return;
        }
        self.ldap_ready = true;
        let _guard = self.iam.lock_exclusive();
        *self.iam.ldap_config().write() = ldap_config;
    }

    async fn try_authn(&mut self) {
        if self.authn_ready {
            return;
        }
        let site_region = self.iam.auth.host.site.snapshot().region(); // do not hold the lock guard across the await
        let (plugin_config, lookup) = idplugin::lookup_config(self.server_config.kv(config::IDENTITY_PLUGIN_SUB_SYS, config::DEFAULT), cfg_http_client(self.iam.auth.host), drain_resp_fn(), &site_region).await;
        match lookup {
            Err(error) => self.warn(format!("Unable to initialize AuthNPlugin: {error}")),
            Ok(()) => {
                self.authn_ready = true;
                self.iam.auth.iam.set_authn_plugin(idplugin::new(GLOBAL_CONTEXT.to_token(), plugin_config));
            }
        }
    }

    async fn try_authz(&mut self) {
        if self.authz_ready {
            return;
        }
        let plugin_args = match polplugin::lookup_config(&self.server_config, drain_resp_fn()).await {
            Ok(args) => {
                self.authz_ready = true;
                args
            }
            Err(error) => {
                self.warn(format!("Unable to initialize AuthZPlugin: {error}"));
                polplugin::Args::default()
            }
        };
        self.wire_authz_plugin(plugin_args).await;
    }

    // Wires the plugin from the arguments it was handed: the legacy OPA settings are consulted
    // only when the lookup returned no endpoint it had already probed.
    pub(super) async fn wire_authz_plugin(&mut self, mut plugin_args: polplugin::Args) {
        if plugin_args.url.is_none() && self.adopt_legacy_opa(&mut plugin_args).await {
            self.authz_ready = true;
        }
        if self.authz_ready {
            self.iam.auth.iam.set_authz_plugin(polplugin::new(plugin_args).map(Arc::new));
        }
    }

    // Copies the legacy OPA settings into the plugin arguments; true when they were found.
    async fn adopt_legacy_opa(&self, plugin_args: &mut polplugin::Args) -> bool {
        match opa::lookup_config(self.server_config.kv(config::POLICY_OPA_SUB_SYS, config::DEFAULT), cfg_http_client(self.iam.auth.host), drain_resp_fn()).await {
            Err(error) => {
                iam_log_if(self.ctx, Some(&anyhow!("Unable to initialize AuthZPlugin from legacy OPA config: {error}")), &[]);
                false
            }
            Ok(opa_config) => {
                plugin_args.url = opa_config.url;
                plugin_args.auth_token = opa_config.auth_token;
                plugin_args.transport = opa_config.transport;
                plugin_args.close_resp_fn = opa_config.close_resp_fn;
                true
            }
        }
    }
}
