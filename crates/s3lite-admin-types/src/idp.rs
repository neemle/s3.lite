#![warn(unused_must_use)]
//! madmin-go v3 identity provider (IDP / LDAP / OpenID) types (part B).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;

// Identity provider names (used for access key `userProvider` and similar).
pub const BUILTIN_PROVIDER: &str = "builtin";
pub const LDAP_PROVIDER: &str = "ldap";
pub const OPEN_ID_PROVIDER: &str = "openid";

// IDP config types (value of the `type` path variable of the idp-cfg API).
pub const OPENID_IDP_CFG: &str = "openid";
pub const LDAPIDP_CFG: &str = "ldap";

/// ValidIDPConfigTypes - set of valid IDP configs.
// TODO(port): set::CreateStringSet argument shape (Vec by value vs slice ref) depends on the pkg::set shim.
pub static VALID_IDP_CONFIG_TYPES: std::sync::LazyLock<crate::pkg::set::StringSet> = std::sync::LazyLock::new(|| {
    crate::pkg::set::create_string_set(vec![OPENID_IDP_CFG.to_string(), LDAPIDP_CFG.to_string()])
});

/// IDPListItem - represents an item in the List IDPs call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPListItem {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "roleARN", skip_serializing_if = "String::is_empty")]
    pub role_arn: String,
}

/// IDPCfgInfo - represents a single configuration or related parameter in an IDP config.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPCfgInfo {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: String,
    #[serde(rename = "isCfg")]
    pub is_cfg: bool,
    #[serde(rename = "isEnv")]
    pub is_env: bool, // relevant only when IsCfg == true
}

/// IDPConfig contains IDP configuration information returned by server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPConfig {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "info")]
    pub info: Vec<IDPCfgInfo>,
}

/// IDPSettings contains key IDP settings for site replication validation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPSettings {
    #[serde(rename = "LDAP")]
    pub ldap: LDAPSettings,
    #[serde(rename = "OpenID")]
    pub open_id: OpenIDSettings,
}

/// LDAPSettings contains LDAP configuration info of a cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LDAPSettings {
    #[serde(rename = "IsLDAPEnabled")]
    pub is_ldap_enabled: bool,
    #[serde(rename = "LDAPUserDNSearchBase")]
    pub ldap_user_dn_search_base: String,
    #[serde(rename = "LDAPUserDNSearchFilter")]
    pub ldap_user_dn_search_filter: String,
    #[serde(rename = "LDAPGroupSearchBase")]
    pub ldap_group_search_base: String,
    #[serde(rename = "LDAPGroupSearchFilter")]
    pub ldap_group_search_filter: String,
}

/// OpenIDSettings contains OpenID configuration info of a cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDSettings {
    // Enabled is true iff there is at least one OpenID IDP configuration.
    #[serde(rename = "Enabled")]
    pub enabled: bool,
    // Region is populated by the caller (the openid package does not know it).
    #[serde(rename = "Region")]
    pub region: String,
    // Roles is a map of role ARN to its provider settings.
    #[serde(rename = "Roles")]
    pub roles: Option<HashMap<String, OpenIDProviderSettings>>,
    // ClaimProvider is the settings of the claim based provider (no role ARN).
    #[serde(rename = "ClaimProvider")]
    pub claim_provider: OpenIDProviderSettings,
}

/// OpenIDProviderSettings contains info on a particular OIDC based provider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDProviderSettings {
    #[serde(rename = "ClaimName")]
    pub claim_name: String,
    #[serde(rename = "ClaimUserinfoEnabled")]
    pub claim_userinfo_enabled: bool,
    #[serde(rename = "RolePolicy")]
    pub role_policy: String,
    #[serde(rename = "ClientID")]
    pub client_id: String,
    #[serde(rename = "HashedClientSecret")]
    pub hashed_client_secret: String,
}
