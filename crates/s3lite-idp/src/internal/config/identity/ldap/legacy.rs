//! PORT OF go-src/internal/config/identity/ldap/legacy.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

/// LegacyConfig contains AD/LDAP server connectivity information from old config
/// V33.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyConfig {
    #[serde(rename = "enabled")]
    pub Enabled: bool,

    // E.g. "ldap.s3.lite.io:636"
    #[serde(rename = "serverAddr")]
    pub ServerAddr: String,

    // User DN search parameters
    #[serde(rename = "userDNSearchBaseDN")]
    pub UserDNSearchBaseDistName: String,
    #[serde(skip)]
    pub UserDNSearchBaseDistNames: Vec<String>, // Generated field
    #[serde(rename = "userDNSearchFilter")]
    pub UserDNSearchFilter: String,

    // Group search parameters
    #[serde(rename = "groupSearchBaseDN")]
    pub GroupSearchBaseDistName: String,
    #[serde(skip)]
    pub GroupSearchBaseDistNames: Vec<String>, // Generated field
    #[serde(rename = "groupSearchFilter")]
    pub GroupSearchFilter: String,

    // Lookup bind LDAP service account
    #[serde(rename = "lookupBindDN")]
    pub LookupBindDN: String,
    #[serde(rename = "lookupBindPassword")]
    pub LookupBindPassword: String,
}

/// SetIdentityLDAP - One time migration code needed, for migrating from older config to new for LDAPConfig.
pub fn SetIdentityLDAP(s: &mut config::Config, ldapArgs: LegacyConfig) {
    if !ldapArgs.Enabled {
        // ldap not enabled no need to preserve it in new settings.
        return;
    }
    s.get_mut(config::IdentityLDAPSubSys).unwrap().insert(config::Default.to_string(), config::KVS(vec![
        config::KV {
            Key: ServerAddr.to_string(),
            Value: ldapArgs.ServerAddr,
            ..Default::default()
        },
        config::KV {
            Key: GroupSearchFilter.to_string(),
            Value: ldapArgs.GroupSearchFilter,
            ..Default::default()
        },
        config::KV {
            Key: GroupSearchBaseDN.to_string(),
            Value: ldapArgs.GroupSearchBaseDistName,
            ..Default::default()
        },
    ]));
}
