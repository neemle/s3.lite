#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
//! madmin-go v3 identity provider (IDP / LDAP / OpenID) types (part B).
use crate::prelude::*;
use chrono::{DateTime, Utc};

// Identity provider names (used for access key `userProvider` and similar).
pub const BuiltinProvider: &str = "builtin";
pub const LDAPProvider: &str = "ldap";
pub const OpenIDProvider: &str = "openid";

// IDP config types (value of the `type` path variable of the idp-cfg API).
pub const OpenidIDPCfg: &str = "openid";
pub const LDAPIDPCfg: &str = "ldap";

/// ValidIDPConfigTypes - set of valid IDP configs.
// TODO(port): set::CreateStringSet argument shape (Vec by value vs slice ref) depends on the pkg::set shim.
pub static ValidIDPConfigTypes: once_cell::sync::Lazy<crate::pkg::set::StringSet> = once_cell::sync::Lazy::new(|| {
    crate::pkg::set::CreateStringSet(vec![OpenidIDPCfg.to_string(), LDAPIDPCfg.to_string()])
});

/// IDPListItem - represents an item in the List IDPs call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPListItem {
    #[serde(rename = "type")]
    pub Type: String,
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "enabled")]
    pub Enabled: bool,
    #[serde(rename = "roleARN", skip_serializing_if = "String::is_empty")]
    pub RoleARN: String,
}

/// IDPCfgInfo - represents a single configuration or related parameter in an IDP config.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPCfgInfo {
    #[serde(rename = "key")]
    pub Key: String,
    #[serde(rename = "value")]
    pub Value: String,
    #[serde(rename = "isCfg")]
    pub IsCfg: bool,
    #[serde(rename = "isEnv")]
    pub IsEnv: bool, // relevant only when IsCfg == true
}

/// IDPConfig contains IDP configuration information returned by server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPConfig {
    #[serde(rename = "type")]
    pub Type: String,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub Name: String,
    #[serde(rename = "info")]
    pub Info: Vec<IDPCfgInfo>,
}

/// IDPSettings contains key IDP settings for site replication validation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IDPSettings {
    #[serde(rename = "ldap")]
    pub LDAP: LDAPSettings,
    #[serde(rename = "openid")]
    pub OpenID: OpenIDSettings,
}

/// LDAPSettings contains LDAP configuration info of a cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LDAPSettings {
    #[serde(rename = "isLDAPEnabled")]
    pub IsLDAPEnabled: bool,
    #[serde(rename = "LDAPUserDNSearchBase")]
    pub LDAPUserDNSearchBase: String,
    #[serde(rename = "LDAPUserDNSearchFilter")]
    pub LDAPUserDNSearchFilter: String,
    #[serde(rename = "LDAPGroupSearchBase")]
    pub LDAPGroupSearchBase: String,
    #[serde(rename = "LDAPGroupSearchFilter")]
    pub LDAPGroupSearchFilter: String,
}

/// OpenIDSettings contains OpenID configuration info of a cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDSettings {
    // Enabled is true iff there is at least one OpenID IDP configuration.
    #[serde(rename = "enabled")]
    pub Enabled: bool,
    // Region is populated by the caller (the openid package does not know it).
    #[serde(rename = "region")]
    pub Region: String,
    // Roles is a map of role ARN to its provider settings.
    #[serde(rename = "roles", skip_serializing_if = "Option::is_none")]
    pub Roles: Option<HashMap<String, OpenIDProviderSettings>>,
    // ClaimProvider is the settings of the claim based provider (no role ARN).
    #[serde(rename = "claimProvider")]
    pub ClaimProvider: OpenIDProviderSettings,
}

/// OpenIDProviderSettings contains info on a particular OIDC based provider.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDProviderSettings {
    #[serde(rename = "claimName")]
    pub ClaimName: String,
    #[serde(rename = "claimUserInfoEnabled")]
    pub ClaimUserinfoEnabled: bool,
    #[serde(rename = "rolePolicy")]
    pub RolePolicy: String,
    #[serde(rename = "clientID")]
    pub ClientID: String,
    #[serde(rename = "hashedClientSecret")]
    pub HashedClientSecret: String,
}
