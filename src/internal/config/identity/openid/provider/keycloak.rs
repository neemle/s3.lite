//! PORT OF go-src/internal/config/identity/openid/provider/keycloak.go (186 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Token - parses the output from IDP id_token.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Token {
    #[serde(rename = "access_token", default)]
    pub AccessToken: String,
    #[serde(rename = "expires_in", default)]
    pub Expiry: i64,
}

/// KeycloakProvider implements Provider interface for KeyCloak Identity Provider.
pub struct KeycloakProvider {
    // sync.Mutex (embedded) guards accessToken
    pub accessToken: parking_lot::Mutex<Token>, // internal value refreshed

    pub oeConfig: DiscoveryDoc,
    pub client: std::option::Option<reqwest::Client>, // http.Client; None == nil Transport
    pub adminURL: String,
    pub realm: String,
}

impl Default for KeycloakProvider {
    fn default() -> Self {
        KeycloakProvider {
            accessToken: parking_lot::Mutex::new(Token::default()),
            oeConfig: DiscoveryDoc::default(),
            client: None,
            adminURL: String::new(),
            realm: String::new(),
        }
    }
}

#[async_trait::async_trait]
impl Provider for KeycloakProvider {
    /// LoginWithUser authenticates username/password, not needed for Keycloak
    async fn LoginWithUser(&self, username: &str, password: &str) -> Result<()> {
        Err(ErrNotImplemented())
    }

    /// LoginWithClientID is implemented by Keycloak service account support
    async fn LoginWithClientID(&self, clientID: &str, clientSecret: &str) -> Result<()> {
        let mut values: Vec<(&str, &str)> = Vec::new();
        values.push(("client_id", clientID));
        values.push(("client_secret", clientSecret));
        values.push(("grant_type", "client_credentials"));

        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(values).finish();
        let client = self.client.clone().unwrap_or_default();
        let resp = client.post(&self.oeConfig.TokenEndpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send().await?;
        // defer resp.Body.Close()

        let accessToken: Token = serde_json::from_slice(&resp.bytes().await?)?;

        // k.Lock()
        *self.accessToken.lock() = accessToken;
        // k.Unlock()
        Ok(())
    }

    /// LookupUser lookup user by their userid.
    async fn LookupUser(&self, userid: &str) -> Result<User> {
        let mut reqURL = url::Url::parse(&self.adminURL)?;
        // req.URL.Path = path.Join(req.URL.Path, "realms", k.realm, "users", userid)
        let joined = path_Join(&[reqURL.path(), "realms", &self.realm, "users", userid]);
        reqURL.set_path(&joined);

        let accessToken = self.accessToken.lock().clone();
        if accessToken.AccessToken == "" {
            return Err(ErrAccessTokenExpired());
        }
        let client = self.client.clone().unwrap_or_default();
        let resp = client.get(reqURL)
            .header("Authorization", format!("Bearer {}", accessToken.AccessToken))
            .send().await?;
        // defer resp.Body.Close()
        let status = resp.status();
        match status.as_u16() {
            200 | 206 => {
                let u: User = serde_json::from_slice(&resp.bytes().await?)?;
                return Ok(u);
            }
            404 => {
                return Ok(User {
                    ID: userid.to_string(),
                    Enabled: false,
                    ..Default::default()
                });
            }
            401 => {
                return Err(ErrAccessTokenExpired());
            }
            _ => {}
        }
        Err(anyhow!("Unable to lookup - keycloak user lookup returned {}", status))
    }
}

/// Go's path.Join: joins non-empty elements with "/" and cleans the result.
fn path_Join(elem: &[&str]) -> String {
    let joined = elem.iter().filter(|e| !e.is_empty()).cloned().collect::<Vec<_>>().join("/");
    if joined.is_empty() {
        return String::new();
    }
    let rooted = joined.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if !out.is_empty() && *out.last().unwrap() != ".." {
                    out.pop();
                } else if !rooted {
                    out.push("..");
                }
            }
            s => out.push(s),
        }
    }
    let r = out.join("/");
    if rooted { format!("/{}", r) } else if r.is_empty() { ".".to_string() } else { r }
}

/// Option is a function type that accepts a pointer Target
/// (named Option_ to avoid shadowing std Option)
pub type Option_ = Box<dyn FnOnce(&mut KeycloakProvider) + Send>;

/// WithTransport provide custom transport
pub fn WithTransport(transport: std::option::Option<reqwest::Client>) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.client = transport;
    })
}

/// WithOpenIDConfig provide OpenID Endpoint configuration discovery document
pub fn WithOpenIDConfig(oeConfig: DiscoveryDoc) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.oeConfig = oeConfig;
    })
}

/// WithAdminURL provide admin URL configuration for Keycloak
pub fn WithAdminURL(url: String) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.adminURL = url;
    })
}

/// WithRealm provide realm configuration for Keycloak
pub fn WithRealm(realm: String) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.realm = realm;
    })
}

/// KeyCloak initializes a new keycloak provider
pub fn KeyCloak(opts: Vec<Option_>) -> Result<Arc<dyn Provider>> {
    let mut p = KeycloakProvider::default();

    for opt in opts {
        opt(&mut p);
    }

    if p.adminURL == "" {
        return Err(anyhow!("Admin URL cannot be empty"));
    }

    if let Err(err) = url::Url::parse(&p.adminURL) {
        return Err(anyhow!("Unable to parse the adminURL {}: {}", p.adminURL, err));
    }

    if p.client.is_none() {
        p.client = Some(reqwest::Client::new()); // http.DefaultTransport
    }

    if p.oeConfig.TokenEndpoint == "" {
        return Err(anyhow!("missing OpenID token endpoint"));
    }

    if p.realm == "" {
        p.realm = "master".to_string(); // default realm
    }

    Ok(Arc::new(p))
}
