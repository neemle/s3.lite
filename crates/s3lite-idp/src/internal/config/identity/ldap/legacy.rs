//! PORT OF go-src/internal/config/identity/ldap/legacy.go (67 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::ldap::config::{GROUP_SEARCH_BASE_DN, GROUP_SEARCH_FILTER, SERVER_ADDR};
use serde::{Deserialize, Serialize};
use crate::internal::config;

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
    server_config.entry(config::IDENTITY_LDAP_SUB_SYS.to_string()).or_default().insert(config::DEFAULT.to_string(), config::KVS(vec![
        config::KV {
            key: SERVER_ADDR.to_string(),
            value: ldap_args.server_addr,
            ..Default::default()
        },
        config::KV {
            key: GROUP_SEARCH_FILTER.to_string(),
            value: ldap_args.group_search_filter,
            ..Default::default()
        },
        config::KV {
            key: GROUP_SEARCH_BASE_DN.to_string(),
            value: ldap_args.group_search_base_dist_name,
            ..Default::default()
        },
    ]));
}
