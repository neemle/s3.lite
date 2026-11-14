//! PORT OF go-src/internal/config/identity/openid/jwt.go (283 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::internal::auth;
use crate::internal::jwt_v4 as jwtgo; // github.com/golang-jwt/jwt/v4
use crate::internal::pkg::net as xnet; // github.com/pgsty/silo-pkg/v3/net
use crate::internal::pkg::policy; // github.com/pgsty/silo-pkg/v3/policy

pub struct publicKeys {
    // *sync.RWMutex + map of kid to public key; shared between clones (Go map semantics)
    pub pkMap: Arc<parking_lot::RwLock<HashMap<String, crypto_PublicKey>>>,
}

impl Clone for publicKeys {
    fn clone(&self) -> Self {
        publicKeys { pkMap: self.pkMap.clone() }
    }
}

impl Default for publicKeys {
    fn default() -> Self {
        publicKeys { pkMap: Arc::new(parking_lot::RwLock::new(HashMap::new())) }
    }
}

impl publicKeys {
    pub fn parseAndAdd(&self, b: impl std::io::Read) -> Result<()> {
        let jwk: JWKS = serde_json::from_reader(b)?;

        for key in &jwk.Keys {
            let pkey = key.DecodePublicKey()?;
            self.add(&key.Kid, pkey);
        }

        Ok(())
    }

    pub fn add(&self, keyID: &str, key: crypto_PublicKey) {
        let mut g = self.pkMap.write();

        g.insert(keyID.to_string(), key);
    }

    pub fn get(&self, kid: &str) -> Option<crypto_PublicKey> {
        let g = self.pkMap.read();
        g.get(kid).cloned()
    }
}

impl Config {
    /// PopulatePublicKey - populates a new publickey from the JWKS URL.
    pub async fn PopulatePublicKey(&self, arn: arn::ARN) -> Result<()> {
        let pCfg = self.arnProviderCfgsMap.get(&arn).cloned().unwrap();
        if pCfg.JWKS.URL.is_none() || pCfg.JWKS.URL.as_ref().unwrap().String() == "" {
            return Ok(());
        }

        let client = self.transport.clone();

        let resp = client.get(pCfg.JWKS.URL.as_ref().unwrap().String()).send().await?;
        // defer r.closeRespFn(resp.Body)
        if resp.status() != reqwest::StatusCode::OK {
            return Err(anyhow!("{}", resp.status()));
        }

        let body = resp.bytes().await?;
        let res = self.pubKeys.parseAndAdd(&body[..]);
        if let Some(f) = &self.closeRespFn {
            f();
        }
        res
    }
}

/// ErrTokenExpired - error token expired
#[derive(Debug, thiserror::Error)]
#[error("token expired")]
pub struct ErrTokenExpiredT;

pub fn ErrTokenExpired() -> Error {
    anyhow::Error::new(ErrTokenExpiredT)
}

pub fn updateClaimsExpiry(dsecs: &str, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
    let expStr = claims.get("exp");
    // Go: expStr == "" (interface compared to empty string)
    if let Some(serde_json::Value::String(s)) = expStr {
        if s.is_empty() {
            return Err(ErrTokenExpired());
        }
    }

    // No custom duration requested, the claims can be used as is.
    if dsecs == "" {
        return Ok(());
    }

    auth::ExpToInt64(auth::ExpAny::from(expStr.unwrap_or(&serde_json::Value::Null)))?;

    let defaultExpiryDuration = GetDefaultExpiration(dsecs)?;

    // update with new expiry.
    claims.insert("exp".to_string(), serde_json::json!(
        (chrono::Utc::now() + chrono::Duration::from_std(defaultExpiryDuration)?).timestamp()
    ));
    Ok(())
}

pub const audClaim: &str = "aud";
pub const azpClaim: &str = "azp";

impl Config {
    /// Validate - validates the id_token.
    pub async fn Validate(&self, arn: arn::ARN, token: &str, accessToken: &str, dsecs: &str, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
        let mut jp = jwtgo::Parser::default();
        jp.ValidMethods = vec![
            "RS256", "RS384", "RS512",
            "ES256", "ES384", "ES512",
            "RS3256", "RS3384", "RS3512",
            "ES3256", "ES3384", "ES3512",
        ].into_iter().map(|s| s.to_string()).collect();

        // The jwt_v4 verifiers take the concrete key type (Go: *rsa.PublicKey behind `any`): JWKS keys are converted here.
        let keyFuncCallback = |jwtToken: &jwtgo::Token| -> Result<rsa::RsaPublicKey> {
            let kid = match jwtToken.Header.get("kid").and_then(|v| v.as_str()) {
                Some(k) => k.to_string(),
                None => {
                    return Err(anyhow!("Invalid kid value {}",
                        jwtToken.Header.get("kid").map(|v| v.to_string()).unwrap_or("<nil>".to_string())));
                }
            };
            let pubkey = self.pubKeys.get(&kid);
            match pubkey {
                None => Err(anyhow!("No public key found for kid {}", kid)),
                Some(crypto_PublicKey::Rsa { N, E }) => {
                    let n = rsa::BigUint::from_bytes_be(&N.to_bytes_be());
                    let e = rsa::BigUint::from(E as u64);
                    rsa::RsaPublicKey::new(n, e).map_err(|_| anyhow!("key is invalid"))
                }
                // TODO(port): ECDSA / EdDSA verification is not implemented by jwt_v4 yet (see SigningMethodECDSA::Verify).
                Some(_) => Err(anyhow!("key is of invalid type")),
            }
        };

        let pCfg = match self.arnProviderCfgsMap.get(&arn) {
            Some(p) => p.clone(),
            None => return Err(anyhow!("Role {} does not exist", arn)),
        };

        // mclaims := jwtgo.MapClaims(claims)  (same underlying map)
        let mut jwtToken = match jp.ParseWithClaims(token, claims, &keyFuncCallback) {
            Ok(t) => t,
            Err(_) => {
                // Re-populate the public key in-case the JWKS
                // pubkeys are refreshed
                self.PopulatePublicKey(arn.clone()).await?;
                jp.ParseWithClaims(token, claims, &keyFuncCallback)?
            }
        };

        if !jwtToken.Valid {
            return Err(ErrTokenExpired());
        }

        updateClaimsExpiry(dsecs, claims)?;

        self.updateUserinfoClaims(arn.clone(), accessToken, claims).await?;

        // Validate that matching clientID appears in the aud or azp claims.

        // REQUIRED. Audience(s) that this ID Token is intended for.
        // It MUST contain the OAuth 2.0 client_id of the Relying Party
        // as an audience value. It MAY also contain identifiers for
        // other audiences. In the general case, the aud value is an
        // array of case sensitive strings. In the common special case
        // when there is one audience, the aud value MAY be a single
        // case sensitive
        let (audValues, ok) = policy::GetValuesFromClaims(claims, audClaim);
        if !ok {
            return Err(anyhow!("STS JWT Token has `aud` claim invalid, `aud` must match configured OpenID Client ID"));
        }
        if !audValues.Contains(&pCfg.ClientID) {
            // if audience claims is missing, look for "azp" claims.
            // OPTIONAL. Authorized party - the party to which the ID
            // Token was issued. If present, it MUST contain the OAuth
            // 2.0 Client ID of this party. This Claim is only needed
            // when the ID Token has a single audience value and that
            // audience is different than the authorized party. It MAY
            // be included even when the authorized party is the same
            // as the sole audience. The azp value is a case sensitive
            // string containing a StringOrURI value
            let (azpValues, ok) = policy::GetValuesFromClaims(claims, azpClaim);
            if !ok {
                return Err(anyhow!("STS JWT Token has `azp` claim invalid, `azp` must match configured OpenID Client ID"));
            }
            if !azpValues.Contains(&pCfg.ClientID) {
                return Err(anyhow!("STS JWT Token has `azp` claim invalid, `azp` must match configured OpenID Client ID"));
            }
        }

        Ok(())
    }

    pub async fn updateUserinfoClaims(&self, arn: arn::ARN, accessToken: &str, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
        let pCfg = self.arnProviderCfgsMap.get(&arn);
        // If claim user info is enabled, get claims from userInfo
        // and overwrite them with the claims from JWT.
        if let Some(pCfg) = pCfg {
            if pCfg.ClaimUserinfo {
                if accessToken == "" {
                    return Err(anyhow!("access_token is mandatory if user_info claim is enabled"));
                }
                let uclaims = pCfg.UserInfo(accessToken, Some(self.transport.clone())).await?;
                for (k, v) in uclaims {
                    if !claims.contains_key(&k) {
                        // only add to claims not update it.
                        claims.insert(k, v);
                    }
                }
            }
        }
        Ok(())
    }
}

/// DiscoveryDoc - parses the output from openid-configuration
/// for example https://accounts.google.com/.well-known/openid-configuration
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiscoveryDoc {
    #[serde(rename = "issuer", default, skip_serializing_if = "String::is_empty")]
    pub Issuer: String,
    #[serde(rename = "authorization_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub AuthEndpoint: String,
    #[serde(rename = "token_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub TokenEndpoint: String,
    #[serde(rename = "end_session_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub EndSessionEndpoint: String,
    #[serde(rename = "userinfo_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub UserInfoEndpoint: String,
    #[serde(rename = "revocation_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub RevocationEndpoint: String,
    #[serde(rename = "jwks_uri", default, skip_serializing_if = "String::is_empty")]
    pub JwksURI: String,
    #[serde(rename = "response_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ResponseTypesSupported: Vec<String>,
    #[serde(rename = "subject_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub SubjectTypesSupported: Vec<String>,
    #[serde(rename = "id_token_signing_alg_values_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub IDTokenSigningAlgValuesSupported: Vec<String>,
    #[serde(rename = "scopes_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ScopesSupported: Vec<String>,
    #[serde(rename = "token_endpoint_auth_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub TokenEndpointAuthMethods: Vec<String>,
    #[serde(rename = "claims_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub ClaimsSupported: Vec<String>,
    #[serde(rename = "code_challenge_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub CodeChallengeMethodsSupported: Vec<String>,
}

/// closeRespFn(resp.Body) -- TODO(port): body is already drained by reqwest, callback takes no args.
pub type CloseRespFn = Arc<dyn Fn() + Send + Sync>;

pub async fn parseDiscoveryDoc(u: &xnet::URL, transport: Option<reqwest::Client>, closeRespFn: Option<CloseRespFn>) -> Result<DiscoveryDoc> {
    let mut d = DiscoveryDoc::default();
    let req = reqwest::Request::new(reqwest::Method::GET, reqwest::Url::parse(&u.String())?);
    // http.Client{Transport: transport}; nil transport => http.DefaultTransport
    let clnt = transport.unwrap_or_default();
    let resp = clnt.execute(req).await?;
    // defer closeRespFn(resp.Body)
    if resp.status() != reqwest::StatusCode::OK {
        let status = resp.status();
        if let Some(f) = &closeRespFn { f(); }
        return Err(anyhow!("unexpected error returned by {} : status({})", u.String(), status));
    }
    let body = resp.bytes().await?;
    if let Some(f) = &closeRespFn { f(); }
    d = serde_json::from_slice(&body)?;
    Ok(d)
}
