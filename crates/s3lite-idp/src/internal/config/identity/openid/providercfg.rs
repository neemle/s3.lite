//! PORT OF go-src/internal/config/identity/openid/providercfg.go (161 lines)
#![warn(unused_must_use)]
use crate::internal::config::identity::openid::jwt::DiscoveryDoc;
use crate::internal::config::identity::openid::openid::{
    CLAIM_NAME, CLAIM_PREFIX, CLAIM_USERINFO, CLIENT_ID, CLIENT_SECRET, KEY_CLOAK_ADMIN_URL,
    KEY_CLOAK_REALM, ROLE_POLICY, USER_ID_CLAIM, USER_READABLE_CLAIM, VENDOR,
};
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::arn;
use crate::internal::config;
use crate::internal::config::endpoint::send_request;
use crate::internal::config::identity::openid::provider;
use crate::internal::pkg::net as xnet; // pkg/net

#[cfg(test)]
#[path = "providercfg_tests.rs"]
mod tests;

#[derive(Default)]
pub struct ProviderCfg {
    // where the provider publishes its signing keys
    pub jwks_url: xnet::URL,
    pub claim_prefix: String,
    pub claim_name: String,
    pub claim_userinfo: bool,
    pub discovery_doc: DiscoveryDoc,
    pub client_id: String,
    pub client_secret: String,
    pub role_policy: String,
    pub user_readable_claim: String,
    pub user_id_claim: String,

    pub role_arn: arn::ARN,
    pub provider: Option<Arc<provider::KeycloakProvider>>,
}

pub(crate) fn new_provider_cfg_from_config(get_cfg_val: &dyn Fn(&str) -> String) -> ProviderCfg {
    ProviderCfg {
        claim_name: get_cfg_val(CLAIM_NAME),
        claim_userinfo: get_cfg_val(CLAIM_USERINFO) == config::ENABLE_ON,
        claim_prefix: get_cfg_val(CLAIM_PREFIX),
        client_id: get_cfg_val(CLIENT_ID),
        client_secret: get_cfg_val(CLIENT_SECRET),
        role_policy: get_cfg_val(ROLE_POLICY),
        user_readable_claim: get_cfg_val(USER_READABLE_CLAIM),
        user_id_claim: get_cfg_val(USER_ID_CLAIM),
        ..Default::default()
    }
}

pub(crate) const KEY_CLOAK_VENDOR: &str = "keycloak";

impl ProviderCfg {
    /// initializeProvider initializes if any additional vendor specific information
    /// was provided, initialization will return an error initial login fails.
    pub(crate) fn initialize_provider(&mut self, cfg_get: &dyn Fn(&str) -> String, transport: &reqwest::Client) -> Result<()> {
        let vendor = cfg_get(VENDOR);
        if vendor == "" {
            return Ok(());
        }
        match vendor.as_str() {
            KEY_CLOAK_VENDOR => {
                self.provider = Some(Arc::new(provider::KeycloakProvider::new(
                    &cfg_get(KEY_CLOAK_ADMIN_URL),
                    &cfg_get(KEY_CLOAK_REALM),
                    &self.discovery_doc.token_endpoint,
                    transport.clone(),
                )?));
                Ok(())
            }
            _ => Err(anyhow!("Unsupported vendor {}", vendor)),
        }
    }

    /// GetRoleArn returns the role ARN.
    pub fn get_role_arn(&self) -> String {
        if self.role_policy == "" {
            return String::new();
        }
        self.role_arn.string()
    }

    /// UserInfo returns claims for authenticated user from userInfo endpoint.
    ///
    /// Some OIDC implementations such as GitLab do not support
    /// claims as part of the normal oauth2 flow, instead rely
    /// on service providers making calls to IDP to fetch additional
    /// claims available from the UserInfo endpoint
    pub(crate) async fn user_info(&self, access_token: &str, transport: &reqwest::Client) -> Result<serde_json::Map<String, serde_json::Value>> {
        let request = transport
            .post(&self.discovery_doc.user_info_endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Authorization", format!("Bearer {}", access_token));
        let response = send_request(request).await?;

        // defer xhttp.DrainBody(resp.Body)
        if response.status() != reqwest::StatusCode::OK {
            return Err(anyhow!("{}", response.status()));
        }

        Ok(response.json().await?)
    }
}
