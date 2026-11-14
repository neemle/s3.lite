//! vendor shim `azidentity` (owner: G4) -- stand-in for github.com/Azure/azure-sdk-for-go/sdk/azidentity.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// ClientSecretCredentialOptions contains optional parameters for ClientSecretCredential.
#[derive(Clone, Debug, Default)]
pub struct ClientSecretCredentialOptions {
    // AdditionallyAllowedTenants specifies additional tenants for which the credential may acquire tokens.
    pub AdditionallyAllowedTenants: Vec<String>,
    // DisableInstanceDiscovery should be set true only by applications authenticating in disconnected clouds.
    pub DisableInstanceDiscovery: bool,
    // TODO(port): azcore.ClientOptions (cloud, transport, retry, ...)
}

/// AccessToken is an access token with an expiration.
#[derive(Clone, Debug, Default)]
pub struct AccessToken {
    pub Token: String,
    pub ExpiresOn: Option<crate::domain::kernel::gotime::Time>,
}

/// TokenRequestOptions contains parameters for GetToken (policy.TokenRequestOptions).
#[derive(Clone, Debug, Default)]
pub struct TokenRequestOptions {
    pub Scopes: Vec<String>,
    pub TenantID: String,
}

/// ClientSecretCredential authenticates an application with a client secret.
#[derive(Clone, Debug, Default)]
pub struct ClientSecretCredential {
    pub tenantID: String,
    pub clientID: String,
    pub clientSecret: String,
    pub opts: ClientSecretCredentialOptions,
}

impl ClientSecretCredential {
    /// GetToken requests an access token from Microsoft Entra ID.
    pub async fn GetToken(&self, opts: TokenRequestOptions) -> Result<AccessToken> {
        // client_credentials grant against the Microsoft Entra ID token endpoint of the tenant (a per-request TenantID
        // overrides the credential tenant; AZURE_AUTHORITY_HOST selects another cloud).
        if opts.Scopes.is_empty() {
            return Err(anyhow!("azidentity: GetToken requires at least one scope"));
        }
        let tenant = if opts.TenantID.is_empty() { self.tenantID.clone() } else { opts.TenantID.clone() };
        let authority = std::env::var("AZURE_AUTHORITY_HOST").unwrap_or_else(|_| "https://login.microsoftonline.com".to_string());
        let url = format!("{}/{}/oauth2/v2.0/token", authority.trim_end_matches('/'), tenant);
        let scope = opts.Scopes.join(" ");
        let form = [("client_id", self.clientID.as_str()), ("client_secret", self.clientSecret.as_str()), ("scope", scope.as_str()), ("grant_type", "client_credentials")];
        let resp = reqwest::Client::new().post(&url).form(&form).send().await.map_err(|e| anyhow!("azidentity: {}", e))?;
        let status = resp.status();
        let body = resp.bytes().await.map_err(|e| anyhow!("azidentity: {}", e))?;
        let v: serde_json::Value = serde_json::from_slice(&body).map_err(|_| anyhow!("azidentity: unexpected response ({}): {}", status, String::from_utf8_lossy(&body)))?;
        if !status.is_success() {
            let desc = v.get("error_description").and_then(|d| d.as_str()).unwrap_or("");
            let code = v.get("error").and_then(|d| d.as_str()).unwrap_or("");
            return Err(anyhow!("ClientSecretCredential authentication failed: {} {}: {}", status, code, desc));
        }
        let token = v.get("access_token").and_then(|t| t.as_str()).ok_or_else(|| anyhow!("azidentity: no access_token in the token response"))?.to_string();
        // expires_in is a number or a numeric string
        let expiresIn = match v.get("expires_in") {
            Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0),
            Some(serde_json::Value::String(s)) => s.parse().unwrap_or(0),
            _ => 0,
        };
        Ok(AccessToken { Token: token, ExpiresOn: Some(crate::domain::kernel::gotime::Now() + chrono::Duration::seconds(expiresIn)) })
    }
}

/// NewClientSecretCredential constructs a ClientSecretCredential.
pub fn NewClientSecretCredential(tenantID: &str, clientID: &str, clientSecret: &str, options: ClientSecretCredentialOptions) -> Result<ClientSecretCredential> {
    if tenantID.is_empty() || !tenantID.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Err(anyhow!("invalid tenantID. You can locate your tenantID by following the instructions listed here: https://learn.microsoft.com/partner-center/find-ids-and-domain-names"));
    }
    if clientID.is_empty() {
        return Err(anyhow!("invalid clientID"));
    }
    if clientSecret.is_empty() {
        return Err(anyhow!("a client secret is required"));
    }
    Ok(ClientSecretCredential {
        tenantID: tenantID.to_string(),
        clientID: clientID.to_string(),
        clientSecret: clientSecret.to_string(),
        opts: options,
    })
}
