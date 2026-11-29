use crate::cmd::{HostPorts, ObjectLayer};
use crate::config_current::etcd_connector::EtcdConnector;
use crate::config_current::ldap_port::{LIVE_LDAP, LdapPort};
use s3lite_idp::internal::config::identity::plugin as idplugin;
use s3lite_idp::internal::config::identity::tls as xtls;
use s3lite_idp::internal::config::policy::plugin as polplugin;
use crate::internal::config;
use s3lite_config::internal::config::{api, batch, compress, drive, heal, scanner, storageclass};
use s3lite_etcd::internal::config::etcd;
use s3lite_idp::internal::config::identity::openid;
use s3lite_idp::internal::config::policy::opa;
use crate::cmd::{
    AppState, cfg_http_client, drain_resp_fn, global_root_ca_ders,
};
use std::future::Future;
use s3lite_types::domain::types::PeerError;
use anyhow::Result;

#[cfg(test)]
#[path = "sub_sys_validator_tests.rs"]
mod tests;

/// Checks the settings of one sub-system.
pub(super) struct SubSysValidator<'a> {
    pub(super) app: &'a AppState,

    pub(super) host: HostPorts<'a>,
    pub(super) config: &'a config::Config,
    pub(super) obj_api: Option<&'a dyn ObjectLayer>,
}

impl SubSysValidator<'_> {
pub(super) fn defaults(&self, sub_sys: &str) -> &config::KVS {
        self.config.kv(sub_sys, config::DEFAULT)
    }

/// Validates the sub-systems whose settings one lookup of their defaults checks; false for any other sub-system.
    pub(super) fn validate_lookup(&self, sub_sys: &str) -> Result<bool> {
        // one lookup per sub-system, all of them ending in the one place where a failed lookup leaves
        let looked_up: Option<Result<()>> = match sub_sys {
            config::SITE_SUB_SYS => Some(config::lookup_site(self.defaults(config::SITE_SUB_SYS), self.defaults(config::REGION_SUB_SYS)).map(drop)),
            config::API_SUB_SYS => Some(api::lookup_config(self.defaults(sub_sys)).map(drop)),
            config::BATCH_SUB_SYS => Some(batch::lookup_config(self.defaults(sub_sys)).map(drop)),
            config::COMPRESSION_SUB_SYS => Some(compress::lookup_config(self.defaults(sub_sys)).map(drop)),
            config::HEAL_SUB_SYS => Some(heal::lookup_config(self.defaults(sub_sys)).map(drop)),
            config::SCANNER_SUB_SYS => Some(scanner::lookup_config(self.defaults(sub_sys)).map(drop)),
            config::IDENTITY_TLS_SUB_SYS => Some(xtls::lookup(self.defaults(sub_sys)).map(drop)),
            config::DRIVE_SUB_SYS => Some(drive::lookup_config(self.defaults(sub_sys)).map(drop)),
            _ => None,
        };
        looked_up.transpose().map(|looked_up| looked_up.is_some())
    }

fn region(&self) -> String {
        self.host.site.snapshot().region()
    }

pub(super) fn validate_storage_class(&self) -> Result<()> {
        let Some(obj_api) = self.obj_api else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        for set_drive_count in obj_api.set_drive_counts() {
            storageclass::lookup_config(self.defaults(config::STORAGE_CLASS_SUB_SYS), set_drive_count)?;
        }
        Ok(())
    }

pub(super) async fn validate_etcd(&self, connector: &dyn EtcdConnector) -> Result<()> {
        let etcd_config = etcd::lookup_config(self.defaults(config::ETCD_SUB_SYS), global_root_ca_ders(self.app.host_ports()))?;
        if etcd_config.enabled {
            // connecting is the validation; the client closes when it drops
            let _ = connector.connect(&etcd_config.config, &etcd_config.path_prefix).await?;
        }
        Ok(())
    }

pub(super) async fn validate_open_id(&self) -> Result<()> {
        let mut scratch = self.config.clone();
        openid::lookup_config(&mut scratch, cfg_http_client(self.app.host_ports()), None, &self.region()).await?;
        Ok(())
    }

pub(super) fn validate_ldap(&self) -> Result<()> {
        self.validate_ldap_with(&LIVE_LDAP)
    }

    fn validate_ldap_with(&self, port: &LdapPort<'_>) -> Result<()> {
        let mut scratch = self.config.clone();
        let (ldap_config, lookup_error) = (port.lookup)(&mut scratch, self.app);
        if let Some(err) = lookup_error {
            return Err(err);
        }
        if ldap_config.enabled() {
            let mut connection = (port.open)(&ldap_config.ldap)?;
            let _ = connection.close(); // Go ignores the returned error
        }
        Ok(())
    }

pub(super) async fn validate_identity_plugin(&self) -> Result<()> {
        let (_, plugin_error) = idplugin::lookup_config(self.defaults(config::IDENTITY_PLUGIN_SUB_SYS), cfg_http_client(self.app.host_ports()), drain_resp_fn(), &self.region()).await;
        plugin_error?;
        Ok(())
    }

pub(super) async fn validate_policy(&self) -> Result<()> {
        self.validate_policy_with(polplugin::lookup_config(self.config, drain_resp_fn())).await
    }

    async fn validate_policy_with(&self, lookup: impl Future<Output = Result<polplugin::Args>>) -> Result<()> {
        let plugin_args = lookup.await?;
        if plugin_args.url.is_none() {
            // Check if legacy opa is configured.
            opa::lookup_config(self.defaults(config::POLICY_OPA_SUB_SYS), cfg_http_client(self.app.host_ports()), drain_resp_fn()).await?;
        }
        Ok(())
    }
}
