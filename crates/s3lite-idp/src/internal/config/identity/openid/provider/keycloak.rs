//! PORT OF go-src/internal/config/identity/openid/provider/keycloak.go (186 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// Token - parses the output from IDP id_token.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Token {
    #[serde(rename = "access_token", default)]
    pub access_token: String,
    #[serde(rename = "expires_in", default)]
    pub expiry: i64,
}

/// KeycloakProvider implements Provider interface for KeyCloak Identity Provider.
pub struct KeycloakProvider {
    // sync.Mutex (embedded) guards accessToken
    pub access_token: parking_lot::Mutex<Token>, // internal value refreshed

    pub oe_config: DiscoveryDoc,
    pub client: std::option::Option<reqwest::Client>, // http.Client; None == nil Transport
    pub admin_url: String,
    pub realm: String,
}

impl Default for KeycloakProvider {
    fn default() -> Self {
        KeycloakProvider {
            access_token: parking_lot::Mutex::new(Token::default()),
            oe_config: DiscoveryDoc::default(),
            client: None,
            admin_url: String::new(),
            realm: String::new(),
        }
    }
}

#[async_trait::async_trait]
impl Provider for KeycloakProvider {
    /// LoginWithUser authenticates username/password, not needed for Keycloak
    async fn login_with_user(&self, _username: &str, _password: &str) -> Result<()> {
        Err(err_not_implemented())
    }

    /// LoginWithClientID is implemented by Keycloak service account support
    async fn login_with_client_id(&self, client_id: &str, client_secret: &str) -> Result<()> {
        let mut values: Vec<(&str, &str)> = Vec::new();
        values.push(("client_id", client_id));
        values.push(("client_secret", client_secret));
        values.push(("grant_type", "client_credentials"));

        let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(values).finish();
        let client = self.client.clone().unwrap_or_default();
        let response = client.post(&self.oe_config.token_endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send().await?;
        // defer resp.Body.Close()

        let access_token: Token = serde_json::from_slice(&response.bytes().await?)?;

        // k.Lock()
        *self.access_token.lock() = access_token;
        // k.Unlock()
        Ok(())
    }

    /// LookupUser lookup user by their userid.
    async fn lookup_user(&self, userid: &str) -> Result<User> {
        let mut req_url = url::Url::parse(&self.admin_url)?;
        // req.URL.Path = path.Join(req.URL.Path, "realms", k.realm, "users", userid)
        let joined = path_join(&[req_url.path(), "realms", &self.realm, "users", userid]);
        req_url.set_path(&joined);

        let access_token = self.access_token.lock().clone();
        if access_token.access_token == "" {
            return Err(err_access_token_expired());
        }
        let client = self.client.clone().unwrap_or_default();
        let response = client.get(req_url)
            .header("Authorization", format!("Bearer {}", access_token.access_token))
            .send().await?;
        // defer resp.Body.Close()
        let status = response.status();
        match status.as_u16() {
            200 | 206 => {
                let u: User = serde_json::from_slice(&response.bytes().await?)?;
                return Ok(u);
            }
            404 => {
                return Ok(User {
                    id: userid.to_string(),
                    enabled: false,
                    ..Default::default()
                });
            }
            401 => {
                return Err(err_access_token_expired());
            }
            _ => {}
        }
        Err(anyhow!("Unable to lookup - keycloak user lookup returned {}", status))
    }
}

/// Go's path.Join: joins non-empty elements with "/" and cleans the result.
fn path_join(element: &[&str]) -> String {
    let joined = element.iter().filter(|e| !e.is_empty()).copied().collect::<Vec<_>>().join("/");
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
pub fn with_transport(transport: std::option::Option<reqwest::Client>) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.client = transport;
    })
}

/// WithOpenIDConfig provide OpenID Endpoint configuration discovery document
pub fn with_open_id_config(oe_config: DiscoveryDoc) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.oe_config = oe_config;
    })
}

/// WithAdminURL provide admin URL configuration for Keycloak
pub fn with_admin_url(url: String) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.admin_url = url;
    })
}

/// WithRealm provide realm configuration for Keycloak
pub fn with_realm(realm: String) -> Option_ {
    Box::new(move |p: &mut KeycloakProvider| {
        p.realm = realm;
    })
}

/// KeyCloak initializes a new keycloak provider
pub fn key_cloak(options: Vec<Option_>) -> Result<Arc<dyn Provider>> {
    let mut p = KeycloakProvider::default();

    for opt in options {
        opt(&mut p);
    }

    if p.admin_url == "" {
        return Err(anyhow!("Admin URL cannot be empty"));
    }

    if let Err(error) = url::Url::parse(&p.admin_url) {
        return Err(anyhow!("Unable to parse the adminURL {}: {}", p.admin_url, error));
    }

    if p.client.is_none() {
        p.client = Some(reqwest::Client::new()); // http.DefaultTransport
    }

    if p.oe_config.token_endpoint == "" {
        return Err(anyhow!("missing OpenID token endpoint"));
    }

    if p.realm == "" {
        p.realm = "master".to_string(); // default realm
    }

    Ok(Arc::new(p))
}
