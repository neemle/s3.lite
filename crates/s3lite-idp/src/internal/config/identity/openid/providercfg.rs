//! PORT OF go-src/internal/config/identity/openid/providercfg.go (161 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::internal::config;
use crate::internal::config::identity::openid::provider;
use crate::internal::pkg::net as xnet; // pkg/net

#[derive(Clone, Default)]
pub struct ProviderCfgJwks {
    pub url: Option<xnet::URL>,
}

#[derive(Clone, Default)]
pub struct ProviderCfg {
    // Used for user interface like console
    pub display_name: String,

    pub jwks: ProviderCfgJwks,
    pub url: Option<xnet::URL>,
    pub claim_prefix: String,
    pub claim_name: String,
    pub claim_userinfo: bool,
    pub redirect_uri: String,
    pub redirect_uri_dynamic: bool,
    pub discovery_doc: DiscoveryDoc,
    pub client_id: String,
    pub client_secret: String,
    pub role_policy: String,
    pub user_readable_claim: String,
    pub user_id_claim: String,

    pub role_arn: arn::ARN,
    pub provider: Option<Arc<dyn provider::Provider>>,
}

pub(crate) fn new_provider_cfg_from_config(get_cfg_val: &dyn Fn(&str) -> String) -> ProviderCfg {
    ProviderCfg {
        display_name: get_cfg_val(DISPLAY_NAME),
        claim_name: get_cfg_val(CLAIM_NAME),
        claim_userinfo: get_cfg_val(CLAIM_USERINFO) == config::ENABLE_ON,
        claim_prefix: get_cfg_val(CLAIM_PREFIX),
        redirect_uri: get_cfg_val(REDIRECT_URI),
        redirect_uri_dynamic: get_cfg_val(REDIRECT_URI_DYNAMIC) == config::ENABLE_ON,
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
    // keyCloakDiscoveryDoc - provider.DiscoveryDoc(p.DiscoveryDoc) -- struct conversion
    fn key_cloak_discovery_doc(&self) -> provider::DiscoveryDoc {
        let dd = &self.discovery_doc;
        provider::DiscoveryDoc {
            issuer: dd.issuer.clone(),
            auth_endpoint: dd.auth_endpoint.clone(),
            token_endpoint: dd.token_endpoint.clone(),
            end_session_endpoint: dd.end_session_endpoint.clone(),
            user_info_endpoint: dd.user_info_endpoint.clone(),
            revocation_endpoint: dd.revocation_endpoint.clone(),
            jwks_uri: dd.jwks_uri.clone(),
            response_types_supported: dd.response_types_supported.clone(),
            subject_types_supported: dd.subject_types_supported.clone(),
            id_token_signing_alg_values_supported: dd.id_token_signing_alg_values_supported.clone(),
            scopes_supported: dd.scopes_supported.clone(),
            token_endpoint_auth_methods: dd.token_endpoint_auth_methods.clone(),
            claims_supported: dd.claims_supported.clone(),
            code_challenge_methods_supported: dd.code_challenge_methods_supported.clone(),
        }
    }

    /// initializeProvider initializes if any additional vendor specific information
    /// was provided, initialization will return an error initial login fails.
    pub(crate) fn initialize_provider(&mut self, cfg_get: &dyn Fn(&str) -> String, transport: Option<reqwest::Client>) -> Result<()> {
        let vendor = cfg_get(VENDOR);
        if vendor == "" {
            return Ok(());
        }
        match vendor.as_str() {
            KEY_CLOAK_VENDOR => {
                let admin_url = cfg_get(KEY_CLOAK_ADMIN_URL);
                let realm = cfg_get(KEY_CLOAK_REALM);
                let dd = self.key_cloak_discovery_doc();
                self.provider = Some(provider::key_cloak(vec![
                    provider::with_admin_url(admin_url),
                    provider::with_open_id_config(dd),
                    provider::with_transport(transport),
                    provider::with_realm(realm),
                ])?);
                Ok(())
            }
            _ => Err(anyhow!("Unsupported vendor {}", KEY_CLOAK_VENDOR)),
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
    pub async fn user_info(&self, access_token: &str, transport: Option<reqwest::Client>) -> Result<serde_json::Map<String, serde_json::Value>> {
        if self.jwks.url.as_ref().is_none_or(|url| url.string() == "") {
            return Err(anyhow!("openid not configured"));
        }

        let mut req = reqwest::Request::new(reqwest::Method::POST, reqwest::Url::parse(&self.discovery_doc.user_info_endpoint)?);

        req.headers_mut().insert("Content-Type", "application/x-www-form-urlencoded".parse()?);
        if access_token != "" {
            req.headers_mut().insert("Authorization", format!("Bearer {}", access_token).parse()?);
        }

        let client = transport.unwrap_or_default();

        let response = client.execute(req).await?;

        // defer xhttp.DrainBody(resp.Body)
        if response.status() != reqwest::StatusCode::OK {
            // uncomment this for debugging when needed.
            // reqBytes, _ := httputil.DumpRequest(req, false)
            // fmt.Println(string(reqBytes))
            // respBytes, _ := httputil.DumpResponse(resp, true)
            // fmt.Println(string(respBytes))
            return Err(anyhow!("{}", response.status()));
        }

        let claims: serde_json::Map<String, serde_json::Value> = match serde_json::from_slice(&response.bytes().await?) {
            Ok(parsed_claims) => parsed_claims,
            Err(error) => {
                // uncomment this for debugging when needed.
                // reqBytes, _ := httputil.DumpRequest(req, false)
                // fmt.Println(string(reqBytes))
                // respBytes, _ := httputil.DumpResponse(resp, true)
                // fmt.Println(string(respBytes))
                return Err(error.into());
            }
        };

        Ok(claims)
    }
}
