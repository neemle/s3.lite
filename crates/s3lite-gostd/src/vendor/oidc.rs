//! vendor shim `oidc` (owner: G2) -- stand-in for `github.com/coreos/go-oidc/v3/oidc`.
//! Discovery (NewProvider) and ID token verification (JWKS fetch + JWS check via `jsonwebtoken`, claim checks, at_hash) are real.
//! ES512 is not verifiable (jsonwebtoken has no P-521 support); such tokens fail with an unsupported-algorithm error.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashMap as StdHashMap;
use std::sync::Arc;

use super::context::Context;

/// ScopeOpenID is the mandatory scope for all OpenID Connect OAuth2 requests.
pub const ScopeOpenID: &str = "openid";

/// ScopeOfflineAccess is an optional scope defined by OpenID Connect for requesting access to the end user's
/// information while they are offline.
pub const ScopeOfflineAccess: &str = "offline_access";

/// ClientContext returns a new Context that carries the provided HTTP client (no-op placeholder: the client is
/// not threaded through Context in this port).
pub fn ClientContext(ctx: &Context, client: reqwest::Client) -> Context {
    // TODO(port): thread the HTTP client through the context.
    ctx.clone()
}

/// ProviderConfig allows creating providers when discovery isn't supported.
#[derive(Debug, Clone, Default)]
pub struct ProviderConfig {
    /// IssuerURL is the identity of the provider, and the string it uses to sign ID tokens with.
    pub IssuerURL: String,
    /// AuthURL is the endpoint used by the provider to support the OAuth 2.0 authorization endpoint.
    pub AuthURL: String,
    /// TokenURL is the endpoint used by the provider to support the OAuth 2.0 token endpoint.
    pub TokenURL: String,
    /// DeviceAuthURL is the endpoint used by the provider to support the OAuth 2.0 device authorization endpoint.
    pub DeviceAuthURL: String,
    /// UserInfoURL is the endpoint used by the provider to support the OpenID Connect UserInfo flow.
    pub UserInfoURL: String,
    /// JWKSURL is the endpoint used by the provider to advertise public keys to verify issued ID tokens.
    pub JWKSURL: String,
    /// Algorithms, if provided, indicate a list of JWT algorithms allowed to sign ID tokens.
    pub Algorithms: Vec<String>,
}

impl ProviderConfig {
    /// NewProvider initializes a provider from a set of endpoints, rather than through discovery.
    pub fn NewProvider(&self, ctx: &Context) -> Provider {
        Provider {
            issuer: self.IssuerURL.clone(),
            authURL: self.AuthURL.clone(),
            tokenURL: self.TokenURL.clone(),
            deviceAuthURL: self.DeviceAuthURL.clone(),
            userInfoURL: self.UserInfoURL.clone(),
            jwksURL: self.JWKSURL.clone(),
            algorithms: self.Algorithms.clone(),
            rawClaims: Vec::new(),
        }
    }
}

/// Provider represents an OpenID Connect server's configuration.
#[derive(Debug, Clone, Default)]
pub struct Provider {
    issuer: String,
    authURL: String,
    tokenURL: String,
    deviceAuthURL: String,
    userInfoURL: String,
    jwksURL: String,
    algorithms: Vec<String>,
    /// Raw claims returned by the server.
    rawClaims: Vec<u8>,
}

#[derive(serde::Deserialize, Default)]
struct providerJSON {
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    authorization_endpoint: String,
    #[serde(default)]
    token_endpoint: String,
    #[serde(default)]
    device_authorization_endpoint: String,
    #[serde(default)]
    jwks_uri: String,
    #[serde(default)]
    userinfo_endpoint: String,
    #[serde(default)]
    id_token_signing_alg_values_supported: Vec<String>,
}

/// supportedAlgorithms is the set of JWS algorithms go-oidc accepts by default.
const supportedAlgorithms: &[&str] = &["RS256", "RS384", "RS512", "ES256", "ES384", "ES512", "PS256", "PS384", "PS512", "EdDSA"];

/// NewProvider uses the OpenID Connect discovery mechanism to construct a Provider. The issuer is the URL
/// identifier for the service.
pub async fn NewProvider(ctx: &Context, issuer: &str) -> Result<Provider> {
    let wellKnown = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
    let client = reqwest::Client::new();
    let resp = client.get(&wellKnown).send().await.map_err(|e| anyhow!("{}", e))?;
    let status = resp.status();
    let body = resp.bytes().await.map_err(|e| anyhow!("unable to read response body: {}", e))?;
    if !status.is_success() {
        return Err(anyhow!("{}: {}", status, String::from_utf8_lossy(&body)));
    }
    let p: providerJSON = serde_json::from_slice(&body).map_err(|e| anyhow!("oidc: failed to decode provider discovery object: {}", e))?;

    // Per OpenID Connect Discovery 1.0 section 4.3, the issuer in the document must match the one used to fetch it.
    if p.issuer != issuer {
        return Err(anyhow!("oidc: issuer did not match the issuer returned by provider, expected \"{}\" got \"{}\"", issuer, p.issuer));
    }
    let algs: Vec<String> = p.id_token_signing_alg_values_supported.iter().filter(|a| supportedAlgorithms.contains(&a.as_str())).cloned().collect();
    Ok(Provider {
        issuer: p.issuer,
        authURL: p.authorization_endpoint,
        tokenURL: p.token_endpoint,
        deviceAuthURL: p.device_authorization_endpoint,
        userInfoURL: p.userinfo_endpoint,
        jwksURL: p.jwks_uri,
        algorithms: algs,
        rawClaims: body.to_vec(),
    })
}

impl Provider {
    /// Endpoint returns the OAuth2 auth and token endpoints for the given provider.
    pub fn Endpoint(&self) -> super::oauth2::Endpoint {
        super::oauth2::Endpoint {
            AuthURL: self.authURL.clone(),
            TokenURL: self.tokenURL.clone(),
            DeviceAuthURL: self.deviceAuthURL.clone(),
            ..Default::default()
        }
    }

    /// Issuer returns the identity of the provider.
    pub fn Issuer(&self) -> String {
        self.issuer.clone()
    }

    /// UserInfoEndpoint returns the OpenID Connect userinfo endpoint for the given provider.
    pub fn UserInfoEndpoint(&self) -> String {
        self.userInfoURL.clone()
    }

    /// Claims unmarshals raw fields returned by the server during discovery.
    pub fn Claims<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        if self.rawClaims.is_empty() {
            return Err(anyhow!("oidc: claims not set"));
        }
        Ok(serde_json::from_slice(&self.rawClaims)?)
    }

    /// Verifier returns an IDTokenVerifier that uses the provider's key set to verify JWTs.
    pub fn Verifier(&self, config: &Config) -> IDTokenVerifier {
        let mut config = config.clone();
        if config.SupportedSigningAlgs.is_empty() && !self.algorithms.is_empty() {
            config.SupportedSigningAlgs = self.algorithms.clone();
        }
        IDTokenVerifier { issuer: self.issuer.clone(), jwksURL: self.jwksURL.clone(), config, keys: Default::default() }
    }

    /// UserInfo uses the token source to query the provider's user info endpoint.
    pub async fn UserInfo(&self, ctx: &Context, accessToken: &str) -> Result<UserInfo> {
        if self.userInfoURL.is_empty() {
            return Err(anyhow!("oidc: user info endpoint is not supported by this provider"));
        }
        let resp = reqwest::Client::new().get(&self.userInfoURL).bearer_auth(accessToken).send().await?;
        let status = resp.status();
        let body = resp.bytes().await?;
        if !status.is_success() {
            return Err(anyhow!("{}: {}", status, String::from_utf8_lossy(&body)));
        }
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        Ok(UserInfo {
            Subject: s("sub"),
            Profile: s("profile"),
            Email: s("email"),
            EmailVerified: v.get("email_verified").and_then(|x| x.as_bool()).unwrap_or(false),
            claims: body.to_vec(),
        })
    }
}

/// UserInfo represents the OpenID Connect userinfo claims.
#[derive(Debug, Clone, Default)]
pub struct UserInfo {
    pub Subject: String,
    pub Profile: String,
    pub Email: String,
    pub EmailVerified: bool,
    claims: Vec<u8>,
}

impl UserInfo {
    /// Claims unmarshals the raw JSON object claims into v.
    pub fn Claims<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_slice(&self.claims)?)
    }
}

/// Config is the configuration for an IDTokenVerifier.
#[derive(Clone, Default)]
pub struct Config {
    /// Expected audience of the token. For a majority of the cases this is expected to be the ID of the client that
    /// initialized the login flow.
    pub ClientID: String,
    /// If specified, only this set of algorithms may be used to sign the JWT.
    pub SupportedSigningAlgs: Vec<String>,
    /// If true, no ClientID check is performed.
    pub SkipClientIDCheck: bool,
    /// If true, token expiry is not checked.
    pub SkipExpiryCheck: bool,
    /// SkipIssuerCheck is intended for specialized cases where the the caller wishes to defer issuer validation.
    pub SkipIssuerCheck: bool,
    /// Time function to check Token expiry. Defaults to time.Now.
    pub Now: Option<Arc<dyn Fn() -> crate::domain::kernel::gotime::Time + Send + Sync>>,
    /// InsecureSkipSignatureCheck causes this package to skip JWT signature validation.
    pub InsecureSkipSignatureCheck: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("ClientID", &self.ClientID)
            .field("SupportedSigningAlgs", &self.SupportedSigningAlgs)
            .field("SkipClientIDCheck", &self.SkipClientIDCheck)
            .field("SkipExpiryCheck", &self.SkipExpiryCheck)
            .field("SkipIssuerCheck", &self.SkipIssuerCheck)
            .field("Now", &self.Now.as_ref().map(|_| "<fn>"))
            .field("InsecureSkipSignatureCheck", &self.InsecureSkipSignatureCheck)
            .finish()
    }
}

/// IDTokenVerifier provides verification for ID Tokens.
#[derive(Debug, Clone)]
pub struct IDTokenVerifier {
    issuer: String,
    jwksURL: String,
    config: Config,
    keys: Arc<parking_lot::Mutex<Option<jsonwebtoken::jwk::JwkSet>>>,
}

// jwtAlgorithm - the JOSE "alg" name as a jsonwebtoken Algorithm (ES512 has no implementation in jsonwebtoken).
fn jwtAlgorithm(alg: &str) -> Result<jsonwebtoken::Algorithm> {
    use jsonwebtoken::Algorithm as A;
    Ok(match alg {
        "RS256" => A::RS256,
        "RS384" => A::RS384,
        "RS512" => A::RS512,
        "ES256" => A::ES256,
        "ES384" => A::ES384,
        "PS256" => A::PS256,
        "PS384" => A::PS384,
        "PS512" => A::PS512,
        "EdDSA" => A::EdDSA,
        other => return Err(anyhow!("oidc: id token signed with unsupported algorithm: {:?}", other)),
    })
}

impl IDTokenVerifier {
    // fetchKeys - GET the JWKS document (go-oidc RemoteKeySet.updateKeys).
    async fn fetchKeys(&self) -> Result<jsonwebtoken::jwk::JwkSet> {
        if self.jwksURL.is_empty() {
            return Err(anyhow!("oidc: provider has no jwks_uri"));
        }
        let resp = reqwest::Client::new().get(&self.jwksURL).send().await.map_err(|e| anyhow!("fetching keys {}", e))?;
        let status = resp.status();
        let body = resp.bytes().await.map_err(|e| anyhow!("unable to read response body: {}", e))?;
        if !status.is_success() {
            return Err(anyhow!("unable to fetch keys {}: {}", status, String::from_utf8_lossy(&body)));
        }
        let set: jsonwebtoken::jwk::JwkSet = serde_json::from_slice(&body).map_err(|e| anyhow!("failed to decode keys: {}", e))?;
        *self.keys.lock() = Some(set.clone());
        Ok(set)
    }

    // verifySignature - verifies the compact JWS with the key set (cached; re-fetched once if no key matches).
    async fn verifySignature(&self, rawIDToken: &str, header: &jsonwebtoken::Header, alg: jsonwebtoken::Algorithm) -> Result<()> {
        let mut validation = jsonwebtoken::Validation::new(alg);
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = false;
        validation.required_spec_claims.clear();
        let cached = self.keys.lock().clone();
        let mut refetched = cached.is_none();
        let mut set = match cached {
            Some(s) => s,
            None => self.fetchKeys().await?,
        };
        loop {
            let mut tried = false;
            for jwk in &set.keys {
                if let (Some(kid), Some(k)) = (&header.kid, &jwk.common.key_id) {
                    if kid != k {
                        continue;
                    }
                }
                let key = match jsonwebtoken::DecodingKey::from_jwk(jwk) {
                    Ok(k) => k,
                    Err(_) => continue,
                };
                tried = true;
                if jsonwebtoken::decode::<serde_json::Value>(rawIDToken, &key, &validation).is_ok() {
                    return Ok(());
                }
            }
            if refetched {
                return Err(if tried { anyhow!("failed to verify signature: signature mismatch") } else { anyhow!("failed to verify signature: no matching key in the JWKS") });
            }
            // key rotation: refresh the key set once
            refetched = true;
            set = self.fetchKeys().await?;
        }
    }

    /// Verify parses a raw ID Token, verifies it's been signed by the provider, performs any additional checks
    /// depending on the Config, and returns the payload.
    pub async fn Verify(&self, ctx: &Context, rawIDToken: &str) -> Result<IDToken> {
        use base64::Engine;
        let parts: Vec<&str> = rawIDToken.split('.').collect();
        if parts.len() < 2 {
            return Err(anyhow!("oidc: malformed jwt, expected 3 parts got {}", parts.len()));
        }
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let payload = b64.decode(parts[1].trim_end_matches('=')).map_err(|e| anyhow!("oidc: malformed jwt payload: {}", e))?;
        #[derive(serde::Deserialize, Default)]
        struct claimSet {
            #[serde(default)]
            iss: String,
            #[serde(default)]
            sub: String,
            #[serde(default)]
            aud: serde_json::Value,
            #[serde(default)]
            exp: Option<f64>,
            #[serde(default)]
            iat: Option<f64>,
            #[serde(default)]
            nonce: String,
            #[serde(default)]
            at_hash: String,
        }
        let c: claimSet = serde_json::from_slice(&payload).map_err(|e| anyhow!("oidc: failed to unmarshal claims: {}", e))?;
        let audience: Vec<String> = match &c.aud {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
            _ => Vec::new(),
        };
        let at = |t: Option<f64>| t.and_then(|t| crate::domain::kernel::gotime::Time::from_unix(t as i64, 0));
        let token = IDToken {
            Issuer: c.iss.clone(),
            Audience: audience.clone(),
            Subject: c.sub.clone(),
            Expiry: at(c.exp),
            IssuedAt: at(c.iat),
            Nonce: c.nonce.clone(),
            AccessTokenHash: c.at_hash.clone(),
            claims: payload,
            sigAlgorithm: String::new(),
        };

        // Throw out tokens with invalid claims before trying to verify the token.
        if !self.config.SkipIssuerCheck && c.iss != self.issuer {
            return Err(anyhow!("oidc: id token issued by a different provider, expected \"{}\" got \"{}\"", self.issuer, c.iss));
        }
        if !self.config.SkipClientIDCheck {
            if self.config.ClientID.is_empty() {
                return Err(anyhow!("oidc: invalid configuration, clientID must be provided or SkipClientIDCheck must be set"));
            }
            if !audience.iter().any(|a| a == &self.config.ClientID) {
                return Err(anyhow!("oidc: expected audience \"{}\" got {:?}", self.config.ClientID, audience));
            }
        }
        if !self.config.SkipExpiryCheck {
            let now = match &self.config.Now {
                Some(f) => f(),
                None => crate::domain::kernel::gotime::Now(),
            };
            match token.Expiry {
                Some(exp) if exp < now => return Err(anyhow!("oidc: token is expired (Token Expiry: {})", exp)),
                None => return Err(anyhow!("oidc: token has no expiry claim")),
                _ => {}
            }
        }

        let header = jsonwebtoken::decode_header(rawIDToken).map_err(|e| anyhow!("oidc: malformed jwt: {}", e))?;
        let algName = match header.alg {
            jsonwebtoken::Algorithm::EdDSA => "EdDSA".to_string(),
            a => format!("{:?}", a),
        };
        let allowed: Vec<String> = if self.config.SupportedSigningAlgs.is_empty() { vec!["RS256".to_string()] } else { self.config.SupportedSigningAlgs.clone() };
        if !self.config.InsecureSkipSignatureCheck {
            if !allowed.iter().any(|a| a == &algName) {
                return Err(anyhow!("oidc: id token signed with unsupported algorithm, expected {:?} got {:?}", allowed, algName));
            }
            let alg = jwtAlgorithm(&algName)?;
            self.verifySignature(rawIDToken, &header, alg).await?;
        }
        Ok(IDToken { sigAlgorithm: algName, ..token })
    }
}

/// IDToken is an OpenID Connect extension that provides a predictable representation of an authorization event.
#[derive(Debug, Clone, Default)]
pub struct IDToken {
    /// The URL of the server which issued this token.
    pub Issuer: String,
    /// The client ID, or set of client IDs, that this token is issued for.
    pub Audience: Vec<String>,
    /// A unique string which identifies the end user.
    pub Subject: String,
    /// Expiry of the token.
    pub Expiry: Option<crate::domain::kernel::gotime::Time>,
    /// When the token was issued by the provider.
    pub IssuedAt: Option<crate::domain::kernel::gotime::Time>,
    /// Initial nonce provided during the authentication redirect.
    pub Nonce: String,
    /// at_hash claim, if set in the ID token.
    pub AccessTokenHash: String,
    claims: Vec<u8>,
    sigAlgorithm: String,
}

impl IDToken {
    /// Claims unmarshals the raw JSON payload of the ID Token into v.
    pub fn Claims<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        if self.claims.is_empty() {
            return Err(anyhow!("oidc: claims not set"));
        }
        Ok(serde_json::from_slice(&self.claims)?)
    }

    /// VerifyAccessToken verifies that the hash of the access token that corresponds to the iD token matches the
    /// hash in the id token.
    pub fn VerifyAccessToken(&self, accessToken: &str) -> Result<()> {
        use base64::Engine;
        use sha2::Digest;
        if self.AccessTokenHash.is_empty() {
            return Err(anyhow!("id token did not have an access token hash"));
        }
        // the hash function is the one of the signing algorithm: ?S256 / ?S384 / ?S512, EdDSA -> SHA-512
        let digest: Vec<u8> = match self.sigAlgorithm.as_str() {
            "RS256" | "ES256" | "PS256" => sha2::Sha256::digest(accessToken.as_bytes()).to_vec(),
            "RS384" | "ES384" | "PS384" => sha2::Sha384::digest(accessToken.as_bytes()).to_vec(),
            "RS512" | "ES512" | "PS512" | "EdDSA" => sha2::Sha512::digest(accessToken.as_bytes()).to_vec(),
            other => return Err(anyhow!("oidc: unsupported signing algorithm {:?}", other)),
        };
        let actual = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&digest[..digest.len() / 2]);
        if actual != self.AccessTokenHash {
            return Err(anyhow!("access token hash does not match value in ID token"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    const testSeed: [u8; 32] = [7u8; 32];

    // Ed25519 PKCS#8 DER = fixed prefix + 32 byte seed.
    fn encodingKey(seed: &[u8; 32]) -> jsonwebtoken::EncodingKey {
        let mut der = hex::decode("302e020100300506032b657004220420").unwrap();
        der.extend_from_slice(seed);
        jsonwebtoken::EncodingKey::from_ed_der(&der)
    }

    fn token(claims: serde_json::Value, seed: &[u8; 32]) -> String {
        let mut h = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::EdDSA);
        h.kid = Some("k1".to_string());
        jsonwebtoken::encode(&h, &claims, &encodingKey(seed)).unwrap()
    }

    fn verifier(jwksURL: &str, clientID: &str) -> IDTokenVerifier {
        IDTokenVerifier {
            issuer: "https://issuer.example".to_string(),
            jwksURL: jwksURL.to_string(),
            config: Config { ClientID: clientID.to_string(), SupportedSigningAlgs: vec!["EdDSA".to_string()], ..Default::default() },
            keys: Default::default(),
        }
    }

    // A tiny HTTP server that serves the JWKS document of the Ed25519 test key.
    fn jwksServer() -> String {
        use std::io::{Read, Write};
        let x = ed25519_dalek::SigningKey::from_bytes(&testSeed).verifying_key().to_bytes();
        let doc = format!(
            r#"{{"keys":[{{"kty":"OKP","crv":"Ed25519","kid":"k1","alg":"EdDSA","use":"sig","x":"{}"}}]}}"#,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(x)
        );
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = match s {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let mut b = [0u8; 2048];
                let _ = s.read(&mut b);
                let _ = s.write_all(format!("HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}
Connection: close

{}", doc.len(), doc).as_bytes());
            }
        });
        format!("http://127.0.0.1:{}/jwks", port)
    }

    #[tokio::test]
    async fn verifyEdDSAWithJWKS() {
        use sha2::Digest;
        let url = jwksServer();
        let exp = (crate::domain::kernel::gotime::Now().timestamp() + 3600) as u64;
        // EdDSA tokens use SHA-512 for at_hash: base64url(left half of the digest)
        let d = sha2::Sha512::digest(b"tok");
        let atHash = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&d[..32]);
        let raw = token(serde_json::json!({"iss": "https://issuer.example", "aud": ["cid"], "sub": "u1", "exp": exp, "nonce": "n", "at_hash": atHash}), &testSeed);
        let t = verifier(&url, "cid").Verify(&Context::Background(), &raw).await.unwrap();
        assert_eq!((t.Subject.as_str(), t.Nonce.as_str(), t.Audience.len()), ("u1", "n", 1));
        assert!(t.VerifyAccessToken("tok").is_ok());
        assert!(t.VerifyAccessToken("other").is_err());

        // wrong audience / signed by another key / expired / disallowed algorithm
        assert!(verifier(&url, "other").Verify(&Context::Background(), &raw).await.is_err());
        let forged = token(serde_json::json!({"iss": "https://issuer.example", "aud": "cid", "exp": exp}), &[9u8; 32]);
        let e = verifier(&url, "cid").Verify(&Context::Background(), &forged).await.unwrap_err();
        assert!(e.to_string().contains("signature"), "{}", e);
        let old = token(serde_json::json!({"iss": "https://issuer.example", "aud": "cid", "exp": 1000}), &testSeed);
        assert!(verifier(&url, "cid").Verify(&Context::Background(), &old).await.unwrap_err().to_string().contains("expired"));
        let mut v = verifier(&url, "cid");
        v.config.SupportedSigningAlgs = vec!["RS256".to_string()];
        assert!(v.Verify(&Context::Background(), &raw).await.unwrap_err().to_string().contains("unsupported algorithm"));
    }
}
