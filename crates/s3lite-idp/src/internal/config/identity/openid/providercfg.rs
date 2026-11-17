//! PORT OF go-src/internal/config/identity/openid/providercfg.go (161 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::internal::config;
use crate::internal::config::identity::openid::provider;
use crate::internal::pkg::net as xnet; // pkg/net

#[derive(Clone, Default)]
pub struct providerCfg_JWKS {
    pub URL: Option<xnet::URL>,
}

#[derive(Clone, Default)]
pub struct providerCfg {
    // Used for user interface like console
    pub DisplayName: String,

    pub JWKS: providerCfg_JWKS,
    pub URL: Option<xnet::URL>,
    pub ClaimPrefix: String,
    pub ClaimName: String,
    pub ClaimUserinfo: bool,
    pub RedirectURI: String,
    pub RedirectURIDynamic: bool,
    pub DiscoveryDoc: DiscoveryDoc,
    pub ClientID: String,
    pub ClientSecret: String,
    pub RolePolicy: String,
    pub UserReadableClaim: String,
    pub UserIDClaim: String,

    pub roleArn: arn::ARN,
    pub provider: Option<Arc<dyn provider::Provider>>,
}

pub fn newProviderCfgFromConfig(getCfgVal: &dyn Fn(&str) -> String) -> providerCfg {
    providerCfg {
        DisplayName: getCfgVal(DisplayName),
        ClaimName: getCfgVal(ClaimName),
        ClaimUserinfo: getCfgVal(ClaimUserinfo) == config::EnableOn,
        ClaimPrefix: getCfgVal(ClaimPrefix),
        RedirectURI: getCfgVal(RedirectURI),
        RedirectURIDynamic: getCfgVal(RedirectURIDynamic) == config::EnableOn,
        ClientID: getCfgVal(ClientID),
        ClientSecret: getCfgVal(ClientSecret),
        RolePolicy: getCfgVal(RolePolicy),
        UserReadableClaim: getCfgVal(UserReadableClaim),
        UserIDClaim: getCfgVal(UserIDClaim),
        ..Default::default()
    }
}

pub const keyCloakVendor: &str = "keycloak";

impl providerCfg {
    // keyCloakDiscoveryDoc - provider.DiscoveryDoc(p.DiscoveryDoc) -- struct conversion
    fn keyCloakDiscoveryDoc(&self) -> provider::DiscoveryDoc {
        let dd = &self.DiscoveryDoc;
        provider::DiscoveryDoc {
            Issuer: dd.Issuer.clone(),
            AuthEndpoint: dd.AuthEndpoint.clone(),
            TokenEndpoint: dd.TokenEndpoint.clone(),
            EndSessionEndpoint: dd.EndSessionEndpoint.clone(),
            UserInfoEndpoint: dd.UserInfoEndpoint.clone(),
            RevocationEndpoint: dd.RevocationEndpoint.clone(),
            JwksURI: dd.JwksURI.clone(),
            ResponseTypesSupported: dd.ResponseTypesSupported.clone(),
            SubjectTypesSupported: dd.SubjectTypesSupported.clone(),
            IDTokenSigningAlgValuesSupported: dd.IDTokenSigningAlgValuesSupported.clone(),
            ScopesSupported: dd.ScopesSupported.clone(),
            TokenEndpointAuthMethods: dd.TokenEndpointAuthMethods.clone(),
            ClaimsSupported: dd.ClaimsSupported.clone(),
            CodeChallengeMethodsSupported: dd.CodeChallengeMethodsSupported.clone(),
        }
    }

    /// initializeProvider initializes if any additional vendor specific information
    /// was provided, initialization will return an error initial login fails.
    pub fn initializeProvider(&mut self, cfgGet: &dyn Fn(&str) -> String, transport: Option<reqwest::Client>) -> Result<()> {
        let vendor = cfgGet(Vendor);
        if vendor == "" {
            return Ok(());
        }
        match vendor.as_str() {
            keyCloakVendor => {
                let adminURL = cfgGet(KeyCloakAdminURL);
                let realm = cfgGet(KeyCloakRealm);
                let dd = self.keyCloakDiscoveryDoc();
                self.provider = Some(provider::KeyCloak(vec![
                    provider::WithAdminURL(adminURL),
                    provider::WithOpenIDConfig(dd),
                    provider::WithTransport(transport),
                    provider::WithRealm(realm),
                ])?);
                Ok(())
            }
            _ => Err(anyhow!("Unsupported vendor {}", keyCloakVendor)),
        }
    }

    /// GetRoleArn returns the role ARN.
    pub fn GetRoleArn(&self) -> String {
        if self.RolePolicy == "" {
            return String::new();
        }
        self.roleArn.String()
    }

    /// UserInfo returns claims for authenticated user from userInfo endpoint.
    ///
    /// Some OIDC implementations such as GitLab do not support
    /// claims as part of the normal oauth2 flow, instead rely
    /// on service providers making calls to IDP to fetch additional
    /// claims available from the UserInfo endpoint
    pub async fn UserInfo(&self, accessToken: &str, transport: Option<reqwest::Client>) -> Result<serde_json::Map<String, serde_json::Value>> {
        if self.JWKS.URL.as_ref().is_none_or(|u| u.String() == "") {
            return Err(anyhow!("openid not configured"));
        }

        let mut req = reqwest::Request::new(reqwest::Method::POST, reqwest::Url::parse(&self.DiscoveryDoc.UserInfoEndpoint)?);

        req.headers_mut().insert("Content-Type", "application/x-www-form-urlencoded".parse()?);
        if accessToken != "" {
            req.headers_mut().insert("Authorization", format!("Bearer {}", accessToken).parse()?);
        }

        let client = transport.unwrap_or_default();

        let resp = client.execute(req).await?;

        // defer xhttp.DrainBody(resp.Body)
        if resp.status() != reqwest::StatusCode::OK {
            // uncomment this for debugging when needed.
            // reqBytes, _ := httputil.DumpRequest(req, false)
            // fmt.Println(string(reqBytes))
            // respBytes, _ := httputil.DumpResponse(resp, true)
            // fmt.Println(string(respBytes))
            return Err(anyhow!("{}", resp.status()));
        }

        let claims: serde_json::Map<String, serde_json::Value> = match serde_json::from_slice(&resp.bytes().await?) {
            Ok(c) => c,
            Err(err) => {
                // uncomment this for debugging when needed.
                // reqBytes, _ := httputil.DumpRequest(req, false)
                // fmt.Println(string(reqBytes))
                // respBytes, _ := httputil.DumpResponse(resp, true)
                // fmt.Println(string(respBytes))
                return Err(err.into());
            }
        };

        Ok(claims)
    }
}
