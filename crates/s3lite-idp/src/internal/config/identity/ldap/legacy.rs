//! PORT OF go-src/internal/config/identity/ldap/legacy.go (67 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::ldap::config::{
    GROUP_SEARCH_BASE_DN, GROUP_SEARCH_FILTER, LOOKUP_BIND_DN, LOOKUP_BIND_PASSWORD,
    SERVER_ADDR, USER_DN_SEARCH_BASE_DN, USER_DN_SEARCH_FILTER,
};
use serde::{Deserialize, Serialize};
use crate::internal::config;

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

/// LegacyConfig contains AD/LDAP server connectivity information from old config
/// V33.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyConfig {
    #[serde(rename = "enabled")]
    pub enabled: bool,

    // E.g. "ldap.s3.lite.io:636"
    #[serde(rename = "serverAddr")]
    pub server_addr: String,

    // User DN search parameters
    #[serde(rename = "userDNSearchBaseDN")]
    pub user_dn_search_base_dist_name: String,
    #[serde(skip)]
    pub user_dn_search_base_dist_names: Vec<String>, // Generated field
    #[serde(rename = "userDNSearchFilter")]
    pub user_dn_search_filter: String,

    // Group search parameters
    #[serde(rename = "groupSearchBaseDN")]
    pub group_search_base_dist_name: String,
    #[serde(skip)]
    pub group_search_base_dist_names: Vec<String>, // Generated field
    #[serde(rename = "groupSearchFilter")]
    pub group_search_filter: String,

    // Lookup bind LDAP service account
    #[serde(rename = "lookupBindDN")]
    pub lookup_bind_dn: String,
    #[serde(rename = "lookupBindPassword")]
    pub lookup_bind_password: String,
}

/// SetIdentityLDAP - One time migration code needed, for migrating from older config to new for LDAPConfig.
pub fn set_identity_ldap(server_config: &mut config::Config, ldap_args: LegacyConfig) {
    if !ldap_args.enabled {
        // ldap not enabled no need to preserve it in new settings.
        return;
    }
    let mut settings = [
        (SERVER_ADDR, ldap_args.server_addr),
        (GROUP_SEARCH_FILTER, ldap_args.group_search_filter),
        (GROUP_SEARCH_BASE_DN, ldap_args.group_search_base_dist_name),
    ].into_iter().map(|(key, value)| config::KV { key: key.into(), value, ..Default::default() })
        .collect::<Vec<_>>();
    for (key, value) in [
        (LOOKUP_BIND_DN, ldap_args.lookup_bind_dn),
        (LOOKUP_BIND_PASSWORD, ldap_args.lookup_bind_password),
        (USER_DN_SEARCH_BASE_DN, ldap_args.user_dn_search_base_dist_name),
        (USER_DN_SEARCH_FILTER, ldap_args.user_dn_search_filter),
    ] {
        if !value.is_empty() {
            settings.push(config::KV { key: key.into(), value, ..Default::default() });
        }
    }
    server_config.entry(config::IDENTITY_LDAP_SUB_SYS.into()).or_default()
        .insert(config::DEFAULT.into(), config::KVS(settings));
}
