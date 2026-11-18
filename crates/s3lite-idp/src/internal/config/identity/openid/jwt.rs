//! PORT OF go-src/internal/config/identity/openid/jwt.go (283 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::internal::arn;
use crate::internal::auth;
use crate::internal::jwt_v4 as jwtgo; // github.com/golang-jwt/jwt/v4
use crate::internal::pkg::net as xnet; // pkg/net
use crate::internal::pkg::policy; // pkg/policy

pub struct PublicKeys {
    // *sync.RWMutex + map of kid to public key; shared between clones (Go map semantics)
    pub pk_map: Arc<parking_lot::RwLock<HashMap<String, CryptoPublicKey>>>,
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
    pub(crate) fn parse_and_add(&self, reader: impl std::io::Read) -> Result<()> {
        let jwk: JWKS = serde_json::from_reader(reader)?;

        for key in &jwk.keys {
            let pkey = key.decode_public_key()?;
            self.add(&key.kid, pkey);
        }

        Ok(())
    }

    pub fn add(&self, key_id: &str, key: CryptoPublicKey) {
        let mut keys = self.pk_map.write();

        keys.insert(key_id.to_string(), key);
    }

    pub fn get(&self, kid: &str) -> Option<CryptoPublicKey> {
        let keys = self.pk_map.read();
        keys.get(kid).cloned()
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
        if p_cfg.jwks.url.as_ref().is_none_or(|url| url.string() == "") {
            return Ok(());
        }

        let client = self.transport.clone();

        let response = client.get(p_cfg.jwks.url.as_ref().unwrap().string()).send().await?;
        // defer r.closeRespFn(resp.Body)
        if response.status() != reqwest::StatusCode::OK {
            return Err(anyhow!("{}", response.status()));
        }

        let body = response.bytes().await?;
        let res = self.pub_keys.parse_and_add(&body[..]);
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
    claims.insert("exp".to_string(), serde_json::json!(
        (Timestamp::now() + chrono::Duration::from_std(default_expiry_duration)?).timestamp()
    ));
    Ok(())
}

pub const AUD_CLAIM: &str = "aud";
pub(crate) const AZP_CLAIM: &str = "azp";

// newJwtParser - the parser of ID tokens: RSA and ECDSA signatures only.
fn new_jwt_parser() -> jwtgo::Parser {
    let mut jp = jwtgo::Parser::default();
    jp.valid_methods = [
        "RS256", "RS384", "RS512",
        "ES256", "ES384", "ES512",
        "RS3256", "RS3384", "RS3512",
        "ES3256", "ES3384", "ES3512",
    ].into_iter().map(std::string::ToString::to_string).collect();
    jp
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
    // publicKeyOf - the JWKS key (converted to jwtgo::PublicKey) the token header names with its kid.
    // The jwt_v4 verifiers take the concrete key type (Go: *rsa.PublicKey / *ecdsa.PublicKey / ed25519.PublicKey
    // behind `any`).
    fn public_key_of(&self, jwt_token: &jwtgo::Token) -> Result<jwtgo::PublicKey> {
        let kid = match jwt_token.header.get("kid").and_then(|value| value.as_str()) {
            Some(k) => k.to_string(),
            None => {
                return Err(anyhow!("Invalid kid value {}",
                    jwt_token.header.get("kid").map(std::string::ToString::to_string).unwrap_or_else(|| "<nil>".to_string())));
            }
        };
        let pubkey = self.pub_keys.get(&kid);
        pubkey
            .map(|k| k.to_jwt_key())
            .ok_or_else(|| anyhow!("No public key found for kid {}", kid))
    }

    /// Validate - validates the id_token.
    pub async fn ensure_valid(&self, arn: arn::ARN, tokens: LoginTokens<'_>, claims: &mut serde_json::Map<String, serde_json::Value>) -> Result<()> {
        let jp = new_jwt_parser();
        let key_func_callback = |jwt_token: &jwtgo::Token| self.public_key_of(jwt_token);

        let p_cfg = match self.arn_provider_cfgs_map.get(&arn) {
            Some(provider) => provider.clone(),
            None => return Err(anyhow!("Role {} does not exist", arn)),
        };

        // mclaims := jwtgo.MapClaims(claims)  (same underlying map)
        let jwt_token = match jp.parse_with_claims(tokens.id_token, claims, key_func_callback) {
            Ok(token) => token,
            Err(_) => {
                // Re-populate the public key in-case the JWKS
                // pubkeys are refreshed
                self.populate_public_key(arn.clone()).await?;
                jp.parse_with_claims(tokens.id_token, claims, key_func_callback)?
            }
        };

        if !jwt_token.valid {
            return Err(err_token_expired());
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
        let uclaims = p_cfg.user_info(access_token, Some(self.transport.clone())).await?;
        for (k, value) in uclaims {
            // only add to claims not update it.
            claims.entry(k).or_insert(value);
        }
        Ok(())
    }
}

/// DiscoveryDoc - parses the output from openid-configuration
/// for example https://accounts.google.com/.well-known/openid-configuration
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DiscoveryDoc {
    #[serde(rename = "issuer", default, skip_serializing_if = "String::is_empty")]
    pub issuer: String,
    #[serde(rename = "authorization_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub auth_endpoint: String,
    #[serde(rename = "token_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub token_endpoint: String,
    #[serde(rename = "end_session_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub end_session_endpoint: String,
    #[serde(rename = "userinfo_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub user_info_endpoint: String,
    #[serde(rename = "revocation_endpoint", default, skip_serializing_if = "String::is_empty")]
    pub revocation_endpoint: String,
    #[serde(rename = "jwks_uri", default, skip_serializing_if = "String::is_empty")]
    pub jwks_uri: String,
    #[serde(rename = "response_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub response_types_supported: Vec<String>,
    #[serde(rename = "subject_types_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub subject_types_supported: Vec<String>,
    #[serde(rename = "id_token_signing_alg_values_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub id_token_signing_alg_values_supported: Vec<String>,
    #[serde(rename = "scopes_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub scopes_supported: Vec<String>,
    #[serde(rename = "token_endpoint_auth_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub token_endpoint_auth_methods: Vec<String>,
    #[serde(rename = "claims_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub claims_supported: Vec<String>,
    #[serde(rename = "code_challenge_methods_supported", default, skip_serializing_if = "Vec::is_empty")]
    pub code_challenge_methods_supported: Vec<String>,
}

/// closeRespFn(resp.Body) -- TODO(port): body is already drained by reqwest, callback takes no args.
pub type CloseRespFn = Arc<dyn Fn() + Send + Sync>;

pub(crate) async fn parse_discovery_doc(url: &xnet::URL, transport: Option<reqwest::Client>, close_resp_fn: Option<CloseRespFn>) -> Result<DiscoveryDoc> {
    let req = reqwest::Request::new(reqwest::Method::GET, reqwest::Url::parse(&url.string())?);
    // http.Client{Transport: transport}; nil transport => http.DefaultTransport
    let clnt = transport.unwrap_or_default();
    let response = clnt.execute(req).await?;
    // defer closeRespFn(resp.Body)
    if response.status() != reqwest::StatusCode::OK {
        let status = response.status();
        if let Some(f) = &close_resp_fn { f(); }
        return Err(anyhow!("unexpected error returned by {} : status({})", url.string(), status));
    }
    let body = response.bytes().await?;
    if let Some(f) = &close_resp_fn { f(); }
    Ok(serde_json::from_slice(&body)?)
}
