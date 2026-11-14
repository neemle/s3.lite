//! vendor shim `oauth2` (owner: G2) -- stand-in for golang.org/x/oauth2 (Config, Endpoint, Token, AuthCodeURL, Exchange).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// AuthStyle represents how requests for tokens are authenticated to the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AuthStyle {
    /// AuthStyleAutoDetect means to auto-detect which authentication style the provider wants.
    #[default]
    AuthStyleAutoDetect,
    /// AuthStyleInParams sends the "client_id" and "client_secret" in the POST body as application/x-www-form-urlencoded parameters.
    AuthStyleInParams,
    /// AuthStyleInHeader sends the client_id and client_password using HTTP Basic Authorization.
    AuthStyleInHeader,
}
pub use AuthStyle::*;

/// Endpoint represents an OAuth 2.0 provider's authorization and token endpoint URLs.
#[derive(Clone, Debug, Default)]
pub struct Endpoint {
    pub AuthURL: String,
    pub DeviceAuthURL: String,
    pub TokenURL: String,
    /// AuthStyle optionally specifies how the endpoint wants the client ID & client secret sent.
    pub AuthStyle: AuthStyle,
}

/// Config describes a typical 3-legged OAuth2 flow, with both the client application information and the server's endpoint URLs.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub ClientID: String,
    pub ClientSecret: String,
    pub Endpoint: Endpoint,
    /// RedirectURL is the URL to redirect users going through the OAuth flow, after the resource owner's URLs.
    pub RedirectURL: String,
    pub Scopes: Vec<String>,
}

/// AuthCodeOption is passed to Config.AuthCodeURL.
#[derive(Clone, Debug, Default)]
pub struct AuthCodeOption {
    pub key: String,
    pub value: String,
}

pub fn SetAuthURLParam(key: &str, value: &str) -> AuthCodeOption {
    AuthCodeOption { key: key.to_string(), value: value.to_string() }
}

pub fn AccessTypeOnline() -> AuthCodeOption {
    SetAuthURLParam("access_type", "online")
}
pub fn AccessTypeOffline() -> AuthCodeOption {
    SetAuthURLParam("access_type", "offline")
}
pub fn ApprovalForce() -> AuthCodeOption {
    SetAuthURLParam("prompt", "consent")
}

/// Token represents the credentials used to authorize the requests to access protected resources on the OAuth 2.0 provider's backend.
#[derive(Clone, Debug, Default)]
pub struct Token {
    pub AccessToken: String,
    pub TokenType: String,
    pub RefreshToken: String,
    pub Expiry: Option<crate::domain::kernel::gotime::Time>,
    raw: serde_json::Value,
}

impl Token {
    /// Type returns t.TokenType if non-empty, else "Bearer".
    pub fn Type(&self) -> String {
        if self.TokenType.eq_ignore_ascii_case("bearer") {
            return "Bearer".to_string();
        }
        if self.TokenType.eq_ignore_ascii_case("mac") {
            return "MAC".to_string();
        }
        if self.TokenType.eq_ignore_ascii_case("basic") {
            return "Basic".to_string();
        }
        if !self.TokenType.is_empty() {
            return self.TokenType.clone();
        }
        "Bearer".to_string()
    }

    /// Extra returns an extra field. Extra fields are key-value pairs returned by the server as a part of the token retrieval response.
    pub fn Extra(&self, key: &str) -> Option<serde_json::Value> {
        match &self.raw {
            serde_json::Value::Object(m) => m.get(key).cloned(),
            _ => None,
        }
    }

    /// Valid reports whether t has an AccessToken and is not expired.
    pub fn Valid(&self) -> bool {
        !self.AccessToken.is_empty() && !self.expired()
    }

    fn expired(&self) -> bool {
        match self.Expiry {
            None => false,
            // expiryDelta = 10s
            Some(e) => e - chrono::Duration::seconds(10) < crate::domain::kernel::gotime::Now(),
        }
    }

    /// WithExtra returns a new Token that's a clone of t, but using the provided raw extra map.
    pub fn WithExtra(&self, extra: serde_json::Value) -> Token {
        let mut t = self.clone();
        t.raw = extra;
        t
    }
}

fn queryEscape(s: &str) -> String {
    super::net_url::QueryEscape(s)
}

impl Config {
    /// AuthCodeURL returns a URL to OAuth 2.0 provider's consent page that asks for permissions for the required scopes explicitly.
    pub fn AuthCodeURL(&self, state: &str) -> String {
        self.AuthCodeURLWithOpts(state, &[])
    }

    pub fn AuthCodeURLWithOpts(&self, state: &str, opts: &[AuthCodeOption]) -> String {
        let mut buf = String::new();
        buf.push_str(&self.Endpoint.AuthURL);
        let mut v: Vec<(String, String)> = vec![
            ("response_type".to_string(), "code".to_string()),
            ("client_id".to_string(), self.ClientID.clone()),
        ];
        if !self.RedirectURL.is_empty() {
            v.push(("redirect_uri".to_string(), self.RedirectURL.clone()));
        }
        if !self.Scopes.is_empty() {
            v.push(("scope".to_string(), self.Scopes.join(" ")));
        }
        if !state.is_empty() {
            v.push(("state".to_string(), state.to_string()));
        }
        for o in opts {
            v.retain(|(k, _)| k != &o.key);
            v.push((o.key.clone(), o.value.clone()));
        }
        // url.Values.Encode sorts by key
        v.sort_by(|a, b| a.0.cmp(&b.0));
        let enc: Vec<String> = v.iter().map(|(k, val)| format!("{}={}", queryEscape(k), queryEscape(val))).collect();
        if buf.contains('?') {
            buf.push('&');
        } else {
            buf.push('?');
        }
        buf.push_str(&enc.join("&"));
        buf
    }

    /// Exchange converts an authorization code into a token.
    pub async fn Exchange<C>(&self, ctx: C, code: &str) -> Result<Token> {
        self.ExchangeWithOpts(ctx, code, &[]).await
    }

    pub async fn ExchangeWithOpts<C>(&self, _ctx: C, code: &str, opts: &[AuthCodeOption]) -> Result<Token> {
        let mut form: Vec<(String, String)> = vec![
            ("grant_type".to_string(), "authorization_code".to_string()),
            ("code".to_string(), code.to_string()),
        ];
        if !self.RedirectURL.is_empty() {
            form.push(("redirect_uri".to_string(), self.RedirectURL.clone()));
        }
        for o in opts {
            form.retain(|(k, _)| k != &o.key);
            form.push((o.key.clone(), o.value.clone()));
        }
        self.retrieveToken(form).await
    }

    async fn retrieveToken(&self, form: Vec<(String, String)>) -> Result<Token> {
        let styles: Vec<AuthStyle> = match self.Endpoint.AuthStyle {
            AuthStyleAutoDetect => vec![AuthStyleInHeader, AuthStyleInParams],
            s => vec![s],
        };
        let mut last: Option<Error> = None;
        for style in styles {
            match self.doTokenRequest(&form, style).await {
                Ok(t) => return Ok(t),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("oauth2: cannot fetch token")))
    }

    async fn doTokenRequest(&self, form: &[(String, String)], style: AuthStyle) -> Result<Token> {
        let client = reqwest::Client::new();
        let mut form: Vec<(String, String)> = form.to_vec();
        let mut req = client.post(&self.Endpoint.TokenURL);
        match style {
            AuthStyleInParams => {
                if !self.ClientID.is_empty() {
                    form.push(("client_id".to_string(), self.ClientID.clone()));
                }
                if !self.ClientSecret.is_empty() {
                    form.push(("client_secret".to_string(), self.ClientSecret.clone()));
                }
            }
            _ => {
                req = req.basic_auth(queryEscape(&self.ClientID), Some(queryEscape(&self.ClientSecret)));
            }
        }
        let body_str = form.iter().map(|(k, v)| format!("{}={}", queryEscape(k), queryEscape(v))).collect::<Vec<_>>().join("&");
        let resp = req
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body_str)
            .send()
            .await?;
        let status = resp.status();
        let body = resp.bytes().await?;
        if !status.is_success() {
            bail!("oauth2: cannot fetch token: {}\nResponse: {}", status, String::from_utf8_lossy(&body));
        }
        let raw: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => {
                // application/x-www-form-urlencoded fallback
                let vals = super::net_url::ParseQuery(&String::from_utf8_lossy(&body))?;
                let mut m = serde_json::Map::new();
                for (k, v) in vals.0.iter() {
                    m.insert(k.clone(), serde_json::Value::String(v.get(0).cloned().unwrap_or_default()));
                }
                serde_json::Value::Object(m)
            }
        };
        let s = |k: &str| raw.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mut t = Token {
            AccessToken: s("access_token"),
            TokenType: s("token_type"),
            RefreshToken: s("refresh_token"),
            Expiry: None,
            raw: raw.clone(),
        };
        let exp = match raw.get("expires_in") {
            Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0),
            Some(serde_json::Value::String(st)) => st.parse::<i64>().unwrap_or(0),
            _ => 0,
        };
        if exp != 0 {
            t.Expiry = Some(crate::domain::kernel::gotime::Now() + chrono::Duration::seconds(exp));
        }
        if t.AccessToken.is_empty() {
            bail!("oauth2: server response missing access_token");
        }
        Ok(t)
    }
}
