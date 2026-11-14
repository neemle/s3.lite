//! vendor shim `consoleoauth2` (owner: G4) -- stand-in for github.com/minio/console/pkg/auth/idp/oauth2.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// ProviderConfig - OpenID IDP Configuration for console.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub URL: String,
    pub DisplayName: String,
    pub ClientID: String,
    pub ClientSecret: String,
    pub HMACSalt: String,
    pub HMACPassphrase: String,
    pub Scopes: String,
    pub Userinfo: bool,
    pub RedirectCallbackDynamic: bool,
    pub RedirectCallback: String,
    pub EndSessionEndpoint: String,
    pub RoleArn: String,
}

/// OpenIDPCfg - map of provider name to its configuration.
pub type OpenIDPCfg = HashMap<String, ProviderConfig>;
