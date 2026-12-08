//! PORT OF go-src/internal/config/identity/openid/jwt.go (283 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::config::identity::openid::jwks::{CryptoPublicKey, JWKS};
use crate::internal::config::identity::openid::openid::{Config, get_default_expiration};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::arn;
use crate::internal::auth;
use crate::internal::jwt_v4 as base_claims; // github.com/golang-jwt/jwt/v4
use crate::internal::pkg::net as xnet; // pkg/net
use crate::internal::pkg::policy; // pkg/policy

#[cfg(test)]
mod key_cache_tests;

#[cfg(test)]
#[path = "jwt_tests.rs"]
mod tests;

pub struct PublicKeys {
    // Key IDs identify keys within one provider's JWKS. Clones share the same per-provider caches.
    pk_map: Arc<parking_lot::RwLock<HashMap<arn::ARN, HashMap<String, CryptoPublicKey>>>>,
}

impl Clone for PublicKeys {
    fn clone(&self) -> Self {
        PublicKeys { pk_map: self.pk_map.clone() }
    }
}

impl Default for PublicKeys {
    fn default() -> Self {
        PublicKeys { pk_map: Arc::new(parking_lot::RwLock::new(HashMap::new())) }
    }
}

impl PublicKeys {
    pub(crate) fn parse_and_add(&self, role: &arn::ARN, document: &[u8]) -> Result<()> {
        let jwk: JWKS = serde_json::from_slice(document)?;

        for key in &jwk.keys {
            let pkey = key.decode_public_key()?;
            self.add(role, &key.kid, pkey);
        }

        Ok(())
    }

    fn add(&self, role: &arn::ARN, key_id: &str, key: CryptoPublicKey) {
        let mut keys = self.pk_map.write();
        keys.entry(role.clone()).or_default().insert(key_id.to_string(), key);
    }

    /// Look up an unambiguous key ID across providers for callers that inspect the cache.
    pub fn get(&self, kid: &str) -> Option<CryptoPublicKey> {
        let keys = self.pk_map.read();
        let mut matching = keys.values().filter_map(|provider| provider.get(kid));
        let key = matching.next()?;
        matching.next().is_none().then(|| key.clone())
    }

    fn get_for_role(&self, role: &arn::ARN, kid: &str) -> Option<CryptoPublicKey> {
        self.pk_map.read().get(role).and_then(|keys| keys.get(kid)).cloned()
    }
}

impl Config {
    /// PopulatePublicKey - populates a new publickey from the JWKS URL.
    pub async fn populate_public_key(&self, arn: arn::ARN) -> Result<()> {
        // Go indexes the map and dereferences the nil result (a panic); an unknown role is an error here.
        let p_cfg = match self.arn_provider_cfgs_map.get(&arn) {
            Some(provider) => provider.clone(),
            None => return Err(anyhow!("Role {} does not exist", arn)),
        };
        let response = crate::internal::config::endpoint::send_request(self.transport.get(p_cfg.jwks_url.string())).await?;
        // defer r.closeRespFn(resp.Body)
        if response.status() != reqwest::StatusCode::OK {
            return Err(anyhow!("{}", response.status()));
        }

        let body = response.bytes().await?;
        let res = self.pub_keys.parse_and_add(&arn, &body);
        if let Some(f) = &self.close_resp_fn {
            f();
        }
        res
    }
}

/// ErrTokenExpired - error token expired
#[derive(Debug, thiserror::Error)]
#[error("token expired")]
pub struct ErrTokenExpiredT;

pub fn err_token_expired() -> Error {
    anyhow::Error::new(ErrTokenExpiredT)
}

pub fn update_claims_expiry(dsecs: &str, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
    let exp_str = claims.get("exp");
    // Go: expStr == "" (interface compared to empty string)
    if let Some(serde_json::Value::String(text)) = exp_str
        && text.is_empty() {
            return Err(err_token_expired());
        }

    // No custom duration requested, the claims can be used as is.
    if dsecs == "" {
        return Ok(());
    }

    auth::exp_to_int64(auth::ExpAny::from(exp_str.unwrap_or(&serde_json::Value::Null)))?;

    let default_expiry_duration = get_default_expiration(dsecs)?;

    // update with new expiry.
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + default_expiry_duration).timestamp()));
    Ok(())
}

pub(crate) const AUD_CLAIM: &str = "aud";
pub(crate) const AZP_CLAIM: &str = "azp";

// newJwtParser - the parser of ID tokens: RSA and ECDSA signatures only.
fn new_jwt_parser() -> base_claims::Parser {
    let mut jwt_parser = base_claims::Parser::default();
    jwt_parser.valid_methods = [
        "RS256", "RS384", "RS512",
        "ES256", "ES384", "ES512",
        "RS3256", "RS3384", "RS3512",
        "ES3256", "ES3384", "ES3512",
    ].into_iter().map(std::string::ToString::to_string).collect();
    jwt_parser
}

// checkAudience - validates that the matching clientID appears in the aud or azp claims.
fn check_audience(claims: &serde_json::Map<String, serde_json::Value>, client_id: &String) -> Result<()> {
    // REQUIRED. Audience(s) that this ID Token is intended for.
    // It MUST contain the OAuth 2.0 client_id of the Relying Party
    // as an audience value. It MAY also contain identifiers for
    // other audiences. In the general case, the aud value is an
    // array of case sensitive strings. In the common special case
    // when there is one audience, the aud value MAY be a single
    // case sensitive
    let (aud_values, ok) = policy::get_values_from_claims(claims, AUD_CLAIM);
    if !ok {
        return Err(anyhow!("STS JWT Token has `aud` claim invalid, `aud` must match configured OpenID Client ID"));
    }
    if aud_values.includes(client_id) {
        return Ok(());
    }
    // if audience claims is missing, look for "azp" claims.
    // OPTIONAL. Authorized party - the party to which the ID
    // Token was issued. If present, it MUST contain the OAuth
    // 2.0 Client ID of this party. This Claim is only needed
    // when the ID Token has a single audience value and that
    // audience is different than the authorized party. It MAY
    // be included even when the authorized party is the same
    // as the sole audience. The azp value is a case sensitive
    // string containing a StringOrURI value
    let (azp_values, ok) = policy::get_values_from_claims(claims, AZP_CLAIM);
    if !ok || !azp_values.includes(client_id) {
        return Err(anyhow!("STS JWT Token has `azp` claim invalid, `azp` must match configured OpenID Client ID"));
    }
    Ok(())
}

// LoginTokens - what a web identity login presents to be validated: the id_token, the access token (needed only when the
// claims come from the user info endpoint) and the requested duration in seconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct LoginTokens<'a> {
    pub id_token: &'a str,
    pub access_token: &'a str,
    pub duration_seconds: &'a str,
}

impl Config {
    // publicKeyOf - the JWKS key (converted to base_claims::PublicKey) the token header names with its kid.
    // The jwt_v4 verifiers take the concrete key type (Go: *rsa.PublicKey / *ecdsa.PublicKey / ed25519.PublicKey
    // behind `any`).
    fn public_key_of(&self, role: &arn::ARN, jwt_token: &base_claims::Token) -> Result<base_claims::PublicKey> {
        let kid = match jwt_token.header.get("kid").and_then(|value| value.as_str()) {
            Some(k) => k.to_string(),
            None => {
                return Err(anyhow!("Invalid kid value {}",
                    jwt_token.header.get("kid").map(std::string::ToString::to_string).unwrap_or_else(|| "<nil>".to_string())));
            }
        };
        let pubkey = self.pub_keys.get_for_role(role, &kid);
        pubkey
            .map(|k| k.to_jwt_key())
            .ok_or_else(|| anyhow!("No public key found for kid {}", kid))
    }

    /// Validate - validates the id_token.
    pub async fn ensure_valid(&self, arn: arn::ARN, tokens: LoginTokens<'_>, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
        let jwt_parser = new_jwt_parser();
        let key_func_callback = |jwt_token: &base_claims::Token| self.public_key_of(&arn, jwt_token);

        let p_cfg = match self.arn_provider_cfgs_map.get(&arn) {
            Some(provider) => provider.clone(),
            None => return Err(anyhow!("Role {} does not exist", arn)),
        };

        // mclaims := base_claims.MapClaims(claims)  (same underlying map)
        if jwt_parser.parse_with_claims(tokens.id_token, claims, key_func_callback).is_err() {
            // Re-populate the public key in-case the JWKS
            // pubkeys are refreshed
            self.populate_public_key(arn.clone()).await?;
            jwt_parser.parse_with_claims(tokens.id_token, claims, key_func_callback)?;
        }

        update_claims_expiry(tokens.duration_seconds, claims)?;

        self.update_userinfo_claims(arn.clone(), tokens.access_token, claims).await?;

        // Validate that matching clientID appears in the aud or azp claims.
        check_audience(claims, &p_cfg.client_id)
    }

    pub(crate) async fn update_userinfo_claims(&self, arn: arn::ARN, access_token: &str, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
        // If claim user info is enabled, get claims from userInfo
        // and overwrite them with the claims from JWT.
        let Some(p_cfg) = self.arn_provider_cfgs_map.get(&arn).filter(|provider| provider.claim_userinfo) else {
            return Ok(());
        };
        if access_token == "" {
            return Err(anyhow!("access_token is mandatory if user_info claim is enabled"));
        }
        let uclaims = p_cfg.user_info(access_token, &self.transport).await?;
        for (k, value) in uclaims {
            // only add to claims not update it.
            claims.entry(k).or_insert(value);
        }
        Ok(())
    }
}

/// DiscoveryDoc - the endpoints of the output of openid-configuration that are used
/// for example https://accounts.google.com/.well-known/openid-configuration
#[derive(Default, Deserialize)]
pub struct DiscoveryDoc {
    #[serde(rename = "token_endpoint", default)]
    pub token_endpoint: String,
    #[serde(rename = "userinfo_endpoint", default)]
    pub user_info_endpoint: String,
    #[serde(rename = "jwks_uri", default)]
    pub jwks_uri: String,
}

/// closeRespFn(resp.Body) -- TODO(port): body is already drained by reqwest, callback takes no args.
pub type CloseRespFn = Arc<dyn Fn() + Send + Sync>;

pub(crate) async fn parse_discovery_doc(url: &xnet::URL, transport: &reqwest::Client, close_resp_fn: Option<&CloseRespFn>) -> Result<DiscoveryDoc> {
    let response = crate::internal::config::endpoint::send_request(transport.get(url.string())).await?;
    // defer closeRespFn(resp.Body)
    if response.status() != reqwest::StatusCode::OK {
        let status = response.status();
        if let Some(f) = close_resp_fn { f(); }
        return Err(anyhow!("unexpected error returned by {} : status({})", url.string(), status));
    }
    let body = response.bytes().await?;
    if let Some(f) = close_resp_fn { f(); }
    Ok(serde_json::from_slice(&body)?)
}
