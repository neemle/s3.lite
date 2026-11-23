use anyhow::anyhow;
use s3lite_bucket_types::bucket_meta_ports::BucketVersioningQueries;
use s3lite_erasure::cmd::ReadAt;
use s3lite_host_ports::host::HostPorts;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::cmd::AppState;
use std::sync::Arc;
use s3lite_types::domain::types::PeerError;
use anyhow::Result;
use crate::cmd::cfg_http_client;
use crate::cmd::drain_resp_fn;
use crate::cmd::global_root_ca_ders;
use crate::cmd::global_root_cert_store;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_config::internal::config::api;
use s3lite_config::internal::config::batch;
use s3lite_config::internal::config::compress;
use s3lite_config::internal::config::drive;
use s3lite_etcd::internal::config::etcd;
use s3lite_config::internal::config::heal;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_idp::internal::config::identity::plugin as idplugin;
use s3lite_idp::internal::config::identity::tls as xtls;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_idp::internal::config::policy::plugin as polplugin;
use s3lite_config::internal::config::scanner;
use s3lite_config::internal::config::storageclass;
use crate::internal::logger;
use s3lite_kernel::pkg::env;





pub async fn validate_sub_sys_config(app: &AppState, ctx: &Ctx, config: &config::Config, sub_sys: &str, obj_api: Option<&dyn ObjectLayer>) -> Result<()> {
    let validator = SubSysValidator { host: app.host_ports(), app, config, obj_api };
    if !validator.validate_lookup(sub_sys)? {
        match sub_sys {
            config::STORAGE_CLASS_SUB_SYS => validator.validate_storage_class()?,
            config::ETCD_SUB_SYS => validator.validate_etcd().await?,
            config::IDENTITY_OPEN_ID_SUB_SYS => validator.validate_open_id().await?,
            config::IDENTITY_LDAP_SUB_SYS => validator.validate_ldap()?,
            config::IDENTITY_PLUGIN_SUB_SYS => validator.validate_identity_plugin().await?,
            // In case legacy OPA config is being set, we treat it as if the AuthZPlugin is being set.
            config::POLICY_OPA_SUB_SYS | config::POLICY_PLUGIN_SUB_SYS => validator.validate_policy().await?,
            _ if config::LOGGER_SUB_SYSTEMS.includes(sub_sys) => {
                logger::validate_sub_sys_config(ctx, config, sub_sys)?;
            }
            _ => {}
        }
    }

    if config::NOTIFY_SUB_SYSTEMS.includes(sub_sys) {
        let ctx_targets = ctx.value::<config::TargetsFromConfig>().map(|targets| targets.0);
        notify::test_sub_sys_notification_targets(&ctx.to_token(), ctx_targets, config, sub_sys, cfg_http_client(app.host_ports())).await?;
    }

    Ok(())
}

/// Checks the settings of one sub-system.
struct SubSysValidator<'a> {
    app: &'a AppState,

    host: HostPorts<'a>,
    config: &'a config::Config,
    obj_api: Option<&'a dyn ObjectLayer>,
}

impl SubSysValidator<'_> {
    fn defaults(&self, sub_sys: &str) -> &config::KVS {
        self.config.kv(sub_sys, config::DEFAULT)
    }

    /// Validates the sub-systems whose settings one lookup of their defaults checks; false for any other sub-system.
    fn validate_lookup(&self, sub_sys: &str) -> Result<bool> {
        match sub_sys {
            config::SITE_SUB_SYS => {
                config::lookup_site(self.defaults(config::SITE_SUB_SYS), self.defaults(config::REGION_SUB_SYS))?;
            }
            config::API_SUB_SYS => {
                api::lookup_config(self.defaults(sub_sys))?;
            }
            config::BATCH_SUB_SYS => {
                batch::lookup_config(self.defaults(sub_sys))?;
            }
            config::COMPRESSION_SUB_SYS => {
                compress::lookup_config(self.defaults(sub_sys))?;
            }
            config::HEAL_SUB_SYS => {
                heal::lookup_config(self.defaults(sub_sys))?;
            }
            config::SCANNER_SUB_SYS => {
                scanner::lookup_config(self.defaults(sub_sys))?;
            }
            config::IDENTITY_TLS_SUB_SYS => {
                xtls::lookup(self.defaults(sub_sys))?;
            }
            config::DRIVE_SUB_SYS => {
                drive::lookup_config(self.defaults(sub_sys))?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn region(&self) -> String {
        self.host.site.snapshot().region()
    }

    fn validate_storage_class(&self) -> Result<()> {
        let Some(obj_api) = self.obj_api else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        for set_drive_count in obj_api.set_drive_counts() {
            storageclass::lookup_config(self.defaults(config::STORAGE_CLASS_SUB_SYS), set_drive_count)?;
        }
        Ok(())
    }

    async fn validate_etcd(&self) -> Result<()> {
        let etcd_config = etcd::lookup_config(self.defaults(config::ETCD_SUB_SYS), global_root_ca_ders(self.app.host_ports()))?;
        if etcd_config.enabled {
            // connecting is the validation; the client closes when it drops
            let _ = etcd::new(etcd_config).await?;
        }
        Ok(())
    }

    async fn validate_open_id(&self) -> Result<()> {
        let mut scratch = self.config.clone();
        openid::lookup_config(&mut scratch, cfg_http_client(self.app.host_ports()), Some(Arc::new(|| {})), &self.region()).await?;
        Ok(())
    }

    fn validate_ldap(&self) -> Result<()> {
        let mut scratch = self.config.clone();
        let (ldap_config, lookup_error) = xldap::lookup(&mut scratch, global_root_cert_store(self.app.host_ports()));
        if let Some(err) = lookup_error {
            return Err(err);
        }
        if ldap_config.enabled() {
            let mut connection = ldap_config.ldap.open_connection()?;
            let _ = connection.close(); // Go ignores the returned error
        }
        Ok(())
    }

    async fn validate_identity_plugin(&self) -> Result<()> {
        let (_, plugin_error) = idplugin::lookup_config(self.defaults(config::IDENTITY_PLUGIN_SUB_SYS), cfg_http_client(self.app.host_ports()), drain_resp_fn(), &self.region()).await;
        plugin_error?;
        Ok(())
    }

    async fn validate_policy(&self) -> Result<()> {
        let plugin_args = polplugin::lookup_config(self.config, drain_resp_fn()).await?;
        if plugin_args.url.is_none() {
            // Check if legacy opa is configured.
            opa::lookup_config(self.defaults(config::POLICY_OPA_SUB_SYS), cfg_http_client(self.app.host_ports()), drain_resp_fn()).await?;
        }
        Ok(())
    }
}

pub async fn validate_config(app: &AppState, ctx: &Ctx, config: &config::Config, sub_sys: &str) -> Result<()> {
    let obj_api = app.infra.object_layer();

    // We must have a global lock for this so nobody else modifies env while we do.
    let _unlock = env::lock_set_env();

    // Disable merging env values with config for validation.
    env::set_env_off();

    // Enable env values to validate KMS.
    scopeguard::defer! { env::set_env_on(); }
    if !sub_sys.is_empty() {
        return validate_sub_sys_config(app, ctx, config, sub_sys, obj_api.as_deref()).await;
    }

    // No sub-system passed. Validate all of them.
    for each_sub_sys in config::SUB_SYSTEMS.to_slice() {
        validate_sub_sys_config(app, ctx, config, &each_sub_sys, obj_api.as_deref()).await?;
    }

    Ok(())
}

